//! # Unified API
//!
//! Protocol-agnostic addressbook and card commands, run against whichever
//! backend the active account defines.

pub mod addressbook;
pub mod arg;
pub mod card;
#[cfg(bindings)]
pub mod query;
#[cfg(any(feature = "jmap", feature = "msgraph", feature = "gpeople"))]
pub mod raw_json;
pub mod receipt;
#[cfg(network)]
pub mod refusal;
pub mod run;
pub mod uuid;
