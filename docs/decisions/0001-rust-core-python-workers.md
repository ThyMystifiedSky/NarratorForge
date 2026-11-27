# 0001: Rust owns the application; Python runs models

**Context.** The ML ecosystem is Python; the application needs reliable process control, state
and low overhead.

**Decision.** All business logic and persistent state are Rust. Each engine runs as a
supervised child process in its own uv environment.

**Consequences.** Engines with conflicting dependencies can coexist. Killing a process reliably
frees CUDA memory. A protocol must be maintained on both sides.
