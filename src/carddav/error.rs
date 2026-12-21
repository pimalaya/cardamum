//! # CardDAV errors
//!
//! The answers refusing a `carddav` command, read off io-webdav's typed
//! errors: the refusal a command prints as its result, the code of each,
//! and the entry of a card a REPORT answered without its data.
//!
//! The unified commands' own failures come coded from io-webdav's binding
//! (`crate::error::pim`).

use core::error::Error;

use io_webdav::{
    client::error::WebdavClientError,
    rfc4918::{
        follow_redirects::WebdavFollowRedirectsError, send::WebdavSendError, summarize_body,
        typed::WebdavUnreadableEntry,
    },
    rfc6578::sync_collection::WebdavSyncCollectionError,
};

use crate::{
    error::{code::ErrorCode, item::ItemError, report::coded_cause},
    shared::refusal::Refusal,
};

/// The status and body of an answer that refused a request, wherever
/// io-webdav surfaces it.
pub fn refused(err: &WebdavClientError) -> Option<(u16, &str)> {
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

/// The code of a CardDAV refusal in an error chain, as neverest reads
/// it.
///
/// A 507, or a body naming `quota-not-exceeded` (RFC 4331 §6), is
/// `quota-exceeded`; a 429 `rate-limited`; a 403 `permission-denied`
/// when its body names `need-privileges` (RFC 3744 §7.1.1) or no
/// precondition at all. A 400 or a 403 refusing the vCard written
/// ([`rejects_card`]) is `card-invalid`; any other 403 names a precondition
/// the written card failed (RFC 6352 §6.3.2), no matter of rights. A 412,
/// the version `--if-match` named no longer the card's, is
/// `precondition-failed`; a `no-uid-conflict` (RFC 6352 §6.3.2.1)
/// `item-duplicate`, as calendula codes a CalDAV one.
pub fn refusal_code(cause: &(dyn Error + 'static)) -> Option<ErrorCode> {
    let err = cause.downcast_ref::<WebdavClientError>()?;

    if err.is_duplicate_uid() {
        return Some(ErrorCode::ItemDuplicate);
    }

    let (status, body) = refused(err)?;
    status_code(status, body)
}

/// The code of a listing row the server answered with `status` and no
/// body, as [`refusal_code`] reads a refusal: a 403 `permission-denied`.
pub fn row_code(status: u16) -> Option<ErrorCode> {
    status_code(status, "")
}

/// The code of a refusal of `status` answered with `body`.
fn status_code(status: u16, body: &str) -> Option<ErrorCode> {
    match status {
        _ if body.contains("quota-not-exceeded") => Some(ErrorCode::QuotaExceeded),
        507 => Some(ErrorCode::QuotaExceeded),
        429 => Some(ErrorCode::RateLimited),
        403 if body.contains("need-privileges") => Some(ErrorCode::PermissionDenied),
        _ if rejects_card(status, body) => Some(ErrorCode::CardInvalid),
        403 if !names_precondition(body) => Some(ErrorCode::PermissionDenied),
        412 => Some(ErrorCode::PreconditionFailed),
        _ => None,
    }
}

/// Whether a refusal of `status` answered with `body` refuses the vCard
/// written rather than the request: a 400 or a 403 whose body names the
/// `valid-address-data` or `supported-address-data` precondition (RFC
/// 6352 §6.3.2.1), or the vCard itself (a `VCARD parse error`).
pub fn rejects_card(status: u16, body: &str) -> bool {
    let body = body.to_ascii_lowercase();
    let names_card = ["valid-address-data", "supported-address-data", "vcard"];

    matches!(status, 400 | 403) && names_card.iter().any(|name| body.contains(name))
}

/// Whether a refusal's body is a `DAV:error` element, which names the
/// precondition the request failed (RFC 4918 §16).
pub fn names_precondition(body: &str) -> bool {
    body.contains(":error") || body.contains("<error")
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
pub fn is_missing(err: &WebdavClientError) -> bool {
    matches!(
        err,
        WebdavClientError::Send(WebdavSendError::HttpStatus {
            status: 404 | 410,
            ..
        })
    )
}

/// The entry of a listed card the server answered without its data: coded
/// from the row's status or the status refusing its properties, a 403
/// `permission-denied`, else `card-unreadable`; each refused property in its
/// sources. The `report query` and `report multiget` rows read the same.
pub fn unreadable_row(row: WebdavUnreadableEntry) -> ItemError {
    let code = row
        .status
        .into_iter()
        .chain(row.failures.iter().map(|failure| failure.status))
        .find_map(row_code)
        .unwrap_or(ErrorCode::CardUnreadable);

    let error = match row.status {
        Some(status) => format!("The server refused the card with status {status}"),
        None if !row.failures.is_empty() => String::from("The server refused the card data"),
        None => String::from("The server sent the card without its data"),
    };

    ItemError {
        id: Some(row.id),
        code: Some(code),
        error,
        sources: row.failures.iter().map(ToString::to_string).collect(),
    }
}

#[cfg(test)]
mod tests {
    use anyhow::Error;
    use io_webdav::rfc4918::WebdavPropFailure;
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

    /// A row of `id` the server answered with `status`, refusing
    /// `failures`.
    fn row(id: &str, status: Option<u16>, failures: &[(&str, u16)]) -> WebdavUnreadableEntry {
        WebdavUnreadableEntry {
            id: id.to_owned(),
            href: format!("/dav/book/{id}"),
            status,
            failures: failures
                .iter()
                .map(|(property, status)| WebdavPropFailure {
                    status: *status,
                    property: String::from(*property),
                })
                .collect(),
        }
    }

    /// Each row the server refused is an entry naming its card, a 403
    /// `permission-denied`, its refused properties in its sources.
    #[test]
    fn a_report_names_the_rows_it_could_not_read() {
        let entries = [
            row("c2.vcf", Some(403), &[]),
            row("c3.vcf", None, &[("address-data", 403)]),
            row("c4.vcf", None, &[]),
        ];
        let entries = Vec::from_iter(entries.into_iter().map(|row| {
            let entry = unreadable_row(row);
            (entry.id.unwrap(), entry.code, entry.error, entry.sources)
        }));

        let denied = Some(ErrorCode::PermissionDenied);
        let expected = [
            (
                "c2.vcf".to_string(),
                denied,
                "The server refused the card with status 403".to_string(),
                vec![],
            ),
            (
                "c3.vcf".to_string(),
                denied,
                "The server refused the card data".to_string(),
                vec!["address-data (403)".to_string()],
            ),
            (
                "c4.vcf".to_string(),
                Some(ErrorCode::CardUnreadable),
                "The server sent the card without its data".to_string(),
                vec![],
            ),
        ];
        assert_eq!(entries, expected);
    }
}
