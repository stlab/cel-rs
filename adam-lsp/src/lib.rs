//! # adam-lsp
//!
//! A [Language Server Protocol](https://microsoft.github.io/language-server-protocol/) server
//! for `adam-lang`, built on [`lsp-server`](https://docs.rs/lsp-server) + `lsp-types`. Surfaces
//! `adam-lang`'s recovered syntax and nonexecuting type diagnostics as
//! `textDocument/publishDiagnostics`.
//!
//! # Explicit modules
//!
//! Initialize with `initializationOptions.moduleSources`, an array of records with
//! string fields `path` (an explicit [`adam_lang::ModulePath`]), `uri` (the absolute
//! source URI), and `text` (the complete source). Both paths and URIs must be unique.
//! Include importing roots as well as definitions:
//!
//! ```json
//! {"moduleSources":[
//!   {"path":"constraints","uri":"file:///repo/constraints.adm2","text":"sheet ordered(a: f64, b: f64) {}"},
//!   {"path":"app","uri":"file:///repo/app.adm2","text":"use constraints::ordered; sheet app { cell x: f64; cell y: f64; relationship ordered(a: x, b: y); }"}
//! ],"checkingEnvironment":null}
//! ```
//!
//! Send the same complete object in `workspace/didChangeConfiguration.settings`
//! to replace the snapshot. `{"moduleSourcesError":"read failure","checkingEnvironment":null}` blocks checking
//! with visible configuration diagnostics until a valid snapshot arrives; it never
//! substitutes empty source text. Invalid snapshots retain the last valid ownership
//! mapping and report errors. An empty `moduleSources` array explicitly removes it.
//! Only initialization permits absent module options for source-only hosts.
//! Refresh settings must explicitly contain `moduleSources` or `moduleSourcesError`,
//! plus `checkingEnvironment` or `checkingEnvironmentError`. Each success/error
//! pair is exclusive. `checkingEnvironment` is null for bundled checking, or
//! `{uri, text, expected: {application, revision}}` for a pinned saved artifact.
//! Application imports replace bundled optional libraries. Failed imports retain
//! ownership but use builtin-only, incomplete checking, never the stale environment.
//! Syntax and independently decidable errors remain visible. Missing application
//! facts produce warnings; a valid authoritative import uses ordinary errors.
//! Only initialization permits either choice to be absent;
//! missing, null, unrelated or misspelled refresh data reports a configuration
//! error without discarding the registered mapping.
//!
//! Open-document text overrides the registered revision by exact URI, including
//! through configuration refreshes. Closing restores the supplied revision. Changes
//! conservatively recheck every registered definition and republish every supplied
//! and open URI, clearing removed-file diagnostics. Labels retain real file owners
//! and become cross-file related information with UTF-16 ranges. Unregistered open
//! files use the same session environment. The server does no filesystem loading, discovery, root instantiation
//! or automatic language migration.
//!
//! Independent module dependency groups are checked separately using structural
//! imports and qualified component uses, including conditional/default branches.
//! A rejected source retains its syntax diagnostic; successfully inserted peers
//! are still checked. Failed groups also receive an explicit incomplete-check
//! status because earlier checker phases can prevent later analysis. Errors in
//! another group never turn a known invalid module into a clean publication.
//!
//! # Example
//!
//! ```rust,no_run
//! fn main() -> anyhow::Result<()> {
//!     adam_lsp::run()
//! }
//! ```

pub mod diagnostics;
mod dispatch;
pub mod environment;
mod modules;

pub use dispatch::{run, serve};
