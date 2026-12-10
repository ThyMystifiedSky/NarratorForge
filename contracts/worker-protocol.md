# Worker protocol, version 1

Newline-delimited JSON between the Rust host and a child process. Rust types:
`crates/workers/src/protocol.rs`. Python runtime: `workers/common/nf_worker`. Both are tested
against `fixtures/protocol_v1.jsonl`.

## Streams

- **stdin**: host to worker, UTF-8, one message per line.
- **stdout**: worker to host, protocol messages only.
- **stderr**: free-form logs; the host keeps the last lines for error reports.

The runtime moves the real stdin and stdout to private descriptors. Library output then goes
to stderr, and importing native libraries cannot deadlock on the host pipe (a real Windows
failure; see `workers/voxcpm/tests/test_stdio_deadlock.py`).

## Messages

Every object has a `type`.

| From | Type | Fields |
|---|---|---|
| host | `hello` | `protocol_versions` |
| host | `request` | `id`, `job_id?`, `method`, `params` |
| host | `cancel` | `id` |
| host | `shutdown` | |
| worker | `ready` | `protocol_version`, `worker`, `worker_version`, `methods`, `pid` |
| worker | `progress` | `id`, `fraction` (0 to 1), `message` |
| worker | `log` | `level`, `message`, `id?` |
| worker | `metric` | `id`, `name`, `value`, `step?` |
| worker | `heartbeat` | `busy`, `gpu_memory_reserved_mib?` |
| worker | `result` | `id`, `data` |
| worker | `error` | `id?`, `code`, `message`, `retryable` |

## Lifecycle

1. Host sends `hello`; worker answers `ready` with the chosen version, or `error`
   `protocol_mismatch`.
2. One request is in flight at a time. It ends with exactly one `result` or `error`.
3. The worker sends a heartbeat every 2 seconds from a separate thread.
4. On `cancel`, a cooperative handler stops with `error` code `cancelled`. After a grace
   period (5 s) the host kills the process tree, which also releases CUDA memory.
5. The host also kills a worker that is silent past the heartbeat timeout, or that exceeds
   the request time limit even while heartbeating.
6. End of stdin means the host is gone: the worker cancels and exits.

## Error codes

`cancelled`, `invalid_request`, `unknown_method`, `not_loaded`, `no_cuda`,
`unsupported_gpu`, `out_of_memory`, `bad_audio`, `internal`, `protocol_mismatch`.

## VoxCPM2 methods

- `load { model_dir, lora_dir? }` returns load time, sample rate, device, dtypes, library
  versions and torch memory figures. With `lora_dir` the engine speaks with that adapter, using
  the settings in its `lora_config.json`.
- `synthesize { text, voice_description?, cfg_value, inference_timesteps, seed,
  reference_path?, prompt_text?, output_path }` writes a 32-bit float WAV to `output_path`
  and returns sample count, timing and peak memory. The host chooses the path.

Large data never travels in messages; pass file paths.

Nano-vLLM implements the same two methods. Its `load` also takes `inference_timesteps`. It
returns no torch memory figures and adds `first_audio_seconds` to a synthesis result.

## Transcription methods

- `load { model_dir }` returns load time, compute type and CTranslate2 version.
- `transcribe { audio_path, language?, skip_silence?, hotwords? }` returns `text`, `language`,
  `duration_secs`, `words` (text, start, end, confidence) and `transcribe_seconds`. `skip_silence`
  marks a long recording: silence is skipped and the audio is decoded in batches of 8. Without it
  the audio is decoded one piece at a time and nothing is skipped. `hotwords` is a
  space-separated list of names the text uses, passed to Whisper as hint words so that invented
  names are spelled as the book spells them.

## Training method

The training worker (`nf_voxcpm.train`, its own process per run) has one method:

`train { trainer, trainer_sha256, model_dir, dataset_dir, output_dir, cache_dir, steps,
batch_size, grad_accum_steps, learning_rate, lora_rank, lora_alpha, save_interval,
valid_interval }` returns `steps_done`, `checkpoint`, `seconds`, `peak_allocated_mib` and
`peak_reserved_mib`.

While running it sends `progress` and one `metric` per value, named `train/<name>` or
`val/<name>` with its `step`. A script whose SHA-256 differs from `trainer_sha256` is refused.
Cancelling kills the trainer; resuming is running `train` again with the same `output_dir`.

## Not covered yet

Remote workers will need an authenticated network transport. Streaming audio has no messages
yet and will need a new protocol version or additive methods.
