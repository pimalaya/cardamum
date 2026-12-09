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

use anyhow::{Context, Error, Result, bail};
use io_gpeople::v1::{
    client::GpeopleRun,
    rest::{
        contact_groups::{
            GpeopleContactGroup, GpeopleContactGroupType, list::GpeopleContactGroupListParams,
        },
        people::{
            GpeoplePerson, GpeoplePersonField,
            connections::list::GpeopleConnectionListParams,
            vcard::{GPEOPLE_PERSON_VCARD_FIELDS, GpeoplePersonVcard},
        },
    },
    send::GpeopleSendError,
};
use log::warn;
use pimalaya_config::secret::SecretResolver;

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
                if group.metadata.as_ref().and_then(|m| m.deleted) == Some(true) {
                    continue;
                }

                let id = group_id(&group.resource_name).to_string();
                if id.is_empty() {
                    continue;
                }

                // NOTE: of the system groups, only myContacts is a
                // container: starred, blocked and the legacy ones are
                // not addressbooks. It is the default one, every person
                // People holds being in it.
                if id == MY_CONTACTS_GROUP {
                    books.insert(
                        0,
                        Addressbook {
                            id,
                            name: "Contacts".to_string(),
                            description: None,
                            color: None,
                            default: true,
                        },
                    );
                } else if group.group_type == Some(GpeopleContactGroupType::UserContactGroup) {
                    let name = group
                        .name
                        .or(group.formatted_name)
                        .unwrap_or_else(|| id.clone());
                    books.push(Addressbook {
                        id,
                        name,
                        description: None,
                        color: None,
                        default: false,
                    });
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
        let created =
            match self
                .inner
                .app
                .gpeople_contact_group_create(&mut self.inner.session, &group, &[])
            {
                Ok(created) => created,
                Err(err) if is_group_taken(&err) => {
                    return Err(error::addressbook_duplicate(name, err.into()));
                }
                Err(err) => return Err(err.into()),
            };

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
    /// group `id`, before anything is read or written through it.
    ///
    /// A listing narrows every connection to the group's members and a
    /// create lands in myContacts before its membership is added, so
    /// without this a typo would list as an empty group, and a create
    /// would leave a contact behind before failing. myContacts is every
    /// account's and costs no request; a user group is read once, its
    /// members left out.
    fn resolve_group(&mut self, id: &str) -> Result<()> {
        if id == MY_CONTACTS_GROUP {
            return Ok(());
        }

        self.inner
            .app
            .gpeople_contact_group_get(
                &mut self.inner.session,
                &format!("contactGroups/{id}"),
                None,
                &[],
            )
            .map_err(|err| group_error(id, err))?;
        Ok(())
    }

    /// Lists the contacts of the group, each projected onto a vCard, the
    /// `take` after the first `skip`.
    ///
    /// People pages the connections of every group at once, so the group's
    /// own are counted as they come: the listing stops once it holds the
    /// `skip` before the window and the window. An unknown group fails
    /// rather than list as empty.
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

            if take.is_some_and(|take| cards.len() >= skip.saturating_add(take)) {
                break;
            }

            match current.next_page_token {
                Some(next) => page_token = Some(next),
                None => break,
            }
        }

        Ok(window(cards, skip, take))
    }

    /// Reads the contact `card_id`, projected onto a vCard document.
    pub fn get_card(&mut self, addressbook_id: &str, card_id: &str) -> Result<Card> {
        self.resolve_group(addressbook_id)?;

        let person = self
            .inner
            .app
            .gpeople_person_get(
                &mut self.inner.session,
                &format!("people/{card_id}"),
                GPEOPLE_PERSON_VCARD_FIELDS,
                &[],
            )
            .map_err(|err| card_error(addressbook_id, card_id, err))?;

        held(addressbook_id, card_id, &person)?;
        Ok(into_card(addressbook_id, person))
    }

    /// Creates the vCard as a People contact, returning its new id.
    ///
    /// Creates always land in myContacts, so a user group target adds
    /// the membership right after, the group resolved before the contact
    /// is created: an unknown one creates nothing. A membership refused
    /// after the create says the contact stays in myContacts. A property
    /// too long for the stash is left out and logged as a warning.
    pub fn create_card(&mut self, addressbook_id: &str, contents: Vec<u8>) -> Result<String> {
        let vcard = into_vcard_text(contents)?;
        let GpeoplePersonVcard { person, dropped } = GpeoplePerson::from_vcard(&vcard)?;

        self.resolve_group(addressbook_id)?;

        let created = self.inner.app.gpeople_contact_create(
            &mut self.inner.session,
            &person,
            GPEOPLE_PERSON_VCARD_FIELDS,
            &[],
        )?;
        let id = created.id().to_string();

        if !dropped.is_empty() {
            let names = dropped.join(", ");
            warn!("card `{id}` stored without {names}: too long for the server");
        }

        if addressbook_id != MY_CONTACTS_GROUP {
            let kept = || {
                format!(
                    "Card `{id}` was created in Contacts but not added to addressbook \
                     `{addressbook_id}`: delete it, or add it to the group"
                )
            };

            let modified = self
                .inner
                .app
                .gpeople_contact_group_member_modify(
                    &mut self.inner.session,
                    &format!("contactGroups/{addressbook_id}"),
                    &[created.resource_name],
                    &[],
                )
                .with_context(kept)?;

            if !modified.not_found_resource_names.is_empty() {
                let names = &modified.not_found_resource_names;
                let err = anyhow::anyhow!("Google group member add rejected: {names:?} not found");
                return Err(err.context(kept()));
            }
        }

        Ok(id)
    }

    /// Updates the contact `card_id` from the vCard.
    ///
    /// The mask shrinks to the fields differing from the server person,
    /// whose etag guards the write unless `if_match` gives one, each
    /// masked field keeping what a vCard cannot show. The returned
    /// properties are stash entries Google refuses to drop, and a
    /// property too long for the stash is left out and logged as a
    /// warning.
    pub fn update_card(
        &mut self,
        addressbook_id: &str,
        card_id: &str,
        contents: Vec<u8>,
        if_match: Option<&str>,
    ) -> Result<CardUpdateOutcome> {
        let vcard = into_vcard_text(contents)?;
        self.resolve_group(addressbook_id)?;
        let resource_name = format!("people/{card_id}");

        let GpeoplePersonVcard {
            mut person,
            dropped,
        } = GpeoplePerson::from_vcard(&vcard)?;
        person.resource_name = resource_name.clone();

        let current = self
            .inner
            .app
            .gpeople_person_get(
                &mut self.inner.session,
                &resource_name,
                GPEOPLE_PERSON_VCARD_FIELDS,
                &[],
            )
            .map_err(|err| card_error(addressbook_id, card_id, err))?;
        held(addressbook_id, card_id, &current)?;

        let base = current.to_vcard();
        let base_person = GpeoplePerson::from_vcard(&base)?.person;
        let outcome = CardUpdateOutcome {
            kept_properties: person.unremovable_properties(&base_person),
        };

        let fields = person.changed_fields(&base_person);

        if !fields.is_empty() {
            // NOTE: a masked update replaces each field whole; the etag
            // guard turns a lost-update race into a clean rejection.
            person.merge_unprojected(&current, &fields);

            person.etag = match if_match {
                Some(etag) => etag.to_string(),
                None => current.etag,
            };

            self.inner.app.gpeople_contact_update(
                &mut self.inner.session,
                &person,
                &fields,
                GPEOPLE_PERSON_VCARD_FIELDS,
                &[],
            )?;
        }

        if !dropped.is_empty() {
            let names = dropped.join(", ");
            warn!("card `{card_id}` stored without {names}: too long for the server");
        }

        Ok(outcome)
    }

    /// Deletes the contact `card_id`.
    ///
    /// Out of myContacts, the person's memberships are read first, so one
    /// the group `addressbook_id` does not hold is a card not found there,
    /// nothing deleted.
    pub fn delete_card(
        &mut self,
        addressbook_id: &str,
        card_id: &str,
        if_match: Option<&str>,
    ) -> Result<()> {
        if if_match.is_some() {
            bail!("Google People cannot gate a delete on an ETag");
        }
        self.resolve_group(addressbook_id)?;
        let resource_name = format!("people/{card_id}");

        if addressbook_id != MY_CONTACTS_GROUP {
            let person = self
                .inner
                .app
                .gpeople_person_get(
                    &mut self.inner.session,
                    &resource_name,
                    &[GpeoplePersonField::Memberships],
                    &[],
                )
                .map_err(|err| card_error(addressbook_id, card_id, err))?;
            held(addressbook_id, card_id, &person)?;
        }

        self.inner
            .app
            .gpeople_contact_delete(&mut self.inner.session, &resource_name)
            .map_err(|err| card_error(addressbook_id, card_id, err))?;
        Ok(())
    }
}

/// Fails `card-not-found` unless the group `addressbook_id` holds the
/// person `card_id`, which myContacts does of every contact.
fn held(addressbook_id: &str, card_id: &str, person: &GpeoplePerson) -> Result<()> {
    if addressbook_id == MY_CONTACTS_GROUP || in_group(person, addressbook_id) {
        return Ok(());
    }

    let cause = anyhow::anyhow!("Google person is not a member of the contact group");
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
    String::from_utf8(contents).map_err(|_| anyhow::anyhow!("Card contents are not valid UTF-8"))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use io_gpeople::v1::rest::people::GpeoplePerson;
    use log::{LevelFilter, Log, Metadata, Record};
    use pimalaya_cli::error::{code_of, with_code};
    use serde_json::{Value, json};

    use crate::{
        error::{self, ErrorCode},
        gpeople::{
            backend::{GpeopleBackend, MY_CONTACTS_GROUP},
            client::GpeopleClient,
        },
        http_script::{self, Script},
    };

    static WARNINGS: Warnings = Warnings(Mutex::new(Vec::new()));

    /// A logger keeping the warnings of the backend.
    struct Warnings(Mutex<Vec<String>>);

    impl Log for Warnings {
        fn enabled(&self, metadata: &Metadata) -> bool {
            metadata.target().ends_with("gpeople::backend")
        }

        fn log(&self, record: &Record) {
            if self.enabled(record.metadata()) {
                self.0.lock().unwrap().push(record.args().to_string());
            }
        }

        fn flush(&self) {}
    }

    fn response(body: &Value) -> Vec<u8> {
        http_script::response(200, "application/json", &body.to_string())
    }

    #[test]
    fn a_create_warns_of_the_properties_too_long_to_store() {
        log::set_logger(&WARNINGS).unwrap();
        log::set_max_level(LevelFilter::Warn);

        let photo = "A".repeat(9000);
        let vcard = format!(
            "BEGIN:VCARD\r\nVERSION:4.0\r\nFN:Jane Doe\r\nX-PET:Rex\r\n\
             PHOTO:data:image/png;base64,{photo}\r\nEND:VCARD\r\n"
        );

        let created = json!({"resourceName": "people/c2", "etag": "%EgUBAi43PRoEAQIFByIM"});
        let (script, requests) = Script::new([response(&created)]);
        let mut backend = GpeopleBackend {
            inner: GpeopleClient::scripted_token(script, "token"),
        };

        let id = backend
            .create_card(MY_CONTACTS_GROUP, vcard.into_bytes())
            .unwrap();
        assert_eq!(id, "c2");

        let requests = requests.lock().unwrap();
        let create = String::from_utf8(requests[0].clone()).unwrap();
        assert!(create.contains("X-PET:Rex") && !create.contains(&photo));

        let warnings = WARNINGS.0.lock().unwrap();
        assert_eq!(
            *warnings,
            ["card `c2` stored without PHOTO: too long for the server"]
        );
    }

    #[test]
    fn an_update_keeps_what_the_vcard_cannot_show() {
        let current = json!({
            "resourceName": "people/c1",
            "etag": "%EgUBAi43PRoEAQIFByIM",
            "names": [{"givenName": "Jane", "familyName": "Doe"}],
            "organizations": [
                {"name": "Acme", "title": "Engineer", "symbol": "ACM"},
                {"name": "Initech", "title": "Advisor"},
            ],
            "clientData": [
                {"key": "cardamum.vcard", "value": "UID:urn:uuid:4fbe8971"},
                {"key": "other.client", "value": "theirs"},
            ],
        });

        let person: GpeoplePerson = serde_json::from_value(current.clone()).unwrap();
        let vcard = person.to_vcard().replace("Acme", "Globex");
        let vcard = vcard.replace("END:VCARD", "X-PET:Rex\r\nEND:VCARD");

        let (script, requests) = Script::new([response(&current), response(&current)]);
        let mut backend = GpeopleBackend {
            inner: GpeopleClient::scripted_token(script, "token"),
        };

        let outcome = backend
            .update_card("myContacts", "c1", vcard.into_bytes(), None)
            .unwrap();
        assert_eq!(outcome.kept_properties, Vec::<String>::new());

        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 2);

        let update = String::from_utf8(requests[1].clone()).unwrap();
        let (head, body) = update.split_once("\r\n\r\n").unwrap();
        let line = head.lines().next().unwrap();
        assert!(
            line.starts_with("PATCH /v1/people/c1:updateContact?")
                && line.contains("updatePersonFields=clientData%2Corganizations&"),
            "{line}"
        );

        let body: Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["etag"], current["etag"]);
        assert_eq!(
            body["organizations"],
            json!([
                {"name": "Globex", "title": "Engineer", "symbol": "ACM"},
                {"name": "Initech", "title": "Advisor"},
            ])
        );
        assert_eq!(
            body["clientData"],
            json!([
                {"key": "cardamum.vcard", "value": "UID:urn:uuid:4fbe8971\nX-PET:Rex"},
                {"key": "other.client", "value": "theirs"},
            ])
        );
    }

    /// The backend over a People server answering `body` with `status`.
    fn refusing(status: u16, body: &Value) -> GpeopleBackend {
        let answer = http_script::response(status, "application/json", &body.to_string());
        let (script, _) = Script::new([answer]);
        GpeopleBackend {
            inner: GpeopleClient::scripted_token(script, "token"),
        }
    }

    /// The code a delete of `c1` refused with `status` and `body` prints
    /// in its failure object.
    fn delete_code(status: u16, body: Value) -> Option<ErrorCode> {
        let err = refusing(status, &body)
            .delete_card(MY_CONTACTS_GROUP, "c1", None)
            .unwrap_err();
        let code = error::code(&err);
        assert_eq!(code_of(&with_code(err, error::code)), code);
        code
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
        let missing = json!({"error": {
            "code": 404,
            "message": "Requested entity was not found.",
            "status": "NOT_FOUND",
        }});

        let err = refusing(404, &missing)
            .get_card(MY_CONTACTS_GROUP, "c9")
            .unwrap_err();
        assert_eq!(code_of(&err), Some(ErrorCode::CardNotFound), "{err:#}");
        assert!(format!("{err:#}").contains("Requested entity"), "{err:#}");

        let err = refusing(404, &missing)
            .delete_addressbook("g9")
            .unwrap_err();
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

        let err = refusing(409, &exists)
            .create_addressbook("Work", None, None)
            .unwrap_err();
        let duplicate = Some(ErrorCode::AddressbookDuplicate);
        assert_eq!(code_of(&err), duplicate, "{err:#}");
        assert_eq!(
            err.to_string(),
            "Cannot create address book `Work`: it exists already"
        );
        assert!(format!("{err:#}").contains("already exists."), "{err:#}");
    }

    /// myContacts, which holds every person People does, is the default
    /// address book; a group the user made is not.
    #[test]
    fn my_contacts_is_the_default() {
        let groups = json!({"contactGroups": [
            {"resourceName": "contactGroups/starred", "groupType": "SYSTEM_CONTACT_GROUP"},
            {"resourceName": "contactGroups/myContacts", "groupType": "SYSTEM_CONTACT_GROUP"},
            {"resourceName": "contactGroups/g1", "groupType": "USER_CONTACT_GROUP",
             "name": "Work"},
        ]});
        let answer = http_script::response(200, "application/json", &groups.to_string());
        let (script, _) = Script::new([answer]);
        let mut backend = GpeopleBackend {
            inner: GpeopleClient::scripted_token(script, "token"),
        };
        let books = backend.list_addressbooks().unwrap();

        let defaults: Vec<_> = books.iter().map(|book| (&*book.id, book.default)).collect();
        assert_eq!(defaults, [(MY_CONTACTS_GROUP, true), ("g1", false)]);
    }

    /// People's answer to a request on something it does not hold.
    fn not_found() -> Vec<u8> {
        let body = json!({"error": {
            "code": 404,
            "message": "Requested entity was not found.",
            "status": "NOT_FOUND",
        }});
        http_script::response(404, "application/json", &body.to_string())
    }

    /// The request lines a scripted server received, in order.
    fn lines(requests: &crate::http_script::Requests) -> Vec<String> {
        let requests = requests.lock().unwrap();
        requests
            .iter()
            .map(|request| {
                let request = String::from_utf8_lossy(request);
                request.lines().next().unwrap_or_default().to_owned()
            })
            .collect()
    }

    const CARD: &str = "BEGIN:VCARD\r\nVERSION:4.0\r\nFN:Jane Doe\r\nEND:VCARD\r\n";

    /// A card command run against a backend, its result dropped.
    type Call = fn(&mut GpeopleBackend) -> anyhow::Result<()>;

    /// A card command naming a contact group People does not hold fails
    /// coded `addressbook-not-found` on the one request reading the group:
    /// a create sends no `createContact`, so no contact is left in
    /// myContacts, and a listing does not read as an empty group.
    #[test]
    fn an_unknown_group_is_not_found_before_anything_is_written() {
        let calls: [(&str, Call); 5] = [
            ("create", |b| b.create_card("nope", CARD.into()).map(drop)),
            ("list", |b| b.list_cards("nope", 0, None).map(drop)),
            ("read", |b| b.get_card("nope", "c1").map(drop)),
            ("update", |b| {
                b.update_card("nope", "c1", CARD.into(), None).map(drop)
            }),
            ("delete", |b| b.delete_card("nope", "c1", None)),
        ];

        for (name, call) in calls {
            let (script, requests) = Script::new([not_found()]);
            let mut backend = GpeopleBackend {
                inner: GpeopleClient::scripted_token(script, "token"),
            };

            let err = call(&mut backend).unwrap_err();
            let code = Some(ErrorCode::AddressbookNotFound);
            assert_eq!(code_of(&err), code, "{name}: {err:#}");
            assert_eq!(err.to_string(), "Addressbook `nope` not found", "{name}");

            let lines = lines(&requests);
            assert_eq!(lines.len(), 1, "{name}: {lines:?}");
            assert!(
                lines[0].starts_with("GET /v1/contactGroups/nope"),
                "{name}: {lines:?}"
            );
        }
    }

    /// A create into a group People holds reads the group, creates the
    /// contact, then adds the membership; a membership refused after the
    /// create says the contact stays in Contacts.
    #[test]
    fn a_create_into_a_group_adds_the_membership_or_says_what_stays() {
        let group = json!({"resourceName": "contactGroups/g1", "etag": "e1", "name": "Work"});
        let created = json!({"resourceName": "people/c2", "etag": "%EgUBAi43PRoEAQIFByIM"});
        let added = json!({});

        let (script, requests) =
            Script::new([response(&group), response(&created), response(&added)]);
        let mut backend = GpeopleBackend {
            inner: GpeopleClient::scripted_token(script, "token"),
        };
        let id = backend.create_card("g1", CARD.into()).unwrap();
        assert_eq!(id, "c2");

        let lines = lines(&requests);
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(
            lines[0].starts_with("GET /v1/contactGroups/g1"),
            "{lines:?}"
        );
        assert!(lines[1].contains("people:createContact"), "{lines:?}");
        assert!(
            lines[2].contains("contactGroups/g1/members:modify"),
            "{lines:?}"
        );

        let (script, _) = Script::new([response(&group), response(&created), not_found()]);
        let mut backend = GpeopleBackend {
            inner: GpeopleClient::scripted_token(script, "token"),
        };
        let err = backend.create_card("g1", CARD.into()).unwrap_err();
        let error = err.to_string();
        assert!(
            error.starts_with("Card `c2` was created in Contacts"),
            "{error}"
        );
        assert!(error.contains("addressbook `g1`"), "{error}");
    }

    /// A person People holds outside the named group is a card not found
    /// there: a read does not print it under that group, an update and a
    /// delete send no write.
    #[test]
    fn a_contact_of_another_group_is_not_found() {
        let group = json!({"resourceName": "contactGroups/g1", "etag": "e1", "name": "Work"});
        let person = json!({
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
        });
        let calls: [(&str, Call); 3] = [
            ("read", |b| b.get_card("g1", "c1").map(drop)),
            ("update", |b| {
                let other = "BEGIN:VCARD\r\nVERSION:4.0\r\nFN:John Doe\r\nEND:VCARD\r\n";
                b.update_card("g1", "c1", other.into(), None).map(drop)
            }),
            ("delete", |b| b.delete_card("g1", "c1", None)),
        ];

        for (name, call) in calls {
            let empty = json!({});
            let (script, requests) =
                Script::new([response(&group), response(&person), response(&empty)]);
            let mut backend = GpeopleBackend {
                inner: GpeopleClient::scripted_token(script, "token"),
            };

            let err = call(&mut backend).unwrap_err();
            let code = Some(ErrorCode::CardNotFound);
            assert_eq!(code_of(&err), code, "{name}: {err:#}");
            assert_eq!(
                err.to_string(),
                "Card `c1` not found in address book `g1`",
                "{name}"
            );

            let lines = lines(&requests);
            assert!(
                lines.iter().all(|line| line.starts_with("GET ")),
                "{name}: {lines:?}"
            );
        }

        let (script, _) = Script::new([response(&group), response(&person)]);
        let mut backend = GpeopleBackend {
            inner: GpeopleClient::scripted_token(script, "token"),
        };
        let card = backend.get_card("g2", "c1").unwrap();
        assert_eq!(card.addressbook_id, "g2");
    }

    /// myContacts is every account's: a listing of it reads no group.
    #[test]
    fn my_contacts_is_never_resolved() {
        let page = json!({"connections": [], "totalItems": 0});
        let (script, requests) = Script::new([response(&page)]);
        let mut backend = GpeopleBackend {
            inner: GpeopleClient::scripted_token(script, "token"),
        };

        let cards = backend.list_cards(MY_CONTACTS_GROUP, 0, None).unwrap();
        assert!(cards.is_empty());

        let lines = lines(&requests);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("connections"), "{lines:?}");
    }

    /// A page of People connections `first..first + len`, its
    /// `nextPageToken` naming the next while `more`.
    fn connection_page(first: usize, len: usize, more: bool) -> Vec<u8> {
        let connections: Vec<_> = (first..first + len)
            .map(|n| {
                json!({"resourceName": format!("people/c{n}"), "etag": "e",
                       "memberships": [{"contactGroupMembership": {
                           "contactGroupResourceName": "contactGroups/myContacts"}}]})
            })
            .collect();
        let mut page = json!({"connections": connections});
        if more {
            page["nextPageToken"] = json!(format!("t{}", first + len));
        }
        response(&page)
    }

    /// A page of a long listing reads the connections only until it holds
    /// the cards before the page, the page and the card telling whether
    /// another follows.
    #[test]
    fn a_page_reads_only_the_pages_it_needs() {
        let pages: Vec<_> = (0..5).map(|n| connection_page(n * 2, 2, n < 4)).collect();
        let (script, requests) = Script::new(pages);
        let mut backend = GpeopleBackend {
            inner: GpeopleClient::scripted_token(script, "token"),
        };

        let cards = backend.list_cards(MY_CONTACTS_GROUP, 0, Some(3)).unwrap();
        let ids: Vec<&str> = cards.iter().map(|card| card.id.as_str()).collect();
        assert_eq!(ids, ["c0", "c1", "c2"]);
        assert_eq!(lines(&requests).len(), 2);

        let pages: Vec<_> = (0..5).map(|n| connection_page(n * 2, 2, n < 4)).collect();
        let (script, requests) = Script::new(pages);
        let mut backend = GpeopleBackend {
            inner: GpeopleClient::scripted_token(script, "token"),
        };

        let cards = backend.list_cards(MY_CONTACTS_GROUP, 2, Some(3)).unwrap();
        let ids: Vec<&str> = cards.iter().map(|card| card.id.as_str()).collect();
        assert_eq!(ids, ["c2", "c3", "c4"]);
        assert_eq!(lines(&requests).len(), 3);
    }

    /// An update People refuses for the stale `etag` it carries is
    /// `precondition-failed`, as the other backends code a stale version:
    /// People answers 400 `FAILED_PRECONDITION`, a 412 reading the same.
    /// An expired sync token, refused the same way, is no stale version.
    #[test]
    fn a_stale_etag_is_a_failed_precondition() {
        let current = json!({
            "resourceName": "people/c1",
            "etag": "e2",
            "names": [{"givenName": "Jane", "familyName": "Doe"}],
        });
        let stale = json!({"error": {
            "code": 400,
            "message": "Request person.etag is different than the current person.etag. Clear local cache and get the latest person.",
            "status": "FAILED_PRECONDITION",
        }});
        let failed = Some(ErrorCode::PreconditionFailed);

        for status in [400, 412] {
            let refused = http_script::response(status, "application/json", &stale.to_string());
            let (script, _) = Script::new([response(&current), refused]);
            let mut backend = GpeopleBackend {
                inner: GpeopleClient::scripted_token(script, "token"),
            };

            let err = backend
                .update_card(MY_CONTACTS_GROUP, "c1", CARD.into(), Some("e1"))
                .unwrap_err();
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
