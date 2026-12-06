@AGENTS.md

## Gotchas learned here

- Windows: a thread blocked reading stdin deadlocks NumPy/PyTorch import. Workers must go
  through `nf_worker`, which moves the pipe off descriptor 0.
- The published `voxcpm` 2.0.3 differs from its GitHub main branch (no `seed` argument, for
  one). Check the installed package, not the repository.
- A running `narratorforge.exe` locks the binary and its data directory.
- In `workers/nanovllm`, `uv sync` or `uv run` can remove the compiled `flash-attn`; call the
  venv's python directly.
- sqlx checksums migration files byte for byte and embeds them at build time. Save new
  migrations with LF line endings before the server runs them. If a migration is applied
  with CRLF, a later LF checkout prevents startup with "previously applied but has been
  modified".
