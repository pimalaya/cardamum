//! # Item errors
//!
//! The failure of one card a listing could not read, coded as a command's
//! is and printed in its `errors`.

use anyhow::{Error, Result};
use pimalaya_cli::error::{PartialOutcome, with_code};

use crate::error::{code::ErrorCode, report::code};

/// The error of one item a listing could not read.
pub type ItemError = pimalaya_cli::error::ItemError<ErrorCode>;

/// The entry of the card `id` a listing could not read, `err` saying why:
/// coded as `err` is, else `card-unreadable`.
pub fn unreadable_card(id: Option<&str>, err: Error) -> ItemError {
    let mut entry = ItemError::new(id, &with_code(err, code));
    entry.code = entry.code.or(Some(ErrorCode::CardUnreadable));
    entry
}

/// Ends a command that printed its result: exit 3 when an item failed.
pub fn partial_when(errors: &[ItemError]) -> Result<()> {
    match errors.is_empty() {
        true => Ok(()),
        false => Err(PartialOutcome::default().into()),
    }
}
