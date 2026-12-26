//! # Pimdir fixture
//!
//! A pimdir store as the tests reach it: through the client of the unified
//! commands, and through the view the `pimdir` commands run on.

use std::path::Path;

use anyhow::Result;
use io_pim_backends::Backend as Binding;
use io_pimdir::client::pim::PimdirPimSession;

use crate::{
    backend::Backend,
    client::Client,
    config::{AccountConfig, Config, PimdirConfig},
    pimdir::client::PimdirClient,
    session::LoadedAccount,
    shared::{
        addressbook::Addressbook,
        card::{Card, page::CardPage},
    },
};

/// An account over a pimdir store, its session open.
pub struct Opened {
    /// The client of its unified commands.
    pub client: Client,
    /// The store as the raw commands read it, opened apart: a failed
    /// capability drops the session it ran on.
    session: PimdirPimSession,
}

impl Opened {
    /// Opens the store at `root`, reading `account`.
    pub fn new(root: &Path, account: Option<&str>) -> Result<Self> {
        let config = AccountConfig {
            pimdir: Some(PimdirConfig {
                root: root.to_path_buf(),
                account: account.map(String::from),
            }),
            ..Default::default()
        };
        let loaded = LoadedAccount::new(Config::default(), String::from("work"), config);
        let mut client = Client::unified(&loaded, Backend::Auto)?;
        client.open(Backend::Pimdir)?;

        let Some(Binding::Pimdir(endpoint)) = client.backends.pim.get("pimdir") else {
            unreachable!("no pimdir backend");
        };
        let session = PimdirPimSession::open(&endpoint.config).unwrap();

        Ok(Self { client, session })
    }

    /// The store the raw commands read.
    pub fn session(&self) -> &PimdirPimSession {
        &self.session
    }

    /// The view the raw commands run on.
    pub fn raw(&self) -> PimdirClient<'_> {
        let session = &self.session;
        PimdirClient { session }
    }

    pub fn list_addressbooks(&mut self) -> Result<Vec<Addressbook>> {
        self.client.list_addressbooks()
    }

    /// The page of `take` cards after `skip`, a multiple of it.
    pub fn list_cards(
        &mut self,
        addressbook: &str,
        skip: usize,
        take: Option<usize>,
    ) -> Result<CardPage> {
        let page = skip / take.unwrap_or(1) + 1;
        let size = take.map(|take| take as u32);
        self.client.list_cards(addressbook, page as u32, size)
    }

    pub fn get_card(&mut self, addressbook: &str, id: &str) -> Result<Card> {
        self.client.get_card(addressbook, id)
    }

    pub fn create_card(&mut self, addressbook: &str, contents: Vec<u8>) -> Result<String> {
        self.client.create_card(addressbook, &contents)
    }

    pub fn update_card(
        &mut self,
        addressbook: &str,
        id: &str,
        contents: Vec<u8>,
        if_match: Option<&str>,
    ) -> Result<()> {
        let updated = self
            .client
            .update_card(addressbook, id, &contents, if_match, None);
        updated.map(drop)
    }

    pub fn delete_card(
        &mut self,
        addressbook: &str,
        id: &str,
        if_match: Option<&str>,
    ) -> Result<()> {
        self.client.delete_card(addressbook, id, if_match)
    }
}
