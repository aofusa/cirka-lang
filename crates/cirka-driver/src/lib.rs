//! cirka-driver: the shared pipeline from common Core to an executable,
//! used by both `achc` and `cirka`.

pub mod cache;
pub mod cli;
pub mod config;
pub mod interp;
pub mod layout;
pub mod native;
pub mod pipeline;
pub mod repl;
pub mod watch;

pub use config::Config;
