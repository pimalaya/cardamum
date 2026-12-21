//! # CardDAV
//!
//! The `carddav` commands: a CLI command per WebDAV method (RFC 4918, 5689,
//! 6352, 6578), run on the session the unified commands connect with
//! io-webdav too.

pub mod check;
pub mod cli;
pub mod client;
pub mod delete;
pub mod discover;
pub mod error;
pub mod get;
pub mod mkcol;
pub mod propfind;
pub mod proppatch;
pub mod put;
pub mod report;
pub mod rmcol;
