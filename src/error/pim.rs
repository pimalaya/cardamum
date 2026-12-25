//! # PIM errors
//!
//! The failures of io-pim's capabilities as cardamum reports them: an
//! error under cardamum's code ([`report`]), and the item errors of a
//! listing ([`item_errors`]).

use std::iter;

use anyhow::{Error, anyhow};
use io_pim::error::{PimError, PimErrorCode};
#[cfg(feature = "pimdir")]
use io_pimdir::client::pim::PimdirPimError;
use pimalaya_cli::error::with_code;

use crate::error::{code::ErrorCode, item::ItemError};

/// What a server refusing a vCard leaves the caller to fix, cardamum
/// forwarding the vCard it is given: providers disagree on what they take.
const CARD_HINT: &str = "cardamum sends the vCard you provide unchanged, and providers disagree \
     on what they accept: most require a UID property, and some (e.g. iCloud) also require an N \
     property";

/// The error of a contract's failure: its text over its sources, under
/// cardamum's code, a refused vCard told what servers ask of one.
///
/// A failure of a pimdir store is given back whole and worded by
/// `crate::pimdir::error`.
#[cfg_attr(not(feature = "pimdir"), allow(unused_mut))]
pub fn report(mut err: PimError) -> Error {
    #[cfg(feature = "pimdir")]
    if let Some(failure) = store_failure(&mut err) {
        return crate::pimdir::error::failure(failure);
    }

    let code = code(err.code);
    let text = match err.code {
        PimErrorCode::CardInvalid => format!("{}. {CARD_HINT}", err.text),
        _ => err.text,
    };

    let mut chain = iter::once(text).chain(err.sources).rev();
    let innermost = anyhow!(chain.next().unwrap_or_default());
    let err = chain.fold(innermost, |err, text| err.context(text));
    with_code(err, move |_| code)
}

/// The failure of the pimdir store `err` was made of, taken out of it.
#[cfg(feature = "pimdir")]
fn store_failure(err: &mut PimError) -> Option<PimdirPimError> {
    let failure = err.origin.take()?.downcast().ok()?;
    Some(*failure)
}

/// Cardamum's item errors of the contract's, under its codes, one of a
/// pimdir store under the store's own.
pub fn item_errors(errors: Vec<(Option<String>, PimError)>) -> Vec<ItemError> {
    errors.into_iter().map(item_error).collect()
}

/// The item error of the item `id`, met as `err`, as [`item_errors`] gives
/// it.
#[cfg_attr(not(feature = "pimdir"), allow(unused_mut))]
pub fn item_error((id, mut err): (Option<String>, PimError)) -> ItemError {
    #[cfg(feature = "pimdir")]
    if let Some(failure) = store_failure(&mut err) {
        let failure = crate::pimdir::error::failure(failure);
        return crate::error::item::unreadable_card(id.as_deref(), failure);
    }

    ItemError {
        id,
        code: code(err.code),
        error: err.text,
        sources: err.sources,
    }
}

/// Cardamum's code of a contract code, `None` for those it prints as
/// `null`.
///
/// The codes of mail and calendars are among these: no contact capability
/// fails with one.
pub fn code(code: PimErrorCode) -> Option<ErrorCode> {
    match code {
        PimErrorCode::Unsupported => Some(ErrorCode::CapabilityMissing),
        PimErrorCode::PermissionDenied => Some(ErrorCode::PermissionDenied),
        PimErrorCode::QuotaExceeded => Some(ErrorCode::QuotaExceeded),
        PimErrorCode::RateLimited => Some(ErrorCode::RateLimited),
        PimErrorCode::Busy => Some(ErrorCode::StoreBusy),
        PimErrorCode::SearchUnsupported => Some(ErrorCode::QueryUnsupported),
        PimErrorCode::AddressbookNotFound => Some(ErrorCode::AddressbookNotFound),
        PimErrorCode::AddressbookDuplicate => Some(ErrorCode::AddressbookDuplicate),
        PimErrorCode::CardNotFound => Some(ErrorCode::CardNotFound),
        PimErrorCode::CardUnreadable => Some(ErrorCode::CardUnreadable),
        PimErrorCode::CardInvalid => Some(ErrorCode::CardInvalid),
        PimErrorCode::PreconditionFailed => Some(ErrorCode::PreconditionFailed),
        PimErrorCode::ItemDuplicate => Some(ErrorCode::ItemDuplicate),
        PimErrorCode::BodyPending => Some(ErrorCode::BodyPending),
        PimErrorCode::PageTokenInvalid => Some(ErrorCode::PageTokenInvalid),
        PimErrorCode::Secret
        | PimErrorCode::Session
        | PimErrorCode::Disconnected
        | PimErrorCode::Backend => None,
        PimErrorCode::MailboxUnreadable
        | PimErrorCode::MailboxNotFound
        | PimErrorCode::MailboxDuplicate
        | PimErrorCode::MessageInvalid
        | PimErrorCode::MessageUnreadable
        | PimErrorCode::MessageNotFound
        | PimErrorCode::RecipientRefused => None,
        PimErrorCode::CalendarNotFound
        | PimErrorCode::CalendarDuplicate
        | PimErrorCode::EventNotFound
        | PimErrorCode::EventUnreadable
        | PimErrorCode::EventInvalid => None,
    }
}

#[cfg(test)]
mod tests {
    use pimalaya_cli::error::code_of;

    use crate::error::pim::*;

    /// A failure of `code` saying `text` for `source`.
    fn failure(code: PimErrorCode, text: &str, source: &str) -> PimError {
        let mut err = PimError::new(code, text);
        err.sources.push(source.to_string());
        err
    }

    #[test]
    fn a_failure_reads_as_its_text_then_its_sources() {
        let code = PimErrorCode::CardNotFound;
        let mut err = failure(code, "Card `a` not found", "HTTP 404");
        err.sources.push("Gone".to_string());

        let err = report(err);
        assert_eq!(code_of(&err), Some(ErrorCode::CardNotFound));
        let chain = Vec::from_iter(err.chain().map(ToString::to_string));
        assert_eq!(chain, ["Card `a` not found", "HTTP 404", "Gone"]);
    }

    /// A secret refused, a session lost and a failure io-pim names no
    /// better all print `"code": null`.
    #[test]
    fn a_failure_no_caller_acts_on_has_no_code() {
        use PimErrorCode::{Backend, Secret, Session};

        for code in [Secret, Session, Backend] {
            let err = report(PimError::new(code, "HTTP 401"));
            assert_eq!(code_of::<ErrorCode>(&err), None, "{code:?}");
        }
    }

    /// A refused vCard says what providers require, the server's answer
    /// kept as its cause.
    #[test]
    fn a_refused_vcard_keeps_the_answer_as_its_cause() {
        let text = "The server rejected the vCard as invalid";
        let err = report(failure(PimErrorCode::CardInvalid, text, "HTTP 403"));

        assert_eq!(code_of(&err), Some(ErrorCode::CardInvalid));
        assert_eq!(
            err.to_string(),
            "The server rejected the vCard as invalid. cardamum sends the vCard you provide \
             unchanged, and providers disagree on what they accept: most require a UID property, \
             and some (e.g. iCloud) also require an N property"
        );
        assert_eq!(err.chain().nth(1).unwrap().to_string(), "HTTP 403");
    }

    #[test]
    fn an_item_error_keeps_its_id_and_sources() {
        let err = failure(PimErrorCode::PermissionDenied, "Refused", "HTTP 403");
        let errors = item_errors(vec![(Some("c1".into()), err)]);

        assert_eq!(errors[0].id.as_deref(), Some("c1"));
        assert_eq!(errors[0].code, Some(ErrorCode::PermissionDenied));
        assert_eq!(errors[0].error, "Refused");
        assert_eq!(errors[0].sources, ["HTTP 403"]);
    }
}
