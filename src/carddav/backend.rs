//! # CardDAV backend
//!
//! Maps the unified addressbook and card operations onto
//! [`io_webdav::client::WebdavRun`] commands (RFC 6352).

use std::collections::BTreeSet;

use anyhow::{Error, Result};
use io_free::{io::Io, run::Run};
use io_http::coroutine::Http;
use io_webdav::{
    client::{WebdavRun, WebdavSession, error::WebdavClientError},
    rfc4918::{
        check_collection_id, check_resource_id, collection_path, send::WebdavSendError,
        typed::WebdavUnreadableEntry,
    },
    rfc6352::{
        addressbook::{CarddavAddressbook, CarddavAddressbookPatch},
        card::{
            CarddavCardEntry,
            list::CarddavCardListOptions,
            read::carddav_card_read,
            update::{CarddavCardUpdateOk, carddav_card_update as webdav_card_update},
        },
    },
};
use pimalaya_config::secret::SecretResolver;
use secrecy::SecretString;
use url::Url;

use crate::{
    carddav::client::{
        CarddavClient, is_missing, names_precondition, open_carddav_client, refused, rejects_card,
        row_code,
    },
    config::CarddavConfig,
    error::{self, ErrorCode, ItemError},
    shared::{
        addressbook::{Addressbook, AddressbookDiff},
        card::{Card, CardUpdateOutcome},
        client::{CardWindow, first_page, window},
        uuid::uuid_v4,
    },
};

/// CardDAV arm of the unified-API client.
///
/// Wraps a connected io-webdav client whose addressbook home-set is
/// already resolved.
pub struct CarddavBackend {
    pub inner: CarddavClient,
}

impl CarddavBackend {
    /// Opens the client from the account's `[carddav]` block.
    ///
    /// Discovery runs when the block needs it, see
    /// [`open_carddav_client`](crate::carddav::client::open_carddav_client).
    pub fn new(config: CarddavConfig, resolver: &mut SecretResolver) -> Result<Self> {
        let inner = open_carddav_client(config, resolver)?;
        Ok(Self { inner })
    }

    /// Lists every addressbook under the discovered home-set.
    pub fn list_addressbooks(&mut self) -> Result<Vec<Addressbook>> {
        let addressbooks = self
            .inner
            .app
            .carddav_addressbook_list(&mut self.inner.session)?;
        Ok(addressbooks.into_iter().map(into_addressbook).collect())
    }

    /// Creates an addressbook collection under the home-set.
    ///
    /// `id` is the URL segment, the name doubling as one when `id` is
    /// `None`, and comes back as the new addressbook id. The unified client
    /// refuses an id no collection can have before connecting
    /// (`check_addressbook_name`).
    pub fn create_addressbook(
        &mut self,
        id: Option<&str>,
        name: &str,
        description: Option<&str>,
        color: Option<&str>,
    ) -> Result<String> {
        let wire = new_addressbook(id, name, description, color);

        if let Err(err) = self
            .inner
            .app
            .carddav_addressbook_create(&mut self.inner.session, &wire)
        {
            return Err(self.create_error(&wire.id, err));
        }

        Ok(wire.id)
    }

    /// The failure of the `MKCOL` creating the address book `id`,
    /// `addressbook-duplicate` when the home set lists it
    /// ([`duplicate_or`]), the listing read only when the refusal asks it
    /// ([`asks_listing`]).
    fn create_error(&mut self, id: &str, err: WebdavClientError) -> Error {
        if !asks_listing(&err) {
            return err.into();
        }

        let listed = self
            .inner
            .app
            .carddav_addressbook_list(&mut self.inner.session);

        duplicate_or(id, err, listed.ok().as_ref())
    }

    /// Applies `patch` to the addressbook identified by `id`.
    ///
    /// The diff maps one-to-one onto a `PROPPATCH`: a field left unset
    /// is absent from the request and keeps its server value, while a
    /// cleared one leaves as a `DAV:remove` instruction.
    pub fn update_addressbook(&mut self, id: &str, patch: AddressbookDiff) -> Result<()> {
        let patch = CarddavAddressbookPatch {
            id: id.to_string(),
            display_name: patch.name.map(Some),
            description: patch.description,
            color: patch.color,
        };

        self.inner
            .app
            .carddav_addressbook_update(&mut self.inner.session, &patch)
            .map_err(|err| addressbook_error(id, err))?;
        Ok(())
    }

    /// Deletes the addressbook collection identified by `id`.
    pub fn delete_addressbook(&mut self, id: &str) -> Result<()> {
        self.inner
            .app
            .carddav_addressbook_delete(&mut self.inner.session, id)
            .map_err(|err| addressbook_error(id, err))?;
        Ok(())
    }

    /// Lists the `take` cards inside `addressbook_id` after the first `skip`.
    ///
    /// Each row the server answered without the card's data is an entry, as
    /// is a listing the server truncated, on the first page only since the
    /// whole address book is read before the page is cut.
    pub fn list_cards(
        &mut self,
        addressbook_id: &str,
        skip: usize,
        take: Option<usize>,
    ) -> Result<CardWindow> {
        let opts = CarddavCardListOptions::default();
        let listed = self
            .inner
            .app
            .carddav_card_list(&mut self.inner.session, addressbook_id, &opts)
            .map_err(|err| addressbook_error(addressbook_id, err))?;

        let cards = listed
            .cards
            .into_iter()
            .map(|entry| into_card(addressbook_id, entry))
            .collect();

        let mut errors: Vec<ItemError> =
            listed.unreadable.into_iter().map(unreadable_row).collect();

        if listed.truncated {
            errors.push(truncated());
        }

        Ok(CardWindow {
            cards: window(cards, skip, take),
            errors: first_page(errors, skip),
        })
    }

    /// Fetches `card_id` from `addressbook_id`.
    pub fn get_card(&mut self, addressbook_id: &str, card_id: &str) -> Result<Card> {
        let body = self
            .inner
            .app
            .carddav_card_read(&mut self.inner.session, addressbook_id, card_id)
            .map_err(|err| card_error(addressbook_id, card_id, err))?;

        Ok(Card {
            id: card_id.to_string(),
            addressbook_id: addressbook_id.to_string(),
            etag: body.etag,
            contents: body.data,
        })
    }

    /// Creates a card inside `addressbook_id` under a fresh UUID name.
    ///
    /// The `PUT` names a resource no card holds yet, so a 404, a 410 or a
    /// 409 naming no precondition (RFC 4918 §9.7.1) says the collection
    /// is missing: `addressbook-not-found` naming it.
    pub fn create_card(&mut self, addressbook_id: &str, contents: Vec<u8>) -> Result<String> {
        let id = fresh_card_id()?;
        let created = self
            .inner
            .app
            .carddav_card_create(&mut self.inner.session, addressbook_id, &id, contents)
            .map_err(|err| card_create_error(addressbook_id, err))?;
        Ok(created.id)
    }

    /// Overwrites `card_id` inside `addressbook_id`, gated on `if_match`,
    /// else on the ETag a read finds first ([`carddav_card_update`]).
    pub fn update_card(
        &mut self,
        addressbook_id: &str,
        card_id: &str,
        contents: Vec<u8>,
        if_match: Option<&str>,
    ) -> Result<CardUpdateOutcome> {
        let CarddavClient { app, session } = &mut self.inner;

        let path = match addressbook_path(session, addressbook_id, card_id) {
            Ok(path) => path,
            Err(err) if if_match.is_none() => return Err(read_error(addressbook_id, card_id, err)),
            Err(err) => return Err(card_write_error(err)),
        };

        let updated = app.run(|io| {
            session.run(io, async |http, base, auth, ua| {
                carddav_card_update(http, base, auth, ua, &path, card_id, contents, if_match).await
            })
        });

        updated.map_err(|err| match err {
            CarddavCardUpdateError::Read(err) => read_error(addressbook_id, card_id, err.into()),
            CarddavCardUpdateError::Write(err) => card_write_error(err.into()),
        })?;

        Ok(CardUpdateOutcome::default())
    }

    /// Permanently deletes `card_id` from `addressbook_id`.
    pub fn delete_card(
        &mut self,
        addressbook_id: &str,
        card_id: &str,
        if_match: Option<&str>,
    ) -> Result<()> {
        self.inner
            .app
            .carddav_card_delete(&mut self.inner.session, addressbook_id, card_id, if_match)
            .map_err(|err| card_error(addressbook_id, card_id, err))?;
        Ok(())
    }
}

/// Maps a wire addressbook to the shared shape, id as fallback name.
fn into_addressbook(wire: CarddavAddressbook) -> Addressbook {
    let name = wire.display_name.unwrap_or_else(|| wire.id.clone());

    Addressbook {
        id: wire.id,
        name,
        description: wire.description,
        color: wire.color,
        default: false,
    }
}

/// Maps a WebDAV [`CarddavCardEntry`] to a shared [`Card`].
fn into_card(addressbook_id: &str, entry: CarddavCardEntry) -> Card {
    Card {
        id: entry.id,
        addressbook_id: addressbook_id.to_string(),
        etag: entry.etag,
        contents: entry.data,
    }
}

/// The entry of a listed card the server answered without its data: coded
/// from the row's status or the status refusing its properties, a 403
/// `permission-denied`, else `card-unreadable`; each refused property in its
/// sources. The `report query` and `report multiget` rows read the same.
pub(crate) fn unreadable_row(row: WebdavUnreadableEntry) -> ItemError {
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

/// The entry of a listing the server truncated (a 507 row, RFC 6352
/// §8.6.1): no card to name and no code, the listing incomplete.
fn truncated() -> ItemError {
    ItemError {
        id: None,
        code: None,
        error: String::from("The server truncated the listing: more cards exist than it returned"),
        sources: Vec::new(),
    }
}

/// Adds a hint when the server rejects a card as an invalid vCard.
///
/// The CardDAV `valid-address-data` precondition (RFC 6352 §6.3.2.1).
/// cardamum forwards the vCard unchanged, and providers disagree on
/// what they accept: most require a `UID`, some (iCloud) also an `N`.
///
/// The server's answer stays the cause, its typed error kept for the
/// readers of [`crate::error::code`].
fn card_write_error(err: WebdavClientError) -> Error {
    let WebdavClientError::Send(WebdavSendError::HttpStatus { status, body }) = &err else {
        return err.into();
    };

    // NOTE: the code reader reads the same refusal, so the hint and the
    // `card-invalid` code never disagree.
    if !rejects_card(*status, body) {
        return err.into();
    }

    Error::new(err).context(
        "The server rejected the vCard as invalid. cardamum sends the vCard \
         you provide unchanged, and providers disagree on what they accept: \
         most require a UID property, and some (e.g. iCloud) also require an N \
         property",
    )
}

/// Whether the `PUT` creating a card found no collection to create it in:
/// 404 or 410, or 409 naming no precondition, the missing parent of RFC
/// 4918 §9.7.1 (a 409 naming one is a `no-uid-conflict`).
fn lacks_collection(err: &WebdavClientError) -> bool {
    match refused(err) {
        Some((409, body)) => !names_precondition(body),
        _ => is_missing(err),
    }
}

/// The failure of a request on the card `card_id`, `card-not-found` when
/// the server holds no such card.
fn card_error(addressbook_id: &str, card_id: &str, err: WebdavClientError) -> Error {
    match is_missing(&err) {
        true => error::card_not_found(addressbook_id, card_id, err.into()),
        false => err.into(),
    }
}

/// The failure of a request on the address book `id`,
/// `addressbook-not-found` naming it when the server holds no such
/// collection, its answer in `sources`.
fn addressbook_error(id: &str, err: WebdavClientError) -> Error {
    match is_missing(&err) {
        true => error::addressbook_not_found(id, err.into()),
        false => err.into(),
    }
}

/// Generates a fresh card resource name, a random UUIDv4 plus `.vcf`.
///
/// CardDAV makes the caller name the resource, and io-webdav uses that
/// name verbatim (it never adds nor strips an extension), so the caller
/// owns the whole of it.
fn fresh_card_id() -> Result<String> {
    Ok(format!("{}.vcf", uuid_v4()?))
}

/// The address book a `MKCOL` creates: at the id given, else at the name,
/// which is its display name either way.
fn new_addressbook(
    id: Option<&str>,
    name: &str,
    description: Option<&str>,
    color: Option<&str>,
) -> CarddavAddressbook {
    CarddavAddressbook {
        id: id.unwrap_or(name).to_string(),
        display_name: Some(name.to_string()),
        description: description.map(str::to_string),
        color: color.map(str::to_string),
        ..Default::default()
    }
}

/// Whether a refused `MKCOL` asks the home set's listing to tell a
/// duplicate: a 403 or a 405.
///
/// RFC 4918 §9.3.1 answers 405 a `MKCOL` on a URL already mapped, but
/// Fastmail answers 403 (cairn/spec/testing/carddav-specific.md), a status
/// a server forbidding any `MKCOL` (iCloud) may answer too.
fn asks_listing(err: &WebdavClientError) -> bool {
    matches!(refused(err), Some((403 | 405, _)))
}

/// The failure of the `MKCOL` creating the address book `id`:
/// `addressbook-duplicate` when the home set `listed` holds it, the
/// refusal as it was otherwise, or when no listing could be read.
fn duplicate_or(
    id: &str,
    err: WebdavClientError,
    listed: Option<&BTreeSet<CarddavAddressbook>>,
) -> Error {
    match listed {
        Some(books) if books.iter().any(|book| book.id == id) => {
            error::addressbook_duplicate(id, err.into())
        }
        _ => err.into(),
    }
}

/// The failure of the `PUT` creating a card in `addressbook_id`:
/// `addressbook-not-found` naming it when the collection is missing
/// ([`lacks_collection`]), else a write failure ([`card_write_error`]).
fn card_create_error(addressbook_id: &str, err: WebdavClientError) -> Error {
    match lacks_collection(&err) {
        true => error::addressbook_not_found(addressbook_id, err.into()),
        false => card_write_error(err),
    }
}

/// The path of the address book `addressbook_id` under the session's home
/// set, its id and the id of the card `card_id` checked as io-webdav checks
/// them.
fn addressbook_path(
    session: &WebdavSession,
    addressbook_id: &str,
    card_id: &str,
) -> Result<String, WebdavClientError> {
    let home = session.addressbook_home_set.as_ref();
    let home = home.ok_or(WebdavClientError::MissingAddressbookHomeSet)?;
    check_collection_id(addressbook_id)?;
    check_resource_id(card_id)?;
    Ok(collection_path(home.path(), addressbook_id))
}

/// The failure of the read an update without `--if-match` sends first.
fn read_error(addressbook_id: &str, card_id: &str, err: WebdavClientError) -> Error {
    card_error(addressbook_id, card_id, err).context(format!(
        "Cannot read the current version of card `{card_id}`"
    ))
}

/// Why a [`carddav_card_update`] failed.
pub(crate) enum CarddavCardUpdateError {
    /// The `GET` reading the card's current ETag.
    Read(WebdavSendError),
    /// The `PUT` writing the card.
    Write(WebdavSendError),
}

/// Overwrites the card `card_id` of the address book at `addressbook_path`
/// with `vcard`, gated on `if_match`, else on the ETag a `GET` of the card
/// reads first.
///
/// A `PUT` is create-or-replace, so without a precondition an unknown id
/// quietly creates a card. The ETag is read rather than `If-Match: *` sent,
/// since iCloud answers 412 to the latter. A card read without an ETag
/// goes out unguarded.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn carddav_card_update(
    http: Io<Http>,
    base: &Url,
    auth: Option<&SecretString>,
    ua: &str,
    addressbook_path: &str,
    card_id: &str,
    vcard: Vec<u8>,
    if_match: Option<&str>,
) -> Result<CarddavCardUpdateOk, CarddavCardUpdateError> {
    let etag = match if_match {
        Some(etag) => Some(etag.to_string()),
        None => {
            let read = carddav_card_read(http, base, auth, ua, addressbook_path, card_id).await;
            read.map_err(CarddavCardUpdateError::Read)?.etag
        }
    };

    let etag = etag.as_deref();
    let update = webdav_card_update(http, base, auth, ua, addressbook_path, card_id, vcard, etag);
    update.await.map_err(CarddavCardUpdateError::Write)
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, future::Future, pin::pin};

    use io_free::{
        buffer::ReadBufferNone,
        io::Io,
        pump::{Pump, PumpState},
    };
    use io_http::{
        coroutine::{Http, HttpOutput, HttpYield},
        rfc9110::{request::HttpRequest, response::HttpResponse, status::HttpStatusCode},
    };
    use io_webdav::{
        client::error::WebdavClientError,
        rfc4918::{WebdavPropFailure, send::WebdavSendError, typed::WebdavUnreadableEntry},
        rfc6352::addressbook::CarddavAddressbook,
    };
    use pimalaya_cli::error::{ErrorReport, code_of, with_code};
    use url::Url;

    use crate::{
        carddav::{
            backend::{
                CarddavCardUpdateError, addressbook_error, asks_listing, card_create_error,
                card_error, card_write_error, carddav_card_update, duplicate_or, new_addressbook,
                read_error, truncated, unreadable_row,
            },
            client::card_refusal,
        },
        error::{self, ErrorCode},
    };

    const CARD: &[u8] = b"BEGIN:VCARD\r\nVERSION:4.0\r\nUID:c1\r\nFN:Jane\r\nEND:VCARD\r\n";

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

    /// The code a card create refused with `err` prints in its failure
    /// object.
    fn create_code(err: WebdavClientError) -> Option<ErrorCode> {
        let err = card_create_error("book", err);
        let code = error::code(&err);
        assert_eq!(code_of(&with_code(err, error::code)), code);
        code
    }

    /// A refusal is coded from its status and the precondition its body
    /// names: a quota, a rate, the account's rights or a `UID` the address
    /// book holds.
    #[test]
    fn a_carddav_refusal_carries_its_code() {
        let privileges =
            r#"<?xml version="1.0"?><D:error xmlns:D="DAV:"><D:need-privileges/></D:error>"#;
        let quota =
            r#"<?xml version="1.0"?><D:error xmlns:D="DAV:"><D:quota-not-exceeded/></D:error>"#;

        let denied = Some(ErrorCode::PermissionDenied);
        assert_eq!(create_code(refused(403, "")), denied);
        assert_eq!(create_code(refused(403, privileges)), denied);
        let quota_exceeded = Some(ErrorCode::QuotaExceeded);
        assert_eq!(create_code(refused(403, quota)), quota_exceeded);
        assert_eq!(create_code(refused(507, "")), quota_exceeded);
        assert_eq!(create_code(refused(429, "")), Some(ErrorCode::RateLimited));
        assert_eq!(
            create_code(duplicate_uid(403)),
            Some(ErrorCode::ItemDuplicate)
        );
        assert_eq!(
            create_code(duplicate_uid(409)),
            Some(ErrorCode::ItemDuplicate)
        );
        assert_eq!(create_code(refused(500, "")), None);
    }

    /// A write `--if-match` guards, refused 412 by a server holding another
    /// version, is `precondition-failed`, on an update as on a delete.
    #[test]
    fn a_stale_version_is_a_precondition_failed() {
        let code = Some(ErrorCode::PreconditionFailed);

        let err = card_write_error(refused(412, ""));
        assert_eq!(error::code(&err), code, "{err:#}");
        assert_eq!(code_of(&with_code(err, error::code)), code);

        let err = card_error("book", "c1.vcf", refused(412, ""));
        assert_eq!(error::code(&err), code, "{err:#}");
    }

    /// A vCard the server refuses keeps the server's answer as the cause
    /// of the hint, a matter of the card and not of rights: coded
    /// `card-invalid`, whether the refusal names the precondition or the
    /// vCard in plain text, on a create as on an update.
    #[test]
    fn a_refused_vcard_keeps_the_answer_as_its_cause() {
        let precondition = r#"<?xml version="1.0"?><D:error xmlns:D="DAV:"><C:valid-address-data xmlns:C="urn:ietf:params:xml:ns:carddav"/></D:error>"#;

        for (status, body) in [
            (403, precondition),
            (403, "VCARD parse error"),
            (400, "null vcard or UID missing from vcard"),
        ] {
            let err = card_create_error("book", refused(status, body));

            assert!(err.to_string().starts_with("The server rejected the vCard"));
            let cause = err.chain().nth(1).unwrap().to_string();
            assert!(cause.contains(&status.to_string()), "{cause}");
            assert_eq!(
                create_code(refused(status, body)),
                Some(ErrorCode::CardInvalid)
            );
        }

        let err = card_write_error(refused(403, "VCARD parse error"));
        assert_eq!(error::code(&err), Some(ErrorCode::CardInvalid), "{err:#}");
    }

    /// A refused write fails with an object coded by the refusal, its
    /// message and causes printing as the backend wrote them.
    #[test]
    fn a_refused_write_prints_its_code_in_its_failure_object() {
        let err = card_error("book", "c1.vcf", refused(403, "")).context("Delete card `c1.vcf`");
        let text = format!("{err:#}");

        let report = ErrorReport::<ErrorCode>::from(with_code(err, error::code));
        let object = serde_json::to_value(&report).unwrap();
        assert_eq!(object["code"], "permission-denied", "{object}");

        let mut chain = vec![object["error"].as_str().unwrap().to_owned()];
        for source in object["sources"].as_array().unwrap() {
            chain.push(source.as_str().unwrap().to_owned());
        }
        assert_eq!(chain.join(": "), text);
    }

    /// A card the address book does not hold is a card not found, on a
    /// read as on a delete.
    #[test]
    fn a_missing_card_is_a_card_not_found() {
        for status in [404, 410] {
            let err = card_error("book", "c9.vcf", refused(status, ""));
            assert_eq!(code_of(&err), Some(ErrorCode::CardNotFound), "{err:#}");
        }
    }

    /// An address book the server does not hold fails
    /// `addressbook-not-found` naming it, the server's answer in `sources`,
    /// on a listing as on a collection write.
    #[test]
    fn an_unknown_address_book_is_not_found() {
        let err = addressbook_error("nope", refused(404, ""));
        assert_eq!(
            code_of(&err),
            Some(ErrorCode::AddressbookNotFound),
            "{err:#}"
        );
        assert_eq!(err.to_string(), "Addressbook `nope` not found");
        assert!(format!("{err:#}").contains("404"), "{err:#}");

        let err = addressbook_error("book", refused(403, ""));
        assert_eq!(error::code(&err), Some(ErrorCode::PermissionDenied));
    }

    /// A `MKCOL` refused on an address book the home set lists, by its
    /// decoded id, is `addressbook-duplicate` naming it, the server's
    /// answer in `sources`: the 405 of RFC 4918 §9.3.1 as Fastmail's 403. A
    /// name the home set does not list keeps the refusal as it was, as does
    /// a listing that failed.
    #[test]
    fn an_address_book_created_twice_is_a_duplicate() {
        let listed = BTreeSet::from([
            CarddavAddressbook {
                id: String::from("My Book"),
                ..Default::default()
            },
            CarddavAddressbook {
                id: String::from("a%2Fb"),
                ..Default::default()
            },
        ]);

        for status in [403, 405] {
            assert!(asks_listing(&refused(status, "")));

            let err = duplicate_or("My Book", refused(status, ""), Some(&listed));
            assert_eq!(
                code_of(&err),
                Some(ErrorCode::AddressbookDuplicate),
                "{err:#}"
            );
            assert_eq!(
                err.to_string(),
                "Cannot create address book `My Book`: it exists already"
            );
            assert!(format!("{err:#}").contains(&status.to_string()), "{err:#}");
        }

        assert!(!asks_listing(&refused(409, "")));
        assert!(!asks_listing(&refused(500, "")));

        let err = duplicate_or("fresh", refused(403, ""), Some(&listed));
        assert_eq!(error::code(&err), Some(ErrorCode::PermissionDenied));

        let err = duplicate_or("My Book", refused(403, ""), None);
        assert_eq!(error::code(&err), Some(ErrorCode::PermissionDenied));
    }

    /// `carddav get` and `carddav delete` naming a card the server does not
    /// hold carry `card-not-found`, as `card read` does, the server's
    /// message kept.
    #[test]
    fn a_specific_command_on_a_missing_card_is_coded() {
        for status in [404, 410] {
            let err = card_refusal(refused(status, "record Id not found"));
            assert_eq!(error::code(&err), Some(ErrorCode::CardNotFound), "{err:#}");
            assert!(err.to_string().contains("record Id not found"), "{err:#}");
        }

        let err = card_refusal(refused(403, ""));
        assert_eq!(error::code(&err), Some(ErrorCode::PermissionDenied));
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
    /// `permission-denied`, its refused properties in its sources; the
    /// truncation an entry naming no card and carrying no code.
    #[test]
    fn a_carddav_listing_names_the_rows_it_could_not_read() {
        let entries: Vec<_> = [
            row("c2.vcf", Some(403), &[]),
            row("c3.vcf", None, &[("address-data", 403)]),
            row("c4.vcf", None, &[]),
        ]
        .into_iter()
        .map(unreadable_row)
        .chain([truncated()])
        .map(|entry| {
            let sources: Vec<String> = entry.sources.clone();
            (entry.id, entry.code, entry.error, sources)
        })
        .collect();

        let owned = |id: &str| Some(id.to_owned());
        assert_eq!(
            entries,
            [
                (
                    owned("c2.vcf"),
                    Some(ErrorCode::PermissionDenied),
                    String::from("The server refused the card with status 403"),
                    vec![],
                ),
                (
                    owned("c3.vcf"),
                    Some(ErrorCode::PermissionDenied),
                    String::from("The server refused the card data"),
                    vec![String::from("address-data (403)")],
                ),
                (
                    owned("c4.vcf"),
                    Some(ErrorCode::CardUnreadable),
                    String::from("The server sent the card without its data"),
                    vec![],
                ),
                (
                    None,
                    None,
                    String::from(
                        "The server truncated the listing: more cards exist than it returned"
                    ),
                    vec![],
                ),
            ]
        );
    }

    /// `addressbook create "My Book" --id book` sends its `MKCOL` to the id
    /// chosen, the name its display name, and prints that id; without
    /// `--id` the name is the id.
    #[test]
    fn a_created_addressbook_takes_the_id_given() {
        let book = new_addressbook(Some("book"), "My Book", Some("Friends"), None);
        assert_eq!(book.id, "book");
        assert_eq!(book.display_name.as_deref(), Some("My Book"));
        assert_eq!(book.description.as_deref(), Some("Friends"));
        assert_eq!(book.color, None);

        let book = new_addressbook(None, "My Book", None, Some("#ff0000"));
        assert_eq!(book.id, "My Book");
        assert_eq!(book.display_name.as_deref(), Some("My Book"));
        assert_eq!(book.color.as_deref(), Some("#ff0000"));
    }

    /// A card added to an address book the server does not hold is
    /// `addressbook-not-found` naming it, the server's answer in `sources`:
    /// the `PUT` of a new resource answered 404, or 409 naming no
    /// precondition, the missing parent of RFC 4918 §9.7.1.
    #[test]
    fn a_card_added_to_an_unknown_address_book_is_not_found() {
        let missing = Some(ErrorCode::AddressbookNotFound);

        for status in [404, 409] {
            let err = card_create_error("nope", refused(status, ""));
            assert_eq!(code_of(&err), missing, "{err:#}");
            assert_eq!(err.to_string(), "Addressbook `nope` not found");
            assert!(format!("{err:#}").contains(&status.to_string()), "{err:#}");
        }
    }

    /// Runs `coroutine` by hand, each request it sends answered with the
    /// next of `replies`: its output and the requests, in order.
    fn drive<F: Future>(coroutine: F, replies: Vec<HttpResponse>) -> (F::Output, Vec<HttpRequest>) {
        let coroutine = pin!(coroutine);
        let mut pump = Pump::<Http, _, _>::new(coroutine, ReadBufferNone::default());
        let mut replies = replies.into_iter();
        let mut sent = Vec::new();

        let output = loop {
            match pump.resume() {
                PumpState::Yielded {
                    request: HttpYield::Send(params),
                    answer,
                } => {
                    sent.push(params.request);
                    let reply = replies.next().expect("a reply for each request");
                    answer.reply(HttpOutput::Send(Ok(reply)));
                }
                PumpState::Yielded { .. } => panic!("the coroutine sends whole requests only"),
                PumpState::Complete(output) => break output,
            }
        };

        assert!(replies.next().is_none(), "a reply was never asked");
        (output, sent)
    }

    /// A response of `status` carrying `headers` and `body`.
    fn response(status: u16, headers: &[(&str, &str)], body: &[u8]) -> HttpResponse {
        HttpResponse {
            status: HttpStatusCode(status),
            version: String::from("HTTP/1.1"),
            headers: headers
                .iter()
                .map(|(name, value)| (name.to_lowercase(), String::from(*value)))
                .collect(),
            body: body.to_vec(),
        }
    }

    /// The ETag the `If-Match` header of `request` names, if any, its
    /// quotes off.
    fn if_match(request: &HttpRequest) -> Option<&str> {
        let header = request.headers.iter();
        let mut header = header.filter(|(name, _)| name.eq_ignore_ascii_case("if-match"));
        header.next().map(|(_, value)| value.trim_matches('"'))
    }

    /// Runs [`carddav_card_update`] on the card `c1.vcf` of `/dav/book/`,
    /// guarded by `guard`, against `replies`.
    fn update(
        guard: Option<&str>,
        replies: Vec<HttpResponse>,
    ) -> (Result<(), CarddavCardUpdateError>, Vec<HttpRequest>) {
        let base = Url::parse("https://dav.example.org/").unwrap();
        let coroutine = async {
            let http = Io::<Http>::new();
            let card = CARD.to_vec();
            let updated =
                carddav_card_update(http, &base, None, "ua", "/dav/book/", "c1.vcf", card, guard);
            updated.await.map(drop)
        };

        drive(coroutine, replies)
    }

    /// An update without `--if-match` reads the card first and guards its
    /// `PUT` with the ETag it read; given `--if-match`, the `PUT` goes
    /// alone, guarded by it.
    #[test]
    fn an_update_is_guarded_by_the_version_it_reads_unless_given_one() {
        let read = response(200, &[("ETag", "\"e1\"")], CARD);
        let written = response(204, &[("ETag", "\"e2\"")], b"");
        let (updated, sent) = update(None, vec![read, written.clone()]);

        assert!(updated.is_ok());
        let lines: Vec<_> = sent
            .iter()
            .map(|request| (request.method.as_str(), request.url.path()))
            .collect();
        assert_eq!(
            lines,
            [("GET", "/dav/book/c1.vcf"), ("PUT", "/dav/book/c1.vcf")]
        );
        assert_eq!(if_match(&sent[0]), None);
        assert_eq!(if_match(&sent[1]), Some("e1"));
        assert_eq!(sent[1].body, CARD);

        let (updated, sent) = update(Some("\"e9\""), vec![written]);
        assert!(updated.is_ok());
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].method, "PUT");
        assert_eq!(if_match(&sent[0]), Some("e9"));
    }

    /// A stale `--if-match` refused 412 is `precondition-failed`, and a
    /// refused read stops the update before any `PUT`, under the context
    /// naming the read.
    #[test]
    fn an_update_refused_names_the_request_that_refused_it() {
        let (updated, _) = update(Some("\"e0\""), vec![response(412, &[], b"")]);
        let Err(CarddavCardUpdateError::Write(err)) = updated else {
            panic!("a 412 PUT is a write failure");
        };
        let err = card_write_error(err.into());
        assert_eq!(error::code(&err), Some(ErrorCode::PreconditionFailed));

        let (updated, sent) = update(None, vec![response(404, &[], b"")]);
        assert_eq!(sent.len(), 1);
        let Err(CarddavCardUpdateError::Read(err)) = updated else {
            panic!("a 404 GET is a read failure");
        };
        let err = read_error("book", "c1.vcf", err.into());
        assert_eq!(
            err.to_string(),
            "Cannot read the current version of card `c1.vcf`"
        );
        assert_eq!(code_of(&err), Some(ErrorCode::CardNotFound), "{err:#}");
    }
}
