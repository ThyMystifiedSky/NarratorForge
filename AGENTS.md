# Guide for development agents

Local-first audiobook training and production studio. Rust owns the application and all
persistent state; Python workers only run models.

## Read before changing

| Topic | Source of truth |
|---|---|
| Module boundaries | `docs/architecture/overview.md` |
| Worker protocol | `contracts/worker-protocol.md` and `contracts/fixtures/` |
| HTTP API | `docs/architecture/api.md` |
| Jobs and GPU | `docs/architecture/jobs-and-gpu.md` |
| Security rules | `docs/architecture/security.md` |
| Why things are this way | `docs/decisions/` |
| What is not done | `docs/development/limitations.md` |
| What was asked for | `docs/project-brief.md` (verbatim; do not edit) |
| Progress checklist and next steps | `docs/development/roadmap.md` |

## Commands

- All checks: `scripts/check.ps1` (Windows) or `scripts/check.sh`
- Nano-vLLM environment: `scripts/build_nanovllm.ps1`
- Server: `cargo run -p nf-cli -- serve`; web dev server: `npm run dev` in `apps/web`

## Rules

- Never claim something works without running it. Keep planned work labelled as planned.
- Tick a box in the project plan only when the item is built and verified.
- Never quantize or lower precision to get around memory limits.
- Never commit media, books, weights, datasets, secrets or private paths.
- Never publish, push or start long GPU jobs without the owner's approval.
- Do not choose or change the project license.
- Do not copy other applications' code; research them and declare dependencies.
- `nf-core` stays free of HTTP, database and UI frameworks.
- A protocol change updates Rust, Python, the fixtures and the contract document together.
- Database changes are new migration files; never edit an applied one.
