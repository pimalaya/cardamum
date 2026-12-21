//! # Account check command
//!
//! Reaches every backend the account configures and reports, one by one,
//! whether it answered.
//!
//! The backends of one account resolve their credentials through the
//! same secret resolver, so a command two of them name is spawned once.

use std::path::PathBuf;

use anyhow::{Result, bail};
use clap::Parser;
#[cfg(any(
    feature = "carddav",
    feature = "jmap",
    feature = "msgraph",
    feature = "gpeople"
))]
use pimalaya_cli::account::BackendCheckTls;
use pimalaya_cli::{
    account::{AccountCheck, AccountCheckOutput, BackendCheck},
    error::{PartialOutcome, with_code},
    printer::Printer,
};
use pimalaya_config::toml::TomlConfig;
#[cfg(any(
    feature = "carddav",
    feature = "jmap",
    feature = "msgraph",
    feature = "gpeople"
))]
use pimalaya_config::{net::TlsConfig, secret::SecretResolver};

#[cfg(feature = "carddav")]
use crate::config::CarddavConfig;
#[cfg(feature = "gpeople")]
use crate::config::GpeopleConfig;
#[cfg(feature = "jmap")]
use crate::config::JmapConfig;
#[cfg(feature = "msgraph")]
use crate::config::MsgraphConfig;
#[cfg(feature = "pimdir")]
use crate::config::PimdirConfig;
#[cfg(feature = "vdir")]
use crate::config::VdirConfig;
use crate::{
    backend::{Backend, NAMES, is_built, not_built},
    config::Config,
    error::{self, ErrorCode},
};

/// Validate the account configuration.
///
/// Picks the active account, from the global `--account` flag or from
/// the default, then reaches every backend `--backend` allows. Each
/// check walks the same handshake and authentication path the other
/// commands take, so a bad credential surfaces here. Under `auto`, a
/// backend the build leaves out fails coded `backend-not-built`.
///
/// The report is printed whole, each backend with its outcome and, when
/// it failed, its code and why. A failed backend exits the command with
/// status 3, the report being the output rather than a failure object.
///
/// JSON output: `{"accounts": [{"account", "backends": [{"backend", "ok",
/// "code", "error", "tls"}]}]}`, `tls` `null` for a local backend or a
/// cleartext connection.
#[derive(Debug, Parser)]
pub struct AccountCheckCommand;

impl AccountCheckCommand {
    #[cfg_attr(
        not(any(
            feature = "vdir",
            feature = "pimdir",
            feature = "carddav",
            feature = "jmap",
            feature = "msgraph",
            feature = "gpeople"
        )),
        allow(unused_mut, unused_variables)
    )]
    pub fn execute(
        self,
        printer: &mut impl Printer,
        config_paths: &[PathBuf],
        account_name: Option<&str>,
        backend: Backend,
    ) -> Result<()> {
        let mut config = Config::load(config_paths)?;
        let (name, account_config) = config.take_account(account_name)?;

        let mut report = AccountCheck {
            account: name,
            backends: Vec::new(),
        };

        #[cfg(any(
            feature = "carddav",
            feature = "jmap",
            feature = "msgraph",
            feature = "gpeople"
        ))]
        let mut resolver = SecretResolver::new();

        #[cfg(feature = "vdir")]
        if backend.allows_vdir()
            && let Some(vdir_config) = &account_config.vdir
        {
            report
                .backends
                .push(backend_check("vdir", connect_vdir(vdir_config)));
        }

        #[cfg(feature = "pimdir")]
        if backend.allows_pimdir()
            && let Some(pimdir_config) = &account_config.pimdir
        {
            report
                .backends
                .push(backend_check("pimdir", connect_pimdir(pimdir_config)));
        }

        #[cfg(feature = "carddav")]
        if backend.allows_carddav()
            && let Some(carddav_config) = &account_config.carddav
        {
            let mut check =
                backend_check("carddav", connect_carddav(carddav_config, &mut resolver));
            check.tls = carddav_tls(carddav_config);
            report.backends.push(check);
        }

        #[cfg(feature = "jmap")]
        if backend.allows_jmap()
            && let Some(jmap_config) = &account_config.jmap
        {
            let mut check = backend_check("jmap", connect_jmap(jmap_config, &mut resolver));
            check.tls = (!is_cleartext(&jmap_config.server)).then(|| trust(&jmap_config.tls));
            report.backends.push(check);
        }

        #[cfg(feature = "msgraph")]
        if backend.allows_msgraph()
            && let Some(msgraph_config) = &account_config.msgraph
        {
            let mut check =
                backend_check("msgraph", connect_msgraph(msgraph_config, &mut resolver));
            check.tls = Some(trust(&msgraph_config.tls));
            report.backends.push(check);
        }

        #[cfg(feature = "gpeople")]
        if backend.allows_gpeople()
            && let Some(gpeople_config) = &account_config.gpeople
        {
            let mut check =
                backend_check("gpeople", connect_gpeople(gpeople_config, &mut resolver));
            check.tls = Some(trust(&gpeople_config.tls));
            report.backends.push(check);
        }

        // NOTE: under `auto`, a backend the build leaves out is reported
        // rather than skipped, at its place in the resolution order.
        if backend == Backend::Auto {
            let names = account_config.backends().into_iter();
            for name in names.filter(|name| !is_built(name)) {
                let check = backend_check(name, Err(not_built(name)));
                report.backends.push(check);
            }
            report
                .backends
                .sort_by_key(|check| NAMES.iter().position(|name| *name == check.backend));
        }

        if report.backends.is_empty() {
            bail!("No backend matching `{backend}` is configured for this account");
        }

        let output = AccountCheckOutput {
            accounts: vec![report],
        };
        let failed = !output.ok();
        printer.out(output)?;

        // NOTE: the report names every backend's outcome, so a failed one
        // ends the command with the partial-outcome status rather than a
        // failure object.
        if failed {
            return Err(PartialOutcome::default().into());
        }

        Ok(())
    }
}

/// Checks the vdir home is a directory, a local tree having nothing to
/// connect to.
#[cfg(feature = "vdir")]
fn connect_vdir(vdir_config: &VdirConfig) -> Result<()> {
    use std::path::Path;

    let home = Path::new(&vdir_config.root);
    if !home.is_dir() {
        bail!(
            "Vdir home `{}` does not exist or is not a directory",
            home.display()
        );
    }

    Ok(())
}

/// Opens the pimdir store, reads its collection list and probes a producer.
///
/// That exercises the index the unified commands read through and the
/// staging lock their writes take, a local store having no handshake nor
/// authentication to check.
#[cfg(feature = "pimdir")]
fn connect_pimdir(pimdir_config: &PimdirConfig) -> Result<()> {
    use crate::pimdir::backend::PimdirBackend;

    PimdirBackend::new(pimdir_config.clone())?.check()
}

/// Resolves the CardDAV context root, then walks the principal and the
/// addressbook home set, proving address, TLS and authentication work.
///
/// A `home` block skips that walk, so the check sends the home one
/// `PROPFIND` of depth 0 instead, which a refused credential fails.
/// A 401 to a block with no `auth` says the block configures none.
#[cfg(feature = "carddav")]
fn connect_carddav(carddav_config: &CarddavConfig, resolver: &mut SecretResolver) -> Result<()> {
    use crate::carddav::client::{open_carddav_client, propfind_home, unauthenticated};

    let auth = &carddav_config.auth;
    let mut client = open_carddav_client(carddav_config.clone(), resolver)
        .map_err(|err| unauthenticated(err, auth))?;

    if carddav_config.home.is_some() {
        propfind_home(&mut client).map_err(|err| unauthenticated(err.into(), auth))?;
    }

    Ok(())
}

/// Establishes the JMAP session, proving address, TLS and authentication
/// work.
#[cfg(feature = "jmap")]
fn connect_jmap(jmap_config: &JmapConfig, resolver: &mut SecretResolver) -> Result<()> {
    use crate::jmap::backend::JmapBackend;

    JmapBackend::new(jmap_config.clone(), resolver)?;

    Ok(())
}

/// Lists the Graph contact folders, proving the token grants access to
/// the contacts API.
#[cfg(feature = "msgraph")]
fn connect_msgraph(msgraph_config: &MsgraphConfig, resolver: &mut SecretResolver) -> Result<()> {
    use crate::msgraph::backend::MsgraphBackend;

    let mut client = MsgraphBackend::new(msgraph_config.clone(), resolver)?;
    client.list_addressbooks()?;

    Ok(())
}

/// Lists the People contact groups, proving the token grants access to
/// the contacts API.
#[cfg(feature = "gpeople")]
fn connect_gpeople(gpeople_config: &GpeopleConfig, resolver: &mut SecretResolver) -> Result<()> {
    use crate::gpeople::backend::GpeopleBackend;

    let mut client = GpeopleBackend::new(gpeople_config.clone(), resolver)?;
    client.list_addressbooks()?;

    Ok(())
}

/// The row of `backend` in the report, coded as the failure object of any
/// other command would be, a code read off a typed error included.
fn backend_check(backend: &'static str, result: Result<()>) -> BackendCheck<ErrorCode> {
    BackendCheck::new(backend, result.map_err(|err| with_code(err, error::code)))
}

/// The TLS of a CardDAV block, `None` when its home or server names a
/// cleartext `http` URL.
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

/// The check row's TLS, as `tls` configures it: `None` where the build's
/// default answers.
#[cfg(any(
    feature = "carddav",
    feature = "jmap",
    feature = "msgraph",
    feature = "gpeople"
))]
fn trust(tls: &TlsConfig) -> BackendCheckTls {
    use pimalaya_config::net::{RustlsCryptoConfig, TlsProviderConfig};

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
mod tests {
    use std::fs::{self, OpenOptions};

    use io_pimdir::client::PimdirStore;
    use pimalaya_cli::error::code_of;

    use crate::account::check::*;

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
        assert!(connect_pimdir(&config).is_err());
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
        connect_pimdir(&config).unwrap();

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
        let err = connect_pimdir(&config).unwrap_err();
        assert_eq!(code_of(&err), Some(ErrorCode::StoreBusy), "{err:#}");

        // NOTE: the report carries the code too, as the failure object
        // of any other command would.
        let check = backend_check("pimdir", connect_pimdir(&config));
        let check = serde_json::to_value(check).unwrap();
        assert_eq!(check["code"], "store-busy", "{check}");

        drop(collector);
        let check = backend_check("pimdir", connect_pimdir(&config));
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
        let vdir = out.lines().find(|line| line.starts_with("vdir:"));
        assert_eq!(
            vdir.map(|line| line.split_whitespace().last()),
            Some(Some("OK")),
            "{out}"
        );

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
