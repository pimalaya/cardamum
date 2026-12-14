//! # Google People backend
//!
//! The People arm of the unified-API client: thin glue mapping the unified
//! addressbook and card operations onto
//! [`io_gpeople::v1::client::GpeopleRun`] commands, projecting persons
//! onto vCard documents through io-gpeople's `vcard` feature.
//!
//! Contact groups are the addressbooks: the myContacts system group, the
//! one every contact belongs to, comes first as Contacts, then the
//! user's own groups. Memberships are m:n labels, so one card can appear
//! under several books and each listing is narrowed to its group. A read,
//! an update or a delete checks the person's memberships the same way, so
//! it acts only on a contact the named group holds.

use anyhow::{Context, Error, Result, anyhow, bail};
use io_free::{io::Io, run::Run};
use io_gpeople::v1::{
    client::GpeopleRun,
    rest::{
        contact_groups::{
            GpeopleContactGroup, GpeopleContactGroupType, get::gpeople_contact_group_get,
            list::GpeopleContactGroupListParams,
            members::modify::gpeople_contact_group_member_modify,
        },
        people::{
            GpeoplePerson, GpeoplePersonField,
            connections::list::GpeopleConnectionListParams,
            create_contact::gpeople_contact_create,
            delete_contact::gpeople_contact_delete,
            get::gpeople_person_get,
            update_contact::gpeople_contact_update,
            vcard::{GPEOPLE_PERSON_VCARD_FIELDS, GpeoplePersonVcard},
        },
    },
    send::GpeopleSendError,
};
use io_http::coroutine::Http;
use log::warn;
use pimalaya_config::secret::SecretResolver;
use secrecy::SecretString;

use crate::{
    config::GpeopleConfig,
    error,
    gpeople::client::{GpeopleClient, is_group_taken, is_missing},
    shared::{
        addressbook::{Addressbook, AddressbookDiff},
        card::{Card, CardUpdateOutcome},
        client::window,
    },
};

/// Contact group id of myContacts, the group every contact belongs to.
pub const MY_CONTACTS_GROUP: &str = "myContacts";

/// Google People backend of the unified-API client.
pub struct GpeopleBackend {
    pub inner: GpeopleClient,
}

impl GpeopleBackend {
    /// Connects to the People API from the account's `[gpeople]` block.
    ///
    /// The credential is resolved through `resolver`, so an account naming
    /// one credential command from several of its backends spawns it once.
    pub fn new(config: GpeopleConfig, resolver: &mut SecretResolver) -> Result<Self> {
        let inner = GpeopleClient::open(config, resolver)?;
        Ok(Self { inner })
    }

    /// Lists the account's contact groups as addressbooks.
    ///
    /// The myContacts system group comes first, as Contacts, marked
    /// `default`, then the user's own groups.
    pub fn list_addressbooks(&mut self) -> Result<Vec<Addressbook>> {
        let mut books = Vec::new();
        let mut page_token: Option<String> = None;

        loop {
            let params = GpeopleContactGroupListParams {
                page_token: page_token.as_deref(),
                ..Default::default()
            };
            let page =
                self.inner
                    .app
                    .gpeople_contact_group_list(&mut self.inner.session, &[], &params)?;

            for group in page.contact_groups {
                match addressbook_of(group) {
                    Some(book) if book.default => books.insert(0, book),
                    Some(book) => books.push(book),
                    None => continue,
                }
            }

            match page.next_page_token {
                Some(next) => page_token = Some(next),
                None => break,
            }
        }

        Ok(books)
    }

    /// Creates a user contact group named `name`.
    ///
    /// Groups carry no description nor color, so passing either bails.
    pub fn create_addressbook(
        &mut self,
        name: &str,
        description: Option<&str>,
        color: Option<&str>,
    ) -> Result<String> {
        if description.is_some() || color.is_some() {
            bail!("Google contact groups support neither description nor color");
        }

        let group = GpeopleContactGroup {
            name: Some(name.to_string()),
            ..Default::default()
        };
        let created = self
            .inner
            .app
            .gpeople_contact_group_create(&mut self.inner.session, &group, &[])
            .map_err(|err| create_group_error(name, err))?;

        Ok(group_id(&created.resource_name).to_string())
    }

    /// Renames the user contact group identified by `id`.
    ///
    /// Groups carry no description nor color, so patching either bails.
    /// The update is guarded by the group's current etag, fetched first.
    pub fn update_addressbook(&mut self, id: &str, patch: AddressbookDiff) -> Result<()> {
        if patch.description.is_some() || patch.color.is_some() {
            bail!("Google contact groups support neither description nor color");
        }
        if id == MY_CONTACTS_GROUP {
            bail!("The Contacts system group cannot be updated");
        }

        let Some(name) = patch.name else {
            return Ok(());
        };

        let resource_name = format!("contactGroups/{id}");
        let current = self
            .inner
            .app
            .gpeople_contact_group_get(&mut self.inner.session, &resource_name, None, &[])
            .map_err(|err| group_error(id, err))?;

        let group = GpeopleContactGroup {
            resource_name,
            etag: current.etag,
            name: Some(name),
            ..Default::default()
        };
        self.inner
            .app
            .gpeople_contact_group_update(&mut self.inner.session, &group, &[], &[])?;

        Ok(())
    }

    /// Deletes the user contact group identified by `id`.
    ///
    /// Its contacts stay in myContacts.
    pub fn delete_addressbook(&mut self, id: &str) -> Result<()> {
        if id == MY_CONTACTS_GROUP {
            bail!("The Contacts system group cannot be deleted");
        }

        self.inner
            .app
            .gpeople_contact_group_delete(
                &mut self.inner.session,
                &format!("contactGroups/{id}"),
                false,
            )
            .map_err(|err| group_error(id, err))?;
        Ok(())
    }

    /// Fails coded `addressbook-not-found` unless People holds the contact
    /// group `id` ([`gpeople_group_resolve`]).
    fn resolve_group(&mut self, id: &str) -> Result<()> {
        let GpeopleClient { app, session } = &mut self.inner;
        app.run(|io| {
            session.run(io, async |http, auth| {
                gpeople_group_resolve(http, auth, id).await
            })
        })
    }

    /// Lists the contacts of the group, each projected onto a vCard, the
    /// `take` after the first `skip`.
    ///
    /// People pages the connections of every group at once, so the group's
    /// own are counted as they come: the listing stops once it holds the
    /// `skip` before the window and the window ([`holds_window`]). An
    /// unknown group fails rather than list as empty.
    pub fn list_cards(
        &mut self,
        addressbook_id: &str,
        skip: usize,
        take: Option<usize>,
    ) -> Result<Vec<Card>> {
        self.resolve_group(addressbook_id)?;

        let mut cards = Vec::new();
        let mut page_token: Option<String> = None;

        loop {
            let params = GpeopleConnectionListParams {
                page_size: Some(1000),
                page_token: page_token.as_deref(),
                ..Default::default()
            };
            let current = self.inner.app.gpeople_connection_list(
                &mut self.inner.session,
                GPEOPLE_PERSON_VCARD_FIELDS,
                &params,
            )?;

            cards.extend(
                current
                    .connections
                    .into_iter()
                    .filter(|person| in_group(person, addressbook_id))
                    .map(|person| into_card(addressbook_id, person)),
            );

            if holds_window(cards.len(), skip, take) {
                break;
            }

            match current.next_page_token {
                Some(next) => page_token = Some(next),
                None => break,
            }
        }

        Ok(window(cards, skip, take))
    }

    /// Reads the contact `card_id`, projected onto a vCard document
    /// ([`gpeople_card_read`]).
    pub fn get_card(&mut self, addressbook_id: &str, card_id: &str) -> Result<Card> {
        let GpeopleClient { app, session } = &mut self.inner;
        let person = app.run(|io| {
            session.run(io, async |http, auth| {
                gpeople_card_read(http, auth, addressbook_id, card_id).await
            })
        })?;

        Ok(into_card(addressbook_id, person))
    }

    /// Creates the vCard as a People contact, returning its new id
    /// ([`gpeople_card_create`]).
    pub fn create_card(&mut self, addressbook_id: &str, contents: Vec<u8>) -> Result<String> {
        let vcard = into_vcard_text(contents)?;
        let GpeoplePersonVcard { person, dropped } = GpeoplePerson::from_vcard(&vcard)?;

        let GpeopleClient { app, session } = &mut self.inner;
        app.run(|io| {
            session.run(io, async |http, auth| {
                gpeople_card_create(http, auth, addressbook_id, &person, &dropped).await
            })
        })
    }

    /// Updates the contact `card_id` from the vCard
    /// ([`gpeople_card_update`]).
    pub fn update_card(
        &mut self,
        addressbook_id: &str,
        card_id: &str,
        contents: Vec<u8>,
        if_match: Option<&str>,
    ) -> Result<CardUpdateOutcome> {
        let vcard = into_vcard_text(contents)?;

        let GpeopleClient { app, session } = &mut self.inner;
        app.run(|io| {
            session.run(io, async |http, auth| {
                gpeople_card_update(http, auth, addressbook_id, card_id, &vcard, if_match).await
            })
        })
    }

    /// Deletes the contact `card_id` ([`gpeople_card_delete`]).
    ///
    /// People gates no delete on an ETag, so `if_match` bails.
    pub fn delete_card(
        &mut self,
        addressbook_id: &str,
        card_id: &str,
        if_match: Option<&str>,
    ) -> Result<()> {
        if if_match.is_some() {
            bail!("Google People cannot gate a delete on an ETag");
        }

        let GpeopleClient { app, session } = &mut self.inner;
        app.run(|io| {
            session.run(io, async |http, auth| {
                gpeople_card_delete(http, auth, addressbook_id, card_id).await
            })
        })
    }
}

/// Fails coded `addressbook-not-found` unless People holds the contact
/// group `id`, before anything is read or written through it.
///
/// A listing narrows every connection to the group's members and a create
/// lands in myContacts before its membership is added, so without this a
/// typo would list as an empty group, and a create would leave a contact
/// behind before failing. myContacts is every account's and costs no
/// request ([`needs_group_read`]); a user group is read once, its members
/// left out.
pub(crate) async fn gpeople_group_resolve(
    http: Io<Http>,
    auth: &SecretString,
    id: &str,
) -> Result<()> {
    if !needs_group_read(id) {
        return Ok(());
    }

    let resource_name = format!("contactGroups/{id}");
    gpeople_contact_group_get(http, auth, &resource_name, None, &[])
        .await
        .map_err(|err| group_error(id, err))?;
    Ok(())
}

/// Reads the person `card_id` the group `addressbook_id` holds: the group
/// resolved first, then the person, a person of another group a card not
/// found there.
pub(crate) async fn gpeople_card_read(
    http: Io<Http>,
    auth: &SecretString,
    addressbook_id: &str,
    card_id: &str,
) -> Result<GpeoplePerson> {
    gpeople_group_resolve(http, auth, addressbook_id).await?;

    let resource_name = format!("people/{card_id}");
    let fields = GPEOPLE_PERSON_VCARD_FIELDS;
    let person = gpeople_person_get(http, auth, &resource_name, fields, &[])
        .await
        .map_err(|err| card_error(addressbook_id, card_id, err))?;

    held(addressbook_id, card_id, &person)?;
    Ok(person)
}

/// Creates `person` as a People contact of the group `addressbook_id`,
/// returning its new id.
///
/// Creates always land in myContacts, so a user group target adds the
/// membership right after, the group resolved before the contact is
/// created: an unknown one creates nothing. A membership refused after the
/// create says the contact stays in myContacts. The properties `dropped`,
/// too long for the stash, are logged as a warning once the contact
/// exists.
pub(crate) async fn gpeople_card_create(
    http: Io<Http>,
    auth: &SecretString,
    addressbook_id: &str,
    person: &GpeoplePerson,
    dropped: &[String],
) -> Result<String> {
    gpeople_group_resolve(http, auth, addressbook_id).await?;

    let fields = GPEOPLE_PERSON_VCARD_FIELDS;
    let created = gpeople_contact_create(http, auth, person, fields, &[]).await?;
    let id = created.id().to_string();

    if let Some(warning) = dropped_warning(&id, dropped) {
        warn!("{warning}");
    }

    if addressbook_id == MY_CONTACTS_GROUP {
        return Ok(id);
    }

    let kept = || {
        format!(
            "Card `{id}` was created in Contacts but not added to addressbook \
             `{addressbook_id}`: delete it, or add it to the group"
        )
    };

    let group = format!("contactGroups/{addressbook_id}");
    let added = [created.resource_name];
    let modified = gpeople_contact_group_member_modify(http, auth, &group, &added, &[])
        .await
        .with_context(kept)?;

    if !modified.not_found_resource_names.is_empty() {
        let names = &modified.not_found_resource_names;
        let err = anyhow!("Google group member add rejected: {names:?} not found");
        return Err(err.context(kept()));
    }

    Ok(id)
}

/// Updates the contact `card_id` of the group `addressbook_id` from the
/// vCard text `vcard`.
///
/// The group is resolved, then the person read: one the group does not
/// hold is a card not found there, nothing written. The mask shrinks to
/// the fields differing from the server person, whose etag guards the
/// write unless `if_match` gives one, each masked field keeping what a
/// vCard cannot show; nothing is written when no field differs. The
/// returned properties are stash entries Google refuses to drop, and a
/// property too long for the stash is left out and logged as a warning.
pub(crate) async fn gpeople_card_update(
    http: Io<Http>,
    auth: &SecretString,
    addressbook_id: &str,
    card_id: &str,
    vcard: &str,
    if_match: Option<&str>,
) -> Result<CardUpdateOutcome> {
    gpeople_group_resolve(http, auth, addressbook_id).await?;
    let resource_name = format!("people/{card_id}");

    let GpeoplePersonVcard {
        mut person,
        dropped,
    } = GpeoplePerson::from_vcard(vcard)?;
    person.resource_name = resource_name.clone();

    let fields = GPEOPLE_PERSON_VCARD_FIELDS;
    let current = gpeople_person_get(http, auth, &resource_name, fields, &[])
        .await
        .map_err(|err| card_error(addressbook_id, card_id, err))?;
    held(addressbook_id, card_id, &current)?;

    let base = current.to_vcard();
    let base_person = GpeoplePerson::from_vcard(&base)?.person;
    let outcome = CardUpdateOutcome {
        kept_properties: person.unremovable_properties(&base_person),
    };

    let changed = person.changed_fields(&base_person);

    if !changed.is_empty() {
        // NOTE: a masked update replaces each field whole; the etag
        // guard turns a lost-update race into a clean rejection.
        person.merge_unprojected(&current, &changed);

        person.etag = match if_match {
            Some(etag) => etag.to_string(),
            None => current.etag,
        };

        gpeople_contact_update(http, auth, &person, &changed, fields, &[]).await?;
    }

    if let Some(warning) = dropped_warning(card_id, &dropped) {
        warn!("{warning}");
    }

    Ok(outcome)
}

/// Deletes the contact `card_id` of the group `addressbook_id`.
///
/// The group is resolved first; out of myContacts, the person's
/// memberships are read, so one the group does not hold is a card not
/// found there, nothing deleted.
pub(crate) async fn gpeople_card_delete(
    http: Io<Http>,
    auth: &SecretString,
    addressbook_id: &str,
    card_id: &str,
) -> Result<()> {
    gpeople_group_resolve(http, auth, addressbook_id).await?;
    let resource_name = format!("people/{card_id}");

    if addressbook_id != MY_CONTACTS_GROUP {
        let fields = [GpeoplePersonField::Memberships];
        let person = gpeople_person_get(http, auth, &resource_name, &fields, &[])
            .await
            .map_err(|err| card_error(addressbook_id, card_id, err))?;
        held(addressbook_id, card_id, &person)?;
    }

    gpeople_contact_delete(http, auth, &resource_name)
        .await
        .map_err(|err| card_error(addressbook_id, card_id, err))?;
    Ok(())
}

/// Whether the contact group `id` is read before a card command goes
/// through it: any group but myContacts, which every account holds.
fn needs_group_read(id: &str) -> bool {
    id != MY_CONTACTS_GROUP
}

/// Whether a listing holding `held` cards of its group holds the `skip`
/// before the window and the window `take`, so it reads no further page;
/// never for a window without end.
fn holds_window(held: usize, skip: usize, take: Option<usize>) -> bool {
    take.is_some_and(|take| held >= skip.saturating_add(take))
}

/// The warning of a contact `id` stored without the properties `dropped`,
/// too long for the server; none when none was dropped.
fn dropped_warning(id: &str, dropped: &[String]) -> Option<String> {
    if dropped.is_empty() {
        return None;
    }

    let names = dropped.join(", ");
    Some(format!(
        "card `{id}` stored without {names}: too long for the server"
    ))
}

/// The address book a listed contact group is: myContacts first, as
/// Contacts, the default; a group the user made under its name; none for
/// a deleted group, a group naming no id, or another system group
/// (starred, blocked and the legacy ones are not containers).
fn addressbook_of(group: GpeopleContactGroup) -> Option<Addressbook> {
    if group.metadata.as_ref().and_then(|m| m.deleted) == Some(true) {
        return None;
    }

    let id = group_id(&group.resource_name).to_string();

    if id.is_empty() {
        return None;
    }

    if id == MY_CONTACTS_GROUP {
        return Some(Addressbook {
            id,
            name: "Contacts".to_string(),
            description: None,
            color: None,
            default: true,
        });
    }

    if group.group_type != Some(GpeopleContactGroupType::UserContactGroup) {
        return None;
    }

    let name = group
        .name
        .or(group.formatted_name)
        .unwrap_or_else(|| id.clone());

    Some(Addressbook {
        id,
        name,
        description: None,
        color: None,
        default: false,
    })
}

/// The failure of a contact group create: `addressbook-duplicate` naming
/// `name` when People holds a group of that name ([`is_group_taken`]).
fn create_group_error(name: &str, err: GpeopleSendError) -> Error {
    match is_group_taken(&err) {
        true => error::addressbook_duplicate(name, err.into()),
        false => err.into(),
    }
}

/// Fails `card-not-found` unless the group `addressbook_id` holds the
/// person `card_id`, which myContacts does of every contact.
fn held(addressbook_id: &str, card_id: &str, person: &GpeoplePerson) -> Result<()> {
    if addressbook_id == MY_CONTACTS_GROUP || in_group(person, addressbook_id) {
        return Ok(());
    }

    let cause = anyhow!("Google person is not a member of the contact group");
    Err(error::card_not_found(addressbook_id, card_id, cause))
}

/// Whether the person is a member of the contact group `id`.
fn in_group(person: &GpeoplePerson, id: &str) -> bool {
    person
        .memberships
        .iter()
        .filter_map(|membership| membership.contact_group_membership.as_ref())
        .filter_map(|group| {
            group
                .contact_group_resource_name
                .as_deref()
                .map(group_id)
                .or(group.contact_group_id.as_deref())
        })
        .any(|group| group == id)
}

/// The io-gpeople person as a shared card.
///
/// The projected vCard document is the contents, the person id the id
/// and the person etag the ETag.
fn into_card(addressbook_id: &str, person: GpeoplePerson) -> Card {
    let vcard = person.to_vcard();
    let etag = (!person.etag.is_empty()).then(|| person.etag.clone());

    Card {
        id: person.id().to_string(),
        addressbook_id: addressbook_id.to_string(),
        etag,
        contents: vcard.into_bytes(),
    }
}

/// Strips the `contactGroups/` prefix off a group resource name.
fn group_id(resource_name: &str) -> &str {
    resource_name
        .strip_prefix("contactGroups/")
        .unwrap_or(resource_name)
}

/// The failure of a request on the person `card_id`, `card-not-found` when
/// People holds no such person.
fn card_error(addressbook_id: &str, card_id: &str, err: GpeopleSendError) -> Error {
    match is_missing(&err) {
        true => error::card_not_found(addressbook_id, card_id, err.into()),
        false => err.into(),
    }
}

/// The failure of a request on the contact group `id`,
/// `addressbook-not-found` when People holds no such group: cardamum's
/// sentence, People's answer in `sources`.
fn group_error(id: &str, err: GpeopleSendError) -> Error {
    match is_missing(&err) {
        true => error::addressbook_not_found(id, err.into()),
        false => err.into(),
    }
}

/// Decodes raw card bytes as UTF-8 vCard text.
fn into_vcard_text(contents: Vec<u8>) -> Result<String> {
    String::from_utf8(contents).map_err(|_| anyhow!("Card contents are not valid UTF-8"))
}

#[cfg(test)]
mod tests {
    use std::{future::Future, pin::pin};

    use anyhow::Error;
    use io_free::{
        buffer::ReadBufferNone,
        io::Io,
        pump::{Pump, PumpState},
    };
    use io_gpeople::v1::{
        rest::{contact_groups::GpeopleContactGroup, people::GpeoplePerson},
        send::{GpeopleApiError, GpeopleSendError},
    };
    use io_http::{
        coroutine::{Http, HttpOutput, HttpYield},
        rfc9110::{request::HttpRequest, response::HttpResponse, status::HttpStatusCode},
    };
    use pimalaya_cli::error::{code_of, with_code};
    use secrecy::SecretString;
    use serde_json::{Value, json};

    use crate::{
        error::{self, ErrorCode},
        gpeople::backend::{
            MY_CONTACTS_GROUP, addressbook_of, card_error, create_group_error, dropped_warning,
            gpeople_card_create, gpeople_card_delete, gpeople_card_read, gpeople_card_update,
            group_error, holds_window, needs_group_read,
        },
    };

    const CARD: &str = "BEGIN:VCARD\r\nVERSION:4.0\r\nFN:Jane Doe\r\nEND:VCARD\r\n";

    /// People's refusal of a `method` request with `status` and `body`, as
    /// io-gpeople builds it.
    fn refused(method: &str, status: u16, body: &Value) -> GpeopleSendError {
        let mut err = GpeopleApiError::parse(status, body.to_string().as_bytes());
        err.method = method.to_owned();
        GpeopleSendError::Api(Box::new(err))
    }

    /// People's answer to a request on something it does not hold.
    fn missing() -> Value {
        json!({"error": {
            "code": 404,
            "message": "Requested entity was not found.",
            "status": "NOT_FOUND",
        }})
    }

    /// The code a delete refused with `status` and `body` prints in its
    /// failure object.
    fn delete_code(status: u16, body: Value) -> Option<ErrorCode> {
        let err = card_error(MY_CONTACTS_GROUP, "c1", refused("DELETE", status, &body));
        let code = error::code(&err);
        assert_eq!(code_of(&with_code(err, error::code)), code);
        code
    }

    /// A property too long for the stash is named in the warning a create
    /// or an update logs; none is logged when nothing was dropped.
    #[test]
    fn a_create_warns_of_the_properties_too_long_to_store() {
        let dropped = [String::from("PHOTO")];
        assert_eq!(
            dropped_warning("c2", &dropped).as_deref(),
            Some("card `c2` stored without PHOTO: too long for the server")
        );
        assert_eq!(dropped_warning("c2", &[]), None);
    }

    /// A 403 is a matter of rights unless it names a rate limit or a
    /// quota, which a 429 always is.
    #[test]
    fn a_people_refusal_carries_its_code() {
        let denied = json!({"error": {
            "code": 403,
            "message": "The caller does not have permission",
            "status": "PERMISSION_DENIED",
        }});
        let throttled = json!({"error": {
            "code": 429,
            "message": "Quota exceeded for quota metric 'Read requests'",
            "status": "RESOURCE_EXHAUSTED",
        }});
        let limited = json!({"error": {
            "code": 403,
            "message": "User Rate Limit Exceeded",
            "errors": [{"reason": "userRateLimitExceeded"}],
        }});
        let failed = json!({"error": {"code": 500, "message": "Internal error"}});

        assert_eq!(delete_code(403, denied), Some(ErrorCode::PermissionDenied));
        assert_eq!(delete_code(429, throttled), Some(ErrorCode::RateLimited));
        assert_eq!(delete_code(403, limited), Some(ErrorCode::RateLimited));
        assert_eq!(delete_code(500, failed), None);
    }

    /// A person People does not hold is a card not found, a group an
    /// addressbook not found.
    #[test]
    fn a_missing_person_is_a_card_not_found() {
        let err = card_error(MY_CONTACTS_GROUP, "c9", refused("GET", 404, &missing()));
        assert_eq!(code_of(&err), Some(ErrorCode::CardNotFound), "{err:#}");
        assert!(format!("{err:#}").contains("Requested entity"), "{err:#}");

        let err = group_error("g9", refused("DELETE", 404, &missing()));
        let code = Some(ErrorCode::AddressbookNotFound);
        assert_eq!(code_of(&err), code, "{err:#}");
        assert_eq!(err.to_string(), "Addressbook `g9` not found");
    }

    /// A group People refuses as one of that name existing, the 409 its
    /// contactGroups.create documents, is `addressbook-duplicate` naming
    /// it, People's message in `sources`.
    #[test]
    fn an_address_book_created_twice_is_a_duplicate() {
        let exists = json!({"error": {
            "code": 409,
            "message": "Contact group name already exists.",
            "status": "ALREADY_EXISTS",
        }});

        let err = create_group_error("Work", refused("POST", 409, &exists));
        let duplicate = Some(ErrorCode::AddressbookDuplicate);
        assert_eq!(code_of(&err), duplicate, "{err:#}");
        assert_eq!(
            err.to_string(),
            "Cannot create address book `Work`: it exists already"
        );
        assert!(format!("{err:#}").contains("already exists."), "{err:#}");
    }

    /// myContacts, which holds every person People does, is the default
    /// address book; a group the user made is not; another system group is
    /// none.
    #[test]
    fn my_contacts_is_the_default() {
        let groups = json!([
            {"resourceName": "contactGroups/starred", "groupType": "SYSTEM_CONTACT_GROUP"},
            {"resourceName": "contactGroups/myContacts", "groupType": "SYSTEM_CONTACT_GROUP"},
            {"resourceName": "contactGroups/g1", "groupType": "USER_CONTACT_GROUP",
             "name": "Work"},
        ]);
        let groups: Vec<GpeopleContactGroup> = serde_json::from_value(groups).unwrap();

        let books: Vec<_> = groups
            .into_iter()
            .map(|group| addressbook_of(group).map(|book| (book.id, book.name, book.default)))
            .collect();

        let book = |id: &str, name: &str, default| Some((id.to_owned(), name.to_owned(), default));
        assert_eq!(
            books,
            [
                None,
                book(MY_CONTACTS_GROUP, "Contacts", true),
                book("g1", "Work", false)
            ]
        );
    }

    /// myContacts is every account's: no command reads it as a group.
    #[test]
    fn my_contacts_is_never_resolved() {
        assert!(!needs_group_read(MY_CONTACTS_GROUP));
        assert!(needs_group_read("g1"));
    }

    /// A page of a long listing reads the connections only until it holds
    /// the cards before the page and the page.
    #[test]
    fn a_page_reads_only_the_pages_it_needs() {
        assert!(!holds_window(2, 0, Some(3)));
        assert!(holds_window(4, 0, Some(3)));
        assert!(!holds_window(4, 2, Some(3)));
        assert!(holds_window(6, 2, Some(3)));
        assert!(!holds_window(usize::MAX, 0, None));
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

    /// A JSON response of `status` carrying `body`.
    fn response(status: u16, body: &Value) -> HttpResponse {
        HttpResponse {
            status: HttpStatusCode(status),
            version: String::from("HTTP/1.1"),
            headers: vec![(
                String::from("content-type"),
                String::from("application/json"),
            )],
            body: body.to_string().into_bytes(),
        }
    }

    /// The method and the path of each request, in order.
    fn lines(sent: &[HttpRequest]) -> Vec<String> {
        let line = |request: &HttpRequest| format!("{} {}", request.method, request.url.path());
        sent.iter().map(line).collect()
    }

    /// The bearer every request of the tests carries.
    fn auth() -> SecretString {
        SecretString::from("Bearer token")
    }

    /// The group `g1`, as People answers its read.
    fn group() -> Value {
        json!({"resourceName": "contactGroups/g1", "etag": "e1", "name": "Work"})
    }

    /// The person `c1`, a member of myContacts and of the group `g2`.
    fn person() -> Value {
        json!({
            "resourceName": "people/c1",
            "etag": "%EgUBAi43PRoEAQIFByIM",
            "names": [{"displayName": "Jane Doe", "unstructuredName": "Jane Doe"}],
            "memberships": [
                {"contactGroupMembership": {
                    "contactGroupId": "myContacts",
                    "contactGroupResourceName": "contactGroups/myContacts",
                }},
                {"contactGroupMembership": {
                    "contactGroupId": "g2",
                    "contactGroupResourceName": "contactGroups/g2",
                }},
            ],
        })
    }

    /// The person a create sends, parsed from [`CARD`].
    fn new_person() -> GpeoplePerson {
        let parsed = GpeoplePerson::from_vcard(CARD).unwrap();
        parsed.person
    }

    /// A card command naming a contact group People does not hold fails
    /// coded `addressbook-not-found` on the one request reading the group:
    /// a create sends no `createContact`, so no contact is left in
    /// myContacts; a read, an update and a delete send nothing more.
    #[test]
    fn an_unknown_group_is_not_found_before_anything_is_written() {
        let auth = auth();
        let person = new_person();
        let http = Io::<Http>::new();
        let not_found = || vec![response(404, &missing())];

        let runs = [
            ("create", {
                let create = gpeople_card_create(http, &auth, "nope", &person, &[]);
                drive(async { create.await.map(drop) }, not_found())
            }),
            ("read", {
                let read = gpeople_card_read(http, &auth, "nope", "c1");
                drive(async { read.await.map(drop) }, not_found())
            }),
            ("update", {
                let update = gpeople_card_update(http, &auth, "nope", "c1", CARD, None);
                drive(async { update.await.map(drop) }, not_found())
            }),
            ("delete", {
                let delete = gpeople_card_delete(http, &auth, "nope", "c1");
                drive(delete, not_found())
            }),
        ];

        for (name, (output, sent)) in runs {
            let err = output.unwrap_err();
            let code = Some(ErrorCode::AddressbookNotFound);
            assert_eq!(code_of(&err), code, "{name}: {err:#}");
            assert_eq!(err.to_string(), "Addressbook `nope` not found", "{name}");
            assert_eq!(lines(&sent), ["GET /v1/contactGroups/nope"], "{name}");
        }
    }

    /// A create into a group People holds reads the group, creates the
    /// contact, then adds the membership; into myContacts it creates
    /// alone; a membership refused after the create says the contact stays
    /// in Contacts.
    #[test]
    fn a_create_into_a_group_adds_the_membership_or_says_what_stays() {
        let auth = auth();
        let person = new_person();
        let http = Io::<Http>::new();
        let created = json!({"resourceName": "people/c2", "etag": "%EgUBAi43PRoEAQIFByIM"});

        let replies = vec![
            response(200, &group()),
            response(200, &created),
            response(200, &json!({})),
        ];
        let (id, sent) = drive(
            gpeople_card_create(http, &auth, "g1", &person, &[]),
            replies,
        );
        assert_eq!(id.unwrap(), "c2");
        assert_eq!(
            lines(&sent),
            [
                "GET /v1/contactGroups/g1",
                "POST /v1/people:createContact",
                "POST /v1/contactGroups/g1/members:modify",
            ]
        );

        let replies = vec![response(200, &created)];
        let create = gpeople_card_create(http, &auth, MY_CONTACTS_GROUP, &person, &[]);
        let (id, sent) = drive(create, replies);
        assert_eq!(id.unwrap(), "c2");
        assert_eq!(lines(&sent), ["POST /v1/people:createContact"]);

        let replies = vec![
            response(200, &group()),
            response(200, &created),
            response(404, &missing()),
        ];
        let (id, _) = drive(
            gpeople_card_create(http, &auth, "g1", &person, &[]),
            replies,
        );
        let error = id.unwrap_err().to_string();
        assert!(
            error.starts_with("Card `c2` was created in Contacts"),
            "{error}"
        );
        assert!(error.contains("addressbook `g1`"), "{error}");
    }

    /// A person People holds outside the named group is a card not found
    /// there: a read does not give it under that group, an update and a
    /// delete send no write. Held by the group, the write follows; in
    /// myContacts no group is read.
    #[test]
    fn a_contact_of_another_group_is_not_found() {
        let auth = auth();
        let http = Io::<Http>::new();
        let other = "BEGIN:VCARD\r\nVERSION:4.0\r\nFN:John Doe\r\nEND:VCARD\r\n";
        let replies = || vec![response(200, &group()), response(200, &person())];

        let runs = [
            ("read", {
                let read = gpeople_card_read(http, &auth, "g1", "c1");
                drive(async { read.await.map(drop) }, replies())
            }),
            ("update", {
                let update = gpeople_card_update(http, &auth, "g1", "c1", other, None);
                drive(async { update.await.map(drop) }, replies())
            }),
            ("delete", {
                drive(gpeople_card_delete(http, &auth, "g1", "c1"), replies())
            }),
        ];

        for (name, (output, sent)) in runs {
            let err = output.unwrap_err();
            let code = Some(ErrorCode::CardNotFound);
            assert_eq!(code_of(&err), code, "{name}: {err:#}");
            assert_eq!(
                err.to_string(),
                "Card `c1` not found in address book `g1`",
                "{name}"
            );
            assert_eq!(
                lines(&sent),
                ["GET /v1/contactGroups/g1", "GET /v1/people/c1"],
                "{name}"
            );
        }

        let group = json!({"resourceName": "contactGroups/g2", "etag": "e2"});
        let replies = vec![response(200, &group), response(200, &person())];
        let (read, _) = drive(gpeople_card_read(http, &auth, "g2", "c1"), replies);
        assert_eq!(read.unwrap().id(), "c1");

        let replies = vec![
            response(200, &group),
            response(200, &person()),
            response(200, &json!({})),
        ];
        let (deleted, sent) = drive(gpeople_card_delete(http, &auth, "g2", "c1"), replies);
        deleted.unwrap();
        assert_eq!(
            lines(&sent),
            [
                "GET /v1/contactGroups/g2",
                "GET /v1/people/c1",
                "DELETE /v1/people/c1:deleteContact",
            ]
        );

        let replies = vec![response(200, &json!({}))];
        let delete = gpeople_card_delete(http, &auth, MY_CONTACTS_GROUP, "c1");
        let (deleted, sent) = drive(delete, replies);
        deleted.unwrap();
        assert_eq!(lines(&sent), ["DELETE /v1/people/c1:deleteContact"]);
    }

    /// An update reads the person, then sends the fields that differ,
    /// guarded by the etag it read unless `--if-match` gives one; a vCard
    /// changing nothing sends no write.
    #[test]
    fn an_update_sends_the_changed_fields_under_the_etag_it_reads() {
        let auth = auth();
        let http = Io::<Http>::new();
        let other = "BEGIN:VCARD\r\nVERSION:4.0\r\nFN:John Doe\r\nN:Doe;John;;;\r\nEND:VCARD\r\n";

        for (guard, etag) in [(None, "%EgUBAi43PRoEAQIFByIM"), (Some("e9"), "e9")] {
            let replies = vec![response(200, &person()), response(200, &person())];
            let update = gpeople_card_update(http, &auth, MY_CONTACTS_GROUP, "c1", other, guard);
            let (outcome, sent) = drive(update, replies);
            outcome.unwrap();

            let lines = lines(&sent);
            assert_eq!(lines[0], "GET /v1/people/c1");
            assert_eq!(lines[1], "PATCH /v1/people/c1:updateContact");
            let body: Value = serde_json::from_slice(&sent[1].body).unwrap();
            assert_eq!(body["etag"], etag);
        }

        let same: GpeoplePerson = serde_json::from_value(person()).unwrap();
        let same = same.to_vcard();
        let replies = vec![response(200, &person())];
        let update = gpeople_card_update(http, &auth, MY_CONTACTS_GROUP, "c1", &same, None);
        let (outcome, sent) = drive(update, replies);
        outcome.unwrap();
        assert_eq!(lines(&sent), ["GET /v1/people/c1"]);
    }

    /// An update People refuses for the stale `etag` it carries is
    /// `precondition-failed`, as the other backends code a stale version:
    /// People answers 400 `FAILED_PRECONDITION`, a 412 reading the same.
    /// An expired sync token, refused the same way, is no stale version.
    #[test]
    fn a_stale_etag_is_a_failed_precondition() {
        let stale = json!({"error": {
            "code": 400,
            "message": "Request person.etag is different than the current person.etag. Clear local cache and get the latest person.",
            "status": "FAILED_PRECONDITION",
        }});
        let failed = Some(ErrorCode::PreconditionFailed);

        for status in [400, 412] {
            let err = Error::from(refused("PATCH", status, &stale));
            assert_eq!(error::code(&err), failed, "{err:#}");
            assert_eq!(code_of(&with_code(err, error::code)), failed);
        }

        let expired = json!({"error": {
            "code": 400,
            "message": "Sync token is expired. Clear local cache and retry call without the sync token.",
            "status": "FAILED_PRECONDITION",
            "details": [{"@type": "type.googleapis.com/google.rpc.ErrorInfo",
                         "reason": "EXPIRED_SYNC_TOKEN"}],
        }});
        assert_eq!(delete_code(400, expired), None);
    }
}
