//! # PIM configuration
//!
//! An account's blocks translated by hand into the backends a client runs
//! on ([`AccountBackends`]): one per block the build compiles and the
//! caller allows, under the name of its backend (`carddav`), holding the
//! binding's configuration and the source of its secret.
//!
//! A block that cannot be translated still becomes a backend, its error
//! raised only when a command reaches it, so an account whose CardDAV
//! block is wrong still reads its vdir.
//!
//! The `tls` and `proxy` tables stay cardamum's, each network backend
//! numbered a profile of its own, which the client registers in the net
//! module when a command first reaches it.

#[cfg(bindings)]
use anyhow::Error;
#[cfg(feature = "carddav")]
use anyhow::anyhow;
#[cfg(network)]
use io_net::connect::NetProfile;
use io_pim::backends::PimBackends;
#[cfg(any(feature = "carddav", not(bindings)))]
use io_pim::endpoint::PimEndpoint;
#[cfg(not(bindings))]
use io_pim::endpoint::PimNone;
#[cfg(feature = "carddav")]
use io_webdav::pim::{WebdavPimAuth, WebdavPimRoot, carddav::CarddavPimConfig};
#[cfg(network)]
use pimalaya_config::net::{ProxyConfig, TlsConfig};
#[cfg(bindings)]
use pimalaya_config::secret::Secret;

#[cfg(feature = "carddav")]
use crate::config::{CarddavAuthConfig, CarddavConfig};
use crate::{backend::Backend, config::AccountConfig};

/// A backend of an account: a variant per binding the build compiles.
#[cfg(bindings)]
pub type AccountBackend = io_pim_backends::Backend;

/// A backend of an account: one serving nothing, never built, the build
/// compiling no binding.
#[cfg(not(bindings))]
pub type AccountBackend = PimEndpoint<PimNone>;

/// The network tables of a backend: its `tls` and its `proxy`, the
/// account's inherited, and the profile it connects with.
#[cfg(network)]
pub struct PimNetTables {
    /// The profile the backend connects with.
    pub profile: NetProfile,
    /// The `tls` table.
    pub tls: TlsConfig,
    /// The `proxy` table, `None` reading the environment's.
    pub proxy: Option<ProxyConfig>,
}

/// What a backend waits for before it opens, each done once, in order.
#[cfg(bindings)]
#[derive(Default)]
pub struct PimPending {
    /// The secret to resolve.
    pub secret: Option<Secret>,
    /// The network tables to register.
    #[cfg(network)]
    pub net: Option<PimNetTables>,
    /// The error of a block that could not be translated, to raise.
    pub broken: Option<Error>,
}

/// An account's blocks as the backends a client runs on.
pub struct AccountBackends {
    /// The backends, in the order `auto` resolves them.
    pub pim: PimBackends<AccountBackend>,
    /// What each backend not reached yet waits for.
    #[cfg(bindings)]
    pub pending: Vec<(Backend, PimPending)>,
    /// How many profiles were numbered, a backend built again getting a
    /// new one.
    #[cfg(network)]
    profiles: u32,
}

impl AccountBackends {
    /// Translates the blocks this build compiles and `filter` allows.
    pub fn of(config: &AccountConfig, filter: Backend) -> Self {
        let mut account = Self {
            pim: PimBackends::new(),
            #[cfg(bindings)]
            pending: Vec::new(),
            #[cfg(network)]
            profiles: 0,
        };

        for backend in Backend::COMPILED {
            if filter.allows(*backend) {
                account.push(config, *backend);
            }
        }

        account
    }

    /// Adds the backend of the `backend` block, under its name, in place
    /// of the one built before; nothing without a block.
    #[cfg_attr(not(bindings), allow(unused_variables))]
    pub fn push(&mut self, config: &AccountConfig, backend: Backend) {
        match backend {
            Backend::Auto => {}
            #[cfg(feature = "carddav")]
            Backend::Carddav => {
                let Some(carddav) = &config.carddav else {
                    return;
                };
                let net = self.net(&carddav.tls, carddav.proxy.as_ref());
                let (binding, secret, broken) = carddav_config(carddav, net.profile);
                let endpoint = PimEndpoint::new(binding, secret.clone());
                let pending = PimPending {
                    secret,
                    net: Some(net),
                    broken,
                };
                self.bind(backend, AccountBackend::Carddav(endpoint), pending);
            }
        }
    }

    /// Adds `binding` as `backend`, waiting for `pending`.
    #[cfg(bindings)]
    fn bind(&mut self, backend: Backend, binding: AccountBackend, pending: PimPending) {
        self.pim.push(backend.name(), binding);
        self.pending.retain(|(known, _)| *known != backend);
        self.pending.push((backend, pending));
    }

    /// The network tables `tls` and `proxy` under the next profile.
    #[cfg(network)]
    fn net(&mut self, tls: &TlsConfig, proxy: Option<&ProxyConfig>) -> PimNetTables {
        let profile = NetProfile(self.profiles);
        self.profiles += 1;
        PimNetTables {
            profile,
            tls: tls.clone(),
            proxy: proxy.cloned(),
        }
    }
}

/// The binding of a `carddav` block connecting with `profile`, the secret
/// of its credential, and its error when it names no address, the binding
/// then standing for it.
#[cfg(feature = "carddav")]
fn carddav_config(
    config: &CarddavConfig,
    profile: NetProfile,
) -> (CarddavPimConfig, Option<Secret>, Option<Error>) {
    let (auth, secret) = match &config.auth {
        CarddavAuthConfig::None => (WebdavPimAuth::None, None),
        CarddavAuthConfig::Basic { username, password } => {
            let username = username.clone();
            (WebdavPimAuth::Basic { username }, Some(password.clone()))
        }
        CarddavAuthConfig::Bearer { token } => (WebdavPimAuth::Bearer, Some(token.clone())),
    };

    let (root, broken) = match (&config.home, &config.server) {
        (Some(home), _) => (WebdavPimRoot::Home(home.clone()), None),
        (None, Some(server)) => (WebdavPimRoot::Server(server.clone()), None),
        (None, None) => {
            let broken = anyhow!("CardDAV config needs `server` or `home`");
            (WebdavPimRoot::Server(String::new()), Some(broken))
        }
    };

    let binding = CarddavPimConfig {
        root,
        alpn: config.alpn.clone(),
        auth,
        profile,
        warn: |warning| log::warn!("{warning}"),
    };
    (binding, secret, broken)
}

#[cfg(all(test, feature = "carddav"))]
mod tests {
    use pimalaya_config::toml::TomlConfig;

    use crate::config::{Config, pim::*};

    /// The backends of the account `a` of the configuration `toml`.
    fn backends(toml: &str) -> AccountBackends {
        let mut config: Config = toml::from_str(toml).unwrap();
        let (_, account) = config.take_account(Some("a")).unwrap();
        AccountBackends::of(&account, Backend::Auto)
    }

    /// `home` wins over `server`, and a block naming neither still becomes
    /// a backend, its error waiting for a command to reach it.
    #[test]
    fn a_carddav_block_becomes_a_backend_whatever_its_address() {
        let root = |toml: &str| {
            let account = backends(toml);
            let broken = account.pending[0].1.broken.as_ref();
            let broken = broken.map(ToString::to_string);
            let Some(AccountBackend::Carddav(endpoint)) = account.pim.get("carddav") else {
                panic!("no CardDAV backend");
            };
            (endpoint.config.root.clone(), broken)
        };

        let toml = "[accounts.a]\ncarddav.server = \"dav.example.org\"\n";
        let server = WebdavPimRoot::Server("dav.example.org".into());
        assert_eq!(root(toml), (server, None));

        let toml = format!("{toml}carddav.home = \"https://dav.example.org/a/\"\n");
        let (home, broken) = root(&toml);
        assert!(matches!(home, WebdavPimRoot::Home(_)));
        assert_eq!(broken, None);

        let (_, broken) = root("[accounts.a]\ncarddav.auth = \"none\"\n");
        let expected = "CardDAV config needs `server` or `home`";
        assert_eq!(broken.as_deref(), Some(expected));
    }

    /// A backend built again takes a profile of its own, the net module
    /// refusing one added before.
    #[test]
    fn a_backend_built_again_takes_a_new_profile() {
        let toml = "[accounts.a]\ncarddav.home = \"http://localhost/a/\"\n";
        let mut config: Config = toml::from_str(toml).unwrap();
        let (_, account) = config.take_account(Some("a")).unwrap();

        let mut backends = AccountBackends::of(&account, Backend::Carddav);
        backends.push(&account, Backend::Carddav);

        let [(_, pending)] = &backends.pending[..] else {
            panic!("not one backend");
        };
        assert_eq!(pending.net.as_ref().unwrap().profile, NetProfile(1));
        assert_eq!(backends.pim.iter().count(), 1);
    }
}
