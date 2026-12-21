//! # Session
//!
//! What the commands of one run share: the account the global flags name,
//! loaded the first time a command needs it ([`AccountSource`]), the
//! secrets resolved by command ([`PimMemo`]) and two clients on the
//! account ([`Client`]), one for the unified commands, the other for the
//! raw ones.
//!
//! A one-shot run uses a fresh [`Session`]; the [`crate::repl`] and the
//! [`crate::mcp`] server keep theirs, so the account loads once and each
//! backend connects once per client.
//!
//! A failed unified command drops its client, its connection being
//! possibly dead or left mid-exchange, and the next one builds it again; a
//! partial outcome (a listing with `errors`) keeps it, the command having
//! run to its end. A failed raw command, one the server refused included,
//! drops the session of its backend alone. Both forget the secrets, which
//! a refused credential may have outlived.
//!
//! The memo lives on the session alone: it is lent to a client for the
//! time of a command, so a command naming one secret, an account's or a
//! proxy's, runs once.

use std::path::PathBuf;

use anyhow::Result;
use io_pim::endpoint::PimMemo;
use pimalaya_cli::error::partial_outcome_of;

use crate::{
    account::context::Account,
    backend::Backend,
    cli::resolve_account,
    client::Client,
    config::{AccountConfig, Config},
};

/// The clients of one run and the account they are opened for.
pub struct Session<'a> {
    /// The account the global flags name, loaded on first use.
    pub source: AccountSource<'a>,
    /// The backend `--backend` allows for the unified commands.
    pub backend: Backend,
    /// The secrets resolved by command, account and proxy ones alike,
    /// lent to the client a command runs on.
    pub memo: PimMemo,
    /// The client of the unified commands, kept until one fails.
    pub unified: Option<Client>,
    /// The client of the raw commands, on every backend of the account.
    pub raw: Option<Client>,
}

impl<'a> Session<'a> {
    /// A session for the account `name` of the configuration at
    /// `config_paths`, the default one when `None`, nothing loaded yet.
    ///
    /// The unified commands run under `backend`.
    pub fn new(config_paths: &'a [PathBuf], name: Option<&'a str>, backend: Backend) -> Self {
        Self {
            source: AccountSource::new(config_paths, name),
            backend,
            memo: PimMemo::new(),
            unified: None,
            raw: None,
        }
    }

    /// Runs the unified `command` over the kept client, built when the
    /// session holds none, and dropped when the command fails short of a
    /// partial outcome.
    pub fn run_unified(&mut self, command: impl FnOnce(&mut Client) -> Result<()>) -> Result<()> {
        let mut client = match self.unified.take() {
            Some(kept) => kept,
            None => Client::unified(self.source.load()?, self.backend)?,
        };

        let result = client.lent(&mut self.memo, command);

        match &result {
            Err(err) if partial_outcome_of(err).is_none() => {
                client.close();
                self.memo.clear();
            }
            _ => self.unified = Some(client),
        }

        result
    }

    /// Runs the raw `command` over `backend`, its session opened first
    /// unless a command before it did, and dropped when the command fails,
    /// the others kept.
    #[cfg(bindings)]
    pub fn run_raw(
        &mut self,
        backend: Backend,
        command: impl FnOnce(&mut Client) -> Result<()>,
    ) -> Result<()> {
        let loaded = self.source.load()?;
        let client = self.raw.get_or_insert_with(|| Client::raw(loaded));

        let result = client.lent(&mut self.memo, |client| {
            client.open(backend)?;
            command(client)
        });

        if result.is_err() {
            client.renew(&loaded.config, backend);
            self.memo.clear();
        }

        result
    }

    /// Closes the sessions the clients keep, a failure logged.
    pub fn close(&mut self) {
        for mut client in [self.unified.take(), self.raw.take()].into_iter().flatten() {
            client.close();
        }
    }
}

/// The account a session runs against, as the global flags name it,
/// loaded the first time a command needs it and kept after it.
pub struct AccountSource<'a> {
    /// The configuration paths, `-c` or the canonical ones.
    pub config_paths: &'a [PathBuf],
    /// The account `-a` names, the default one when `None`.
    pub name: Option<&'a str>,
    /// The account once loaded.
    loaded: Option<LoadedAccount>,
}

impl<'a> AccountSource<'a> {
    /// The account `name` of the configuration at `config_paths`, not
    /// loaded yet.
    pub fn new(config_paths: &'a [PathBuf], name: Option<&'a str>) -> Self {
        Self {
            config_paths,
            name,
            loaded: None,
        }
    }

    /// The account, loaded the first time it is asked; a failure to load
    /// it is given back each time, nothing kept.
    pub fn load(&mut self) -> Result<&LoadedAccount> {
        match self.loaded.take() {
            Some(loaded) => Ok(self.loaded.insert(loaded)),
            None => {
                let loaded = LoadedAccount::load(self.config_paths, self.name)?;
                Ok(self.loaded.insert(loaded))
            }
        }
    }
}

/// An account as loaded from the configuration.
pub struct LoadedAccount {
    /// The account's name.
    pub name: String,
    /// The account's block, its `tls` and `proxy` tables handed to its
    /// backends.
    pub config: AccountConfig,
    /// The merged settings, the global ones under the account's.
    pub account: Account,
}

impl LoadedAccount {
    /// Loads the account `name` of the configuration at `config_paths`,
    /// the default one when `None`.
    pub fn load(config_paths: &[PathBuf], name: Option<&str>) -> Result<Self> {
        let (config, name, account) = resolve_account(config_paths, name)?;
        Ok(Self::new(config, name, account))
    }

    /// The account `name` of `config`, its block `account`.
    pub fn new(config: Config, name: String, account: AccountConfig) -> Self {
        Self {
            name,
            account: Account::from(config).merge(Account::from(account.clone())),
            config: account,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use crate::session::*;

    #[test]
    fn an_account_loads_once_and_a_failed_load_keeps_nothing() {
        let dir = TempDir::new().unwrap();
        let config_path = dir.path().join("config.toml");
        let config_paths = [config_path.clone()];
        let mut source = AccountSource::new(&config_paths, None);

        assert!(source.load().is_err());

        fs::write(&config_path, "[accounts.a]\ndefault = true\n").unwrap();
        assert_eq!(source.load().unwrap().name, "a");

        fs::write(&config_path, "[accounts.b]\ndefault = true\n").unwrap();
        assert_eq!(source.load().unwrap().name, "a");
    }

    /// A partial outcome keeps the client, a failure drops it.
    #[cfg(feature = "carddav")]
    #[test]
    fn a_partial_outcome_keeps_the_client_a_failure_drops_it() {
        use anyhow::anyhow;
        use pimalaya_cli::error::PartialOutcome;

        let dir = TempDir::new().unwrap();
        let config_paths = [dir.path().join("config.toml")];
        let config = "[accounts.a]\ndefault = true\ncarddav.home = \"http://localhost/a/\"\n";
        fs::write(&config_paths[0], config).unwrap();
        let mut session = Session::new(&config_paths, None, Backend::Auto);

        let partial = session.run_unified(|_| Err(PartialOutcome::default().into()));
        assert!(partial.is_err());
        assert!(session.unified.is_some());

        let failed = session.run_unified(|_| Err(anyhow!("Gone")));
        assert!(failed.is_err());
        assert!(session.unified.is_none());
    }

    /// A block naming no address fails each command reaching it, a failed
    /// one building its backend again.
    #[cfg(feature = "carddav")]
    #[test]
    fn a_wrong_block_fails_every_raw_command_reaching_it() {
        let dir = TempDir::new().unwrap();
        let config_paths = [dir.path().join("config.toml")];
        let config = "[accounts.a]\ndefault = true\ncarddav.auth = \"none\"\n";
        fs::write(&config_paths[0], config).unwrap();
        let mut session = Session::new(&config_paths, None, Backend::Auto);

        for _ in 0..2 {
            let failed = session.run_raw(Backend::Carddav, |_| Ok(()));
            let expected = "CardDAV config needs `server` or `home`";
            assert_eq!(failed.unwrap_err().to_string(), expected);
        }
    }
}
