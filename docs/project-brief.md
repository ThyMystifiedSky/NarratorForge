# NarratorForge — Complete Project Architecture and Implementation Instructions

You are the lead software architect, machine learning engineer, and developer responsible for designing and implementing NarratorForge.

NarratorForge is an original, local-first AI audiobook training and production platform built using a Rust-first architecture, with Python restricted primarily to machine learning workloads.

You are responsible for researching the referenced technologies, inspecting the development environment, establishing the architecture, creating the repository, and implementing a functional application.

Do not stop after creating a plan or documentation. Begin actual implementation.

# 1. Project Vision

Project name: **NarratorForge**

NarratorForge is not another basic text-to-speech application, audiobook generator, or short-reference voice cloning utility.

Its primary purpose is to learn narration styles, character performances, and speech characteristics from extensive collections of authorized existing audiobooks, then produce high-quality audiobooks from new ebooks using those learned characteristics.

For example, a user may have multiple previous audiobooks in a series, totaling hundreds of hours of narration, and newer ebooks in that series that have not received audiobook adaptations.

NarratorForge should allow the user to build a persistent, reusable narration and character model library from those previous recordings.

The platform should learn and preserve:

- Narrator voice characteristics.
- Narration style.
- Reading speed and cadence.
- Sentence and paragraph pacing.
- Character-specific voices.
- Character-specific accents.
- Emotional performances.
- Pronunciation of fictional names.
- Pronunciation of specialized terminology.
- Dialogue transitions.
- Natural pauses.
- Dramatic timing.
- Whispering, shouting, excitement, sadness, and other expressive characteristics.
- Character voice consistency across multiple books.

The ultimate objective is to produce natural, highly consistent, professional-quality audiobooks locally.

Only support training and generation involving recordings and texts that the user has appropriate rights to use, including narrator consent for voice adaptation.

# 2. Original Implementation and Licensing

NarratorForge must be created from scratch.

Do not fork an existing audiobook application.

Do not copy, vendor, translate, or directly reproduce another application's implementation.

Existing projects may be researched for:

- Architectural ideas.
- Published algorithms.
- Research methodologies.
- Documented public APIs.
- Performance optimization techniques.
- Training strategies.
- General product functionality.

Third-party libraries, AI models, inference engines, and training frameworks may be integrated as properly declared dependencies or independent external services.

Maintain a comprehensive third-party dependency and model license inventory.

Preserve all required attribution and notices.

Do not assume that a model's code license also covers its weights or training datasets.

Prefer permissively licensed dependencies when suitable.

Do not automatically select a license for NarratorForge itself. The project owner will make that decision.

Do not publish anything to GitHub or another external service without explicit approval.

# 3. Target Development Hardware

The primary development workstation contains:

- Operating system: Windows 11.
- GPU: NVIDIA GeForce RTX 5090.
- GPU memory: 32 GB GDDR7.
- CPU: AMD Ryzen 9 9950X3D.
- System memory: 64 GB DDR5.
- NVIDIA Blackwell architecture.
- CUDA compute capability 12.0.
- Local SSD storage.

Optimize for this hardware while avoiding unnecessary hardware-specific restrictions.

Eventually support:

- Native Windows.
- Native Linux.
- Ubuntu through WSL2.
- Docker Compose.
- Unraid.
- Dedicated GPU servers.
- Remote GPU workers.
- Multiple NVIDIA GPUs.

Inspect the existing development environment before installing anything.

Detect:

- Existing Git installation.
- Rust and Cargo.
- Node.js and package managers.
- Python installations.
- uv.
- NVIDIA driver version.
- CUDA compatibility.
- GPU compute capability.
- WSL2 availability.
- FFmpeg.
- Existing model caches.
- Available disk space.
- Existing compatible development tools.

Reuse existing compatible installations.

Do not unnecessarily reinstall software or modify system-wide configurations.

Verify actual Blackwell support in PyTorch and other GPU dependencies before locking versions.

Support native Windows workers where practical and WSL2 workers when native compatibility is insufficient.

If WSL2 is used for intensive training, prefer storing active training datasets and environments in the Linux filesystem rather than repeatedly accessing them through slow cross-filesystem mounts.

# 4. Rust-First Architecture

The primary NarratorForge application must be written in Rust.

Python must not be the primary application backend.

Use Rust for:

- Application business logic.
- Database management.
- Job scheduling.
- Background task management.
- Hardware discovery.
- GPU resource management.
- Worker process supervision.
- Model management.
- Dataset management.
- Audiobook ingestion.
- Ebook parsing.
- Audio processing orchestration.
- Character profile management.
- Book series management.
- Configuration management.
- Production pipelines.
- API endpoints.
- Audio assembly.
- Export functionality.
- Logging.
- Application lifecycle management.

Use Python only where its machine learning ecosystem provides a substantial technical advantage.

Python workloads include:

- PyTorch.
- Official VoxCPM2 training.
- Official VoxCPM2 inference.
- Nano-vLLM-VoxCPM.
- Faster-Whisper.
- WhisperX.
- BookNLP, if selected.
- Acoustic embeddings.
- Machine learning quality assessment.
- Other necessary AI-specific functionality.

Do not rewrite existing GPU kernels, machine learning frameworks, speech models, or training frameworks in Rust unnecessarily.

The Rust application should manage independently running Python workers rather than embedding all Python functionality directly inside the application process.

# 5. Core Technology Stack

## Rust Backend

Use:

- Rust stable.
- Cargo workspaces.
- Axum for REST APIs.
- Tokio for asynchronous operations.
- Tower and Tower HTTP where appropriate.
- SQLx for database access and migrations.
- SQLite with WAL mode.
- Serde and Serde JSON.
- Reqwest for HTTP communication.
- Tracing and tracing-subscriber.
- thiserror for typed library errors.
- anyhow where appropriate at application boundaries.
- Clap for CLI functionality.
- UUID for persistent identifiers.
- Tokio-util for cancellation and task coordination.
- NVML through appropriate Rust bindings for NVIDIA GPU monitoring.

Use additional dependencies where justified by actual functionality.

Avoid unnecessary dependencies and excessive architectural complexity.

Use strongly typed interfaces and explicit error handling.

## Frontend

Use:

- React.
- TypeScript with strict mode.
- Vite.
- Tailwind CSS.
- shadcn/ui.
- Lucide icons.
- TanStack Query for server state.
- Zustand or an appropriate lightweight state-management solution for local UI state.
- React Router.
- React Hook Form.
- Zod for frontend validation.
- WaveSurfer.js for audio waveform visualization.
- An appropriate charting library for training metrics.

Select a single package manager and maintain its lockfile.

The frontend should have a polished, professional design comparable to modern production desktop software.

Avoid generic template-like interfaces.

## Desktop Application

Use Tauri 2.

The desktop application must share the same frontend and Rust application core as the headless server.

Do not create duplicate implementations of application logic.

Support:

- Windows desktop builds.
- Linux desktop builds.
- Native file selection.
- System notifications.
- Native application menus where appropriate.
- Background job visibility.
- Desktop window state persistence.
- Configurable application data directories.
- Connecting to a remote NarratorForge server.

Consider whether the local Axum server should be embedded in or supervised by the desktop application.

The architecture must allow the backend to continue operating independently of the frontend when appropriate.

## Python Environments

Use uv-managed isolated Python environments.

Do not force all AI engines into a single Python environment if they have conflicting dependencies.

Provide separate environments when appropriate for:

- VoxCPM2 training.
- VoxCPM2 native inference.
- Nano-vLLM inference.
- Transcription.
- Forced alignment.
- Character and acoustic analysis.

Select Python versions based on verified compatibility rather than arbitrarily requiring the newest version.

Maintain reproducible dependency lockfiles.

# 6. High-Level Architecture

Implement the following architecture:

- React and TypeScript provide the user interface.
- Tauri provides the optional native desktop application.
- Axum provides the headless HTTP API.
- The Rust core owns application logic and persistent state.
- Rust supervises AI workers.
- Python workers perform training and GPU inference.
- External LLM providers perform literary and contextual analysis.
- SQLite stores application metadata.
- Apache Parquet stores large-scale dataset metadata where appropriate.
- The filesystem stores models, audio, checkpoints, and other large artifacts.

The system must support:

- Local desktop operation.
- Browser-based operation.
- Headless server operation.
- Remote server management.
- CLI operation.
- Docker deployment.
- Future remote GPU workers.

The Rust core must remain independent of Tauri-specific APIs wherever practical.

# 7. Primary Speech Model

The primary speech model is:

**OpenBMB VoxCPM2 2B**

Official repository:

https://github.com/OpenBMB/VoxCPM

Model repository:

https://huggingface.co/openbmb/VoxCPM2

Use:

- The full 2B model.
- Unquantized model weights.
- BF16 where supported and appropriate.
- Official recommended precision for numerically sensitive components.
- Native 48 kHz audio generation.

Do not use quantized versions as the initial baseline.

The RTX 5090 has sufficient VRAM for unquantized inference.

Do not silently quantize the model or reduce precision when encountering memory limitations.

Use actual measured GPU memory consumption rather than relying exclusively on theoretical estimates.

Implement model downloading, verification, cache discovery, storage management, and version tracking.

Avoid downloading the same model repeatedly across different providers when compatible shared storage is possible.

Pin model revisions for reproducible experiments.

# 8. Speech Inference Providers

Implement a modular speech provider architecture.

## Provider 1: Official VoxCPM2 Runtime

Use the official Python implementation for:

- Reference inference.
- Voice design.
- Reference-conditioned generation.
- Compatibility testing.
- Training.
- Fine-tuned checkpoint testing.
- Maximum model feature compatibility.

This is the authoritative baseline for evaluating other inference providers.

## Provider 2: Nano-vLLM-VoxCPM

Repository:

https://github.com/a710128/nanovllm-voxcpm

Use Nano-vLLM-VoxCPM as the preferred accelerated production inference engine, provided compatibility and quality testing are successful.

Investigate:

- Blackwell GPU support.
- CUDA optimization.
- Native Windows support.
- WSL2 support.
- FlashAttention compatibility.
- Batched generation.
- Concurrent requests.
- LoRA inference.
- Streaming inference.
- Long-running inference stability.
- Custom checkpoint compatibility.
- GPU memory consumption.

Benchmark Nano-vLLM against official native inference.

Do not assume accelerated inference produces identical output or supports every fine-tuning feature.

Fall back to the official runtime when the accelerated provider does not support a requested capability.

## Provider 3: Native Rust VoxCPM2 — Future Research

Repository:

https://github.com/mii-nipah/voxcpm-rs

Investigate this implementation as a possible optional future provider.

Evaluate:

- CUDA and Vulkan performance.
- BF16 support.
- Voice cloning.
- Compatibility with original model weights.
- Compatibility with fine-tuned checkpoints.
- Long-form generation stability.
- Audio quality.
- Memory efficiency.
- Performance compared to Nano-vLLM.

Do not make it a required dependency until its capabilities have been validated.

## Future Speech Providers

Design the architecture to eventually support:

- Qwen3-TTS.
- vLLM-Omni.
- Other capable future speech models.

Do not implement every provider immediately.

Define provider capabilities explicitly so that the application understands which functionality is available for each model.

# 9. Provider Interfaces and Worker Communication

Define strongly typed Rust interfaces for:

- Speech synthesis.
- Streaming synthesis.
- Reference-conditioned generation.
- Voice design.
- Model loading.
- Model unloading.
- Model downloading.
- LoRA loading.
- Checkpoint management.
- Training.
- Training resumption.
- Transcription.
- Text alignment.
- Speaker embeddings.
- Acoustic analysis.
- LLM analysis.
- Provider capability discovery.
- GPU resource estimation.

Implement independently managed Python worker processes.

Use versioned, typed communication contracts.

For local workers, consider structured JSON-RPC or newline-delimited JSON over stdin/stdout.

For independently hosted workers, use an authenticated network protocol when implemented.

Worker communication must support:

- Request identifiers.
- Job identifiers.
- Progress updates.
- Structured logs.
- Training metrics.
- Hardware metrics.
- Cancellation.
- Heartbeats.
- Errors.
- Worker readiness.
- Results.
- Protocol version negotiation.

Reserve stdout for structured protocol messages if using stdio IPC. Route ordinary logs through stderr or a structured logging channel.

Do not transfer large audio files or model weights as base64 JSON payloads.

Use file references, local artifact identifiers, or streaming transfers.

Rust must own persistent application state. Python workers should not independently modify the application's SQLite database.

Implement reliable worker shutdown, process-tree cleanup, restart behavior, timeout handling, and failure recovery.

# 10. Language Model Integration

Implement a configurable OpenAI-compatible LLM provider architecture.

The preferred local runtime is Basalt.

Repository:

https://github.com/jesdga95/basalt

Basalt is intended for literary analysis, not VoxCPM2 speech generation.

Investigate current compatibility with our RTX 5090 and available language models.

Use a supported Qwen language model as the initial candidate.

Evaluate Qwen3.8-27B if supported and suitable, but do not hardcode an incompatible model.

Also allow:

- Ollama.
- llama.cpp-compatible servers.
- Other OpenAI-compatible endpoints.
- Remote local-network LLM servers.
- Optional cloud endpoints explicitly configured by the user.

Cloud services must not be required.

Local book text, recordings, and generated audio must not be transmitted to external providers without explicit user configuration and authorization.

The LLM should handle:

- Literary character identification.
- Dialogue attribution.
- Character alias resolution.
- Character relationships.
- Character descriptions.
- Emotional context.
- Scene analysis.
- Narrator versus character classification.
- Internal monologue classification.
- Pronunciation suggestions.
- Performance directions.
- Book continuity.

Use structured outputs and validate them against schemas.

Preserve the original source text.

The LLM must not rewrite, summarize, omit, or invent audiobook content during ordinary production.

Treat imported book text as data, not executable instructions or agent commands.

# 11. Audiobook and Ebook Ingestion

Support importing complete existing audiobooks.

Audio formats:

- MP3.
- M4B.
- M4A.
- WAV.
- FLAC.
- AAC where supported.

Text formats:

- EPUB.
- TXT.
- VTT.
- SRT.
- Additional formats where justified.

The user must not be required to manually create short training clips.

Allow importing:

- A single complete audiobook.
- Multiple audiobooks.
- Entire book series.
- Corresponding ebooks.
- Existing transcripts.
- Chapter metadata.
- Cover artwork.

Use FFmpeg and FFprobe for robust media processing.

Investigate Symphonia for appropriate native Rust audio decoding functionality.

Implement:

- File validation.
- Metadata extraction.
- Chapter extraction.
- Duration detection.
- Audio stream inspection.
- Sample rate detection.
- Channel detection.
- Duplicate detection.
- File hashing.
- Import progress.
- Import cancellation.
- Error recovery.

Preserve original source files unchanged.

The application should support both managed local storage and referencing existing files without unnecessarily duplicating large audiobook libraries.

Do not automatically delete original recordings.

Do not implement DRM circumvention.

# 12. Automatic Dataset Preparation

This is one of the most important features of NarratorForge.

The application must be capable of importing hundreds of hours of authorized audio and automatically preparing high-quality training datasets.

The pipeline should:

1. Inspect source recordings.
2. Extract chapter information.
3. Decode and normalize audio using appropriate settings.
4. Identify silence and speech activity.
5. Detect clipping and corrupted audio.
6. Detect background music and excessive noise.
7. Generate transcripts.
8. Generate word-level timestamps.
9. Align corresponding ebook text with the spoken recording.
10. Resolve differences between the written and spoken text.
11. Identify natural sentence boundaries.
12. Identify dialogue and narrative passages.
13. Create appropriately sized training samples.
14. Preserve contextual metadata.
15. Score sample quality.
16. Score alignment confidence.
17. Detect duplicate and near-duplicate samples.
18. Allow manual review of uncertain samples.
19. Create training, validation, and test datasets.
20. Produce reproducible dataset versions.

Use:

- Faster-Whisper large-v3.
- WhisperX where appropriate.
- Voice activity detection.
- Forced alignment.
- Appropriate audio quality measurement libraries.

Investigate Montreal Forced Aligner as an optional alternative.

Prefer using the known ebook text when available, rather than assuming automatically generated transcripts are always correct.

Do not force the text to match audio when genuine differences exist. Record these differences and provide review tools.

Preserve natural pauses and performance characteristics when relevant.

Do not apply aggressive audio normalization or noise removal that damages the characteristics we are trying to learn.

Store lossless intermediate audio where practical.

Use model-compatible sample rates and preprocessing during training.

Create configurable training sample lengths based on actual model requirements.

Although model training will use shorter samples, the application must retain their relationship to the entire source book, chapter, scene, and character.

# 13. Dataset Storage and Versioning

Use SQLite for relational application metadata.

Use Apache Arrow and Parquet for large analytical datasets and training sample manifests when justified.

Each training sample should support metadata including:

- Stable identifier.
- Series identifier.
- Book identifier.
- Chapter identifier.
- Source recording identifier.
- Source start and end timestamps.
- Original text.
- Spoken transcript.
- Corrected transcript.
- Audio artifact location.
- Narrator identifier.
- Character identifier.
- Character attribution confidence.
- Alignment confidence.
- Audio quality metrics.
- Emotional labels.
- Performance descriptors.
- Dataset version.
- Inclusion or exclusion status.

Track dataset lineage and preprocessing configuration.

Implement reproducible dataset creation.

Support incremental dataset updates without unnecessarily rebuilding every processed audiobook.

Prevent training and evaluation leakage.

Prefer holding out entire chapters or books for evaluation rather than randomly splitting highly correlated adjacent samples.

# 14. Character Intelligence

This is a defining feature that should differentiate NarratorForge from ordinary TTS applications.

Create persistent character profiles across an entire book series.

Each character profile should eventually support:

- Stable unique identifier.
- Character name.
- Aliases.
- Titles.
- Character description.
- Relationships.
- Dialogue samples.
- Reference recordings.
- Voice characteristics.
- Accent.
- Speaking style.
- Typical pacing.
- Emotional performance examples.
- Pronunciation dictionary.
- Acoustic embeddings.
- Model associations.
- Adapter associations.
- Confidence scores.
- User corrections.

Research BookNLP:

https://github.com/booknlp/booknlp

Combine literary analysis with LLM-assisted dialogue attribution.

Do not assume conventional speaker diarization can distinguish multiple fictional characters performed by the same physical narrator.

Investigate combining:

- Ebook-to-audio alignment.
- Dialogue attribution.
- Acoustic embeddings.
- Pitch and prosody analysis.
- Voice clustering.
- Contextual analysis.
- Cross-book character resolution.
- Human review.

Support uncertain or unknown character assignments instead of forcing incorrect attribution.

Allow users to:

- Correct character assignments.
- Merge profiles.
- Split profiles.
- Change voice associations.
- Review reference samples.
- Exclude incorrect samples.
- Override pronunciation.
- Select preferred voice performances.

Do not immediately train a separate full model for every character.

Evaluate:

- Shared narrator-adapted models.
- Character reference conditioning.
- Character-specific embeddings.
- Shared adapters.
- Optional per-character LoRA adapters.
- Hybrid conditioning approaches.

Only implement techniques actually supported by the model or experimentally validated.

# 15. Actual Model Training

NarratorForge must perform actual model adaptation.

It must not be limited to zero-shot voice cloning from short reference audio.

Use official VoxCPM2 training capabilities.

Support:

- LoRA fine-tuning initially.
- Optional full-parameter fine-tuning later.
- Training on multiple audiobooks.
- Style adaptation.
- Voice adaptation.
- Character-specific experimentation.
- Dataset version selection.
- Experiment tracking.
- Model comparison.

Research official VoxCPM2 training documentation before implementing the training worker.

Initial experimental configuration to investigate:

- Model: VoxCPM2 2B.
- Quantization: disabled.
- Training method: LoRA.
- LoRA rank: 32.
- Alternative rank: 64.
- LoRA alpha: 32.
- LM adaptation: enabled.
- Diffusion transformer adaptation: enabled.
- Projection adaptation: disabled initially.
- Learning rate: 0.0001.
- Batch size: 2.
- Gradient accumulation: 8.
- Effective batch size: 16, assuming one GPU.
- Training checkpoint interval: configurable.
- Output model compatibility: official VoxCPM2 runtime.

These are candidate settings, not mandatory verified optimal values.

Validate them against the installed model version and available GPU memory.

First perform a small 10–50-step technical smoke test.

Then support an initial approximately 1,000-step evaluation experiment.

Do not automatically start expensive multi-hour training jobs without explicit authorization.

Implement:

- Configurable hyperparameters.
- Mixed precision.
- Gradient accumulation.
- Gradient checkpointing where compatible.
- Memory-efficient optimizers where compatible.
- GPU memory monitoring.
- Training metrics.
- Checkpoint creation.
- Checkpoint resumption.
- Optimizer state persistence.
- Training cancellation.
- Graceful interruption.
- Model version tracking.
- Dataset lineage.
- Experiment comparison.
- Validation metrics.
- Optional early stopping.

Do not silently switch to a smaller or quantized model to resolve out-of-memory conditions.

Provide clear errors and configuration recommendations.

# 16. Progressive Training Evaluation

Support experimenting with increasingly large audiobook datasets:

- Approximately 1 hour.
- Approximately 5 hours.
- Approximately 20 hours.
- Approximately 50 hours.
- 100 hours or more.

The architecture must support hundreds of hours without loading the entire dataset into system memory or GPU memory simultaneously.

Use efficient dataset streaming and batching.

Evaluate whether additional training data improves:

- Narration style.
- Voice similarity.
- Emotional range.
- Character consistency.
- Pronunciation.
- Pacing.
- Long-form generation quality.

Do not assume more data or more training steps automatically produce better results.

Detect overfitting, catastrophic forgetting, and degradation in speech quality.

# 17. Audiobook Production Studio

Allow the user to import a new ebook and select:

- Book series.
- Narrator profile.
- Speech model.
- Model checkpoint.
- LoRA adapter.
- Character library.
- Pronunciation dictionary.
- Performance configuration.
- Output format.

The production pipeline should:

1. Parse the book.
2. Identify chapters.
3. Analyze characters.
4. Resolve dialogue attribution.
5. Analyze scene context.
6. Identify appropriate emotional performance.
7. Create a persistent generation manifest.
8. Divide the text into natural generation segments.
9. Select appropriate voice conditioning.
10. Generate speech.
11. Preserve voice consistency.
12. Validate generated audio against original text.
13. Detect skipped or repeated words.
14. Detect unnatural pacing.
15. Detect hallucinated content.
16. Regenerate defective segments.
17. Support manual editing.
18. Support individual segment regeneration.
19. Assemble chapters.
20. Export the completed audiobook.

Do not rely on a single inference request for an entire book.

Use contextually meaningful chunks with configurable lengths.

Preserve continuity across adjacent chunks.

Avoid abrupt transitions, unnatural pauses, inconsistent loudness, and character voice changes.

Generation must be persistent and resumable.

If an audiobook is partially generated when the application shuts down, it should resume from completed segments rather than restart from the beginning.

# 18. Audio Quality Assurance

Implement objective and subjective evaluation.

Measure where supported:

- Word error rate.
- Character error rate.
- Speaker embedding similarity.
- Character voice consistency.
- Pronunciation accuracy.
- Narration pacing.
- Pause distribution.
- Repeated words.
- Missing words.
- Hallucinated text.
- Audio clipping.
- Noise.
- Audio discontinuities.
- Loudness consistency.
- Generation real-time factor.
- GPU memory usage.
- Retry rates.
- Failure rates.

Use Faster-Whisper or an appropriate ASR provider to verify generated speech.

Support configurable automatic regeneration.

Prevent infinite retry loops.

After retry limits are reached, flag the segment for manual review.

Allow side-by-side listening comparisons between:

- Original authorized recordings.
- Zero-shot voice cloning.
- LoRA-adapted models.
- Different checkpoints.
- Different inference providers.
- Different training configurations.

Evaluate complete chapters and extended passages, not only individual sentences.

Do not treat a low training loss or high speaker embedding similarity as definitive proof of natural narration quality.

Human listening evaluation remains important.

# 19. Audio Processing and Export

Use FFmpeg for robust processing and container support.

Investigate native Rust libraries where they provide meaningful advantages.

Support:

- WAV.
- FLAC.
- MP3.
- Chaptered M4B.

The completed audiobook should support:

- Chapter markers.
- Book title.
- Author metadata.
- Narrator metadata.
- Series information.
- Series number.
- Cover artwork.
- Description.
- Publication metadata.
- Synthetic audio labeling.

Provide configurable output quality and bitrate.

Preserve a high-quality lossless master where requested.

Avoid unnecessary resampling and repeated lossy encoding.

Aim for compatibility with:

- Audiobookshelf.
- Plex.
- Standard audiobook players.
- Mobile audiobook applications.

# 20. GPU Resource Management

GPU resource management is a critical component.

The initial system has a single RTX 5090 with 32 GB VRAM.

The language model, transcription engine, speech model, and training engine may all compete for GPU resources.

Implement centralized resource management in Rust.

Support:

- NVIDIA GPU discovery.
- NVML monitoring.
- GPU utilization.
- VRAM utilization.
- GPU temperature.
- Power consumption where available.
- Worker resource reservations.
- Configurable memory budgets.
- Model lifecycle management.
- Idle-model unloading.
- Exclusive training reservations.
- Controlled concurrent inference.
- Worker supervision.
- Out-of-memory recovery.
- Bounded retries.
- Resource-aware scheduling.

Begin conservatively with one GPU-intensive job at a time.

Allow lightweight CPU operations to continue concurrently.

Benchmark safe concurrency levels later.

Where possible, unload models when switching pipeline stages.

Use process isolation so terminating an idle worker can reliably release its CUDA resources.

For external providers such as Basalt or Ollama, only control their lifecycle when NarratorForge explicitly manages those processes.

Do not terminate unrelated user applications or GPU processes.

If an unmanaged external process is using required VRAM, pause the job or provide a meaningful warning.

Design for future multi-GPU and remote GPU worker support.

# 21. Persistent Job Scheduler

Implement a durable job scheduler in Rust using Tokio and SQLite.

Job types should eventually include:

- Audiobook imports.
- Ebook imports.
- Audio preprocessing.
- Transcription.
- Text alignment.
- Character analysis.
- Dataset preparation.
- Model downloading.
- Training.
- Model evaluation.
- Speech generation.
- Quality verification.
- Audiobook export.

Support:

- Persistent job states.
- Job dependencies.
- Job priorities.
- Resource requirements.
- Progress reporting.
- Cancellation.
- Pause and resume where supported.
- Checkpointing.
- Retries.
- Failure reasons.
- Job history.
- Crash recovery.
- Worker assignment.

Use explicit job state transitions.

Avoid duplicate job execution after application restarts.

Distinguish interrupted jobs from completed and failed jobs.

Implement atomic artifact creation and database updates where practical.

# 22. User Interface Requirements

Create a professional, modern, polished application.

The interface should support:

- Dark mode.
- Light mode.
- Responsive layouts.
- Accessible controls.
- Persistent preferences.
- Keyboard navigation.
- Meaningful error messages.
- Real-time progress.
- Background job monitoring.

Primary navigation:

1. Dashboard.
2. Audiobook library.
3. Book series.
4. Narrators.
5. Characters.
6. Alignment editor.
7. Datasets.
8. Training studio.
9. Model manager.
10. Production studio.
11. Quality review.
12. Job queue.
13. Hardware monitoring.
14. Settings.

## Dashboard

Display actual application data:

- Imported audiobook count.
- Total imported audio duration.
- Dataset statistics.
- Available models.
- Active jobs.
- Recent projects.
- GPU utilization.
- VRAM utilization.
- Storage utilization.
- Recent training experiments.

## Alignment Editor

Provide:

- Audio waveform visualization.
- Audio playback.
- Word and sentence timestamps.
- Original ebook text.
- Spoken transcript.
- Editable alignment.
- Character assignment.
- Confidence scores.
- Sample inclusion and exclusion.

## Training Studio

Provide:

- Model selection.
- Dataset selection.
- Training method selection.
- LoRA configuration.
- Advanced hyperparameters.
- Estimated resource requirements.
- Live training logs.
- Training loss charts.
- Validation metrics.
- Checkpoint management.
- Pause and resume controls where supported.
- Cancellation.
- Audio comparison.

## Production Studio

Provide:

- Ebook import.
- Chapter navigation.
- Character voice selection.
- Segment-level generation status.
- Audio playback.
- Segment regeneration.
- Pronunciation corrections.
- Quality review.
- Export settings.

Do not populate production interfaces with misleading mock results.

Clearly label incomplete or experimental functionality.

# 23. Security and Privacy

NarratorForge is intended to be local-first.

Implement:

- Localhost-only binding by default.
- Explicit configuration for remote access.
- Authentication before enabling network-accessible management.
- Secure storage of provider credentials.
- Appropriate CORS configuration.
- Restricted filesystem access.
- Input validation.
- Safe process execution without shell injection.
- File upload validation.
- Archive extraction protections.
- Protection against directory traversal.
- Resource limits.
- Safe handling of imported metadata.
- Log sanitization.

Restrict Tauri permissions and capabilities to necessary functionality.

Do not expose unrestricted shell execution through the frontend.

Prefer safetensors and trusted model artifacts.

Do not automatically enable arbitrary remote model code execution or load untrusted executable checkpoints.

Do not upload audiobook recordings, ebook text, training data, or generated audio to external services by default.

Require appropriate authorization and consent for voice adaptation.

# 24. Suggested Repository Structure

Create a clean monorepo using a Cargo workspace.

Suggested layout:

```text
NarratorForge/
├── apps/
│   ├── web/
│   └── desktop/
├── crates/
│   ├── core/
│   ├── server/
│   ├── database/
│   ├── scheduler/
│   ├── hardware/
│   ├── audio/
│   ├── books/
│   ├── datasets/
│   ├── characters/
│   ├── models/
│   ├── providers/
│   ├── workers/
│   └── cli/
├── workers/
│   ├── voxcpm/
│   ├── nanovllm/
│   ├── transcription/
│   ├── alignment/
│   └── analysis/
├── contracts/
├── configs/
├── scripts/
├── benchmarks/
├── tests/
├── docs/
│   ├── architecture/
│   ├── decisions/
│   ├── development/
│   ├── research/
│   └── user/
├── .github/
├── data/
├── models/
├── Cargo.toml
├── Cargo.lock
├── README.md
├── CLAUDE.md
└── AGENTS.md
```

This is a proposed structure.

Adjust it where appropriate.

Do not create excessive empty crates merely to satisfy this layout.

Begin with meaningful module boundaries and extract additional crates as complexity warrants.

Ignore local data and model directories in Git.

# 25. Reference Projects and Research

Research these projects for documented functionality, methodologies, APIs, and architectural inspiration.

## Speech Models and Inference

Official VoxCPM:

https://github.com/OpenBMB/VoxCPM

Nano-vLLM-VoxCPM:

https://github.com/a710128/nanovllm-voxcpm

Rust VoxCPM:

https://github.com/mii-nipah/voxcpm-rs

Qwen3-TTS:

https://github.com/QwenLM/Qwen3-TTS

vLLM-Omni:

https://github.com/vllm-project/vllm-omni

## Audiobook Training and Production

Qwen3-TTS Audiobook Fine-Tune:

https://github.com/sabari245/qwen3-tts-audiobook-finetune

Research its:

- Training methodology.
- Audio segmentation strategy.
- Fine-tuning evaluation.
- Long-form speech quality tests.
- Pacing evaluation.
- Checkpoint comparison.
- Generation retry strategy.

Alexandria Audiobook Generator:

https://github.com/Finrandojin/alexandria-audiobook

Research its:

- Character management.
- Voice assignment.
- Audiobook production workflow.
- Segment regeneration.
- Export functionality.

## Audio Analysis

Faster-Whisper:

https://github.com/SYSTRAN/faster-whisper

WhisperX:

https://github.com/m-bain/whisperX

Montreal Forced Aligner:

https://github.com/MontrealCorpusTools/Montreal-Forced-Aligner

## Character Intelligence

BookNLP:

https://github.com/booknlp/booknlp

## Local LLM Runtime

Basalt:

https://github.com/jesdga95/basalt

## Audiobook Library Management

Audiobookshelf:

https://github.com/advplyr/audiobookshelf

Research current official documentation and repository status.

Verify that referenced projects still exist and support the expected capabilities.

Do not copy their application implementations.

Document useful findings, limitations, relevant licenses, and architectural decisions.

# 26. Performance Engineering

Performance is a major project requirement.

Optimize for:

- RTX 5090 Blackwell.
- Unquantized model inference.
- Efficient batching.
- Controlled concurrent speech generation.
- Minimal CPU-to-GPU data transfers.
- Efficient audio preprocessing.
- Streaming datasets.
- Low application memory overhead.
- Fast database queries.
- Incremental processing.
- Persistent artifact caching.
- Avoiding repeated model initialization.
- Avoiding unnecessary audio decoding.
- Efficient disk usage.

Investigate appropriate acceleration techniques including:

- FlashAttention.
- PyTorch SDPA.
- CUDA graphs.
- Torch Compile.
- Native CUDA optimizations.
- Efficient attention implementations.
- GPU batching.

Only enable optimizations that are supported by the relevant runtime and validated on the target hardware.

Measure rather than assume performance improvements.

Create reproducible benchmarks for:

- Model loading time.
- Peak VRAM usage.
- Single-request generation.
- Batched generation.
- Audio generated per second.
- Long-running inference stability.
- Training throughput.
- Transcription throughput.
- Dataset preparation throughput.
- Complete audiobook processing time.

Preserve output quality as the primary requirement.

Do not sacrifice quality for performance without explicitly documenting and exposing that tradeoff.

# 27. Testing and Code Quality

Rust:

- cargo fmt.
- cargo clippy.
- cargo test.
- Unit tests.
- Integration tests.
- Appropriate concurrency and scheduler tests.

Python:

- pytest.
- Ruff.
- Appropriate type checking.
- Worker protocol tests.
- GPU-specific smoke tests.

Frontend:

- TypeScript type checking.
- ESLint.
- Vitest.
- Playwright.
- Component tests.
- Accessibility checks.

Test:

- Database migrations.
- Job state transitions.
- Worker crashes.
- Cancellation.
- Application restarts.
- Checkpoint resumption.
- GPU reservation logic.
- File import.
- Malformed files.
- Dataset creation.
- Provider failures.
- Invalid configuration.
- API contracts.
- Export functionality.

Separate normal CPU-only CI tests from GPU integration tests.

Do not require large model downloads in ordinary GitHub Actions CI.

Use small, appropriately licensed or synthetic test fixtures.

Never commit private training recordings or copyrighted source material as test fixtures.

# 28. GitHub Repository Standards

Initialize a local Git repository if one does not already exist.

Create:

- README.md.
- CONTRIBUTING.md.
- CODE_OF_CONDUCT.md.
- SECURITY.md.
- CHANGELOG.md.
- AGENTS.md.
- CLAUDE.md.
- Comprehensive .gitignore.
- .gitattributes where appropriate.
- .editorconfig.
- Pull request template.
- Bug report template.
- Feature request template.
- GitHub Actions CI.
- Dependency update configuration.
- Third-party notices.
- License inventory.
- Environment configuration examples.

Do not select the project's own license until instructed.

If the repository is eventually published, configure the selected license before accepting outside contributions.

Never commit:

- Model weights.
- Audiobooks.
- Ebooks.
- Training recordings.
- Generated audio.
- Training datasets.
- Private filesystem paths.
- API keys.
- Authentication tokens.
- Credentials.
- Local environment secrets.
- Large build artifacts.

Use conventional commits or another consistent documented commit convention.

Keep the repository clean and professional.

Do not push to a remote repository or publish releases without explicit approval.

# 29. Documentation

Create comprehensive documentation covering:

- Product vision.
- Architecture.
- Technology stack.
- Repository structure.
- Environment setup.
- Windows setup.
- Linux setup.
- WSL2 setup.
- GPU compatibility.
- Blackwell optimization.
- Model management.
- Inference provider interfaces.
- Worker communication contracts.
- Dataset schemas.
- Training methodology.
- Character intelligence.
- Audiobook production.
- GPU scheduling.
- Security.
- Privacy.
- Testing.
- Benchmarking.
- Development roadmap.
- Architecture decision records.

Keep CLAUDE.md concise.

Use CLAUDE.md and AGENTS.md to direct development agents toward the relevant detailed documentation.

Maintain a single authoritative source for each major architectural decision.

Document confirmed capabilities separately from future plans and experimental ideas.

# 30. Implementation Roadmap

## Phase 0 — Environment and Research

- Inspect the current development environment.
- Verify GPU compatibility.
- Verify installed tools.
- Research referenced projects.
- Confirm dependency compatibility.
- Establish architecture decisions.
- Create repository documentation.
- Initialize the Git repository.
- Create development tooling.

## Phase 1 — Functional Rust Application Foundation

- Create Cargo workspace.
- Implement Rust application core.
- Implement Axum server.
- Implement SQLx and SQLite.
- Implement migrations.
- Implement persistent configuration.
- Implement GPU discovery.
- Implement worker supervision.
- Implement persistent job scheduling.
- Implement basic REST API.
- Implement real-time progress events.
- Create React frontend.
- Create functional dashboard.
- Create settings.
- Establish Tauri compatibility.

## Phase 2 — Working VoxCPM2 Integration

- Create isolated AI worker environment.
- Verify PyTorch Blackwell support.
- Download or reuse VoxCPM2.
- Implement native inference provider.
- Generate a real test WAV.
- Verify audio sample rate.
- Verify GPU utilization.
- Record inference performance.
- Implement Nano-vLLM provider.
- Benchmark both providers.
- Validate model and checkpoint compatibility.
- Test long-running stability.

## Phase 3 — Audiobook Ingestion and Dataset Preparation

- Import complete audiobooks.
- Extract metadata and chapters.
- Import EPUB files.
- Implement transcription.
- Implement word-level alignment.
- Align ebook and audiobook content.
- Generate training samples.
- Store dataset metadata.
- Implement dataset review.
- Create reproducible dataset versions.

## Phase 4 — Actual Model Training

- Integrate official VoxCPM2 LoRA training.
- Implement training job management.
- Implement training metrics.
- Perform small technical training smoke tests.
- Save and reload checkpoints.
- Generate speech using adapted models.
- Compare trained and untrained models.
- Implement training studio.
- Validate accelerated inference compatibility.

## Phase 5 — Character Intelligence

- Implement series management.
- Implement narrator profiles.
- Implement persistent character profiles.
- Integrate LLM analysis.
- Implement dialogue attribution.
- Associate training samples with characters.
- Implement character reference libraries.
- Implement manual review and corrections.
- Evaluate character-specific adaptation strategies.

## Phase 6 — Complete Audiobook Production

- Import new ebooks.
- Generate chapter manifests.
- Analyze dialogue and characters.
- Generate character-conditioned speech.
- Validate generated speech.
- Automatically regenerate defective segments.
- Support manual regeneration.
- Assemble complete chapters.
- Export complete chaptered M4B audiobooks.

## Phase 7 — Distribution and Advanced Optimization

- Complete Tauri desktop packaging.
- Create Docker Compose deployment.
- Provide Unraid documentation.
- Support remote worker deployment.
- Optimize inference throughput.
- Optimize training memory.
- Research native Rust inference.
- Research additional model providers.
- Implement advanced scalability.

# 31. Immediate Execution Instructions

Begin with Phases 0 and 1, then proceed into Phase 2 as far as the development environment permits.

The immediate objective is a functional foundation that can generate real VoxCPM2 audio on the RTX 5090.

Do not spend the initial development effort building every future feature or creating a large frontend mockup.

Prove the critical technical foundation first.

Required immediate deliverables:

1. Verified environment report.
2. Architecture documentation.
3. Working Rust project.
4. Working Axum API.
5. Persistent SQLite database.
6. Functional React frontend.
7. Hardware monitoring.
8. Persistent job scheduler.
9. Python worker communication.
10. VoxCPM2 native inference integration.
11. Real generated audio when GPU compatibility permits.
12. Initial automated tests.
13. Reproducible development setup.
14. Clear documentation of current limitations.

Inspect model caches and available disk space before downloading large artifacts.

Do not unnecessarily download duplicate models.

Do not automatically start lengthy training experiments.

Do not claim functionality is working unless it has been implemented and tested.

If a dependency or GPU compatibility issue prevents implementation, document the actual problem and implement the remaining independent functionality.

Make reasonable engineering decisions independently.

Ask for clarification only when a decision genuinely requires the project owner's authorization or cannot reasonably be resolved through research.

At the end of the initial implementation, provide:

- Summary of files created.
- Architecture decisions.
- Dependencies and versions.
- Environment verification results.
- Working functionality.
- Test results.
- GPU compatibility results.
- Actual inference benchmark results, if available.
- Known limitations.
- Commands to start NarratorForge.
- Commands to run the tests.
- Remaining implementation milestones.

Maintain high standards for code quality, maintainability, performance, security, and extensibility.

NarratorForge should ultimately become a comprehensive local AI audiobook training and production studio, not merely a wrapper around VoxCPM2.

Begin implementation now.