//! # Error report
//!
//! The code a failure is reported under at every exit (one-shot run, REPL
//! line, MCP call): [`code`] reads it off the chain, for pimalaya-cli's
//! `with_code` to attach.
//!
//! A server's refusal takes a code of the vocabulary Himalaya shares,
//! `permission-denied`, `quota-exceeded` and `rate-limited`. The failure
//! of a capability carries it already (`crate::error::pim`); that of a raw
//! command keeps the typed error of its library, which one reader per
//! backend reads. cardamum retries nothing, so `rate-limited` codes the
//! first throttled answer met.
//!
//! The account a command names, or the default one it takes, is coded the
//! same way, read from the `AccountError` pimalaya-config returns.

use core::error;
#[cfg(network)]
use core::fmt;

use anyhow::Error;
use pimalaya_cli::error::code_of;
use pimalaya_config::toml::AccountError;

use crate::error::code::ErrorCode;

/// The code of `err`: the one a coded error in its chain carries, else
/// the one a typed error under it names.
pub fn code(err: &Error) -> Option<ErrorCode> {
    code_of(err).or_else(|| typed_code(err))
}

/// A reader of one kind of typed errors, coding those it knows.
type Reader = fn(&(dyn error::Error + 'static)) -> Option<ErrorCode>;

/// The code a typed error of `err`'s chain names, the account taken or
/// the refusal of the backend that answered: the first cause a reader
/// codes.
fn typed_code(err: &Error) -> Option<ErrorCode> {
    let readers: &[Reader] = &[
        #[cfg(network)]
        coded_cause_code,
        account_code,
        #[cfg(feature = "jmap")]
        crate::jmap::error::refusal_code,
        #[cfg(feature = "carddav")]
        crate::carddav::error::refusal_code,
        #[cfg(feature = "gpeople")]
        crate::gpeople::client::refusal_code,
        #[cfg(feature = "msgraph")]
        crate::msgraph::client::refusal_code,
        #[cfg(feature = "vdir")]
        crate::vdir::client::missing_code,
    ];

    err.chain()
        .find_map(|cause| readers.iter().find_map(|reader| reader(cause)))
}

/// The code of the account `-a` names, or the default one, not taken.
fn account_code(cause: &(dyn error::Error + 'static)) -> Option<ErrorCode> {
    match cause.downcast_ref::<AccountError>()? {
        AccountError::Missing { .. } => Some(ErrorCode::AccountMissing),
        AccountError::NoDefault => Some(ErrorCode::AccountDefaultMissing),
        AccountError::SeveralDefaults(_) => Some(ErrorCode::AccountDefaultSeveral),
    }
}

/// A typed error a code was put on, kept whole in the chain: a protocol
/// command still prints what the server answered
/// ([`crate::shared::refusal`]), which a `with_code` rebuilding the
/// chain from its messages would lose.
#[cfg(network)]
#[derive(Debug)]
pub struct CodedCause {
    code: ErrorCode,
    cause: Box<dyn error::Error + Send + Sync + 'static>,
}

#[cfg(network)]
impl CodedCause {
    /// The typed error, as the backend returned it.
    pub fn cause(&self) -> &(dyn error::Error + 'static) {
        &*self.cause
    }
}

#[cfg(network)]
impl fmt::Display for CodedCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.cause, f)
    }
}

#[cfg(network)]
impl error::Error for CodedCause {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        self.cause.source()
    }
}

/// `cause` carrying `code`, the typed error kept whole.
#[cfg(any(feature = "carddav", feature = "gpeople", feature = "msgraph", test))]
#[cfg(network)]
pub fn coded_cause(cause: impl error::Error + Send + Sync + 'static, code: ErrorCode) -> Error {
    Error::new(CodedCause {
        code,
        cause: Box::new(cause),
    })
}

/// The code a [`CodedCause`] carries.
#[cfg(network)]
fn coded_cause_code(cause: &(dyn error::Error + 'static)) -> Option<ErrorCode> {
    cause.downcast_ref::<CodedCause>().map(|coded| coded.code)
}

#[cfg(test)]
mod tests {
    use pimalaya_cli::error::with_code;

    use crate::error::report::*;

    /// Every way of not taking an account carries its own code, read off
    /// the error pimalaya-config returns as `resolve_account` passes it.
    #[test]
    fn an_account_not_taken_is_coded() {
        let failures = [
            (
                AccountError::Missing {
                    name: "default".into(),
                    names: vec!["work".into()],
                },
                ErrorCode::AccountMissing,
            ),
            (AccountError::NoDefault, ErrorCode::AccountDefaultMissing),
            (
                AccountError::SeveralDefaults(vec!["a".into(), "b".into()]),
                ErrorCode::AccountDefaultSeveral,
            ),
        ];

        for (err, expected) in failures {
            let err = Error::from(err);
            assert_eq!(code(&err), Some(expected));
            assert_eq!(code_of(&with_code(err, code)), Some(expected));
        }
    }
}
