//! Supervision of Python worker processes and the versioned protocol they speak.

pub mod protocol;
mod supervisor;

pub use supervisor::{Update, WorkerError, WorkerProcess, WorkerSpec};
