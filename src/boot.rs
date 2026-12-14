//! # Bootstrap catalogue
//!
//! The io-free catalogue of what runs before any backend connects: loading
//! the configuration (its files and the environment) and running the
//! secret commands, which may prompt on the terminal.

use std::path::PathBuf;

use anyhow::Result;
use io_free::{app, run::Run};
use io_fs::path::FsPath;
use io_fs_std::fs_path_from_std;
#[cfg(any(
    feature = "carddav",
    feature = "jmap",
    feature = "msgraph",
    feature = "gpeople"
))]
use pimalaya_config::secret::{Secret, SecretResolver};
use pimalaya_config::toml::{self, LoadError};

use crate::config::Config;

app! {
    fs: io_fs_std;
    env: io_env_std;
    process: io_process_std;
}

impl App<'static> {
    /// The bootstrap catalogue, lending the terminal to a secret command
    /// when there is one, so that it can prompt.
    pub fn boot() -> Self {
        let mut app = Self::new(&());
        app.modules.process.terminal = true;
        app
    }
}

/// Loads the configuration from `paths`, else from the default ones.
///
/// A missing configuration fails with the loader's `ConfigMissingError`
/// itself, which main meets with the welcome.
pub fn load(paths: &[PathBuf]) -> Result<Config> {
    let paths: Vec<FsPath> = paths.iter().map(|path| fs_path_from_std(path)).collect();

    let mut app = App::boot();

    match app.run(|io| toml::load::<Config, _>(io, &paths)) {
        Ok(config) => Ok(config),
        Err(LoadError::Missing(err)) => Err(err.into()),
        Err(err) => Err(err.into()),
    }
}

/// The value of `secret`, its command run through `resolver` unless the
/// resolver ran it already, so a command several fields name runs once.
#[cfg(any(
    feature = "carddav",
    feature = "jmap",
    feature = "msgraph",
    feature = "gpeople"
))]
pub fn secret(resolver: &mut SecretResolver, secret: &Secret) -> Result<secrecy::SecretString> {
    let mut app = App::boot();
    Ok(app.run(|io| resolver.resolve(io, secret))?)
}
