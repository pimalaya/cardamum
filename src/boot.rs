//! # Bootstrap catalogue
//!
//! The io-free catalogue of what runs before any backend connects: loading
//! the configuration (its files and the environment) and running the
//! secret commands, which may prompt on the terminal.

use std::path::PathBuf;

use anyhow::Result;
use io_free::{fs::path::FsPath, run::Run};
use io_free_hosts::fs::std::fs_path_from_std;
use pimalaya_config::toml::{self, LoadError};

use crate::config::Config;

io_free::app! {
    fs: io_free_hosts::fs::std;
    env: io_free_hosts::env::std;
    process: io_free_hosts::process::std;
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
pub fn secret(
    resolver: &mut pimalaya_config::secret::SecretResolver,
    secret: &pimalaya_config::secret::Secret,
) -> Result<secrecy::SecretString> {
    let mut app = App::boot();
    Ok(app.run(|io| resolver.resolve(io, secret))?)
}
