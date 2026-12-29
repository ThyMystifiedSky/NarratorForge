//! Durable job scheduler. State lives in SQLite; this holds only what is running right now.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use nf_core::{Event, EventBus, Job, JobId, JobKind, JobStatus, ResourceRequirements};
use nf_database::{Db, DbError, NewJob, TransitionData};
use serde_json::Value;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

const POLL_INTERVAL: Duration = Duration::from_secs(2);
const MAX_CPU_JOBS: usize = 2;

#[derive(Debug)]
pub enum JobError {
    Cancelled,
    /// Stopped at a safe point because a pause was asked for. Recorded as interrupted with
    /// `{"paused": true}` as its result, so dependents keep waiting and a retry resumes it.
    Paused,
    Failed {
        message: String,
        retryable: bool,
    },
}

/// The result recorded on a job that stopped because it was paused.
pub fn paused_result() -> Value {
    serde_json::json!({ "paused": true })
}

/// The message a running job shows between a pause request and the pause.
pub const PAUSING_MESSAGE: &str = "Pausing after the current passage";

impl JobError {
    pub fn fatal(message: impl Into<String>) -> Self {
        Self::Failed {
            message: message.into(),
            retryable: false,
        }
    }
}

#[async_trait]
pub trait JobHandler: Send + Sync {
    fn kind(&self) -> JobKind;

    /// Asked at dispatch time, so a handler can account for memory it already holds.
    async fn requirements(&self, job: &Job) -> ResourceRequirements;

    /// Whether `run` watches `JobContext::pause_requested` and stops with
    /// `JobError::Paused` at a point where a retry loses nothing.
    fn pausable(&self) -> bool {
        false
    }

    async fn run(&self, context: JobContext) -> Result<Value, JobError>;
}

/// Where free GPU memory comes from; `None` means unknown, which does not block.
pub trait VramProbe: Send + Sync {
    fn free_vram_mib(&self) -> Option<u64>;
}

#[derive(Clone)]
pub struct JobContext {
    pub job: Job,
    pub cancel: CancellationToken,
    pause: CancellationToken,
    db: Db,
    events: EventBus,
}

impl JobContext {
    /// True once someone asked this job to pause at its next safe point.
    pub fn pause_requested(&self) -> bool {
        self.pause.is_cancelled()
    }

    pub async fn progress(&self, fraction: f64, message: &str) {
        if let Err(error) = self
            .db
            .set_progress(self.job.id, fraction, Some(message))
            .await
        {
            tracing::warn!(%error, "could not record progress");
            return;
        }
        publish_job(&self.db, &self.events, self.job.id).await;
    }

    /// Fire-and-forget progress for synchronous callbacks. Updates are applied in order.
    pub fn progress_channel(&self) -> ProgressSender {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(f64, String)>();
        let context = self.clone();
        let task = tokio::spawn(async move {
            while let Some((fraction, message)) = rx.recv().await {
                context.progress(fraction, &message).await;
            }
        });
        ProgressSender { tx, task }
    }

    pub fn events(&self) -> &EventBus {
        &self.events
    }
}

pub struct ProgressSender {
    tx: tokio::sync::mpsc::UnboundedSender<(f64, String)>,
    task: tokio::task::JoinHandle<()>,
}

impl ProgressSender {
    pub fn send(&self, fraction: f64, message: impl Into<String>) {
        let _ = self.tx.send((fraction, message.into()));
    }

    /// Waits until every update is stored.
    pub async fn finish(self) {
        drop(self.tx);
        let _ = self.task.await;
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SchedulerError {
    #[error(transparent)]
    Db(#[from] DbError),
    #[error("job is {0} and cannot be cancelled")]
    NotCancellable(JobStatus),
    #[error("job is {0} and cannot be retried")]
    NotRetryable(JobStatus),
    #[error("{0}")]
    NotPausable(String),
}

struct Running {
    cancel: CancellationToken,
    pause: CancellationToken,
    pausable: bool,
    gpu: bool,
}

struct Inner {
    db: Db,
    events: EventBus,
    probe: Arc<dyn VramProbe>,
    handlers: HashMap<JobKind, Arc<dyn JobHandler>>,
    running: Mutex<HashMap<JobId, Running>>,
    wake: Notify,
    stop: CancellationToken,
    tasks: TaskTracker,
}

impl Inner {
    fn running(&self) -> MutexGuard<'_, HashMap<JobId, Running>> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[derive(Clone)]
pub struct Scheduler {
    inner: Arc<Inner>,
}

impl Scheduler {
    /// Marks jobs left `running` by a previous process as interrupted, then starts dispatching.
    pub async fn start(
        db: Db,
        events: EventBus,
        probe: Arc<dyn VramProbe>,
        handlers: Vec<Arc<dyn JobHandler>>,
    ) -> Result<Self, SchedulerError> {
        let recovered = db.recover_interrupted().await?;
        if !recovered.is_empty() {
            tracing::warn!(
                count = recovered.len(),
                "marked unfinished jobs as interrupted"
            );
        }
        let inner = Arc::new(Inner {
            db,
            events,
            probe,
            handlers: handlers.into_iter().map(|h| (h.kind(), h)).collect(),
            running: Mutex::default(),
            wake: Notify::new(),
            stop: CancellationToken::new(),
            tasks: TaskTracker::new(),
        });
        let dispatcher = inner.clone();
        inner.tasks.spawn(async move {
            loop {
                if let Err(error) = dispatch(&dispatcher).await {
                    tracing::error!(%error, "scheduler dispatch failed");
                }
                tokio::select! {
                    () = dispatcher.stop.cancelled() => break,
                    () = dispatcher.wake.notified() => {}
                    () = tokio::time::sleep(POLL_INTERVAL) => {}
                }
            }
        });
        Ok(Self { inner })
    }

    pub async fn submit(&self, job: NewJob) -> Result<Job, SchedulerError> {
        let job = self.inner.db.create_job(job).await?;
        self.inner.events.publish(Event::Job {
            job: Box::new(job.clone()),
        });
        self.inner.wake.notify_one();
        Ok(job)
    }

    pub async fn cancel(&self, id: JobId) -> Result<Job, SchedulerError> {
        // Two passes cover a queued job being claimed while we look at it.
        for _ in 0..2 {
            let job = self.inner.db.job(id).await?;
            match job.status {
                JobStatus::Running => {
                    self.inner.db.request_cancel(id).await?;
                    if let Some(running) = self.inner.running().get(&id) {
                        running.cancel.cancel();
                    }
                    publish_job(&self.inner.db, &self.inner.events, id).await;
                    return Ok(self.inner.db.job(id).await?);
                }
                JobStatus::Queued | JobStatus::Interrupted | JobStatus::Failed => {
                    let result = self
                        .inner
                        .db
                        .transition(
                            id,
                            job.status,
                            JobStatus::Cancelled,
                            TransitionData::default(),
                        )
                        .await;
                    match result {
                        Ok(job) => {
                            self.inner.events.publish(Event::Job {
                                job: Box::new(job.clone()),
                            });
                            self.inner.wake.notify_one();
                            return Ok(job);
                        }
                        Err(DbError::InvalidTransition { .. }) => continue,
                        Err(error) => return Err(error.into()),
                    }
                }
                other => return Err(SchedulerError::NotCancellable(other)),
            }
        }
        Err(SchedulerError::NotCancellable(
            self.inner.db.job(id).await?.status,
        ))
    }

    /// Asks a running job to stop at its next safe point. It then becomes `interrupted`
    /// with a paused result, and `retry` resumes it. Asking twice is harmless.
    pub async fn pause(&self, id: JobId) -> Result<Job, SchedulerError> {
        let job = self.inner.db.job(id).await?;
        if job.status != JobStatus::Running {
            return Err(SchedulerError::NotPausable(format!(
                "job is {} and cannot be paused",
                job.status
            )));
        }
        let requested = {
            let running = self.inner.running();
            match running.get(&id) {
                Some(r) if r.pausable => {
                    r.pause.cancel();
                    true
                }
                Some(_) => false,
                // Finished between the two looks; report what it is now.
                None => true,
            }
        };
        if !requested {
            return Err(SchedulerError::NotPausable(format!(
                "{} jobs cannot be paused; cancel it instead",
                job.kind
            )));
        }
        self.inner
            .db
            .set_progress(id, job.progress, Some(PAUSING_MESSAGE))
            .await?;
        publish_job(&self.inner.db, &self.inner.events, id).await;
        Ok(self.inner.db.job(id).await?)
    }

    pub async fn retry(&self, id: JobId) -> Result<Job, SchedulerError> {
        let job = self.inner.db.job(id).await?;
        if !job.status.can_transition_to(JobStatus::Queued) || job.status == JobStatus::Running {
            return Err(SchedulerError::NotRetryable(job.status));
        }
        self.inner.db.reset_attempts(id).await?;
        let job = self
            .inner
            .db
            .transition(id, job.status, JobStatus::Queued, TransitionData::default())
            .await?;
        self.inner.events.publish(Event::Job {
            job: Box::new(job.clone()),
        });
        self.inner.wake.notify_one();
        Ok(job)
    }

    pub fn is_gpu_busy(&self) -> bool {
        self.inner.running().values().any(|r| r.gpu)
    }

    /// Stops dispatching and cancels running work, which is recorded as interrupted.
    pub async fn shutdown(&self) {
        self.inner.stop.cancel();
        for running in self.inner.running().values() {
            running.cancel.cancel();
        }
        self.inner.tasks.close();
        if tokio::time::timeout(Duration::from_secs(30), self.inner.tasks.wait())
            .await
            .is_err()
        {
            tracing::error!(
                "jobs did not stop in time; they will be marked interrupted on restart"
            );
        }
    }
}

async fn publish_job(db: &Db, events: &EventBus, id: JobId) {
    match db.job(id).await {
        Ok(job) => events.publish(Event::Job { job: Box::new(job) }),
        Err(error) => tracing::warn!(%error, "could not load job for event"),
    }
}

async fn dispatch(inner: &Arc<Inner>) -> Result<(), SchedulerError> {
    for id in inner.db.blocked_jobs().await? {
        let data = TransitionData {
            error: Some("a job this one depends on failed or was cancelled"),
            ..Default::default()
        };
        inner
            .db
            .transition(id, JobStatus::Queued, JobStatus::Failed, data)
            .await?;
        publish_job(&inner.db, &inner.events, id).await;
    }

    let margin = inner.db.runtime_settings().await?.vram_safety_margin_mib;
    // Once a GPU job has to wait, later ones must not overtake and starve it.
    let mut gpu_blocked = false;
    for job in inner.db.ready_jobs().await? {
        if inner.stop.is_cancelled() {
            break;
        }
        let Some(handler) = inner.handlers.get(&job.kind).cloned() else {
            let data = TransitionData {
                error: Some("no handler for this job kind"),
                ..Default::default()
            };
            inner
                .db
                .transition(job.id, JobStatus::Queued, JobStatus::Failed, data)
                .await?;
            publish_job(&inner.db, &inner.events, job.id).await;
            continue;
        };
        let needs = handler.requirements(&job).await;
        let (gpu_busy, cpu_running) = {
            let running = inner.running();
            (
                running.values().any(|r| r.gpu),
                running.values().filter(|r| !r.gpu).count(),
            )
        };
        if needs.gpu && (gpu_busy || gpu_blocked) || !needs.gpu && cpu_running >= MAX_CPU_JOBS {
            continue;
        }
        if needs.vram_mib > 0
            && let Some(free) = inner.probe.free_vram_mib()
            && free < needs.vram_mib + margin
        {
            gpu_blocked |= needs.gpu;
            let message = format!(
                "Waiting for GPU memory: needs {} MiB plus a {margin} MiB margin, {} MiB free. \
                 Other applications may be using the GPU.",
                needs.vram_mib,
                // Rounded so small fluctuations do not rewrite the message every poll.
                free / 256 * 256
            );
            if inner.db.set_waiting_message(job.id, &message).await? {
                publish_job(&inner.db, &inner.events, job.id).await;
            }
            continue;
        }

        // Registered before claiming so a cancel can never miss a running job.
        let cancel = CancellationToken::new();
        let pause = CancellationToken::new();
        inner.running().insert(
            job.id,
            Running {
                cancel: cancel.clone(),
                pause: pause.clone(),
                pausable: handler.pausable(),
                gpu: needs.gpu,
            },
        );
        let claimed = match inner.db.claim_job(job.id).await {
            Ok(Some(claimed)) => claimed,
            Ok(None) => {
                inner.running().remove(&job.id);
                continue;
            }
            Err(error) => {
                inner.running().remove(&job.id);
                return Err(error.into());
            }
        };
        inner.events.publish(Event::Job {
            job: Box::new(claimed.clone()),
        });
        let owner = inner.clone();
        inner
            .tasks
            .spawn(async move { execute(owner, handler, claimed, cancel, pause).await });
    }
    Ok(())
}

async fn execute(
    inner: Arc<Inner>,
    handler: Arc<dyn JobHandler>,
    job: Job,
    cancel: CancellationToken,
    pause: CancellationToken,
) {
    let id = job.id;
    let context = JobContext {
        job: job.clone(),
        cancel: cancel.clone(),
        pause,
        db: inner.db.clone(),
        events: inner.events.clone(),
    };
    // A separate task turns a handler panic into a failed job instead of a stuck one.
    let outcome = tokio::spawn(async move { handler.run(context).await })
        .await
        .unwrap_or_else(|e| Err(JobError::fatal(format!("job handler crashed: {e}"))));

    let stopping = inner.stop.is_cancelled();
    let mut message = None;
    let (to, result, error): (JobStatus, Option<Value>, Option<String>) = match outcome {
        Ok(value) => (JobStatus::Succeeded, Some(value), None),
        Err(JobError::Paused) => {
            message = Some("Paused");
            (JobStatus::Interrupted, Some(paused_result()), None)
        }
        Err(_) if stopping => (
            JobStatus::Interrupted,
            None,
            Some("NarratorForge shut down while this job was running".into()),
        ),
        Err(JobError::Cancelled) => (JobStatus::Cancelled, None, None),
        Err(JobError::Failed { message, retryable }) => {
            if retryable && job.attempts < job.max_attempts && !cancel.is_cancelled() {
                (JobStatus::Queued, None, Some(message))
            } else {
                (JobStatus::Failed, None, Some(message))
            }
        }
    };
    let data = TransitionData {
        result: result.as_ref(),
        error: error.as_deref(),
        message,
    };
    if let Err(error) = inner.db.transition(id, JobStatus::Running, to, data).await {
        tracing::error!(%error, job = %id, "could not record job outcome");
    }
    inner.running().remove(&id);
    publish_job(&inner.db, &inner.events, id).await;
    inner.wake.notify_one();
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    use super::*;
    use serde_json::json;

    /// Behaviour is chosen by `params.mode`.
    #[derive(Default)]
    struct Fake {
        active: AtomicUsize,
        peak: AtomicUsize,
        order: Mutex<Vec<i64>>,
    }

    struct FakeHandler(Arc<Fake>, JobKind);

    #[async_trait]
    impl JobHandler for FakeHandler {
        fn kind(&self) -> JobKind {
            self.1
        }

        async fn requirements(&self, job: &Job) -> ResourceRequirements {
            ResourceRequirements {
                gpu: self.1 == JobKind::SpeechSynthesis,
                vram_mib: job.params["vram"].as_u64().unwrap_or(0),
            }
        }

        fn pausable(&self) -> bool {
            self.1 == JobKind::SpeechSynthesis
        }

        async fn run(&self, context: JobContext) -> Result<Value, JobError> {
            let now = self.0.active.fetch_add(1, Ordering::SeqCst) + 1;
            self.0.peak.fetch_max(now, Ordering::SeqCst);
            self.0.order.lock().unwrap().push(context.job.priority);
            let result = match context.job.params["mode"].as_str().unwrap_or("ok") {
                "wait" => {
                    context.cancel.cancelled().await;
                    Err(JobError::Cancelled)
                }
                // Works in small steps and stops between them once asked to pause.
                "steps" => loop {
                    if context.cancel.is_cancelled() {
                        break Err(JobError::Cancelled);
                    }
                    if context.pause_requested() {
                        break Err(JobError::Paused);
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                },
                "flaky" => Err(JobError::Failed {
                    message: "transient".into(),
                    retryable: true,
                }),
                "panic" => panic!("boom"),
                _ => {
                    tokio::time::sleep(Duration::from_millis(30)).await;
                    Ok(json!({"done": true}))
                }
            };
            self.0.active.fetch_sub(1, Ordering::SeqCst);
            result
        }
    }

    struct Probe(Arc<AtomicU64>);

    impl VramProbe for Probe {
        fn free_vram_mib(&self) -> Option<u64> {
            Some(self.0.load(Ordering::SeqCst))
        }
    }

    struct Harness {
        _dir: tempfile::TempDir,
        db: Db,
        scheduler: Scheduler,
        fake: Arc<Fake>,
        free_vram: Arc<AtomicU64>,
    }

    async fn harness() -> Harness {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("t.db")).await.unwrap();
        harness_with(dir, db).await
    }

    async fn harness_with(dir: tempfile::TempDir, db: Db) -> Harness {
        let fake = Arc::new(Fake::default());
        let free_vram = Arc::new(AtomicU64::new(32_000));
        let scheduler = Scheduler::start(
            db.clone(),
            EventBus::default(),
            Arc::new(Probe(free_vram.clone())),
            vec![
                Arc::new(FakeHandler(fake.clone(), JobKind::SpeechSynthesis)),
                Arc::new(FakeHandler(fake.clone(), JobKind::ModelVerify)),
            ],
        )
        .await
        .unwrap();
        Harness {
            _dir: dir,
            db,
            scheduler,
            fake,
            free_vram,
        }
    }

    fn gpu_job(params: Value) -> NewJob {
        NewJob::new(JobKind::SpeechSynthesis, params)
    }

    async fn wait_for(db: &Db, id: JobId, status: JobStatus) -> Job {
        for _ in 0..500 {
            let job = db.job(id).await.unwrap();
            if job.status == status {
                return job;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("job never became {status}: {:?}", db.job(id).await.unwrap());
    }

    #[tokio::test]
    async fn gpu_jobs_run_one_at_a_time_in_priority_order() {
        let h = harness().await;
        let blocker = h
            .scheduler
            .submit(gpu_job(json!({"mode": "wait"})))
            .await
            .unwrap();
        wait_for(&h.db, blocker.id, JobStatus::Running).await;
        let low = h.scheduler.submit(gpu_job(json!({}))).await.unwrap();
        let high = h
            .scheduler
            .submit(NewJob {
                priority: 5,
                ..gpu_job(json!({}))
            })
            .await
            .unwrap();
        h.scheduler.cancel(blocker.id).await.unwrap();
        wait_for(&h.db, blocker.id, JobStatus::Cancelled).await;
        wait_for(&h.db, low.id, JobStatus::Succeeded).await;
        wait_for(&h.db, high.id, JobStatus::Succeeded).await;
        assert_eq!(h.fake.peak.load(Ordering::SeqCst), 1);
        assert_eq!(*h.fake.order.lock().unwrap(), [0, 5, 0]);
        h.scheduler.shutdown().await;
    }

    #[tokio::test]
    async fn retries_are_bounded_and_panics_fail_the_job() {
        let h = harness().await;
        let flaky = h
            .scheduler
            .submit(NewJob {
                max_attempts: 3,
                ..gpu_job(json!({"mode": "flaky"}))
            })
            .await
            .unwrap();
        let job = wait_for(&h.db, flaky.id, JobStatus::Failed).await;
        assert_eq!(job.attempts, 3);
        assert_eq!(job.error.as_deref(), Some("transient"));

        let panics = h
            .scheduler
            .submit(gpu_job(json!({"mode": "panic"})))
            .await
            .unwrap();
        let job = wait_for(&h.db, panics.id, JobStatus::Failed).await;
        assert!(job.error.unwrap().contains("crashed"));
        // The GPU slot was released.
        let next = h.scheduler.submit(gpu_job(json!({}))).await.unwrap();
        wait_for(&h.db, next.id, JobStatus::Succeeded).await;
        h.scheduler.shutdown().await;
    }

    #[tokio::test]
    async fn waits_for_vram_without_spending_an_attempt() {
        let h = harness().await;
        h.free_vram.store(4_000, Ordering::SeqCst);
        let job = h
            .scheduler
            .submit(gpu_job(json!({"vram": 9_000})))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(150)).await;
        let waiting = h.db.job(job.id).await.unwrap();
        assert_eq!((waiting.status, waiting.attempts), (JobStatus::Queued, 0));
        assert!(
            waiting
                .message
                .unwrap()
                .starts_with("Waiting for GPU memory")
        );
        h.free_vram.store(20_000, Ordering::SeqCst);
        wait_for(&h.db, job.id, JobStatus::Succeeded).await;
        h.scheduler.shutdown().await;
    }

    #[tokio::test]
    async fn shutdown_interrupts_and_restart_does_not_rerun() {
        let h = harness().await;
        let job = h
            .scheduler
            .submit(gpu_job(json!({"mode": "wait"})))
            .await
            .unwrap();
        wait_for(&h.db, job.id, JobStatus::Running).await;
        h.scheduler.shutdown().await;
        assert_eq!(
            h.db.job(job.id).await.unwrap().status,
            JobStatus::Interrupted
        );

        let restarted = harness_with(h._dir, h.db).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(
            restarted.db.job(job.id).await.unwrap().status,
            JobStatus::Interrupted
        );
        assert_eq!(restarted.fake.order.lock().unwrap().len(), 0);
        // An explicit retry does run it again.
        restarted.scheduler.retry(job.id).await.unwrap();
        wait_for(&restarted.db, job.id, JobStatus::Running).await;
        restarted.scheduler.shutdown().await;
    }

    #[tokio::test]
    async fn a_paused_job_keeps_its_dependents_waiting_and_retry_resumes_it() {
        let h = harness().await;
        let first = h
            .scheduler
            .submit(gpu_job(json!({"mode": "steps"})))
            .await
            .unwrap();
        let second = h
            .scheduler
            .submit(NewJob {
                depends_on: vec![first.id],
                ..gpu_job(json!({}))
            })
            .await
            .unwrap();
        wait_for(&h.db, first.id, JobStatus::Running).await;
        let pausing = h.scheduler.pause(first.id).await.unwrap();
        // pause() reads the job after signalling the worker. The worker may
        // already have finished its current step and persisted the pause.
        match pausing.status {
            JobStatus::Running => assert_eq!(pausing.message.as_deref(), Some(PAUSING_MESSAGE)),
            JobStatus::Interrupted => assert_eq!(pausing.message.as_deref(), Some("Paused")),
            other => panic!("unexpected job state after pause: {other:?}"),
        }

        let paused = wait_for(&h.db, first.id, JobStatus::Interrupted).await;
        assert_eq!(paused.result, Some(paused_result()));
        assert_eq!(paused.message.as_deref(), Some("Paused"));
        assert_eq!(paused.error, None);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(h.db.job(second.id).await.unwrap().status, JobStatus::Queued);
        assert!(matches!(
            h.scheduler.pause(first.id).await,
            Err(SchedulerError::NotPausable(_))
        ));

        // Resuming clears the paused result and runs it again; the dependent follows.
        let resumed = h.scheduler.retry(first.id).await.unwrap();
        assert_eq!(resumed.result, None);
        wait_for(&h.db, first.id, JobStatus::Running).await;
        h.scheduler.cancel(first.id).await.unwrap();
        wait_for(&h.db, second.id, JobStatus::Failed).await;
        h.scheduler.shutdown().await;
    }

    #[tokio::test]
    async fn jobs_that_do_not_watch_for_a_pause_refuse_one() {
        let h = harness().await;
        let job = h
            .scheduler
            .submit(NewJob::new(JobKind::ModelVerify, json!({"mode": "wait"})))
            .await
            .unwrap();
        wait_for(&h.db, job.id, JobStatus::Running).await;
        assert!(matches!(
            h.scheduler.pause(job.id).await,
            Err(SchedulerError::NotPausable(_))
        ));
        assert_eq!(h.db.job(job.id).await.unwrap().status, JobStatus::Running);
        h.scheduler.cancel(job.id).await.unwrap();
        wait_for(&h.db, job.id, JobStatus::Cancelled).await;
        h.scheduler.shutdown().await;
    }

    #[tokio::test]
    async fn cancelled_dependency_fails_dependents_and_finished_jobs_stay_finished() {
        let h = harness().await;
        let first = h
            .scheduler
            .submit(gpu_job(json!({"mode": "wait"})))
            .await
            .unwrap();
        let second = h
            .scheduler
            .submit(NewJob {
                depends_on: vec![first.id],
                ..gpu_job(json!({}))
            })
            .await
            .unwrap();
        wait_for(&h.db, first.id, JobStatus::Running).await;
        h.scheduler.cancel(first.id).await.unwrap();
        wait_for(&h.db, second.id, JobStatus::Failed).await;

        let done = h.scheduler.submit(gpu_job(json!({}))).await.unwrap();
        wait_for(&h.db, done.id, JobStatus::Succeeded).await;
        assert!(matches!(
            h.scheduler.cancel(done.id).await,
            Err(SchedulerError::NotCancellable(JobStatus::Succeeded))
        ));
        assert!(matches!(
            h.scheduler.retry(done.id).await,
            Err(SchedulerError::NotRetryable(JobStatus::Succeeded))
        ));
        h.scheduler.shutdown().await;
    }
}
