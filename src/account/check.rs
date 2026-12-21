//! # Account check command
//!
//! Reaches every backend the account configures and reports, one by one,
//! whether it answered.
//!
//! The backends of one account run on one raw client, so a secret command
//! two of them name is spawned once.

use std::path::PathBuf;

use anyhow::Result;
use clap::Parser;
#[cfg(network)]
use pimalaya_cli::account::BackendCheckTls;
use pimalaya_cli::{
    account::{AccountCheck, AccountCheckEvent, AccountCheckOutput, BackendCheck},
    error::{PartialOutcome, with_code},
    printer::Printer,
};
#[cfg(network)]
use pimalaya_config::net::{RustlsCryptoConfig, TlsConfig, TlsProviderConfig};

use crate::{
    backend::{Backend, not_built, unmatched},
    error::{code::ErrorCode, report::code},
    session::LoadedAccount,
};
#[cfg(feature = "carddav")]
use crate::{
    carddav::client::CarddavClient,
    client::{endpoint, opened},
    config::CarddavConfig,
    error::pim::report,
};
#[cfg(bindings)]
use crate::{client::Client, config::AccountConfig};

/// Validate the account configuration.
///
/// Picks the active account, from the global `--account` flag or from
/// the default, then reaches every backend `--backend` allows. Each
/// check walks the same handshake and authentication path the other
/// commands take, so a bad credential surfaces here. Under `auto`, a
/// backend the build leaves out fails coded `backend-not-built`.
///
/// Each backend prints an event as soon as it is checked, a sentence such
/// as `Checking carddav… OK, TLS` or `… FAIL (<why>)` on a terminal (none
/// when stdout is redirected), then a blank line and the report: how many
/// backends answered, then each failed one and why. A failed backend
/// exits the command with status 3, the report being the output rather
/// than a failure object.
///
/// JSON output: one `{"event": "backend-checked", "account", "backend",
/// "ok", "code", "error", "tls"}` line per backend as it is checked, then
/// `{"accounts": [{"account", "backends": [{"backend", "ok", "code",
/// "error", "tls"}]}]}`, `tls` `null` for a local backend or a cleartext
/// connection.
#[derive(Debug, Parser)]
pub struct AccountCheckCommand;

impl AccountCheckCommand {
    /// Checks every backend the account configures and `backend` allows,
    /// in the order `auto` resolves them, printing each as soon as it is
    /// checked, then the report.
    ///
    /// The report names every backend's outcome, so a failed one ends the
    /// command with the partial-outcome status.
    pub fn execute(
        self,
        printer: &mut impl Printer,
        config_paths: &[PathBuf],
        account_name: Option<&str>,
        backend: Backend,
    ) -> Result<()> {
        let loaded = LoadedAccount::load(config_paths, account_name)?;

        let mut names = loaded.config.backends();
        names.retain(|name| backend == Backend::Auto || *name == backend.name());

        if names.is_empty() {
            return Err(unmatched(backend));
        }

        #[cfg(bindings)]
        let mut client = Client::raw(&loaded);
        let mut backends = Vec::new();

        for (i, name) in names.iter().enumerate() {
            let check = match name.parse() {
                #[cfg(bindings)]
                Ok(backend) => check_backend(&mut client, &loaded.config, backend),
                #[cfg(not(bindings))]
                Ok(Backend::Auto) => backend_check(name, Ok(())),
                Err(_) => backend_check(name, Err(not_built(name))),
            };

            printer.event(AccountCheckEvent::BackendChecked {
                account: loaded.name.clone(),
                check: check.clone(),
                last: i + 1 == names.len(),
            })?;
            backends.push(check);
        }

        #[cfg(bindings)]
        client.close();

        let output = AccountCheckOutput {
            accounts: vec![AccountCheck {
                account: loaded.name,
                backends,
            }],
        };
        let ok = output.ok();
        printer.out(output)?;

        match ok {
            true => Ok(()),
            false => Err(PartialOutcome::default().into()),
        }
    }
}

/// Checks `backend`, which `config` declares, on `client`.
#[cfg(bindings)]
fn check_backend(
    client: &mut Client,
    config: &AccountConfig,
    backend: Backend,
) -> BackendCheck<ErrorCode> {
    let name = backend.name();
    match backend {
        Backend::Auto => backend_check(name, Err(unmatched(backend))),
        #[cfg(feature = "carddav")]
        Backend::Carddav => {
            let mut check = backend_check(name, connect_carddav(client));
            check.tls = config.carddav.as_ref().and_then(carddav_tls);
            check
        }
    }
}

/// Resolves the CardDAV context root, then walks the principal and the
/// addressbook home set, proving address, TLS and authentication work.
///
/// A `home` block skips that walk, so the check sends the home one
/// `PROPFIND` of depth 0 instead, which a refused credential fails.
/// A 401 to a block with no `auth` says the block configures none.
#[cfg(feature = "carddav")]
fn connect_carddav(client: &mut Client) -> Result<()> {
    use io_webdav::pim::WebdavPimRoot;

    client.open(Backend::Carddav)?;

    let endpoint = endpoint!(client, Carddav)?;
    if let WebdavPimRoot::Server(_) = endpoint.config.root {
        return Ok(());
    }

    let config = endpoint.config.clone();
    let mut carddav = CarddavClient {
        app: &mut client.app,
        session: opened(endpoint)?,
    };
    let answered = carddav.propfind_home();
    answered.map_err(|err| report(config.error(err)))
}

/// The row of a backend checked with `result`, a failure's code read as a
/// command's is.
fn backend_check(backend: &'static str, result: Result<()>) -> BackendCheck<ErrorCode> {
    BackendCheck::new(backend, result.map_err(|err| with_code(err, code)))
}

/// The TLS a CardDAV check connects with, none for an `http` URL.
#[cfg(feature = "carddav")]
fn carddav_tls(config: &CarddavConfig) -> Option<BackendCheckTls> {
    let cleartext = match (&config.home, &config.server) {
        (Some(home), _) => home.scheme() == "http",
        (None, Some(server)) => is_cleartext(server),
        (None, None) => false,
    };

    (!cleartext).then(|| trust(&config.tls))
}

/// Whether `server` names a cleartext scheme, `http` or JMAP's `jmap`.
#[cfg(any(feature = "carddav", feature = "jmap"))]
fn is_cleartext(server: &str) -> bool {
    let scheme = server.split_once("://").map(|(scheme, _)| scheme);
    scheme.is_some_and(|s| s.eq_ignore_ascii_case("http") || s.eq_ignore_ascii_case("jmap"))
}

/// The TLS a network backend's `tls` block configures.
#[cfg(network)]
fn trust(tls: &TlsConfig) -> BackendCheckTls {
    let provider = tls.provider.as_ref().map(|provider| match provider {
        TlsProviderConfig::Rustls => "rustls",
        TlsProviderConfig::NativeTls => "native-tls",
    });
    let crypto = tls.rustls.crypto.as_ref().map(|crypto| match crypto {
        RustlsCryptoConfig::Aws => "aws",
        RustlsCryptoConfig::Ring => "ring",
    });
    let client = tls.client.as_ref();

    BackendCheckTls {
        provider: provider.map(String::from),
        crypto: crypto.map(String::from),
        cert: tls.cert.as_ref().map(|cert| cert.display().to_string()),
        client_cert: client.map(|client| client.cert.display().to_string()),
    }
}

#[cfg(all(test, feature = "carddav"))]
mod tests {
    use std::path::PathBuf;

    use pimalaya_config::{net::TlsProviderConfig, secret::Secret};
    use secrecy::SecretString;
    use serde_json::{Value, json};

    use crate::{
        account::check::{backend_check, carddav_tls},
        config::{CarddavAuthConfig, CarddavConfig},
    };

    /// A CardDAV block over `server` or `home`, its bearer token made up.
    fn config(server: Option<String>, home: Option<&str>) -> CarddavConfig {
        CarddavConfig {
            server,
            home: home.map(|home| home.parse().unwrap()),
            tls: Default::default(),
            alpn: vec![String::from("http/1.1")],
            proxy: None,
            auth: CarddavAuthConfig::Bearer {
                token: Secret::Raw(SecretString::from("made-up")),
            },
        }
    }

    /// A row names the TLS its block configures over an `https` URL, and
    /// none over a cleartext `http` one.
    #[test]
    fn a_row_names_its_tls_unless_cleartext() {
        let mut secure = config(Some(String::from("https://127.0.0.1:1/")), None);
        secure.tls.provider = Some(TlsProviderConfig::NativeTls);
        secure.tls.cert = Some(PathBuf::from("/ca.pem"));
        let mut row = backend_check("carddav", Ok(()));
        row.tls = carddav_tls(&secure);
        let row = serde_json::to_value(row).unwrap();
        assert_eq!(
            row.get("tls"),
            Some(&json!({
                "provider": "native-tls",
                "crypto": null,
                "cert": "/ca.pem",
                "clientCert": null,
            })),
            "{row}"
        );

        let mut row = backend_check("carddav", Ok(()));
        row.tls = carddav_tls(&config(Some(String::from("http://127.0.0.1:1/")), None));
        let row = serde_json::to_value(row).unwrap();
        assert_eq!(row.get("tls"), Some(&Value::Null), "{row}");
    }
}
