//! # Session
//!
//! What the commands of one run share: the account the global flags name,
//! loaded the first time a command needs it ([`AccountSource`]), the
//! secrets resolved by command ([`PimMemo`]) and two clients on the
//! account ([`Client`]), one for the unified commands, the other for the
//! raw ones.
//!
//! A one-shot run uses a fresh [`Session`]; the [`crate::repl`] and the
//! [`crate::mcp`] server keep theirs, so while the commands succeed the
//! account loads once and each backend connects once per client.
//!
//! A failed unified command drops its client, its connection being
//! possibly dead or left mid-exchange, and the next one builds it again; a
//! partial outcome (a listing with `errors`) keeps it, the command having
//! run to its end. A failed raw command, one the server refused included,
//! leaves it alone. Both forget the account, its secrets and the raw
//! client, so a configuration corrected after a failure is read again.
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
    /// partial outcome, the account forgotten with it.
    pub fn run_unified(&mut self, command: impl FnOnce(&mut Client) -> Result<()>) -> Result<()> {
        let result = self.on_unified(command);

        if let Err(err) = &result
            && partial_outcome_of(err).is_none()
        {
            if let Some(mut client) = self.unified.take() {
                client.close();
            }
            self.forget();
        }

        result
    }

    /// Runs the unified `command` over the kept client, built first when
    /// the session holds none.
    fn on_unified(&mut self, command: impl FnOnce(&mut Client) -> Result<()>) -> Result<()> {
        let client = match self.unified.take() {
            Some(kept) => kept,
            None => Client::unified(self.source.load()?, self.backend)?,
        };

        let client = self.unified.insert(client);
        client.lent(&mut self.memo, command)
    }

    /// Runs the raw `command` over `backend`, its session opened first
    /// unless a command before it did. `checked` is what the command
    /// refuses of its own arguments, raised once the account is loaded and
    /// before anything opens.
    ///
    /// A failure drops the raw client whole and forgets the account.
    #[cfg(bindings)]
    pub fn run_raw(
        &mut self,
        backend: Backend,
        checked: Result<()>,
        command: impl FnOnce(&mut Client) -> Result<()>,
    ) -> Result<()> {
        let result = self.on_raw(backend, checked, command);

        if result.is_err() {
            self.forget();
        }

        result
    }

    /// Runs the raw `command` over `backend` as [`Self::run_raw`] does, a
    /// failure left to it.
    #[cfg(bindings)]
    fn on_raw(
        &mut self,
        backend: Backend,
        checked: Result<()>,
        command: impl FnOnce(&mut Client) -> Result<()>,
    ) -> Result<()> {
        let loaded = self.source.load()?;
        checked?;

        let client = self.raw.get_or_insert_with(|| Client::raw(loaded));
        client.lent(&mut self.memo, |client| {
            client.open(backend)?;
            command(client)
        })
    }

    /// Forgets the account, its secrets and the raw client, so the next
    /// command reads the configuration again: a failure may come from a
    /// file corrected since.
    fn forget(&mut self) {
        if let Some(mut client) = self.raw.take() {
            client.close();
        }

        self.source.loaded = None;
        self.memo.clear();
    }

    /// Closes the sessions the clients keep, a failure logged.
    pub fn close(&mut self) {
        for mut client in [self.unified.take(), self.raw.take()].into_iter().flatten() {
            client.close();
        }
    }
}

/// The account a session runs against, as the global flags name it,
/// loaded when a command needs it and kept until one fails.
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
            let failed = session.run_raw(Backend::Carddav, Ok(()), |_| Ok(()));
            let expected = "CardDAV config needs `server` or `home`";
            assert_eq!(failed.unwrap_err().to_string(), expected);
        }
    }

    /// A failure forgets the account: a file corrected after it is read
    /// again by the next command, as a script fixing a password in a
    /// running session expects. The unified client a raw failure left
    /// alone stays on what it was built from.
    #[cfg(feature = "carddav")]
    #[test]
    fn a_failure_has_the_next_command_read_the_file_again() {
        use anyhow::{Result, anyhow, ensure};
        use io_webdav::pim::WebdavPimRoot;

        use crate::client::{Client, endpoint};

        fn on(client: &mut Client, user: &str) -> Result<()> {
            let endpoint = endpoint!(client, Carddav)?;
            let home = WebdavPimRoot::Home(format!("http://localhost/{user}/").parse()?);
            ensure!(endpoint.config.root == home, "{:?}", endpoint.config.root);
            Ok(())
        }

        let dir = TempDir::new().unwrap();
        let config_paths = [dir.path().join("config.toml")];
        let write = |user: &str| {
            let config = format!(
                "[accounts.a]\ndefault = true\ncarddav.home = \"http://localhost/{user}/\"\n"
            );
            fs::write(&config_paths[0], config).unwrap();
        };
        write("wrong");
        let mut session = Session::new(&config_paths, None, Backend::Auto);

        session.run_unified(|client| on(client, "wrong")).unwrap();
        let failed = session.run_raw(Backend::Carddav, Ok(()), |_| Err(anyhow!("401")));
        assert!(failed.is_err());

        write("right");
        let raw = session.run_raw(Backend::Carddav, Ok(()), |client| on(client, "right"));
        raw.unwrap();
        session.run_unified(|client| on(client, "wrong")).unwrap();

        assert!(session.run_unified(|_| Err(anyhow!("401"))).is_err());
        session.run_unified(|client| on(client, "right")).unwrap();

        write("moved");
        assert!(session.run_unified(|_| Err(anyhow!("401"))).is_err());
        session.run_unified(|client| on(client, "moved")).unwrap();
        let raw = session.run_raw(Backend::Carddav, Ok(()), |client| on(client, "moved"));
        raw.unwrap();
    }
}
