# Security and privacy

## Threats considered

Other web pages in the user's browser (cross-site requests, DNS rebinding), other hosts on
the network, malformed or malicious input, and untrusted model files.

## Implemented

- Listens on `127.0.0.1` by default. Any other address requires a token of 24+ characters.
- Without a token, the `Host` header must be a known local name.
- State-changing requests from another origin are rejected. No CORS headers are sent.
- With a token: bearer header, or a random session id in an HttpOnly, SameSite=Strict
  cookie. The token is compared in constant time and read only from the environment. The
  container image makes one on first start if none is given, and keeps it readable only by
  its owner in `api-token` in the data folder.
- Content-Security-Policy and related headers.
- 64 KiB request bodies; bounded text lengths; unknown fields rejected.
- Workers are started with a fixed program and arguments, never through a shell, with tokens
  removed from their environment.
- Worker output is size-limited and stripped of control characters.
- Client-supplied paths for browsing and importing must resolve inside a library folder. One
  message covers "missing" and "not allowed".
- Library folders come from `config.toml` or are added in the app. Adding them, and the folder
  picker that lists folder names anywhere on the machine, work only when the server listens on
  loopback with no extra `allowed_hosts`; otherwise they answer 403 and added folders are
  ignored. A whole drive cannot be added. Anyone who can use the local UI can therefore import
  from any folder your user can read. A reverse proxy that rewrites `Host` to a local name and
  forwards to loopback would not be detected: set `allowed_hosts` or a token behind a proxy.
- Audio is served only from recorded artifact paths.
- FFmpeg is limited to local files (`-protocol_whitelist file`) and known containers, so a
  crafted file cannot make it fetch a URL. Ebooks are read in memory with size limits; XML
  DTDs are refused.
- The Nano-vLLM build runs upstream build code (`flash-attn`'s `setup.py`) from a pinned commit.
- Training runs one upstream script, fetched from a pinned commit and checked against its
  SHA-256 before every run. It runs offline with caches inside the data directory.
- Models are pinned by SHA-256; repository Python code is not executed; pickle files are
  loaded with `weights_only=True`.
- GPU nodes authenticate with their own tokens: random, shown once, stored only as SHA-256
  hashes, and revoked by removing the node. A node token opens only the node routes, never the
  API. A node can fetch only files offered to its own running request, and can upload only
  the outputs of that request, inside the folders the request named; uploads are written
  under a temporary name and renamed. A node never opens a path the server sends: it rewrites
  file parameters by role and checks content hashes ([protocol](../../contracts/worker-protocol.md#paths-on-gpu-nodes)).
  Over plain HTTP the link, the files and the token can be read on the network: use a trusted
  LAN, or `https://` through a TLS proxy.
- No telemetry. Outbound connections are a model download you start, and requests to the
  language model server in Settings.
- Book text goes only to that server. An address other than this computer needs a separate
  opt-in, redirects are not followed, and loopback addresses bypass proxies. A key in
  `NARRATORFORGE_LLM_API_KEY` is sent to whatever address is configured, so anyone who can
  change settings can receive it.
- Book text is sent as user content only, and the reply can only label quotes and describe
  speakers; no tool access is granted.

## Not implemented

TLS (put a reverse proxy in front for anything beyond a trusted network), user accounts,
login rate limiting beyond a short delay, session expiry (sessions end with the process),
encrypted credential storage (the language model key lives only in the environment; the
desktop app keeps a node token in plain text in its settings file), and limits on what a GPU
node uploads: a node with a valid token can fill the server's disk. Third-party Python
packages may have their own network behaviour; the worker sets Hugging Face offline mode but
is not sandboxed.

Anyone who can run processes as your user can read the data directory.

## Consent

Reference conditioning requires an explicit confirmation of rights and speaker consent
(`--i-have-consent`). This records intent; it cannot verify it.

Training adapts a model to a narrator's voice, so a training run starts or resumes only
when that narrator's profile holds consent in force: who gave it, the date, what it covers
and where the written consent is kept, confirmed by the owner. Withdrawing consent stops
further training; the record and its withdrawal stay in the profile's history, and a
profile with any consent record cannot be deleted. NarratorForge cannot check the
document itself. Voices trained before consent was withdrawn are not deleted, and
generating speech with a trained voice is not gated.
