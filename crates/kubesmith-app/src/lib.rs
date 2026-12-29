//! The kubesmith command layer. The GUI and the web mode call the functions in `commands`.

pub mod commands;
mod error;
pub mod host;
pub mod workspace;

pub use error::{AppError, AppErrorKind};
pub use kubesmith_core::{VERSION, version_line};
