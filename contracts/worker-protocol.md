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

## GPU nodes

A GPU node is another computer that runs workers for a server, the **hub** (ADR 0008). The
worker protocol above is unchanged: the node runs ordinary worker processes and relays their
messages over one WebSocket. Rust types: `crates/workers/src/link.rs`. Examples, tested by
Rust: `fixtures/link_v1.jsonl`. The hub side is `crates/server/src/nodes.rs`, the node side
`crates/node`.

**Connecting.** The node opens `GET /api/node/connect` on the hub's address (`ws://` or
`wss://`), with `Authorization: Bearer <node token>`. It sends `hello` within 15 seconds; the
hub answers `welcome` with the name the node was added under, or closes the link if the
`link_version` differs. The hub drops a link that has said nothing for 60 seconds; the node
sends `status` every 5 seconds and reconnects after failures, waiting 2 seconds at first and
up to 60. A node whose token is refused (401) stops trying.

Text frames, one JSON object each, tagged by `type`:

| From | Type | Fields |
|---|---|---|
| node | `hello` | `name`, `version`, `link_version` (1), `gpu?`, `workers` |
| node | `status` | `gpu?` |
| node | `opened` | `session` |
| node | `update` | `session`, `update` (a `progress`, `log` or `metric`, tagged by `kind`) |
| node | `result` | `session`, `data` |
| node | `error` | `session`, `error` (`code`, `message`, `retryable`) |
| node | `closed` | `session`, `reason` |
| hub | `welcome` | `node_id`, `name` |
| hub | `open` | `session`, `kind`, `request_timeout_secs`, `heartbeat_timeout_secs` |
| hub | `request` | `session`, `method`, `params`, `job_id?`, `inputs` |
| hub | `cancel` | `session` |
| hub | `close` | `session` |

`gpu` is `{ name, total_mib, free_mib }`. `workers` lists, for each worker kind
(`voxcpm2-native`, `voxcpm2-nanovllm`, `transcription`, `voxcpm-training`), a `problem` that
stops it from running there, or `null`. A node of another NarratorForge version is shown but
not used.

**Sessions.** A session is one worker process on the node. `open` starts the worker of `kind`
with the hub's time limits; the node answers `opened` once the worker is ready, or `closed`
with the reason. Each `request` ends with exactly one `result` or `error`, after any number of
`update`s. `cancel` cancels the request in progress; the hub waits 60 seconds for the node to
report back. `close` stops the worker, which releases its GPU memory. `closed` from the node
means the worker is gone. When the link drops, every session on it ends: requests in flight
fail with `node_disconnected`, which is retryable.

## Paths on GPU nodes

A node never opens a path the hub sends. For each worker kind and method,
`crates/workers/src/roles.rs` lists which parameters name files and what they are. Only the
methods listed there may run on a node; anything else is refused with `invalid_request`.

| Role | Hub sends | Node uses |
|---|---|---|
| Model | `nf-model:<id>` | its own verified copy of the pinned model |
| Input file | the file name; the file is offered by hash | a fetched copy |
| Input folder | the folder name; each file is offered by hash | a fetched copy of the folder |
| Output file | the file name | a file in the session's folder, uploaded after the request |
| Work folder | the folder name; its current files are offered | a folder kept for the session; changed files are uploaded every minute and at the end, even when the request fails or is cancelled |
| Scratch | `null` | a folder of its own for that kind |
| Trainer | `null` | its own copy of the training script |

| Kind and method | Parameters |
|---|---|
| speech `load` | `model_dir` model, `lora_dir` input folder |
| speech `synthesize` | `reference_path` input file, `output_path` output file |
| transcription `load` | `model_dir` model |
| transcription `transcribe` | `audio_path` input file |
| training `train` | `trainer` trainer, `model_dir` model, `dataset_dir` input folder, `output_dir` work folder, `cache_dir` scratch |

**Inputs.** Each request lists its `inputs`: `{ param, relative?, sha256, size }`, where
`relative` places a file inside a folder with `/` separators. The node fetches files it does not
have from `GET /api/node/files/{sha256}` into a cache named by hash, checks the hash and size,
and links or copies them into place. The hub serves a file only to the node whose request
offered it, and only while that request runs. Cached files unused for 14 days are removed when
the node starts.

**Outputs.** The node uploads with `PUT /api/node/sessions/{session}/outputs/{param}` for an
output file, or `.../outputs/{param}/{relative}` for a file in a work folder, each segment
percent-encoded. The hub accepts only the parameters of the session's current request, keeps
`relative` inside the folder, and writes each file under a `.partial` name before renaming it.
Outputs are uploaded before the node sends `result`, so the files are in place when the hub
reads the result.

**Results.** A path in a result is the node's own. The node replaces each one with
`nf-path:<param>` followed by the rest of the path, and the hub turns that back into its own
folder: a training result names the checkpoints folder on the hub.

## Not covered yet

Streaming audio has no messages yet and will need a new protocol version or additive methods.
