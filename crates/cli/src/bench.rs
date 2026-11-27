//! Reproducible inference benchmark through the same job pipeline the application uses.

use std::path::PathBuf;

use anyhow::Context;
use clap::Args;
use nf_core::AppConfig;
use nf_server::SpeechInput;
use serde_json::{Value, json};

use crate::{require_success, start, wait_for_job};

/// Original text written for this benchmark.
const PROMPTS: &[(&str, &str)] = &[
    (
        "short",
        "The lamp in the window had been dark for three nights.",
    ),
    (
        "medium",
        "Marta counted the stairs as she climbed them, the way her grandmother had taught her. \
         On the seventeenth step the wood sighed, and she stopped to listen. Nothing moved above.",
    ),
    (
        "long",
        "By the time the ferry reached the far shore, the fog had swallowed the town behind them \
         completely. The captain did not seem troubled by it. He tied off the line with two quick \
         turns, lit his pipe, and said that the river always kept what it was given, but that it \
         usually gave a fair warning first. Nobody on board asked him what the warning sounded \
         like, and he did not offer to explain.",
    ),
];

#[derive(Args)]
pub struct BenchArgs {
    /// Passes over the prompt set; the first request of the first pass is a cold start.
    #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u32).range(1..=500))]
    passes: u32,
    #[arg(long, default_value_t = 10)]
    steps: u32,
    #[arg(long, default_value_t = 2.0)]
    cfg: f64,
    #[arg(long, default_value_t = 42)]
    seed: u32,
    /// Give every request its own seed, for stability runs with varied output.
    #[arg(long)]
    vary_seed: bool,
    /// Also transcribe and retake as the application would. Off by default so that
    /// figures measure synthesis alone.
    #[arg(long)]
    verify: bool,
    /// voxcpm2-native or voxcpm2-nanovllm.
    #[arg(long, default_value = "voxcpm2-native")]
    provider: String,
    /// Where to write the JSON report.
    #[arg(long, default_value = "benchmarks/results/latest.json")]
    output: PathBuf,
}

pub async fn run(config: AppConfig, args: BenchArgs) -> anyhow::Result<()> {
    let app = start(config).await?;
    let gpu_before = app.hardware.snapshot();
    let mut runs: Vec<Value> = Vec::new();

    let outcome: anyhow::Result<()> = async {
        for pass in 0..args.passes {
            for (name, text) in PROMPTS {
                let input = SpeechInput {
                    text: (*text).into(),
                    cfg_value: Some(args.cfg),
                    inference_timesteps: Some(args.steps),
                    seed: Some(args.seed.wrapping_add(if args.vary_seed { runs.len() as u32 } else { 0 })),
                    provider: Some(args.provider.clone()),
                    verify: Some(args.verify),
                    ..Default::default()
                };
                let job = app.submit_speech(input, None).await?;
                let job = require_success(wait_for_job(&app, job.id).await?)?;
                let result = job.result.context("job returned no result")?;
                runs.push(json!({
                    "pass": pass,
                    "prompt": name,
                    "characters": text.len(),
                    "attempts": job.attempts,
                    "audio_seconds": result["duration_secs"],
                    "wall_seconds": (job.finished_at.unwrap_or(0) - job.started_at.unwrap_or(0)) as f64 / 1000.0,
                    "metrics": result["metrics"],
                    "generation_id": result["generation_id"],
                    "verification": result["verification"],
                }));
            }
        }
        Ok(())
    }
    .await;
    app.shutdown().await;

    let warm: Vec<&Value> = runs
        .iter()
        .filter(|r| r["metrics"]["cold_start"] == json!(false))
        .collect();
    let sum = |f: &dyn Fn(&Value) -> Option<f64>| warm.iter().filter_map(|r| f(r)).sum::<f64>();
    let audio = sum(&|r| r["audio_seconds"].as_f64());
    let generate = sum(&|r| r["metrics"]["generate_seconds"].as_f64());
    let peak = |key: &str| runs.iter().filter_map(|r| r["metrics"][key].as_u64()).max();
    let report = json!({
        "provider": args.provider,
        "model": app.speech_model.repo,
        "revision": app.speech_model.revision,
        "settings": { "inference_timesteps": args.steps, "cfg_value": args.cfg, "seed": args.seed, "vary_seed": args.vary_seed },
        "gpu_before": gpu_before,
        "summary": {
            "requests": runs.len(),
            "completed": outcome.is_ok(),
            "warm_requests": warm.len(),
            "cold_load_seconds": runs.first().map(|r| &r["metrics"]["load_seconds"]),
            "warm_audio_seconds": audio,
            "warm_generate_seconds": generate,
            "warm_real_time_factor": (audio > 0.0).then(|| generate / audio),
            "peak_allocated_mib": peak("peak_allocated_mib"),
            "peak_reserved_mib": peak("peak_reserved_mib"),
            "device_used_peak_mib": peak("device_used_peak_mib"),
        },
        "runs": runs,
    });
    if let Some(parent) = args.output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&args.output, serde_json::to_string_pretty(&report)?)?;
    println!("{}", serde_json::to_string_pretty(&report["summary"])?);
    println!("report: {}", args.output.display());
    outcome
}
