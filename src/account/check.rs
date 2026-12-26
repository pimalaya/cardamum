//! # Account check command
//!
//! Reaches every backend the account configures and reports, one by one,
//! whether it answered.
//!
//! The backends of one account run on one raw client, so a secret command
//! two of them name is spawned once.

#[cfg(feature = "vdir")]
use std::path::Path;
use std::path::PathBuf;

use anyhow::Result;
#[cfg(feature = "vdir")]
use anyhow::bail;
use clap::Parser;
#[cfg(any(feature = "jmap", feature = "msgraph", feature = "gpeople"))]
use io_pim::{capability::PimCapability, collection::PimCollectionListParams, run::PimRun};
#[cfg(feature = "pimdir")]
use io_pimdir::client::pim::PimdirItemDomain;
#[cfg(network)]
use pimalaya_cli::account::BackendCheckTls;
use pimalaya_cli::{
    account::{AccountCheck, AccountCheckEvent, AccountCheckOutput, BackendCheck},
    error::{PartialOutcome, with_code},
    printer::Printer,
};
#[cfg(network)]
use pimalaya_config::net::{RustlsCryptoConfig, TlsConfig, TlsProviderConfig};

#[cfg(bindings)]
use crate::client::Client;
#[cfg(any(feature = "carddav", feature = "vdir", feature = "pimdir"))]
use crate::client::endpoint;
#[cfg(any(feature = "carddav", feature = "pimdir"))]
use crate::client::opened;
#[cfg(network)]
use crate::config::AccountConfig;
#[cfg(network)]
use crate::error::pim::report;
#[cfg(feature = "pimdir")]
use crate::pimdir::{client::PimdirClient, error::failure};
use crate::{
    backend::{Backend, not_built, unmatched},
    error::{code::ErrorCode, report::code},
    session::LoadedAccount,
};
#[cfg(feature = "carddav")]
use crate::{carddav::client::CarddavClient, config::CarddavConfig};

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
                #[cfg(network)]
                Ok(backend) => {
                    let mut check = backend_check(name, connect(&mut client, backend));
                    check.tls = backend_tls(&loaded.config, backend);
                    check
                }
                #[cfg(all(bindings, not(network)))]
                Ok(backend) => backend_check(name, connect(&mut client, backend)),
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

/// Checks `backend` on `client`, proving it answers.
#[cfg(bindings)]
fn connect(client: &mut Client, backend: Backend) -> Result<()> {
    match backend {
        Backend::Auto => Err(unmatched(backend)),
        #[cfg(feature = "carddav")]
        Backend::Carddav => connect_carddav(client),
        #[cfg(feature = "jmap")]
        Backend::Jmap => list_addressbooks(client, backend),
        #[cfg(feature = "msgraph")]
        Backend::Msgraph => list_addressbooks(client, backend),
        #[cfg(feature = "gpeople")]
        Backend::Gpeople => list_addressbooks(client, backend),
        #[cfg(feature = "pimdir")]
        Backend::Pimdir => connect_pimdir(client),
        #[cfg(feature = "vdir")]
        Backend::Vdir => connect_vdir(client),
    }
}

/// The TLS `backend` connects with under `config`, none for a local
/// backend or a cleartext server.
#[cfg(network)]
fn backend_tls(config: &AccountConfig, backend: Backend) -> Option<BackendCheckTls> {
    match backend {
        #[cfg(feature = "carddav")]
        Backend::Carddav => config.carddav.as_ref().and_then(carddav_tls),
        #[cfg(feature = "jmap")]
        Backend::Jmap => {
            let jmap = config.jmap.as_ref();
            let jmap = jmap.filter(|jmap| !is_cleartext(&jmap.server));
            jmap.map(|jmap| trust(&jmap.tls))
        }
        #[cfg(feature = "msgraph")]
        Backend::Msgraph => config.msgraph.as_ref().map(|msgraph| trust(&msgraph.tls)),
        #[cfg(feature = "gpeople")]
        Backend::Gpeople => config.gpeople.as_ref().map(|gpeople| trust(&gpeople.tls)),
        _ => None,
    }
}

/// Checks the vdir home is a directory, a local tree having nothing to
/// connect to.
#[cfg(feature = "vdir")]
fn connect_vdir(client: &mut Client) -> Result<()> {
    let root = &endpoint!(client, Vdir)?.config.root;
    if !Path::new(root.as_str()).is_dir() {
        bail!("Vdir home `{root}` does not exist or is not a directory");
    }

    Ok(())
}

/// Opens the pimdir store, reads its collection list and probes a producer.
///
/// That exercises the index the unified commands read through and the
/// staging lock their writes take, a local store having no handshake nor
/// authentication to check.
#[cfg(feature = "pimdir")]
fn connect_pimdir(client: &mut Client) -> Result<()> {
    client.open(Backend::Pimdir)?;

    let session = opened(endpoint!(client, Pimdir)?)?;
    let listed = session.list_item_collections(PimdirItemDomain::Contact);
    listed.map_err(failure)?;
    PimdirClient { session }.probe()
}

/// Opens `backend` and lists its address books, proving the token and
/// the API work: opening Graph or People sends nothing, and a JMAP
/// session may name an API out of reach.
#[cfg(any(feature = "jmap", feature = "msgraph", feature = "gpeople"))]
fn list_addressbooks(client: &mut Client, backend: Backend) -> Result<()> {
    client.open(backend)?;

    let backends = &mut client.backends.pim;
    backends.set_override(PimCapability::AddressbookList, backend.name());

    let listed = client
        .app
        .addressbook_list(backends, &PimCollectionListParams);
    listed.map(drop).map_err(report)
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

#[cfg(all(test, feature = "pimdir"))]
mod pimdir_tests {
    use std::fs::{self, OpenOptions};

    use anyhow::Result;
    use io_pimdir::client::PimdirStore;
    use pimalaya_cli::error::code_of;

    use crate::{
        account::check::{backend_check, connect_pimdir},
        backend::Backend,
        client::Client,
        config::{AccountConfig, Config, PimdirConfig},
        error::code::ErrorCode,
        session::LoadedAccount,
    };

    /// Checks the store `config` names, as the command does.
    fn checked(config: &PimdirConfig) -> Result<()> {
        let account = AccountConfig {
            pimdir: Some(config.clone()),
            ..Default::default()
        };
        let loaded = LoadedAccount::new(Config::default(), String::from("a"), account);
        connect_pimdir(&mut Client::unified(&loaded, Backend::Pimdir)?)
    }

    /// A store a reader opens but whose staging lock a producer cannot
    /// take fails the check rather than the first write.
    #[test]
    fn a_store_no_producer_opens_fails_the_check() {
        let dir = tempfile::tempdir().unwrap();
        PimdirStore::open(dir.path())
            .unwrap()
            .ensure_collection("book", "text/vcard")
            .unwrap();
        let lock = dir.path().join("objects.lock");
        let _ = fs::remove_file(&lock);
        fs::create_dir(&lock).unwrap();

        let config = PimdirConfig {
            root: dir.path().to_path_buf(),
            account: None,
        };
        assert!(checked(&config).is_err());
    }

    /// The check takes the staging lock through a producer probe, which
    /// leaves no file in the blob tree.
    #[test]
    fn a_check_leaves_no_body_behind() {
        let dir = tempfile::tempdir().unwrap();
        PimdirStore::open(dir.path())
            .unwrap()
            .ensure_collection("book", "text/vcard")
            .unwrap();

        let config = PimdirConfig {
            root: dir.path().to_path_buf(),
            account: None,
        };
        checked(&config).unwrap();

        let objects = dir.path().join("objects");
        let left: Vec<_> = match fs::read_dir(&objects) {
            Ok(entries) => entries.map(|entry| entry.unwrap().path()).collect(),
            Err(_) => Vec::new(),
        };
        assert!(left.is_empty(), "{left:?}");
    }

    /// A collector holding the staging lock fails the check at once with
    /// `store-busy`, rather than leaving it waiting, and the check stages
    /// nothing into the blob tree.
    #[test]
    fn a_held_staging_lock_fails_the_check_as_busy() {
        let dir = tempfile::tempdir().unwrap();
        PimdirStore::open(dir.path())
            .unwrap()
            .ensure_collection("book", "text/vcard")
            .unwrap();
        let collector = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.path().join("objects.lock"))
            .unwrap();
        collector.try_lock().unwrap();

        let config = PimdirConfig {
            root: dir.path().to_path_buf(),
            account: None,
        };
        let err = checked(&config).unwrap_err();
        assert_eq!(code_of(&err), Some(ErrorCode::StoreBusy), "{err:#}");

        // NOTE: the report carries the code too, as the failure object
        // of any other command would.
        let check = backend_check("pimdir", checked(&config));
        let check = serde_json::to_value(check).unwrap();
        assert_eq!(check["code"], "store-busy", "{check}");

        drop(collector);
        let check = backend_check("pimdir", checked(&config));
        let check = serde_json::to_value(check).unwrap();
        assert_eq!(check.get("code"), Some(&serde_json::Value::Null), "{check}");

        let objects = dir.path().join("objects");
        let left: Vec<_> = match fs::read_dir(&objects) {
            Ok(entries) => entries.map(|entry| entry.unwrap().path()).collect(),
            Err(_) => Vec::new(),
        };
        assert!(left.is_empty(), "{left:?}");
    }
}

#[cfg(all(test, feature = "vdir"))]
mod vdir_tests {
    use core::{fmt, slice};

    use std::{fs, path::Path};

    use anyhow::Result;
    use pimalaya_cli::{error::partial_outcome_of, output::Bytes, printer::Printer};
    use serde::Serialize;

    use crate::{account::check::AccountCheckCommand, backend::Backend};

    /// A printer keeping what it is handed, as text.
    #[derive(Default)]
    struct Capture(String);

    impl Printer for Capture {
        fn out<T: fmt::Display + Serialize>(&mut self, data: T) -> Result<()> {
            self.0.push_str(&data.to_string());
            Ok(())
        }

        fn event<T: fmt::Display + serde::Serialize>(&mut self, _event: T) -> Result<()> {
            Ok(())
        }

        fn out_bytes(&mut self, _bytes: Bytes) -> Result<()> {
            Ok(())
        }

        fn is_json(&self) -> bool {
            false
        }
    }

    /// A script reads the verdict from the exit code, so a backend that
    /// fails fails the command, naming it and why.
    #[test]
    fn a_failed_backend_fails_the_check() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.toml");
        let check = |home: &Path| {
            fs::write(
                &config,
                format!(
                    "[accounts.test]\ndefault = true\nvdir.root = {:?}\n",
                    home.display().to_string(),
                ),
            )
            .unwrap();
            let mut printer = Capture::default();
            let result = AccountCheckCommand.execute(
                &mut printer,
                slice::from_ref(&config),
                None,
                Backend::Auto,
            );
            (result, printer.0)
        };

        let (result, out) = check(dir.path());
        result.unwrap();
        assert_eq!(out.trim_end(), "1/1 backends of test answered");

        // NOTE: the report still prints, the failure only setting the
        // partial-outcome exit status.
        let (result, out) = check(&dir.path().join("missing"));
        let err = result.unwrap_err();
        let partial = partial_outcome_of(&err);
        assert_eq!(partial.map(|partial| partial.status()), Some(3), "{err:#}");
        let vdir = out.lines().find(|line| line.starts_with("vdir:"));
        let vdir = vdir.unwrap_or_default();
        assert!(
            vdir.contains("FAIL (") && vdir.contains("does not exist"),
            "{out}"
        );
    }
}

#[cfg(all(test, feature = "carddav"))]
mod carddav_tests {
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
