//! # JMAP backend
//!
//! The JMAP arm of the unified-API client: maps the unified addressbook
//! and card operations onto io-jmap calls (RFC 9610), converting
//! ContactCards to vCard documents through [`project`].
//!
//! JMAP AddressBooks are the addressbooks; ContactCards are
//! account-level with m:n memberships, so each listing queries the
//! requested AddressBook. A ContactCard write takes no If-Match
//! equivalent (last-write-wins), so `--if-match` is compared with the hash
//! of the card read just before the write: the update reads the card as
//! its patch base anyway, the delete reads it first. Each read checks the
//! card's `addressBookIds`, so a read, an update or a delete acts only on a
//! card the named AddressBook holds.

use std::collections::BTreeMap;

use anyhow::{Error, Result, anyhow, bail};
use base64_codec::codec::Base64Codec;
use io_free::{io::Io, run::Run};
use io_http::coroutine::Http;
use io_jmap::{
    client::{JmapRun, error::JmapClientError},
    rfc8620::session::JmapSession,
    rfc9610::{
        JMAP_CONTACTS_CAPABILITY,
        address_book::{
            JmapAddressBook,
            get::{JmapAddressBookGetOptions, jmap_address_book_get},
            set::{JmapAddressBookCreate, JmapAddressBookSetArgs, JmapAddressBookUpdate},
        },
        contact_card::{
            JmapContactCard,
            get::{JmapContactCardGetOptions, JmapContactCardGetOutput, jmap_contact_card_get},
            query::{
                JmapContactCardFilter, JmapContactCardQueryOptions, JmapContactCardQueryOutput,
                jmap_contact_card_query,
            },
            set::{
                JmapContactCardPatch, JmapContactCardSetArgs, JmapContactCardSetItemError,
                jmap_contact_card_set,
            },
        },
    },
};
use pimalaya_cli::error::CodedError;
use pimalaya_config::secret::SecretResolver;
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Map, Value};

use crate::{
    app::App,
    config::{JmapAuthConfig, JmapConfig},
    error::{self, ErrorCode},
    jmap::{
        client::JmapClient,
        error::{JmapSetError, format_set_error, set_error, set_error_message},
        project,
    },
    shared::{
        addressbook::{Addressbook, AddressbookDiff},
        card::{Card, CardUpdateOutcome},
        client::CardWindow,
    },
};

/// The unified-API backend, over an io-jmap client with a live session.
pub struct JmapBackend {
    pub inner: JmapClient,
}

impl JmapBackend {
    /// Establishes the JMAP session from the account's `[jmap]` block.
    ///
    /// The credential is resolved through `resolver`, so an account naming
    /// one credential command from several of its backends spawns it once.
    pub fn new(config: JmapConfig, resolver: &mut SecretResolver) -> Result<Self> {
        let inner = JmapClient::open(config, resolver)?;
        Ok(Self { inner })
    }

    /// Lists the account's AddressBooks (RFC 9610 §2.1).
    pub fn list_addressbooks(&mut self) -> Result<Vec<Addressbook>> {
        let out = self
            .inner
            .app
            .jmap_address_book_get(&mut self.inner.state, JmapAddressBookGetOptions::default())?;

        Ok(out
            .address_books
            .into_iter()
            .map(into_addressbook)
            .collect())
    }

    /// Creates an AddressBook and returns its server-assigned id; refused
    /// before any request when the account may not create one.
    ///
    /// JMAP AddressBooks carry no color, so passing one bails.
    pub fn create_addressbook(
        &mut self,
        name: &str,
        description: Option<&str>,
        color: Option<&str>,
    ) -> Result<String> {
        if color.is_some() {
            bail!("JMAP AddressBooks do not support color");
        }

        let session = self.inner.state.session.as_deref();

        if session.and_then(may_create_addressbook) == Some(false) {
            let message = "The JMAP account may not create address books (`mayCreateAddressBook`)";
            return Err(CodedError::new(ErrorCode::PermissionDenied, message).into());
        }

        let create = BTreeMap::from([(
            "c0".to_string(),
            JmapAddressBookCreate {
                name: Some(name.to_string()),
                description: description.map(str::to_string),
                ..Default::default()
            },
        )]);
        let args = JmapAddressBookSetArgs {
            create: Some(create),
            ..Default::default()
        };
        let out = self
            .inner
            .app
            .jmap_address_book_set(&mut self.inner.state, args)?;

        if let Some(err) = out.not_created.into_values().next() {
            return Err(set_error("JMAP AddressBook create rejected", &err));
        }

        out.created
            .into_values()
            .next()
            .and_then(|created| created.id)
            .ok_or_else(|| anyhow!("JMAP create response is missing the AddressBook id"))
    }

    /// Applies `patch` to the AddressBook identified by `id`.
    ///
    /// JMAP AddressBooks carry no color, so patching one bails.
    pub fn update_addressbook(&mut self, id: &str, patch: AddressbookDiff) -> Result<()> {
        if patch.color.is_some() {
            bail!("JMAP AddressBooks do not support color");
        }

        let update = BTreeMap::from([(
            id.to_string(),
            JmapAddressBookUpdate {
                name: patch.name,
                description: patch.description,
                ..Default::default()
            },
        )]);
        let args = JmapAddressBookSetArgs {
            update: Some(update),
            ..Default::default()
        };
        let out = self
            .inner
            .app
            .jmap_address_book_set(&mut self.inner.state, args)?;

        if let Some(err) = out.not_updated.into_values().next() {
            return Err(set_error("JMAP AddressBook update rejected", &err));
        }

        Ok(())
    }

    /// Destroys the AddressBook with its exclusive cards (RFC 9610 §2.3).
    pub fn delete_addressbook(&mut self, id: &str) -> Result<()> {
        let args = JmapAddressBookSetArgs {
            destroy: Some(vec![id.to_string()]),
            on_destroy_remove_contents: Some(true),
            ..Default::default()
        };
        let out = self
            .inner
            .app
            .jmap_address_book_set(&mut self.inner.state, args)?;

        if let Some(err) = out.not_destroyed.into_values().next() {
            return Err(set_error("JMAP AddressBook destroy rejected", &err));
        }

        Ok(())
    }

    /// Lists the AddressBook's cards as vCard documents, the `take` after
    /// the first `skip`.
    ///
    /// The query asks for that window alone, in chunks no wider than the
    /// session's `maxObjectsInGet` ([`query_window`]), the chained
    /// `ContactCard/get` fetching what the query found, until
    /// [`query_done`]. A card that does not convert to a vCard is left out,
    /// an entry naming it instead, on the page holding it. The first query
    /// is checked against the address books ([`jmap_card_query`]).
    pub fn list_cards(
        &mut self,
        addressbook_id: &str,
        skip: usize,
        take: Option<usize>,
    ) -> Result<CardWindow> {
        let max_get = self
            .inner
            .state
            .session
            .as_ref()
            .and_then(|session| session.core_capability().max_objects_in_get)
            .filter(|max| *max > 0);
        let mut places = Vec::new();

        loop {
            let (position, limit) = query_window(skip, take, max_get, places.len());
            let opts = query_options(addressbook_id, position, limit);
            let first = places.is_empty();
            let out = self.run(async |http, session, auth| {
                jmap_card_query(http, session, auth, addressbook_id, opts, first).await
            })?;

            let listed = (out.cards.len() + out.not_found.len()) as u64;
            places.extend(out.cards.into_iter().map(Some));
            places.extend(out.not_found.iter().map(|_| None));

            if query_done(skip, take, places.len(), listed, limit, out.total) {
                break;
            }
        }

        Ok(project_cards(addressbook_id, places, take))
    }

    /// Runs `coroutine`, lent the session and the credential, inside the
    /// HTTP layer of the state.
    fn run<T>(
        &mut self,
        coroutine: impl AsyncFnOnce(Io<Http>, &JmapSession, &SecretString) -> Result<T>,
    ) -> Result<T> {
        let JmapClient { app, state } = &mut self.inner;
        let (session, auth) = state.context()?;
        let coroutine =
            async { Ok::<_, JmapClientError>(coroutine(Io::new(), &session, &auth).await) };
        app.run(|io| state.run(io, coroutine))?
    }

    /// Reads the ContactCard `card_id`, converted to a vCard document
    /// ([`jmap_card_held`]).
    pub fn get_card(&mut self, addressbook_id: &str, card_id: &str) -> Result<Card> {
        let card = self.run(async |http, session, auth| {
            jmap_card_held(http, session, auth, addressbook_id, card_id, None).await
        })?;
        project::to_card(addressbook_id, card).map_err(Error::msg)
    }

    /// Creates the vCard as a ContactCard, returning the id the server
    /// minted ([`jmap_card_create`]).
    pub fn create_card(&mut self, addressbook_id: &str, contents: Vec<u8>) -> Result<String> {
        let vcard = into_vcard_text(contents)?;
        let card = project::to_jscontact(&vcard).map_err(Error::msg)?;
        let unmapped = unmapped_properties(card.get("vCardProps"));

        self.run(async |http, session, auth| {
            jmap_card_create(http, session, auth, addressbook_id, card, &unmapped).await
        })
    }

    /// Updates the ContactCard `card_id` from the vCard
    /// ([`jmap_card_write`]).
    pub fn update_card(
        &mut self,
        addressbook_id: &str,
        card_id: &str,
        contents: Vec<u8>,
        if_match: Option<&str>,
    ) -> Result<CardUpdateOutcome> {
        let vcard = into_vcard_text(contents)?;
        let vcard = Some(vcard.as_str());

        self.run(async |http, session, auth| {
            jmap_card_write(
                http,
                session,
                auth,
                addressbook_id,
                card_id,
                vcard,
                if_match,
            )
            .await
        })?;

        Ok(CardUpdateOutcome::default())
    }

    /// Destroys the ContactCard `card_id` ([`jmap_card_write`]).
    pub fn delete_card(
        &mut self,
        addressbook_id: &str,
        card_id: &str,
        if_match: Option<&str>,
    ) -> Result<()> {
        self.run(async |http, session, auth| {
            jmap_card_write(http, session, auth, addressbook_id, card_id, None, if_match).await
        })
    }
}

/// Queries the cards of the AddressBook `addressbook_id` as `opts` asks,
/// with the chained `ContactCard/get`.
///
/// The `first` query of a listing that fails or finds nothing
/// ([`needs_book_check`]) is checked against the address books, one
/// `AddressBook/get`, so an unknown one fails `addressbook-not-found`
/// naming it ([`unknown_book`]) rather than reading as empty or as the
/// server's refusal of the filter.
pub(crate) async fn jmap_card_query(
    http: Io<Http>,
    session: &JmapSession,
    auth: &SecretString,
    addressbook_id: &str,
    opts: JmapContactCardQueryOptions,
    first: bool,
) -> Result<JmapContactCardQueryOutput> {
    let queried = jmap_contact_card_query(http, session, auth, opts)
        .await
        .map_err(JmapClientError::from);

    if !needs_book_check(first, &queried) {
        return Ok(queried?);
    }

    match jmap_addressbook_held(http, session, auth, addressbook_id).await? {
        true => Ok(queried?),
        false => Err(unknown_book(addressbook_id, queried)),
    }
}

/// Whether the account holds the AddressBook `id`, read by one
/// `AddressBook/get` of it.
pub(crate) async fn jmap_addressbook_held(
    http: Io<Http>,
    session: &JmapSession,
    auth: &SecretString,
    id: &str,
) -> Result<bool, JmapClientError> {
    let opts = JmapAddressBookGetOptions {
        ids: Some(vec![id.to_string()]),
        ..Default::default()
    };
    let out = jmap_address_book_get(http, session, auth, opts).await?;

    Ok(out
        .address_books
        .iter()
        .any(|book| book.id.as_deref() == Some(id)))
}

/// Reads the ContactCard `card_id`, its `properties` alone when given,
/// failing `card-not-found` unless the AddressBook `addressbook_id` holds
/// it ([`held`]).
pub(crate) async fn jmap_card_held(
    http: Io<Http>,
    session: &JmapSession,
    auth: &SecretString,
    addressbook_id: &str,
    card_id: &str,
    properties: Option<Vec<String>>,
) -> Result<JmapContactCard> {
    let opts = JmapContactCardGetOptions {
        ids: Some(vec![card_id.to_string()]),
        properties,
    };
    let out = jmap_contact_card_get(http, session, auth, opts)
        .await
        .map_err(JmapClientError::from)?;

    held(addressbook_id, card_id, out)
}

/// Creates `card` as a ContactCard of the AddressBook `addressbook_id`,
/// returning the id the server minted.
///
/// A create refused with no code of its own, or `notFound`
/// ([`asks_book_check`]), is checked against the address books, one
/// `AddressBook/get`, so a card added to an unknown one fails
/// `addressbook-not-found` naming it ([`create_refusal`]), the server's
/// refusal in `sources`, the properties `unmapped` named in its hint.
pub(crate) async fn jmap_card_create(
    http: Io<Http>,
    session: &JmapSession,
    auth: &SecretString,
    addressbook_id: &str,
    card: Map<String, Value>,
    unmapped: &[String],
) -> Result<String> {
    let create = BTreeMap::from([(
        "c0".to_string(),
        JmapContactCard {
            id: None,
            address_book_ids: BTreeMap::from([(addressbook_id.to_string(), true)]),
            card,
        },
    )]);
    let args = JmapContactCardSetArgs {
        create: Some(create),
        ..Default::default()
    };
    let out = jmap_contact_card_set(http, session, auth, args)
        .await
        .map_err(JmapClientError::from)?;

    if let Some(err) = out.not_created.into_values().next() {
        let held = match asks_book_check(&err) {
            true => jmap_addressbook_held(http, session, auth, addressbook_id).await?,
            false => true,
        };

        return Err(create_refusal(addressbook_id, &err, unmapped, held));
    }

    out.created
        .into_values()
        .next()
        .and_then(|created| created.id)
        .ok_or_else(|| anyhow!("JMAP create response is missing the card id"))
}

/// Updates the ContactCard `card_id` from the vCard text `vcard`, or
/// destroys it when `vcard` is `None`.
///
/// The card is read first ([`jmap_card_held`]), so one the AddressBook
/// `addressbook_id` does not hold is a card not found there, nothing
/// written; a destroy without `if_match` reads its `addressBookIds` alone.
/// JMAP has no If-Match guard (writes are last-write-wins), so `if_match`
/// is compared with the hash of the card read, a write landing between
/// that read and the set not caught. An update patches the card read: the
/// changed properties alone, plus nulls for the removed ones.
pub(crate) async fn jmap_card_write(
    http: Io<Http>,
    session: &JmapSession,
    auth: &SecretString,
    addressbook_id: &str,
    card_id: &str,
    vcard: Option<&str>,
    if_match: Option<&str>,
) -> Result<()> {
    let base = match (vcard, if_match) {
        (None, None) => {
            let properties = vec!["addressBookIds".to_string()];
            let properties = Some(properties);
            jmap_card_held(http, session, auth, addressbook_id, card_id, properties).await?;
            None
        }
        _ => {
            let card = jmap_card_held(http, session, auth, addressbook_id, card_id, None).await?;
            let base = project::to_card(addressbook_id, card).map_err(Error::msg)?;

            if let Some(expected) = if_match
                && !error::version_matches(base.etag.as_deref(), expected)
            {
                return Err(error::card_changed(card_id, SERVER));
            }

            Some(base)
        }
    };

    let Some(vcard) = vcard else {
        let args = JmapContactCardSetArgs {
            destroy: Some(vec![card_id.to_string()]),
            ..Default::default()
        };
        let out = jmap_contact_card_set(http, session, auth, args)
            .await
            .map_err(JmapClientError::from)?;

        if let Some(err) = out.not_destroyed.into_values().next() {
            let refusal = set_error("JMAP ContactCard destroy rejected", &err);
            return Err(card_refusal(addressbook_id, card_id, &err, refusal));
        }

        return Ok(());
    };

    let base_vcard = into_vcard_text(base.map(|base| base.contents).unwrap_or_default())?;
    let patch = project::to_patch(vcard, Some(&base_vcard)).map_err(Error::msg)?;
    let unmapped = unmapped_properties(patch.get("vCardProps"));

    let update = BTreeMap::from([(card_id.to_string(), JmapContactCardPatch(patch))]);
    let args = JmapContactCardSetArgs {
        update: Some(update),
        ..Default::default()
    };
    let out = jmap_contact_card_set(http, session, auth, args)
        .await
        .map_err(JmapClientError::from)?;

    if let Some(err) = out.not_updated.into_values().next() {
        let refusal = card_write_error("update", &err, &unmapped);
        return Err(card_refusal(addressbook_id, card_id, &err, refusal));
    }

    Ok(())
}

/// The query of the cards of `addressbook_id` from `position`, `limit` at
/// most.
fn query_options(
    addressbook_id: &str,
    position: u64,
    limit: Option<u64>,
) -> JmapContactCardQueryOptions {
    JmapContactCardQueryOptions {
        filter: Some(JmapContactCardFilter {
            in_address_book: Some(addressbook_id.to_string()),
            ..Default::default()
        }),
        position: Some(position),
        limit,
        ..Default::default()
    }
}

/// The position and the limit of the next query of a listing of the
/// `take` after the first `skip`, holding `held` cards already: from where
/// the last one stopped, no more than the window has left nor than the
/// session's `maxObjectsInGet` (`max_get`) allows.
fn query_window(
    skip: usize,
    take: Option<usize>,
    max_get: Option<u64>,
    held: usize,
) -> (u64, Option<u64>) {
    let left = take.map(|take| take.saturating_sub(held) as u64);
    let limit = match (left, max_get) {
        (Some(left), Some(max)) => Some(left.min(max)),
        (left, max) => left.or(max),
    };

    ((skip + held) as u64, limit)
}

/// Whether a listing of the `take` after the first `skip` stops, holding
/// `held` cards once a query asking `limit` listed `listed` of a `total`:
/// on a query listing nothing or the window full; else while `total` says
/// more follow, or, giving none, while the server answered every card
/// asked.
fn query_done(
    skip: usize,
    take: Option<usize>,
    held: usize,
    listed: u64,
    limit: Option<u64>,
    total: Option<u64>,
) -> bool {
    listed == 0
        || take.is_some_and(|take| held >= take)
        || match total {
            Some(total) => (skip + held) as u64 >= total,
            None => limit.is_none_or(|limit| listed < limit),
        }
}

/// Whether the `first` query of a listing, answered `queried`, is checked
/// against the address books: when it failed or found no card.
fn needs_book_check<T>(first: bool, queried: &Result<JmapContactCardQueryOutput, T>) -> bool {
    first && !matches!(queried, Ok(out) if !out.cards.is_empty())
}

/// The failure of a listing of the AddressBook `id` the account does not
/// hold: `addressbook-not-found` naming it, the refusal of its query, if
/// any, as its cause.
fn unknown_book<T>(id: &str, queried: Result<T, JmapClientError>) -> Error {
    match queried {
        Ok(_) => {
            let cause = anyhow!("JMAP AddressBook/get answered the id as `notFound`");
            error::addressbook_not_found(id, cause)
        }
        Err(err) => error::addressbook_not_found(id, err.into()),
    }
}

/// The card `card_id` a `ContactCard/get` answered `out`, failing
/// `card-not-found` when it answered none, or one the AddressBook
/// `addressbook_id` does not hold per its `addressBookIds`.
fn held(
    addressbook_id: &str,
    card_id: &str,
    out: JmapContactCardGetOutput,
) -> Result<JmapContactCard> {
    let card = out.cards.into_iter().next().ok_or_else(|| {
        let cause = anyhow!("JMAP ContactCard/get answered the id as `notFound`");
        error::card_not_found(addressbook_id, card_id, cause)
    })?;

    if card.address_book_ids.get(addressbook_id) != Some(&true) {
        let cause = anyhow!("JMAP ContactCard is not in the AddressBook");
        return Err(error::card_not_found(addressbook_id, card_id, cause));
    }

    Ok(card)
}

/// Whether a create refused with `err` is checked against the address
/// books: when it carries no code of its own, or `notFound`.
fn asks_book_check(err: &JmapContactCardSetItemError) -> bool {
    matches!(err.code(), None | Some(ErrorCode::CardNotFound))
}

/// The failure of a create into the AddressBook `addressbook_id` refused
/// with `err` ([`card_write_error`], the properties `unmapped` named in its
/// hint): `addressbook-not-found` naming the book unless the account
/// `held` it, the refusal as its cause.
fn create_refusal(
    addressbook_id: &str,
    err: &JmapContactCardSetItemError,
    unmapped: &[String],
    held: bool,
) -> Error {
    let refusal = card_write_error("create", err, unmapped);

    match held {
        true => refusal,
        false => error::addressbook_not_found(addressbook_id, refusal),
    }
}

/// Whether the account of `session` may create AddressBooks, as its
/// contacts capability states (RFC 9610 §1.4.1), `None` when it states
/// nothing.
fn may_create_addressbook(session: &JmapSession) -> Option<bool> {
    let account = session.account_for(JMAP_CONTACTS_CAPABILITY).ok()?;
    let capabilities = &session.accounts.get(account)?.account_capabilities;
    let contacts = capabilities.get(JMAP_CONTACTS_CAPABILITY)?;
    contacts.get("mayCreateAddressBook")?.as_bool()
}

/// The refusal of a write on the card `card_id`, worded `refusal`: a
/// `notFound` is a card not found, the server's answer in `sources`.
fn card_refusal(
    addressbook_id: &str,
    card_id: &str,
    err: &JmapContactCardSetItemError,
    refusal: Error,
) -> Error {
    match err.code() {
        Some(ErrorCode::CardNotFound) => error::card_not_found(addressbook_id, card_id, refusal),
        _ => refusal,
    }
}

/// The server a refused guard names.
const SERVER: &str = "the JMAP server";

/// Renders a [`JmapAuthConfig`] as the `Authorization` header value.
///
/// The credential goes through `resolver`, its command run on `app`, so a
/// command it already spawned for this account is not run again.
pub fn jmap_http_auth(
    config: JmapAuthConfig,
    app: &mut App<'static>,
    resolver: &mut SecretResolver,
) -> Result<SecretString> {
    match config {
        JmapAuthConfig::Header(header) => Ok(app.run(|io| resolver.resolve(io, &header))?),
        JmapAuthConfig::Bearer { token } => {
            let token = app.run(|io| resolver.resolve(io, &token))?;
            Ok(format!("Bearer {}", token.expose_secret()).into())
        }
        JmapAuthConfig::Basic { username, password } => {
            let password = app.run(|io| resolver.resolve(io, &password))?;
            let creds = format!("{}:{}", username, password.expose_secret());
            let mut encoded = Vec::new();
            Base64Codec::default().encode_vec(creds.as_bytes(), &mut encoded);
            // NOTE: the base64 alphabet is ASCII, so this never falls back.
            let encoded = String::from_utf8(encoded).unwrap_or_default();
            Ok(format!("Basic {encoded}").into())
        }
    }
}

/// The queried `places` as vCard documents of `addressbook_id`, beside an
/// entry for each card that does not convert, `None` standing for a card
/// the query found and the get did not.
///
/// Every place holds one card of the window, so the page counts it: a
/// card that does not convert, or that the get did not find, holds it
/// with a [`placeholder`], as does the card past a page of `take` minus
/// one, which only tells that another follows and is never converted.
fn project_cards(
    addressbook_id: &str,
    places: Vec<Option<JmapContactCard>>,
    take: Option<usize>,
) -> CardWindow {
    let mut cards = Vec::new();
    let mut errors = Vec::new();

    for (index, place) in places.into_iter().enumerate() {
        let Some(card) = place else {
            cards.push(placeholder(addressbook_id, None));
            continue;
        };
        let id = card.id.clone();

        if take.is_some_and(|take| index + 1 >= take) {
            cards.push(placeholder(addressbook_id, id));
            continue;
        }

        match project::to_card(addressbook_id, card) {
            Ok(card) => cards.push(card),
            Err(err) => {
                let err =
                    Error::msg(err).context("Cannot convert the JMAP contact card to a vCard");
                errors.push(error::unreadable_card(id.as_deref(), err));
                cards.push(placeholder(addressbook_id, id));
            }
        }
    }

    CardWindow { cards, errors }
}

/// The card holding the place of one the page leaves out: its `id`,
/// empty when it has none, and no contents.
fn placeholder(addressbook_id: &str, id: Option<String>) -> Card {
    Card {
        id: id.unwrap_or_default(),
        addressbook_id: addressbook_id.to_string(),
        etag: None,
        contents: Vec::new(),
    }
}

/// Maps a [`JmapAddressBook`] to the shared shape, id as name fallback.
fn into_addressbook(book: JmapAddressBook) -> Addressbook {
    let id = book.id.unwrap_or_default();
    let name = book.name.filter(|name| !name.is_empty());

    Addressbook {
        name: name.unwrap_or_else(|| id.clone()),
        id,
        description: book.description,
        color: None,
        default: book.is_default,
    }
}

/// Decodes raw card bytes as UTF-8 vCard text.
fn into_vcard_text(contents: Vec<u8>) -> Result<String> {
    String::from_utf8(contents).map_err(|_| anyhow!("Card contents are not valid UTF-8"))
}

/// The vCard property names carried by a JSContact `vCardProps` member.
///
/// That member holds each unmappable property in jCard syntax (RFC 9555
/// §2.15), the name being the first element of its array.
fn unmapped_properties(vcard_props: Option<&Value>) -> Vec<String> {
    let Some(Value::Array(props)) = vcard_props else {
        return Vec::new();
    };

    props
        .iter()
        .filter_map(|prop| prop.get(0)?.as_str())
        .map(|name| name.to_uppercase())
        .collect()
}

/// A rejected card write, rendered as prose and coded by its type.
///
/// A vCard property JSContact cannot model travels in the standard
/// `vCardProps` member, which some servers (Fastmail) refuse outright,
/// taking the whole write down with it. The server error only points at
/// `vCardProps`, so the hint names the properties that landed there:
/// they are what has to go for the write to pass.
fn card_write_error(verb: &str, err: &JmapContactCardSetItemError, unmapped: &[String]) -> Error {
    let msg = format!("JMAP ContactCard {verb} rejected{}", format_set_error(err));

    if !err.properties().iter().any(|prop| prop == "vCardProps") {
        return set_error_message(msg, err);
    }

    let hint = "This server refuses the standard `vCardProps` member, where a vCard property JSContact cannot model is preserved";
    let msg = match unmapped {
        [] => format!("{msg}. {hint}"),
        names => format!(
            "{msg}. {hint}; the card carries {}, which JMAP has no home for on this server",
            names.join(", ")
        ),
    };

    set_error_message(msg, err)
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
    use io_http::{
        coroutine::{Http, HttpOutput, HttpYield},
        rfc9110::{request::HttpRequest, response::HttpResponse, status::HttpStatusCode},
    };
    use io_jmap::{
        client::error::JmapClientError,
        rfc8620::{error::JmapMethodError, send::JmapSendError, session::JmapSession},
        rfc9610::{
            address_book::JmapAddressBook,
            contact_card::{
                JmapContactCard, get::JmapContactCardGetOutput, query::JmapContactCardQueryError,
            },
        },
    };
    use pimalaya_cli::error::code_of;
    use pimalaya_config::secret::{Secret, SecretResolver};
    use secrecy::{ExposeSecret, SecretString};
    use serde_json::{Map, Value, json};

    use crate::{
        app::App,
        config::JmapAuthConfig,
        error::{self, ErrorCode},
        jmap::{
            backend::{
                held, into_addressbook, jmap_card_create, jmap_card_held, jmap_card_query,
                jmap_card_write, jmap_http_auth, may_create_addressbook, project_cards, query_done,
                query_options, query_window,
            },
            project,
        },
    };

    const CARD: &str = "BEGIN:VCARD\r\nVERSION:4.0\r\nFN:Ada Byron\r\nEND:VCARD\r\n";

    /// A session addressing the contacts of the account `a1`, its
    /// `accounts` holding `accounts`.
    fn session(accounts: Value) -> JmapSession {
        serde_json::from_value(json!({
            "username": "", "accounts": accounts, "capabilities": {},
            "primaryAccounts": {"urn:ietf:params:jmap:contacts": "a1"},
            "apiUrl": "https://jmap.example.org/api/", "downloadUrl": "",
            "uploadUrl": "", "eventSourceUrl": "", "state": "",
        }))
        .unwrap()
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

    /// A 200 JSON answer of `body`.
    fn response(body: &str) -> HttpResponse {
        HttpResponse {
            status: HttpStatusCode(200),
            version: String::from("HTTP/1.1"),
            headers: vec![(
                String::from("content-type"),
                String::from("application/json"),
            )],
            body: body.as_bytes().to_vec(),
        }
    }

    /// The answers each of `bodies`.
    fn responses(bodies: &[&str]) -> Vec<HttpResponse> {
        bodies.iter().map(|body| response(body)).collect()
    }

    /// The first method each request calls, in order.
    fn methods(sent: &[HttpRequest]) -> Vec<String> {
        let method = |request: &HttpRequest| {
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            body["methodCalls"][0][0].as_str().unwrap().to_owned()
        };
        sent.iter().map(method).collect()
    }

    /// A `ContactCard/get` answering the card `c1`.
    const GET: &str = r#"{"methodResponses": [["ContactCard/get", {
        "accountId": "a1", "state": "s1", "notFound": [],
        "list": [{"id": "c1", "addressBookIds": {"book": true},
                  "@type": "Card", "name": {"full": "Ada"}}]
    }, "c0"]], "sessionState": "s"}"#;

    /// A `ContactCard/set` answering every write accepted.
    const SET: &str = r#"{"methodResponses": [["ContactCard/set", {
        "accountId": "a1", "oldState": "s1", "newState": "s2",
        "updated": {"c1": null}, "destroyed": ["c1"]
    }, "c0"]], "sessionState": "s"}"#;

    /// An `AddressBook/get` answering `found` as found, the others not.
    fn books(found: &[&str], not_found: &[&str]) -> String {
        let list: Vec<_> = found
            .iter()
            .map(|id| json!({"id": id, "name": id}))
            .collect();
        let args = json!({
            "accountId": "a1", "state": "s1", "list": list, "notFound": not_found,
        });
        json!({"methodResponses": [["AddressBook/get", args, "c0"]], "sessionState": "s"})
            .to_string()
    }

    /// The card `c1`, held by the AddressBook `book`.
    fn card() -> JmapContactCard {
        let card = json!({"id": "c1", "addressBookIds": {"book": true}, "@type": "Card"});
        serde_json::from_value(card).unwrap()
    }

    /// A `ContactCard/get` answering `cards`, `not_found` alongside.
    fn got(cards: Vec<JmapContactCard>, not_found: &[&str]) -> JmapContactCardGetOutput {
        JmapContactCardGetOutput {
            cards,
            not_found: not_found.iter().map(|id| id.to_string()).collect(),
            new_state: String::from("s1"),
        }
    }

    /// A write `--if-match` guards is compared with the hash of the card
    /// read before it, which an update reads as its patch base anyway: a
    /// stale one is refused `precondition-failed` before the set, the one
    /// a read reports lets it through.
    #[test]
    fn a_write_is_guarded_by_the_hash_of_the_card_it_reads() {
        let session = session(json!({}));
        let auth = SecretString::from("Bearer token");
        let http = Io::<Http>::new();

        let read = jmap_card_held(http, &session, &auth, "book", "c1", None);
        let (card, _) = drive(read, responses(&[GET]));
        let etag = project::to_card("book", card.unwrap())
            .unwrap()
            .etag
            .unwrap();
        let stale = Some(ErrorCode::PreconditionFailed);

        for vcard in [Some(CARD), None] {
            let write = jmap_card_write(http, &session, &auth, "book", "c1", vcard, Some("0"));
            let (written, sent) = drive(write, responses(&[GET]));
            let err = written.unwrap_err();
            assert_eq!(code_of(&err), stale, "{vcard:?}: {err:#}");
            assert_eq!(methods(&sent), ["ContactCard/get"], "{vcard:?}");

            let guard = Some(etag.as_str());
            let write = jmap_card_write(http, &session, &auth, "book", "c1", vcard, guard);
            let (written, sent) = drive(write, responses(&[GET, SET]));
            written.unwrap();
            assert_eq!(
                methods(&sent),
                ["ContactCard/get", "ContactCard/set"],
                "{vcard:?}"
            );
        }
    }

    /// A card the server does not hold reads as cardamum words a card not
    /// found, the server's answer in `sources`.
    #[test]
    fn a_missing_card_reads_as_a_card_not_found() {
        let err = held("book", "c9", got(Vec::new(), &["c9"])).unwrap_err();

        assert_eq!(code_of(&err), Some(ErrorCode::CardNotFound));
        assert_eq!(
            err.to_string(),
            "Card `c9` not found in address book `book`"
        );
        assert!(err.chain().nth(1).is_some(), "{err:#}");
    }

    /// A card the server holds outside the named address book is a card
    /// not found there: a read does not give it under that book, an
    /// update and a delete send no `ContactCard/set`.
    #[test]
    fn a_card_of_another_address_book_is_not_found() {
        let missing = Some(ErrorCode::CardNotFound);

        let err = held("other", "c1", got(vec![card()], &[])).unwrap_err();
        assert_eq!(code_of(&err), missing, "{err:#}");
        assert_eq!(
            err.to_string(),
            "Card `c1` not found in address book `other`"
        );
        assert_eq!(
            held("book", "c1", got(vec![card()], &[])).unwrap().id,
            card().id
        );

        let session = session(json!({}));
        let auth = SecretString::from("Bearer token");
        let http = Io::<Http>::new();

        for vcard in [Some(CARD), None] {
            let write = jmap_card_write(http, &session, &auth, "other", "c1", vcard, None);
            let (written, sent) = drive(write, responses(&[GET]));
            let err = written.unwrap_err();
            assert_eq!(code_of(&err), missing, "{vcard:?}: {err:#}");
            assert_eq!(methods(&sent), ["ContactCard/get"], "{vcard:?}");
        }
    }

    /// A listing of an address book the account does not hold fails
    /// `addressbook-not-found` naming it, whether the server refuses the
    /// filter or answers nothing; an empty one it holds lists empty.
    #[test]
    fn an_unknown_address_book_is_not_found() {
        let refused = r#"{"methodResponses": [["error", {
            "type": "invalidArguments", "arguments": ["filter/inAddressBook"]
        }, "c0"]], "sessionState": "s"}"#;
        let empty = r#"{"methodResponses": [
            ["ContactCard/query", {"accountId": "a1", "queryState": "q", "ids": [],
                "position": 0, "canCalculateChanges": false}, "c0"],
            ["ContactCard/get", {"accountId": "a1", "state": "s1", "list": [],
                "notFound": []}, "c1"]
        ], "sessionState": "s"}"#;
        let unknown = books(&[], &["nope"]);
        let session = session(json!({}));
        let auth = SecretString::from("Bearer token");
        let http = Io::<Http>::new();
        let query = |id: &'static str| {
            let opts = query_options(id, 0, None);
            jmap_card_query(http, &session, &auth, id, opts, true)
        };
        let listed = ["ContactCard/query", "AddressBook/get"];

        for answer in [refused, empty] {
            let (queried, sent) = drive(query("nope"), responses(&[answer, &unknown]));
            let err = queried.unwrap_err();

            let missing = Some(ErrorCode::AddressbookNotFound);
            assert_eq!(code_of(&err), missing, "{err:#}");
            assert_eq!(err.to_string(), "Addressbook `nope` not found");
            assert!(err.chain().nth(1).is_some(), "{err:#}");
            assert_eq!(methods(&sent), listed);
        }

        let held = books(&["RBk"], &[]);
        let (queried, _) = drive(query("RBk"), responses(&[empty, &held]));
        let out = queried.unwrap();
        assert!(out.cards.is_empty() && out.not_found.is_empty());

        let (queried, _) = drive(query("RBk"), responses(&[refused, &held]));
        let err = queried.unwrap_err();
        assert_eq!(code_of::<ErrorCode>(&err), None, "{err:#}");
    }

    /// The address book the server states is the default says so.
    #[test]
    fn the_default_address_book_is_the_one_the_server_states() {
        let books = json!([
            {"id": "RBk", "name": "Personal", "isDefault": true},
            {"id": "B2", "name": "Work", "isDefault": false},
        ]);
        let books: Vec<JmapAddressBook> = serde_json::from_value(books).unwrap();

        let defaults: Vec<_> = books
            .into_iter()
            .map(into_addressbook)
            .map(|book| (book.id, book.default))
            .collect();
        let default = |id: &str, default| (id.to_owned(), default);
        assert_eq!(defaults, [default("RBk", true), default("B2", false)]);
    }

    #[test]
    fn basic_auth_is_standard_padded_base64() {
        let auth = JmapAuthConfig::Basic {
            username: String::from("user"),
            password: Secret::Raw(SecretString::from("pa\u{e9}ss")),
        };
        let header = jmap_http_auth(auth, &mut App::local(), &mut SecretResolver::new()).unwrap();
        assert_eq!(header.expose_secret(), "Basic dXNlcjpwYcOpc3M=");
    }

    /// A card that does not convert is an entry, the other cards listed,
    /// and keeps its place in the window, as does the card past the page,
    /// never converted, and a card the get did not find.
    #[test]
    fn a_card_that_does_not_project_is_an_entry_the_others_listed() {
        let card = |id: Option<&str>, name: &str| JmapContactCard {
            id: id.map(String::from),
            address_book_ids: Default::default(),
            card: json!({"@type": "Card", "name": {"full": name}})
                .as_object()
                .unwrap()
                .clone(),
        };
        let places = vec![
            Some(card(Some("c1"), "Ada")),
            Some(card(None, "Nobody")),
            None,
            Some(card(Some("c4"), "Bob")),
            Some(card(None, "Next")),
        ];

        let window = project_cards("book", places, Some(5));
        let ids: Vec<&str> = window.cards.iter().map(|card| card.id.as_str()).collect();
        assert_eq!(ids, ["c1", "", "", "c4", ""]);
        let held: Vec<bool> = window.cards.iter().map(|c| c.contents.is_empty()).collect();
        assert_eq!(held, [false, true, true, false, true]);
        assert_eq!(window.errors.len(), 1);
        assert_eq!(window.errors[0].id, None);
        assert_eq!(window.errors[0].code, Some(ErrorCode::CardUnreadable));
        assert_eq!(
            window.errors[0].sources,
            ["JMAP ContactCard is missing its id"]
        );
    }

    /// A page asks the query for its own window alone, the page and the
    /// card telling whether another follows, from the cards before it.
    #[test]
    fn a_page_queries_its_window_alone() {
        assert_eq!(query_window(2, Some(3), None, 0), (2, Some(3)));
        assert!(query_done(2, Some(3), 3, 3, Some(3), Some(9)));
    }

    /// A page wider than the session's `maxObjectsInGet` is read in
    /// chunks no wider, and a server answering fewer cards than asked is
    /// asked again from where it stopped while its `total` says more
    /// follow, or, giving none, while it answered every card asked.
    #[test]
    fn a_page_is_read_in_chunks_the_server_takes() {
        assert_eq!(query_window(0, Some(3), Some(2), 0), (0, Some(2)));
        assert!(!query_done(0, Some(3), 2, 2, Some(2), Some(9)));
        assert_eq!(query_window(0, Some(3), Some(2), 2), (2, Some(1)));
        assert!(query_done(0, Some(3), 3, 1, Some(1), Some(9)));

        assert_eq!(query_window(0, Some(3), None, 0), (0, Some(3)));
        assert!(!query_done(0, Some(3), 1, 1, Some(3), Some(9)));
        assert_eq!(query_window(0, Some(3), None, 1), (1, Some(2)));
        assert!(query_done(0, Some(3), 3, 2, Some(2), Some(9)));

        assert_eq!(query_window(0, None, Some(2), 0), (0, Some(2)));
        assert!(!query_done(0, None, 2, 2, Some(2), Some(3)));
        assert_eq!(query_window(0, None, Some(2), 2), (2, Some(2)));
        assert!(query_done(0, None, 3, 1, Some(2), Some(3)));

        assert!(!query_done(0, None, 2, 2, Some(2), None));
        assert!(query_done(0, None, 3, 1, Some(2), None));
        assert!(query_done(0, None, 2, 0, Some(2), None));
    }

    /// A card added to an address book the account does not hold is
    /// `addressbook-not-found` naming it, whatever SetError the server
    /// refuses the create with, as the other verbs answer an unknown one;
    /// one it holds keeps the server's refusal as it is.
    #[test]
    fn a_card_added_to_an_unknown_address_book_is_not_found() {
        let refused = |set_error: &str| {
            format!(
                r#"{{"methodResponses": [["ContactCard/set", {{
                    "accountId": "a1", "oldState": "s1", "newState": "s1",
                    "notCreated": {{"c0": {set_error}}}
                }}, "c0"]], "sessionState": "s"}}"#
            )
        };
        let invalid = refused(r#"{"type": "invalidProperties", "properties": ["addressBookIds"]}"#);
        let not_found = refused(r#"{"type": "notFound"}"#);
        let session = session(json!({}));
        let auth = SecretString::from("Bearer token");
        let http = Io::<Http>::new();
        let card = project::to_jscontact(CARD).unwrap();
        let create = |id: &'static str, card: Map<String, Value>| {
            jmap_card_create(http, &session, &auth, id, card, &[])
        };

        for set in [&invalid, &not_found] {
            let unknown = books(&[], &["nope"]);
            let replies = responses(&[set, &unknown]);
            let (created, sent) = drive(create("nope", card.clone()), replies);
            let err = created.unwrap_err();

            let missing = Some(ErrorCode::AddressbookNotFound);
            assert_eq!(code_of(&err), missing, "{err:#}");
            assert_eq!(err.to_string(), "Addressbook `nope` not found");
            assert!(format!("{err:#}").contains("rejected"), "{err:#}");
            assert_eq!(methods(&sent), ["ContactCard/set", "AddressBook/get"]);
        }

        let held = books(&["RBk"], &[]);
        let (created, _) = drive(create("RBk", card.clone()), responses(&[&invalid, &held]));
        let err = created.unwrap_err();
        assert_eq!(error::code(&err), None, "{err:#}");

        let minted = r#"{"methodResponses": [["ContactCard/set", {
            "accountId": "a1", "oldState": "s1", "newState": "s2",
            "created": {"c0": {"id": "n1"}}
        }, "c0"]], "sessionState": "s"}"#;
        let (created, sent) = drive(create("RBk", card), responses(&[minted]));
        assert_eq!(created.unwrap(), "n1");
        assert_eq!(methods(&sent), ["ContactCard/set"]);
    }

    /// A listing the server refuses carries the code of its refusal: an
    /// HTTP 403 `permission-denied`, a 429 `rate-limited`, as does a
    /// `forbidden` method error answering the query of an address book
    /// the account holds.
    #[test]
    fn a_refused_listing_carries_its_code() {
        let refused = |err: JmapContactCardQueryError| Error::from(JmapClientError::from(err));
        let status = |status| {
            refused(JmapContactCardQueryError::Send(JmapSendError::HttpStatus(
                status,
            )))
        };
        let denied = Some(ErrorCode::PermissionDenied);

        let err = status(403);
        assert_eq!(error::code(&err), denied, "{err:#}");

        let err = status(429);
        assert_eq!(error::code(&err), Some(ErrorCode::RateLimited), "{err:#}");

        let forbidden: JmapMethodError =
            serde_json::from_value(json!({"type": "forbidden"})).unwrap();
        let err = refused(JmapContactCardQueryError::QueryMethod(forbidden));
        assert_eq!(error::code(&err), denied, "{err:#}");
    }

    /// An account whose contacts capability states
    /// `mayCreateAddressBook: false` is refused before any
    /// `AddressBook/set`; one stating nothing is left to the server.
    #[test]
    fn an_account_that_may_not_create_is_refused_before_the_set() {
        let with_contacts = |contacts: Value| {
            session(json!({"a1": {
                "name": "a", "isPersonal": true, "isReadOnly": false,
                "accountCapabilities": {"urn:ietf:params:jmap:contacts": contacts},
            }}))
        };

        let session = with_contacts(json!({"mayCreateAddressBook": false}));
        assert_eq!(may_create_addressbook(&session), Some(false));
        let session = with_contacts(json!({"mayCreateAddressBook": true}));
        assert_eq!(may_create_addressbook(&session), Some(true));
        let session = with_contacts(json!({}));
        assert_eq!(may_create_addressbook(&session), None);
    }
}
