//! Supervision of Python worker processes and the versioned protocol they speak, whether the
//! process runs here or on a GPU node.

mod launch;
pub mod link;
pub mod protocol;
pub mod roles;
mod supervisor;

pub use launch::{Launcher, LocalLauncher, Placement, Worker, local};
pub use supervisor::{Update, WorkerError, WorkerProcess, WorkerSpec};
