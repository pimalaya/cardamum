//! # CardDAV errors
//!
//! The answers refusing a `carddav` command, read off io-webdav's typed
//! errors: the refusal a command prints as its result, and the code of
//! each.
//!
//! The unified commands' own failures come coded from io-webdav's binding
//! (`crate::error::pim`).

use core::error::Error;

use io_webdav::{
    client::error::WebdavClientError,
    pim::carddav::CarddavPimConfig,
    rfc4918::{
        follow_redirects::WebdavFollowRedirectsError, send::WebdavSendError, summarize_body,
    },
    rfc6578::sync_collection::WebdavSyncCollectionError,
};

use crate::{
    error::{code::ErrorCode, pim, report::coded_cause},
    shared::refusal::Refusal,
};

/// The status and body of an answer that refused a request, wherever
/// io-webdav surfaces it.
fn refused(err: &WebdavClientError) -> Option<(u16, &str)> {
    match err {
        WebdavClientError::Send(WebdavSendError::HttpStatus { status, body })
        | WebdavClientError::WebdavSyncCollection(WebdavSyncCollectionError::Send(
            WebdavSendError::HttpStatus { status, body },
        ))
        | WebdavClientError::WebdavFollowRedirects(WebdavFollowRedirectsError::HttpStatus {
            status,
            body,
        }) => Some((*status, body)),
        _ => None,
    }
}

/// The refusal of a CardDAV error in a chain, for the `carddav` commands:
/// the status the server answered and the summary of its body, else the
/// error's own text; a WebDAV server names no reason of its own.
pub fn refusal(cause: &(dyn Error + 'static)) -> Option<Refusal> {
    let err = cause.downcast_ref::<WebdavClientError>()?;
    let (status, body) = answered(err)?;
    let message = match summarize_body(body) {
        summary if summary.is_empty() => err.to_string(),
        summary => summary,
    };

    Some(Refusal {
        status: Some(status),
        reason: None,
        message,
        code: None,
        retry_after: None,
    })
}

/// The status and body of every answer refusing a request, the ones
/// io-webdav names a reason for (an unsupported report or filter, a
/// duplicate `UID`) included.
fn answered(err: &WebdavClientError) -> Option<(u16, &str)> {
    if let Some(refused) = refused(err) {
        return Some(refused);
    }

    let WebdavClientError::Send(send) = err else {
        return None;
    };

    match send {
        WebdavSendError::UnsupportedReport { status, body }
        | WebdavSendError::UnsupportedFilter { status, body }
        | WebdavSendError::DuplicateUid { status, body } => Some((*status, body)),
        _ => None,
    }
}

/// The code of a CardDAV refusal in an error chain, the one io-webdav's
/// binding gives a refused capability.
pub fn refusal_code(cause: &(dyn Error + 'static)) -> Option<ErrorCode> {
    let err = cause.downcast_ref::<WebdavClientError>()?;
    pim::code(CarddavPimConfig::error_code(err))
}

/// The failure of a request naming one card, coded `card-not-found` when
/// the server holds no such card, its message the server's: the specific
/// commands code it as the unified ones do.
pub fn card_refusal(err: WebdavClientError) -> anyhow::Error {
    match is_missing(&err) {
        true => coded_cause(err, ErrorCode::CardNotFound),
        false => err.into(),
    }
}

/// Whether a card request found no card: 404, or 410 for one gone.
fn is_missing(err: &WebdavClientError) -> bool {
    matches!(
        err,
        WebdavClientError::Send(WebdavSendError::HttpStatus {
            status: 404 | 410,
            ..
        })
    )
}

#[cfg(test)]
mod tests {
    use anyhow::Error;
    use pimalaya_cli::error::{ErrorReport, code_of, with_code};

    use crate::{carddav::error::*, error::report::code};

    /// A refusal of `status` carrying `body`, as io-webdav builds it.
    fn refused(status: u16, body: &str) -> WebdavClientError {
        let body = body.to_owned();
        WebdavClientError::Send(WebdavSendError::HttpStatus { status, body })
    }

    /// A `no-uid-conflict` refusal of `status`, as io-webdav's `PUT` builds
    /// it.
    fn duplicate_uid(status: u16) -> WebdavClientError {
        let body = String::from(
            r#"<?xml version="1.0"?><D:error xmlns:D="DAV:"><C:no-uid-conflict xmlns:C="urn:ietf:params:xml:ns:carddav"/></D:error>"#,
        );
        WebdavClientError::Send(WebdavSendError::DuplicateUid { status, body })
    }

    /// The code a raw command refused with `err` prints.
    fn raw_code(err: WebdavClientError) -> Option<ErrorCode> {
        let err = Error::from(err);
        let coded = code(&err);
        assert_eq!(code_of(&with_code(err, code)), coded);
        coded
    }

    /// A refusal is coded from its status and the precondition its body
    /// names: a quota, a rate, the account's rights, a version, a vCard or
    /// a `UID` the address book holds.
    #[test]
    fn a_carddav_refusal_carries_its_code() {
        let privileges =
            r#"<?xml version="1.0"?><D:error xmlns:D="DAV:"><D:need-privileges/></D:error>"#;
        let quota =
            r#"<?xml version="1.0"?><D:error xmlns:D="DAV:"><D:quota-not-exceeded/></D:error>"#;
        let invalid = r#"<?xml version="1.0"?><D:error xmlns:D="DAV:"><C:valid-address-data xmlns:C="urn:ietf:params:xml:ns:carddav"/></D:error>"#;

        let cases = [
            (403, "", Some(ErrorCode::PermissionDenied)),
            (403, privileges, Some(ErrorCode::PermissionDenied)),
            (403, quota, Some(ErrorCode::QuotaExceeded)),
            (507, "", Some(ErrorCode::QuotaExceeded)),
            (429, "", Some(ErrorCode::RateLimited)),
            (412, "", Some(ErrorCode::PreconditionFailed)),
            (403, invalid, Some(ErrorCode::CardInvalid)),
            (403, "VCARD parse error", Some(ErrorCode::CardInvalid)),
            (
                400,
                "null vcard or UID missing from vcard",
                Some(ErrorCode::CardInvalid),
            ),
            (500, "", None),
        ];
        for (status, body, expected) in cases {
            assert_eq!(raw_code(refused(status, body)), expected, "{status} {body}");
        }

        for status in [403, 409] {
            let duplicate = Some(ErrorCode::ItemDuplicate);
            assert_eq!(raw_code(duplicate_uid(status)), duplicate);
        }
    }

    /// A refused write fails with an object coded by the refusal, its
    /// message and causes printing as the backend wrote them.
    #[test]
    fn a_refused_write_prints_its_code_in_its_failure_object() {
        let err = card_refusal(refused(403, "")).context("Delete card `c1.vcf`");
        let text = format!("{err:#}");

        let report = ErrorReport::<ErrorCode>::from(with_code(err, code));
        let object = serde_json::to_value(&report).unwrap();
        assert_eq!(object["code"], "permission-denied", "{object}");

        let mut chain = vec![object["error"].as_str().unwrap().to_owned()];
        for source in object["sources"].as_array().unwrap() {
            chain.push(source.as_str().unwrap().to_owned());
        }
        assert_eq!(chain.join(": "), text);
    }

    /// `carddav get` and `carddav delete` naming a card the server does not
    /// hold carry `card-not-found`, as `card read` does, the server's
    /// message kept.
    #[test]
    fn a_specific_command_on_a_missing_card_is_coded() {
        for status in [404, 410] {
            let err = card_refusal(refused(status, "record Id not found"));
            assert_eq!(code(&err), Some(ErrorCode::CardNotFound), "{err:#}");
            assert!(err.to_string().contains("record Id not found"), "{err:#}");
        }

        let err = card_refusal(refused(403, ""));
        assert_eq!(code(&err), Some(ErrorCode::PermissionDenied));
    }
}
