//! # Backend selector
//!
//! The value of the global `--backend` flag, naming which backend a
//! unified command runs against.
//!
//! `Auto` takes the first configured backend in the command's own
//! priority order, a named value pins that one and bails when the
//! account declares no matching block. Protocol-specific commands
//! ignore the flag, since their backend is their name.
//!
//! A backend the build leaves out still names its configuration block,
//! which loads unread so one file serves every build: a command reaching
//! it fails coded `backend-not-built`, naming the cargo feature.

use std::{fmt, iter, str::FromStr};

use anyhow::{Error, Result, anyhow, bail};
use clap::{
    Parser,
    builder::{PossibleValue, PossibleValuesParser, TypedValueParser},
};
use pimalaya_cli::error::CodedError;

use crate::{config::AccountConfig, error::code::ErrorCode};

/// Every backend an account may configure, in the order `auto` resolves
/// them. Each one's cargo feature is its name.
pub const NAMES: [&str; 6] = ["vdir", "pimdir", "carddav", "jmap", "msgraph", "gpeople"];

/// Whether this build carries the backend `name`.
pub fn is_built(name: &str) -> bool {
    let mut compiled = Backend::COMPILED.iter();
    compiled.any(|backend| backend.name() == name)
}

/// What each backend of [`NAMES`] speaks, as the help names it.
const PROTOCOLS: [&str; 6] = [
    "vdir",
    "pimdir",
    "CardDAV",
    "JMAP",
    "Microsoft Graph",
    "Google People",
];

/// The value parser of `--backend`: `auto` then every backend an account
/// may name, built or not, so the help and a refused value list them all,
/// as Himalaya's do; one the build leaves out then fails naming its
/// feature.
pub fn parser() -> impl TypedValueParser<Value = Backend> {
    let auto = PossibleValue::new("auto")
        .help("Let the command pick the first backend it is configured for");
    let pinned = NAMES.into_iter().zip(PROTOCOLS).map(|(name, protocol)| {
        let help = format!("Pin the command to the account's {protocol} backend");
        PossibleValue::new(name).help(help)
    });

    let values = iter::once(auto).chain(pinned);
    PossibleValuesParser::new(values).try_map(|name| name.parse::<Backend>())
}

/// The failure of a command reaching the backend `name`, which this build
/// leaves out.
pub fn not_built(name: &str) -> Error {
    let message =
        format!("This build leaves out the `{name}` backend, rebuild with `--features {name}`");
    CodedError::new(ErrorCode::BackendNotBuilt, message).into()
}

/// The failure of a command over an account configuring no backend
/// `backend` allows.
pub fn unmatched(backend: Backend) -> Error {
    anyhow!("No backend matching `{backend}` is configured for this account")
}

/// The backend a unified command targets.
#[derive(Clone, Copy, Debug, Default, Parser, PartialEq, Eq)]
pub enum Backend {
    /// The first backend the account configures, in priority order.
    #[default]
    Auto,
    /// CardDAV, over io-webdav.
    #[cfg(feature = "carddav")]
    Carddav,
    /// JMAP for contacts, over io-jmap.
    #[cfg(feature = "jmap")]
    Jmap,
    /// Microsoft Graph, over io-msgraph.
    #[cfg(feature = "msgraph")]
    Msgraph,
    /// Google People, over io-gpeople.
    #[cfg(feature = "gpeople")]
    Gpeople,
    /// A local pimdir store, over io-pimdir.
    #[cfg(feature = "pimdir")]
    Pimdir,
    /// A local vdir folder, over io-vdir.
    #[cfg(feature = "vdir")]
    Vdir,
}

impl Backend {
    /// The backends this build carries, in the order of [`NAMES`].
    pub const COMPILED: &[Self] = &[
        #[cfg(feature = "vdir")]
        Self::Vdir,
        #[cfg(feature = "pimdir")]
        Self::Pimdir,
        #[cfg(feature = "carddav")]
        Self::Carddav,
        #[cfg(feature = "jmap")]
        Self::Jmap,
        #[cfg(feature = "msgraph")]
        Self::Msgraph,
        #[cfg(feature = "gpeople")]
        Self::Gpeople,
    ];

    /// The name of the backend, its value of `--backend` and its cargo
    /// feature.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            #[cfg(feature = "carddav")]
            Self::Carddav => "carddav",
            #[cfg(feature = "jmap")]
            Self::Jmap => "jmap",
            #[cfg(feature = "msgraph")]
            Self::Msgraph => "msgraph",
            #[cfg(feature = "gpeople")]
            Self::Gpeople => "gpeople",
            #[cfg(feature = "pimdir")]
            Self::Pimdir => "pimdir",
            #[cfg(feature = "vdir")]
            Self::Vdir => "vdir",
        }
    }

    /// Whether the flag lets a command reach `backend`.
    pub fn allows(self, backend: Self) -> bool {
        self == Self::Auto || self == backend
    }

    /// The backend the unified commands run on: the first one `config`
    /// declares that the flag allows, `None` without any.
    ///
    /// Fails coded `backend-not-built` when, under `auto`, that first one
    /// is left out of the build: the account's backend is the same in
    /// every build, so another build never silently takes the next one.
    pub fn resolve(self, config: &AccountConfig) -> Result<Option<Self>> {
        for name in config.backends() {
            match name.parse::<Self>() {
                Ok(found) if self.allows(found) => return Ok(Some(found)),
                Err(err) if self == Self::Auto => return Err(err),
                _ => continue,
            }
        }

        Ok(None)
    }
}

impl FromStr for Backend {
    type Err = Error;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        if name == Self::Auto.name() {
            return Ok(Self::Auto);
        }

        let mut compiled = Self::COMPILED.iter().copied();
        match compiled.find(|backend| backend.name() == name) {
            Some(backend) => Ok(backend),
            None if NAMES.contains(&name) => Err(not_built(name)),
            None => bail!("Invalid backend {name}"),
        }
    }
}

impl fmt::Display for Backend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}
