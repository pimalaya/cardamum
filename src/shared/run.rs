//! # Run
//!
//! What a unified command runs on the session's client ([`Client`]): one
//! method per capability, run through io-pim's [`PimRun`] on the one
//! backend the client holds.
//!
//! An id or a name the backend can address nothing by is refused before
//! anything connects, as is a capability it does not serve
//! ([`Client::require`]).

use anyhow::Result;
use io_pim::{
    backends::PimBackends,
    capability::PimCapability,
    collection::{
        PimCollectionCreateParams, PimCollectionDeleteParams, PimCollectionListParams,
        PimCollectionUpdateParams, PimItemAddParams, PimItemDeleteParams, PimItemGetParams,
        PimItemListParams, PimItemUpdateParams,
    },
    error as pim,
    run::PimRun,
};
use pimalaya_cli::error::CodedError;

#[cfg(any(feature = "carddav", feature = "pimdir"))]
use crate::backend::Backend;
#[cfg(bindings)]
use crate::shared::card::search::{CardSearch, CardSearchPage, matched_page};
use crate::{
    app::App,
    capability,
    client::Client,
    config::pim::AccountBackend,
    error::{code::ErrorCode, note, pim::report},
    shared::{
        addressbook::{Addressbook, AddressbookDiff},
        card::{
            Card, CardUpdateOutcome,
            page::{self, CardPage},
        },
    },
};

impl Client {
    /// Fails with `capability-missing` when the backend does not serve one
    /// of `capabilities`, before anything connects.
    pub fn require(&self, capabilities: &[PimCapability]) -> Result<()> {
        capability::require(self.backend, capabilities)
    }

    /// Whether the backend serves `capability` at any level but `none`.
    pub fn serves(&self, capability: PimCapability) -> bool {
        capability::support(self.backend, capability).is_served()
    }

    /// Whether the backend queues a write for a sync to push rather than
    /// make it on the server (pimdir), so a write is confirmed as queued.
    pub fn queues_writes(&self) -> bool {
        self.backend.name() == "pimdir"
    }

    /// Runs `run` on the App and the backend once it is ready
    /// ([`Client::ready`]), its error reported, what the backend did before
    /// it logged.
    fn run<T>(
        &mut self,
        run: impl FnOnce(&mut App<'static>, &mut PimBackends<AccountBackend>) -> pim::Result<T>,
    ) -> Result<T> {
        #[cfg(bindings)]
        self.ready(self.backend)?;

        run(&mut self.app, &mut self.backends.pim).map_err(|err| {
            note::log(self.backend, None, err.notes());
            report(err)
        })
    }

    /// Refuses, before anything connects, an address book id the backend
    /// cannot address and, when the call names one, a card id: on CardDAV
    /// one out of the home set, coded as an address book or a card the
    /// server does not hold.
    #[cfg_attr(not(feature = "carddav"), allow(unused_variables))]
    fn check_ids(&self, addressbook_id: &str, card_id: Option<&str>) -> Result<()> {
        match self.backend {
            #[cfg(feature = "carddav")]
            Backend::Carddav => {
                use crate::carddav::check::{check_addressbook_id, check_card_id};

                check_addressbook_id(addressbook_id)?;
                card_id.map_or(Ok(()), |id| check_card_id(addressbook_id, id))
            }
            _ => Ok(()),
        }
    }

    /// Refuses, before anything connects, the name of an address book to
    /// create the backend cannot address: on CardDAV, where the name is
    /// the collection's id, one out of the home set.
    #[cfg_attr(not(feature = "carddav"), allow(unused_variables))]
    fn check_name(&self, name: &str) -> Result<()> {
        match self.backend {
            #[cfg(feature = "carddav")]
            Backend::Carddav => crate::carddav::check::check_addressbook_name(name),
            _ => Ok(()),
        }
    }

    /// Lists every addressbook available to the active account.
    pub fn list_addressbooks(&mut self) -> Result<Vec<Addressbook>> {
        let listed =
            self.run(|app, backends| app.addressbook_list(backends, &PimCollectionListParams))?;
        let books = listed.collections.into_iter().map(Addressbook::from);
        Ok(books.collect())
    }

    /// Refuses, on pimdir, the one backend queuing its writes, a create
    /// naming the address book `id` the store holds already, coded
    /// `addressbook-duplicate` before the capability check refuses the
    /// create itself; every other backend answers on the create, and a
    /// store it cannot open leaves the refusal to that check.
    pub fn check_new_addressbook(&mut self, id: &str) -> Result<()> {
        if !self.queues_writes() {
            return Ok(());
        }

        #[cfg(bindings)]
        if self.open(self.backend).is_err() {
            return Ok(());
        }

        let books = self.list_addressbooks()?;
        if books.iter().any(|book| book.id == id) {
            let message = format!("Cannot create address book `{id}`: it exists already");
            return Err(CodedError::new(ErrorCode::AddressbookDuplicate, message).into());
        }

        Ok(())
    }

    /// Creates an addressbook and returns the id the backend assigned.
    ///
    /// `id` reaches the backends letting a client choose one, the
    /// capability check refusing it on the others.
    pub fn create_addressbook(
        &mut self,
        id: Option<&str>,
        name: &str,
        description: Option<&str>,
        color: Option<&str>,
    ) -> Result<String> {
        self.check_name(id.unwrap_or(name))?;

        let params = PimCollectionCreateParams {
            id,
            name,
            description,
            color,
        };
        let created = self.run(|app, backends| app.addressbook_create(backends, &params))?;
        note::log(self.backend, None, &created.notes);
        Ok(created.id)
    }

    /// Applies a partial update to the addressbook identified by `id`.
    pub fn update_addressbook(&mut self, id: &str, patch: AddressbookDiff) -> Result<()> {
        self.check_ids(id, None)?;

        let params = PimCollectionUpdateParams {
            id,
            name: patch.name.as_deref(),
            description: patch.description.as_ref().map(Option::as_deref),
            color: patch.color.as_ref().map(Option::as_deref),
        };
        self.run(|app, backends| app.addressbook_update(backends, &params))?;
        Ok(())
    }

    /// Deletes the addressbook identified by `id`.
    pub fn delete_addressbook(&mut self, id: &str) -> Result<()> {
        self.check_ids(id, None)?;

        let params = PimCollectionDeleteParams { id };
        self.run(|app, backends| app.addressbook_delete(backends, &params))?;
        Ok(())
    }

    /// Lists the 1-indexed `page` of the cards inside `addressbook_id`,
    /// each page `page_size` long, every card without one.
    pub fn list_cards(
        &mut self,
        addressbook_id: &str,
        page: u32,
        page_size: Option<u32>,
    ) -> Result<CardPage> {
        self.check_ids(addressbook_id, None)?;

        let take = page_size.map(|size| size as usize);
        let before = page.saturating_sub(1) as usize;
        let params = PimItemListParams {
            collection: addressbook_id,
            skip: before.saturating_mul(take.unwrap_or_default()),
            take,
        };
        let listed = self.run(|app, backends| app.card_list(backends, &params))?;
        note::log(self.backend, None, &listed.notes);
        Ok(CardPage::from(listed))
    }

    /// The page of cards `search` hits, by the search of the backend that
    /// has one, else matched by cardamum over every card of its scope.
    ///
    /// The backend opens first, so one that cannot be reached fails as
    /// such, whatever the query.
    #[cfg(bindings)]
    pub fn search_cards(&mut self, search: &CardSearch) -> Result<CardSearchPage> {
        self.open(self.backend)?;

        #[cfg(feature = "pimdir")]
        if self.backend == Backend::Pimdir {
            let params = search.params();
            let found = self.run(|app, backends| app.card_search(backends, &params))?;
            return Ok(CardSearchPage::from(found));
        }

        matched_page(self, search)
    }

    /// Fetches the card `card_id` from `addressbook_id`.
    pub fn get_card(&mut self, addressbook_id: &str, card_id: &str) -> Result<Card> {
        self.check_ids(addressbook_id, Some(card_id))?;

        let params = PimItemGetParams {
            collection: addressbook_id,
            id: card_id,
        };
        let read = self.run(|app, backends| app.card_get(backends, &params))?;
        note::log(self.backend, Some(card_id), &read.notes);
        Ok(page::card(read.item))
    }

    /// Appends a raw vCard and returns the id the backend assigned.
    pub fn create_card(&mut self, addressbook_id: &str, contents: &[u8]) -> Result<String> {
        self.check_ids(addressbook_id, None)?;

        let params = PimItemAddParams {
            collection: addressbook_id,
            contents,
        };
        let added = self.run(|app, backends| app.card_add(backends, &params))?;
        note::log(self.backend, Some(&added.id), &added.notes);
        Ok(added.id)
    }

    /// Replaces the contents of `card_id` inside `addressbook_id`.
    ///
    /// The `if_match` entity tag gates the update, `None` overwriting
    /// unconditionally; `read` is the vCard it was read with, when the
    /// caller read it.
    pub fn update_card(
        &mut self,
        addressbook_id: &str,
        card_id: &str,
        contents: &[u8],
        if_match: Option<&str>,
        read: Option<&[u8]>,
    ) -> Result<CardUpdateOutcome> {
        self.check_ids(addressbook_id, Some(card_id))?;

        let params = PimItemUpdateParams {
            collection: addressbook_id,
            id: card_id,
            contents,
            if_match,
            read,
        };
        let updated = self.run(|app, backends| app.card_update(backends, &params))?;
        note::log(self.backend, Some(card_id), &updated.notes);
        Ok(CardUpdateOutcome {
            kept_properties: note::kept(&updated.notes),
        })
    }

    /// Permanently deletes `card_id` from `addressbook_id`, gated by
    /// `if_match` as [`update_card`](Self::update_card) is.
    pub fn delete_card(
        &mut self,
        addressbook_id: &str,
        card_id: &str,
        if_match: Option<&str>,
    ) -> Result<()> {
        self.check_ids(addressbook_id, Some(card_id))?;

        let params = PimItemDeleteParams {
            collection: addressbook_id,
            id: card_id,
            if_match,
        };
        let deleted = self.run(|app, backends| app.card_delete(backends, &params))?;
        note::log(self.backend, Some(card_id), &deleted.notes);
        Ok(())
    }
}
