//! cirkalang-lsp: the language server of CirkaLang (FEAT-0311,
//! ADR-200..204, docs/design/cirkalang/lsp.md), run by `cirka lsp`.
//!
//! It speaks JSON-RPC 2.0 over stdin and stdout with the base protocol of
//! LSP ([`transport`]: `Content-Length` headers), on one thread. JSON is
//! written by hand ([`json`]), with the standard library only. The open
//! documents are kept in memory; each change is analyzed by the front end
//! of the compiler ([`analysis`]) and its diagnostics are published
//! (`textDocument/publishDiagnostics`), with positions in UTF-16 code
//! units ([`position`]).
//!
//! The crate depends only on the front end and the linter; how a document
//! finds its imports (its package, the libraries) comes from the command
//! that runs it ([`Host`]).

pub mod analysis;
pub mod crash;
pub mod features;
pub mod index;
pub mod json;
pub mod position;
pub mod server;
pub mod transport;

pub use analysis::{Depth, Host, Project};
pub use server::run;
