//! # Microsoft Graph backend
//!
//! The Graph arm of the unified-API client, mapping the addressbook and card
//! operations onto [`io_msgraph::v1::client::MsgraphRun`] commands and
//! projecting contacts onto vCard documents through io-msgraph's `vcard`
//! feature.
//!
//! Graph contact folders are the addressbooks, except the default Contacts
//! folder, which the folders endpoint does not list: it is surfaced under
//! the [`CONTACTS_FOLDER`] sentinel id. Graph takes no If-Match on a
//! contact write (last-write-wins), so `--if-match` is compared with the
//! `changeKey` read just before the write: the update reads the contact as
//! its delta base anyway, the delete reads it first. Each read checks the
//! contact's folder, so a read, an update or a delete acts only on a
//! contact the named folder holds.

use std::collections::VecDeque;

use anyhow::{Error, Result, anyhow, bail};
use io_free::{io::Io, run::Run};
use io_http::coroutine::Http;
use io_msgraph::v1::{
    client::MsgraphRun,
    page::msgraph_page_get,
    rest::users::{
        contact_folders::{
            MsgraphContactFolder,
            child_folders::msgraph_contact_child_folder_list,
            list::{MsgraphContactFolderListParams, msgraph_contact_folder_list},
        },
        contacts::{
            MsgraphContact, delete::msgraph_contact_delete, get::msgraph_contact_get,
            list::MsgraphContactListParams, update::msgraph_contact_update,
            vcard::MSGRAPH_CONTACT_STASH_EXPAND,
        },
    },
    send::MsgraphSendError,
};
use pimalaya_config::secret::SecretResolver;
use secrecy::SecretString;

use crate::{
    config::MsgraphConfig,
    error,
    msgraph::client::{MsgraphClient, is_folder_taken, is_missing},
    shared::{
        addressbook::{Addressbook, AddressbookDiff},
        card::{Card, CardUpdateOutcome},
        client::window,
    },
};

/// Sentinel addressbook id of the default Contacts folder, which Graph
/// addresses by omitting the folder segment.
pub const CONTACTS_FOLDER: &str = "contacts";

/// Microsoft Graph backend of the unified-API client.
pub struct MsgraphBackend {
    pub inner: MsgraphClient,
}

impl MsgraphBackend {
    /// Connects to the Graph API from the account's `[msgraph]` block.
    ///
    /// The credential is resolved through `resolver`, so an account naming
    /// one credential command from several of its backends spawns it once.
    pub fn new(config: MsgraphConfig, resolver: &mut SecretResolver) -> Result<Self> {
        let inner = MsgraphClient::open(config, resolver)?;
        Ok(Self { inner })
    }

    /// Lists the contact folders as addressbooks, the default Contacts
    /// folder first ([`msgraph_folder_walk`]).
    pub fn list_addressbooks(&mut self) -> Result<Vec<Addressbook>> {
        let MsgraphClient { app, session } = &mut self.inner;
        app.run(|io| {
            session.run(io, async |http, auth, user_id| {
                msgraph_folder_walk(http, auth, user_id).await
            })
        })
    }

    /// Creates a contact folder named `name`.
    ///
    /// Graph folders carry no description nor color, so passing either
    /// bails.
    pub fn create_addressbook(
        &mut self,
        name: &str,
        description: Option<&str>,
        color: Option<&str>,
    ) -> Result<String> {
        if description.is_some() || color.is_some() {
            bail!("Microsoft Graph contact folders support neither description nor color");
        }

        let folder = MsgraphContactFolder {
            display_name: name.to_string(),
            ..Default::default()
        };
        let created = self
            .inner
            .app
            .msgraph_contact_folder_create(&mut self.inner.session, &folder)
            .map_err(|err| folder_create_error(name, err))?
            .response;

        Ok(created.id)
    }

    /// Renames the contact folder identified by `id`.
    ///
    /// Graph folders carry no description nor color, so patching either
    /// bails.
    pub fn update_addressbook(&mut self, id: &str, patch: AddressbookDiff) -> Result<()> {
        if patch.description.is_some() || patch.color.is_some() {
            bail!("Microsoft Graph contact folders support neither description nor color");
        }
        if id == CONTACTS_FOLDER {
            bail!("The default Contacts folder cannot be updated");
        }

        let Some(name) = patch.name else {
            return Ok(());
        };

        let folder = MsgraphContactFolder {
            display_name: name,
            ..Default::default()
        };
        self.inner
            .app
            .msgraph_contact_folder_update(&mut self.inner.session, id, &folder)
            .map_err(|err| folder_error(id, err))?;

        Ok(())
    }

    /// Deletes the contact folder identified by `id` and every contact
    /// it contains.
    pub fn delete_addressbook(&mut self, id: &str) -> Result<()> {
        if id == CONTACTS_FOLDER {
            bail!("The default Contacts folder cannot be deleted");
        }

        self.inner
            .app
            .msgraph_contact_folder_delete(&mut self.inner.session, id)
            .map_err(|err| folder_error(id, err))?;
        Ok(())
    }

    /// Lists the contacts of the folder, each projected onto a vCard
    /// document, the `take` after the first `skip`.
    ///
    /// Graph is asked for that window alone ([`list_params`]), and a next
    /// link is followed only until the window is held ([`holds_window`]),
    /// Graph answering fewer contacts than asked when it pleases.
    pub fn list_cards(
        &mut self,
        addressbook_id: &str,
        skip: usize,
        take: Option<usize>,
    ) -> Result<Vec<Card>> {
        let params = list_params(skip, take);

        let mut current = self
            .inner
            .app
            .msgraph_contact_list(&mut self.inner.session, folder(addressbook_id), &params)
            .map_err(|err| folder_error(addressbook_id, err))?
            .response;

        let mut cards = Vec::new();
        loop {
            cards.extend(
                current
                    .value
                    .into_iter()
                    .map(|contact| into_card(addressbook_id, contact)),
            );

            if holds_window(cards.len(), take) {
                break;
            }

            match current.next_link {
                Some(next) => current = self.inner.page_get(&next, None)?.response,
                None => break,
            }
        }

        Ok(window(cards, 0, take))
    }

    /// Reads the contact `card_id`, projected onto a vCard document
    /// ([`msgraph_contact_held`]).
    pub fn get_card(&mut self, addressbook_id: &str, card_id: &str) -> Result<Card> {
        let MsgraphClient { app, session } = &mut self.inner;
        let expand = Some(MSGRAPH_CONTACT_STASH_EXPAND);
        let contact = app.run(|io| {
            session.run(io, async |http, auth, user_id| {
                let card = (addressbook_id, card_id);
                msgraph_contact_held(http, auth, user_id, card, expand).await
            })
        })?;

        Ok(into_card(addressbook_id, contact))
    }

    /// Creates the vCard as a Graph contact in the folder.
    ///
    /// Graph names the resource, so the returned id is server-assigned.
    pub fn create_card(&mut self, addressbook_id: &str, contents: Vec<u8>) -> Result<String> {
        let vcard = into_vcard_text(contents)?;
        let contact = MsgraphContact::create_from_vcard(&vcard)?;

        let created = self
            .inner
            .app
            .msgraph_contact_create(&mut self.inner.session, folder(addressbook_id), &contact)
            .map_err(|err| folder_error(addressbook_id, err))?
            .response;

        Ok(created.id)
    }

    /// Updates the contact `card_id` from the vCard
    /// ([`msgraph_contact_write`]).
    pub fn update_card(
        &mut self,
        addressbook_id: &str,
        card_id: &str,
        contents: Vec<u8>,
        if_match: Option<&str>,
    ) -> Result<CardUpdateOutcome> {
        let vcard = into_vcard_text(contents)?;
        let vcard = Some(vcard.as_str());

        let MsgraphClient { app, session } = &mut self.inner;
        app.run(|io| {
            session.run(io, async |http, auth, user_id| {
                let card = (addressbook_id, card_id);
                msgraph_contact_write(http, auth, user_id, card, vcard, if_match).await
            })
        })?;

        Ok(CardUpdateOutcome::default())
    }

    /// Deletes the contact `card_id` ([`msgraph_contact_write`]).
    pub fn delete_card(
        &mut self,
        addressbook_id: &str,
        card_id: &str,
        if_match: Option<&str>,
    ) -> Result<()> {
        let MsgraphClient { app, session } = &mut self.inner;
        app.run(|io| {
            session.run(io, async |http, auth, user_id| {
                let card = (addressbook_id, card_id);
                msgraph_contact_write(http, auth, user_id, card, None, if_match).await
            })
        })
    }
}

/// Lists every contact folder of the mailbox of `user_id` as an
/// addressbook, whatever its depth, the default Contacts folder first
/// under the [`CONTACTS_FOLDER`] sentinel id, marked `default`: the folder
/// Graph creates a contact in when none is named.
///
/// The folders are walked breadth first: the top-level ones, then the
/// children of each folder listed in turn, every page of each listing
/// read through its `@odata.nextLink`.
pub(crate) async fn msgraph_folder_walk(
    http: Io<Http>,
    auth: &SecretString,
    user_id: &str,
) -> Result<Vec<Addressbook>> {
    let mut books = vec![contacts_book()];
    let params = MsgraphContactFolderListParams::default();
    let mut parents: VecDeque<Option<String>> = VecDeque::from([None]);

    while let Some(parent) = parents.pop_front() {
        let mut page = match parent {
            None => {
                msgraph_contact_folder_list(http, auth, user_id, &params)
                    .await?
                    .response
            }
            Some(id) => {
                msgraph_contact_child_folder_list(http, auth, user_id, &id, &params)
                    .await
                    .map_err(|err| folder_error(&id, err))?
                    .response
            }
        };

        loop {
            for folder in page.value {
                if let Some(book) = folder_book(folder) {
                    parents.push_back(Some(book.id.clone()));
                    books.push(book);
                }
            }

            match page.next_link {
                Some(next) => page = msgraph_page_get(http, auth, &next, None).await?.response,
                None => break,
            }
        }
    }

    Ok(books)
}

/// Reads the contact `card_id` of the mailbox of `user_id`, `$expand`ing
/// `expand` when given, failing `card-not-found` unless the folder
/// `addressbook_id` holds it ([`holds`]).
///
/// Graph reads a contact by id whatever its folder, so its
/// `parentFolderId` is compared with the folder's id. The default Contacts
/// folder has no id under its sentinel: it is the parent of the folders
/// Graph lists, one of which is read.
pub(crate) async fn msgraph_contact_held(
    http: Io<Http>,
    auth: &SecretString,
    user_id: &str,
    (addressbook_id, card_id): (&str, &str),
    expand: Option<&str>,
) -> Result<MsgraphContact> {
    let contact = msgraph_contact_get(http, auth, user_id, card_id, expand)
        .await
        .map_err(|err| card_error(addressbook_id, card_id, err))?
        .response;
    let parent = contact.parent_folder_id.as_deref();

    let contacts_parent = match folder(addressbook_id) {
        Some(_) => None,
        None => {
            let params = MsgraphContactFolderListParams {
                top: Some(1),
                select: Some("parentFolderId"),
                ..Default::default()
            };
            let folders = msgraph_contact_folder_list(http, auth, user_id, &params)
                .await?
                .response;
            let first = folders.value.into_iter().next();
            first.map(|folder| folder.parent_folder_id)
        }
    };
    let contacts_parent = contacts_parent.as_ref().map(|first| first.as_deref());

    if !holds(addressbook_id, parent, contacts_parent) {
        let cause = anyhow!("Graph files the contact in another folder");
        return Err(error::card_not_found(addressbook_id, card_id, cause));
    }

    Ok(contact)
}

/// Updates the contact `card_id` of the mailbox of `user_id` from the
/// vCard text `vcard`, or deletes it when `vcard` is `None`.
///
/// The contact is read first ([`msgraph_contact_held`]), so one the folder
/// `addressbook_id` does not hold is a card not found there, nothing
/// written. Graph writes are last-write-wins, so `if_match` is compared
/// with the `changeKey` read, a write landing between that read and the
/// write not caught. An update patches the contact read: the changed
/// fields alone, plus nulls for the removed ones.
pub(crate) async fn msgraph_contact_write(
    http: Io<Http>,
    auth: &SecretString,
    user_id: &str,
    (addressbook_id, card_id): (&str, &str),
    vcard: Option<&str>,
    if_match: Option<&str>,
) -> Result<()> {
    let card = (addressbook_id, card_id);
    let expand = vcard.map(|_| MSGRAPH_CONTACT_STASH_EXPAND);
    let base = msgraph_contact_held(http, auth, user_id, card, expand).await?;

    if let Some(expected) = if_match
        && !error::version_matches(base.change_key.as_deref(), expected)
    {
        return Err(error::card_changed(card_id, SERVER));
    }

    match vcard {
        Some(vcard) => {
            let contact = MsgraphContact::update_from_vcard(vcard, &base.to_vcard())?;
            msgraph_contact_update(http, auth, user_id, card_id, &contact)
                .await
                .map_err(|err| card_error(addressbook_id, card_id, err))?;
        }
        None => {
            msgraph_contact_delete(http, auth, user_id, card_id)
                .await
                .map_err(|err| card_error(addressbook_id, card_id, err))?;
        }
    }

    Ok(())
}

/// The server a refused guard names.
const SERVER: &str = "Microsoft Graph";

/// The most contacts one listing request asks Graph for (`$top`).
const PAGE_SIZE: u32 = 100;

/// The default Contacts folder, under its sentinel id, the default address
/// book.
fn contacts_book() -> Addressbook {
    Addressbook {
        id: CONTACTS_FOLDER.to_string(),
        name: "Contacts".to_string(),
        description: None,
        color: None,
        default: true,
    }
}

/// The address book a listed contact folder is, keyed by its id and named
/// by its display name, the id standing in for an empty one; none for a
/// folder naming no id.
fn folder_book(folder: MsgraphContactFolder) -> Option<Addressbook> {
    if folder.id.is_empty() {
        return None;
    }

    let name = match folder.display_name.is_empty() {
        true => folder.id.clone(),
        false => folder.display_name,
    };

    Some(Addressbook {
        name,
        id: folder.id,
        description: None,
        color: None,
        default: false,
    })
}

/// Whether the folder `addressbook_id` holds a contact Graph files under
/// `parent`: a user folder when `parent` is its id; the default Contacts
/// folder when `parent` is the parent of the first folder Graph lists
/// (`contacts_parent`), or whatever it is when Graph lists none.
fn holds(
    addressbook_id: &str,
    parent: Option<&str>,
    contacts_parent: Option<Option<&str>>,
) -> bool {
    match folder(addressbook_id) {
        Some(id) => parent == Some(id),
        None => match contacts_parent {
            Some(first) => parent.is_some() && parent == first,
            None => true,
        },
    }
}

/// The parameters of the first request of a listing of the `take` after
/// the first `skip`: `$skip` past the cards before the window, `$top` the
/// window capped at [`PAGE_SIZE`], the stash expanded.
fn list_params(skip: usize, take: Option<usize>) -> MsgraphContactListParams<'static> {
    let top = take.map_or(PAGE_SIZE, |take| take.min(PAGE_SIZE as usize) as u32);

    MsgraphContactListParams {
        top: Some(top),
        skip: (skip > 0).then(|| u32::try_from(skip).unwrap_or(u32::MAX)),
        expand: Some(MSGRAPH_CONTACT_STASH_EXPAND),
        ..Default::default()
    }
}

/// Whether a listing holding `held` cards holds the window `take`, so it
/// follows no further next link; never for a window without end.
fn holds_window(held: usize, take: Option<usize>) -> bool {
    take.is_some_and(|take| held >= take)
}

/// Maps the sentinel Contacts folder id to the omitted folder segment.
fn folder(addressbook_id: &str) -> Option<&str> {
    (addressbook_id != CONTACTS_FOLDER).then_some(addressbook_id)
}

/// io-msgraph contact to the shared card shape: the projected vCard
/// document as contents, the Graph id as id and the changeKey as ETag.
fn into_card(addressbook_id: &str, contact: MsgraphContact) -> Card {
    let vcard = contact.to_vcard();
    Card {
        id: contact.id,
        addressbook_id: addressbook_id.to_string(),
        etag: contact.change_key,
        contents: vcard.into_bytes(),
    }
}

/// Decodes raw card bytes as UTF-8 vCard text.
fn into_vcard_text(contents: Vec<u8>) -> Result<String> {
    String::from_utf8(contents).map_err(|_| anyhow!("Card contents are not valid UTF-8"))
}

/// The failure of a request on the contact `card_id`, `card-not-found`
/// when Graph holds no such contact.
fn card_error(addressbook_id: &str, card_id: &str, err: MsgraphSendError) -> Error {
    match is_missing(&err) {
        true => error::card_not_found(addressbook_id, card_id, err.into()),
        false => err.into(),
    }
}

/// The failure of a request on the contact folder `id`,
/// `addressbook-not-found` naming it when Graph holds no such folder or
/// the id cannot name one, Graph's answer in `sources`.
fn folder_error(id: &str, err: MsgraphSendError) -> Error {
    match is_missing(&err) {
        true => error::addressbook_not_found(id, err.into()),
        false => err.into(),
    }
}

/// The failure of a contact folder create: `addressbook-duplicate` naming
/// `name` when its parent holds a folder of that name
/// ([`is_folder_taken`]).
fn folder_create_error(name: &str, err: MsgraphSendError) -> Error {
    match is_folder_taken(&err) {
        true => error::addressbook_duplicate(name, err.into()),
        false => err.into(),
    }
}

#[cfg(test)]
mod tests {
    use std::{future::Future, pin::pin};

    use io_free::{
        buffer::ReadBufferNone,
        io::Io,
        pump::{Pump, PumpState},
    };
    use io_http::{
        coroutine::{Http, HttpOutput, HttpYield},
        rfc9110::{request::HttpRequest, response::HttpResponse, status::HttpStatusCode},
    };
    use io_msgraph::v1::{
        rest::users::contact_folders::MsgraphContactFolder,
        send::{MsgraphApiError, MsgraphSendError},
    };
    use pimalaya_cli::error::{code_of, with_code};
    use secrecy::SecretString;
    use serde_json::{Value, json};

    use crate::{
        error::{self, ErrorCode},
        msgraph::backend::{
            CONTACTS_FOLDER, card_error, contacts_book, folder_book, folder_create_error,
            folder_error, holds, holds_window, list_params, msgraph_contact_held,
            msgraph_contact_write, msgraph_folder_walk,
        },
    };

    /// Graph's refusal of a `method` request with `status` and an error
    /// envelope of `code`, as io-msgraph builds it.
    fn refused(method: &str, status: u16, code: &str) -> MsgraphSendError {
        let body = json!({"error": {"code": code, "message": "Refused"}}).to_string();
        let mut err = MsgraphApiError::parse(status, [], body.as_bytes());
        err.method = method.to_owned();
        MsgraphSendError::Api(Box::new(err))
    }

    /// The code a delete of a contact refused with `status` and `code`
    /// prints in its failure object.
    fn delete_code(status: u16, code: &str) -> Option<ErrorCode> {
        let err = card_error(CONTACTS_FOLDER, "AAMk", refused("DELETE", status, code));
        let code = error::code(&err);
        assert_eq!(code_of(&with_code(err, error::code)), code);
        code
    }

    #[test]
    fn a_graph_refusal_carries_its_code() {
        let denied = Some(ErrorCode::PermissionDenied);
        let quota = Some(ErrorCode::QuotaExceeded);

        assert_eq!(delete_code(403, "ErrorAccessDenied"), denied);
        assert_eq!(delete_code(507, "ErrorQuotaExceeded"), quota);
        assert_eq!(delete_code(400, "ErrorQuotaExceeded"), quota);
        assert_eq!(
            delete_code(429, "TooManyRequests"),
            Some(ErrorCode::RateLimited)
        );
        assert_eq!(delete_code(500, "ErrorInternalServerError"), None);
    }

    /// A folder Graph refuses as one of that name existing is
    /// `addressbook-duplicate` naming it, Graph's answer in `sources`.
    #[test]
    fn an_address_book_created_twice_is_a_duplicate() {
        let err = folder_create_error("Work", refused("POST", 409, "ErrorFolderExists"));
        let duplicate = Some(ErrorCode::AddressbookDuplicate);
        assert_eq!(code_of(&err), duplicate, "{err:#}");
        assert_eq!(
            err.to_string(),
            "Cannot create address book `Work`: it exists already"
        );
        assert!(format!("{err:#}").contains("Refused"), "{err:#}");

        let err = folder_create_error("Work", refused("POST", 403, "ErrorAccessDenied"));
        assert_eq!(error::code(&err), Some(ErrorCode::PermissionDenied));
    }

    /// A contact Graph does not hold, or an id that cannot name one, is a
    /// card not found; another 400 is not.
    #[test]
    fn a_missing_contact_is_a_card_not_found() {
        let missing = Some(ErrorCode::CardNotFound);

        assert_eq!(delete_code(404, "ErrorItemNotFound"), missing);
        assert_eq!(delete_code(400, "ErrorInvalidIdMalformed"), missing);
        assert_eq!(delete_code(400, "ErrorInvalidRequest"), None);
    }

    /// A folder Graph does not hold, or an id that cannot name one, fails
    /// `addressbook-not-found` naming it, Graph's answer in `sources`.
    #[test]
    fn an_unknown_folder_is_not_found() {
        let missing = Some(ErrorCode::AddressbookNotFound);

        let err = folder_error("nope", refused("GET", 400, "ErrorInvalidIdMalformed"));
        assert_eq!(code_of(&err), missing, "{err:#}");
        assert_eq!(err.to_string(), "Addressbook `nope` not found");
        assert!(format!("{err:#}").contains("Refused"), "{err:#}");

        let err = folder_error("AAMkF", refused("POST", 404, "ErrorItemNotFound"));
        assert_eq!(code_of(&err), missing, "{err:#}");

        let err = folder_error("AAMkF", refused("DELETE", 403, "ErrorAccessDenied"));
        assert_eq!(error::code(&err), Some(ErrorCode::PermissionDenied));
    }

    /// The default Contacts folder, where Graph adds a contact naming no
    /// folder, is the default address book; the other folders are not,
    /// keyed by their id and named by their display name, the id standing
    /// in for an empty one.
    #[test]
    fn the_contacts_folder_is_the_default() {
        let contacts = contacts_book();
        assert_eq!((&*contacts.id, contacts.default), (CONTACTS_FOLDER, true));

        let folder = |id: &str, name: &str| MsgraphContactFolder {
            id: id.to_owned(),
            display_name: name.to_owned(),
            ..Default::default()
        };
        let book = folder_book(folder("AAMkF", "Friends")).unwrap();
        assert_eq!(
            (&*book.id, &*book.name, book.default),
            ("AAMkF", "Friends", false)
        );
        let book = folder_book(folder("AAMkF", "")).unwrap();
        assert_eq!(book.name, "AAMkF");
        assert!(folder_book(folder("", "Nameless")).is_none());
    }

    /// A page of a long folder asks Graph for that page alone, `$skip`
    /// past the cards before it and `$top` the page, capped, and follows a
    /// short answer's next link only until it holds it.
    #[test]
    fn a_page_reads_only_the_pages_it_needs() {
        let params = list_params(0, Some(3));
        assert_eq!((params.top, params.skip), (Some(3), None));
        let params = list_params(4, Some(3));
        assert_eq!((params.top, params.skip), (Some(3), Some(4)));
        let params = list_params(0, None);
        assert_eq!((params.top, params.skip), (Some(100), None));
        let params = list_params(0, Some(500));
        assert_eq!(params.top, Some(100));

        assert!(!holds_window(2, Some(3)));
        assert!(holds_window(4, Some(3)));
        assert!(!holds_window(usize::MAX, None));
    }

    /// The folder `addressbook_id` holds a contact filed under its id; the
    /// default Contacts folder one filed under the parent of the folders
    /// Graph lists, or any when it lists none.
    #[test]
    fn a_folder_holds_the_contacts_filed_under_it() {
        assert!(holds("AAMkF", Some("AAMkF"), None));
        assert!(!holds("AAMkF", Some("AAMkG"), None));
        assert!(holds(CONTACTS_FOLDER, Some("AAMkC"), Some(Some("AAMkC"))));
        assert!(!holds(CONTACTS_FOLDER, Some("AAMkF"), Some(Some("AAMkC"))));
        assert!(!holds(CONTACTS_FOLDER, None, Some(None)));
        assert!(holds(CONTACTS_FOLDER, Some("AAMkF"), None));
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

    /// An answer of `status` carrying `body`.
    fn response(status: u16, body: &Value) -> HttpResponse {
        let body = match body {
            Value::Null => Vec::new(),
            body => body.to_string().into_bytes(),
        };

        HttpResponse {
            status: HttpStatusCode(status),
            version: String::from("HTTP/1.1"),
            headers: vec![(
                String::from("content-type"),
                String::from("application/json"),
            )],
            body,
        }
    }

    /// The method of each request, in order.
    fn methods(sent: &[HttpRequest]) -> Vec<String> {
        sent.iter()
            .map(|request| request.method.to_string())
            .collect()
    }

    /// The user folder the guard tests address, holding the contact `AAMk`.
    const FOLDER: &str = "AAMkF";

    const CARD: &str = "BEGIN:VCARD\r\nVERSION:4.0\r\nFN:Ada Byron\r\nEND:VCARD\r\n";

    /// The contact `AAMk` filed in the folder `parent`.
    fn contact_in(parent: &str) -> HttpResponse {
        let body = json!({
            "id": "AAMk", "changeKey": "k1", "displayName": "Ada", "parentFolderId": parent,
        });
        response(200, &body)
    }

    /// The answer of Graph to `write`: the contact a `PATCH` gives back,
    /// nothing for a `DELETE`.
    fn done(write: &str) -> HttpResponse {
        match write {
            "PATCH" => response(200, &json!({"id": "AAMk", "changeKey": "k2"})),
            _ => response(204, &Value::Null),
        }
    }

    /// An update or a delete `--if-match` guards is compared with the
    /// `changeKey` of the contact it reads first: a stale one is refused
    /// `precondition-failed` before the write, the one read lets it
    /// through, quoted or not, no request added.
    #[test]
    fn an_update_is_guarded_by_the_change_key_it_reads() {
        let auth = SecretString::from("Bearer token");
        let http = Io::<Http>::new();
        let card = (FOLDER, "AAMk");

        for (vcard, write) in [(Some(CARD), "PATCH"), (None, "DELETE")] {
            let stale = msgraph_contact_write(http, &auth, "me", card, vcard, Some("k0"));
            let (written, sent) = drive(stale, vec![contact_in(FOLDER)]);
            let err = written.unwrap_err();
            assert_eq!(code_of(&err), Some(ErrorCode::PreconditionFailed));
            assert!(
                err.to_string().contains("changed on Microsoft Graph"),
                "{err}"
            );
            assert_eq!(methods(&sent), ["GET"], "{write}");

            for guard in [Some("\"k1\""), Some("k1"), None] {
                let fresh = msgraph_contact_write(http, &auth, "me", card, vcard, guard);
                let (written, sent) = drive(fresh, vec![contact_in(FOLDER), done(write)]);
                written.unwrap();
                assert_eq!(methods(&sent), ["GET", write], "{guard:?}");
            }
        }
    }

    /// A delete reads the contact first, refusing a stale `changeKey` an
    /// `--if-match` names before the `DELETE`, and reads it without the
    /// stash an update expands.
    #[test]
    fn a_delete_is_guarded_by_the_change_key_it_reads_first() {
        let auth = SecretString::from("Bearer token");
        let http = Io::<Http>::new();
        let card = (FOLDER, "AAMk");

        let delete = msgraph_contact_write(http, &auth, "me", card, None, Some("k0"));
        let (deleted, sent) = drive(delete, vec![contact_in(FOLDER)]);
        assert!(deleted.is_err());
        assert_eq!(methods(&sent), ["GET"]);
        assert!(
            sent[0]
                .url
                .query()
                .is_none_or(|query| !query.contains("expand"))
        );

        let update = msgraph_contact_write(http, &auth, "me", card, Some(CARD), Some("k0"));
        let (_, sent) = drive(update, vec![contact_in(FOLDER)]);
        assert!(
            sent[0]
                .url
                .query()
                .is_some_and(|query| query.contains("expand"))
        );
    }

    /// A contact Graph holds outside the named folder is a card not found
    /// there, whether that folder is a user folder or the default Contacts
    /// one: a read does not give it under that folder, an update and a
    /// delete send no `PATCH` nor `DELETE`. The default folder is told by
    /// a second `GET`, of the folders Graph lists.
    #[test]
    fn a_contact_of_another_folder_is_not_found() {
        let auth = SecretString::from("Bearer token");
        let http = Io::<Http>::new();
        let missing = Some(ErrorCode::CardNotFound);
        let folders = || {
            response(
                200,
                &json!({"value": [{"id": "AAMkF", "parentFolderId": "AAMkC"}]}),
            )
        };

        for (book, parent) in [("AAMkF", "AAMkG"), (CONTACTS_FOLDER, "AAMkF")] {
            let card = (book, "AAMk");
            let replies = || match book {
                CONTACTS_FOLDER => vec![contact_in(parent), folders()],
                _ => vec![contact_in(parent)],
            };

            let read = msgraph_contact_held(http, &auth, "me", card, None);
            let (read, _) = drive(read, replies());
            let err = read.unwrap_err();
            assert_eq!(code_of(&err), missing, "{book}: {err:#}");
            assert_eq!(
                err.to_string(),
                format!("Card `AAMk` not found in address book `{book}`")
            );

            for vcard in [Some(CARD), None] {
                let write = msgraph_contact_write(http, &auth, "me", card, vcard, None);
                let (written, sent) = drive(write, replies());
                let err = written.unwrap_err();
                assert_eq!(code_of(&err), missing, "{book}: {err:#}");
                assert!(
                    methods(&sent).iter().all(|method| method == "GET"),
                    "{book}"
                );
            }
        }

        let card = (CONTACTS_FOLDER, "AAMk");
        let read = msgraph_contact_held(http, &auth, "me", card, None);
        let (read, sent) = drive(read, vec![contact_in("AAMkC"), folders()]);
        read.unwrap();
        assert_eq!(methods(&sent), ["GET", "GET"]);

        let none = response(200, &json!({"value": []}));
        let read = msgraph_contact_held(http, &auth, "me", card, None);
        drive(read, vec![contact_in("AAMkC"), none]).0.unwrap();

        let read = msgraph_contact_held(http, &auth, "me", ("AAMkF", "AAMk"), None);
        let (read, sent) = drive(read, vec![contact_in("AAMkF")]);
        read.unwrap();
        assert_eq!(methods(&sent), ["GET"]);
    }

    /// A page of Graph contact folders, `(id, displayName)` each, its
    /// `@odata.nextLink` set when `next` names one.
    fn folder_page(folders: &[(&str, &str)], next: Option<&str>) -> HttpResponse {
        let value: Vec<_> = folders
            .iter()
            .map(|(id, name)| json!({"id": id, "displayName": name}))
            .collect();
        let mut body = json!({"value": value});
        if let Some(next) = next {
            body["@odata.nextLink"] = json!(next);
        }
        response(200, &body)
    }

    /// Every contact folder is an address book whatever its depth: each
    /// folder's children are listed in turn, breadth first, every page of
    /// each listing read, a child keyed by its id and named by its display
    /// name, the default Contacts folder first.
    #[test]
    fn every_folder_depth_is_listed() {
        let next = "https://graph.microsoft.com/v1.0/me/contactFolders/AAMkW/childFolders?$skip=1";
        let replies = vec![
            folder_page(&[("AAMkW", "Work"), ("AAMkF", "Friends")], None),
            folder_page(&[("AAMkP", "Projects")], Some(next)),
            folder_page(&[("AAMkC", "Clients")], None),
            folder_page(&[], None),
            folder_page(&[("AAMkY", "2026")], None),
            folder_page(&[], None),
            folder_page(&[], None),
        ];
        let auth = SecretString::from("Bearer token");
        let walk = msgraph_folder_walk(Io::<Http>::new(), &auth, "me");
        let (books, sent) = drive(walk, replies);

        let books: Vec<_> = books
            .unwrap()
            .into_iter()
            .map(|book| (book.id, book.name, book.default))
            .collect();
        let book = |id: &str, name: &str, default| (id.to_owned(), name.to_owned(), default);
        assert_eq!(
            books,
            [
                book(CONTACTS_FOLDER, "Contacts", true),
                book("AAMkW", "Work", false),
                book("AAMkF", "Friends", false),
                book("AAMkP", "Projects", false),
                book("AAMkC", "Clients", false),
                book("AAMkY", "2026", false),
            ]
        );

        let paths: Vec<_> = sent.iter().map(|request| request.url.path()).collect();
        assert_eq!(
            paths,
            [
                "/v1.0/me/contactFolders",
                "/v1.0/me/contactFolders/AAMkW/childFolders",
                "/v1.0/me/contactFolders/AAMkW/childFolders",
                "/v1.0/me/contactFolders/AAMkF/childFolders",
                "/v1.0/me/contactFolders/AAMkP/childFolders",
                "/v1.0/me/contactFolders/AAMkC/childFolders",
                "/v1.0/me/contactFolders/AAMkY/childFolders",
            ]
        );
        assert_eq!(sent[2].url.query(), Some("$skip=1"));
    }
}
