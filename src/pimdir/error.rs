//! # Pimdir errors
//!
//! A failure of the store as cardamum reports it, whichever door it came
//! through: a raw command ([`refusal`]) or io-pimdir's PIM backend
//! ([`failure`]), which leaves to the application the names of its
//! configuration and of itself.

use std::fmt;

use anyhow::Error;
use io_pim::error::PimError;
use io_pimdir::{
    client::{PimdirError, pim::PimdirPimError},
    sql::FORMAT_VERSION,
    version::PimdirFormatRefusal,
};
use pimalaya_cli::error::CodedError;

use crate::error::{code::ErrorCode, pim::report};

/// The name a refusal of the store gives this program.
const PROGRAM: &str = "cardamum";

/// A pimdir failure under `context`, carrying under `--json` the code
/// io-pimdir names for it when a caller acts on it (see
/// [`ErrorCode::of_pimdir`]).
///
/// The message is io-pimdir's own, which says what the store asks of the
/// user, a store of another format version naming cardamum as the program
/// (see [`PimdirFormatRefusal`]). Deleting the store is never the fix, a
/// resync restoring neither its queue nor what it keeps alone.
pub fn refusal(err: PimdirError, context: impl fmt::Display + Send + Sync + 'static) -> Error {
    let message = match &err {
        PimdirError::Version { found } => PimdirFormatRefusal {
            found: found.as_deref(),
            own: FORMAT_VERSION,
            program: PROGRAM,
        }
        .to_string(),
        err => err.to_string(),
    };

    match ErrorCode::of_pimdir(&err) {
        Some(code) => Error::new(CodedError::new(code, message)).context(context),
        None => Error::new(err).context(context),
    }
}

/// A failure of the PIM backend as cardamum reports it, the steps it met
/// it in as the contexts.
///
/// A store failure is worded by [`refusal`] under its step, and passed as
/// it is, uncoded, without one.
pub fn failure(err: PimdirPimError) -> Error {
    match err {
        PimdirPimError::Context { text, cause } => match *cause {
            PimdirPimError::Store(err) => refusal(err, text),
            cause => failure(cause).context(text),
        },
        PimdirPimError::Store(err) => err.into(),
        PimdirPimError::Uncreated(root) => {
            let context = format!("Open pimdir store `{}`", root.display());
            refusal(PimdirError::Uncreated, context)
        }
        PimdirPimError::AccountUnknown { account, held } => {
            let message = format!(
                "The pimdir store holds no account `{account}` ({}); fix `pimdir.account`",
                names(&held),
            );
            CodedError::new(ErrorCode::StoreAccountUnknown, message).into()
        }
        PimdirPimError::AccountAmbiguous { accounts, .. } => {
            let message = format!(
                "The pimdir store holds several accounts of contacts ({}); name one with \
                 `pimdir.account`",
                names(&accounts),
            );
            CodedError::new(ErrorCode::StoreAccountAmbiguous, message).into()
        }
        err @ PimdirPimError::CollectionUnsynced { .. } => {
            CodedError::new(ErrorCode::NoPerformer, err.to_string()).into()
        }
        err => {
            let mut err = PimError::from(err);
            err.origin = None;
            report(err)
        }
    }
}

/// The names of `accounts`, joined.
fn names(accounts: &[Option<String>]) -> String {
    let names = accounts
        .iter()
        .map(|account| account.as_deref().unwrap_or("<ungrouped>"));
    Vec::from_iter(names).join(", ")
}
