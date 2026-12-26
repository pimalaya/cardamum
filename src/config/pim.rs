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
#[cfg(feature = "gpeople")]
use io_gpeople::pim::GpeoplePimConfig;
#[cfg(feature = "jmap")]
use io_jmap::pim::{JmapPimAuth, JmapPimConfig};
#[cfg(feature = "msgraph")]
use io_msgraph::pim::MsgraphPimConfig;
#[cfg(network)]
use io_net::connect::NetProfile;
use io_pim::backends::PimBackends;
use io_pim::endpoint::PimEndpoint;
#[cfg(not(bindings))]
use io_pim::endpoint::PimNone;
#[cfg(feature = "pimdir")]
use io_pimdir::client::pim::PimdirPimConfig;
#[cfg(feature = "vdir")]
use io_vdir::{path::VdirPath, pim::VdirPimConfig};
#[cfg(feature = "carddav")]
use io_webdav::pim::{WebdavPimAuth, WebdavPimRoot, carddav::CarddavPimConfig};
#[cfg(network)]
use pimalaya_config::net::{ProxyConfig, TlsConfig};
#[cfg(bindings)]
use pimalaya_config::secret::Secret;
#[cfg(feature = "jmap")]
use url::Url;

#[cfg(feature = "carddav")]
use crate::config::{CarddavAuthConfig, CarddavConfig};
use crate::{backend::Backend, config::AccountConfig};
#[cfg(feature = "jmap")]
use crate::{
    config::{JmapAuthConfig, JmapConfig},
    jmap::client::parse_jmap_server,
};

/// The process name each staged action records (pimdir STORAGE §15.1).
///
/// Diagnostic only: it says who asked, never who applies.
#[cfg(feature = "pimdir")]
const PRODUCER: &str = "cardamum";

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

#[cfg(network)]
impl PimNetTables {
    /// The tables `tls` and `proxy` of `backend`, under the profile its
    /// place among the kinds numbers.
    fn new(backend: Backend, tls: &TlsConfig, proxy: Option<&ProxyConfig>) -> Self {
        Self {
            profile: NetProfile(backend as u32),
            tls: tls.clone(),
            proxy: proxy.cloned(),
        }
    }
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
}

impl AccountBackends {
    /// Translates the blocks this build compiles and `filter` allows.
    pub fn of(config: &AccountConfig, filter: Backend) -> Self {
        let mut account = Self {
            pim: PimBackends::new(),
            #[cfg(bindings)]
            pending: Vec::new(),
        };

        for backend in Backend::COMPILED {
            if filter.allows(*backend) {
                account.push(config, *backend);
            }
        }

        account
    }

    /// Adds the backend of the `backend` block, under its name; nothing
    /// without a block.
    #[cfg_attr(not(bindings), allow(unused_variables))]
    fn push(&mut self, config: &AccountConfig, backend: Backend) {
        match backend {
            Backend::Auto => {}
            #[cfg(feature = "vdir")]
            Backend::Vdir => {
                let Some(vdir) = &config.vdir else {
                    return;
                };
                let root = VdirPath::from(vdir.root.clone());
                let endpoint = PimEndpoint::new(VdirPimConfig { root }, None);
                let pending = PimPending::default();
                self.bind(backend, AccountBackend::Vdir(endpoint), pending);
            }
            #[cfg(feature = "pimdir")]
            Backend::Pimdir => {
                let Some(pimdir) = &config.pimdir else {
                    return;
                };
                let binding = PimdirPimConfig {
                    root: pimdir.root.clone(),
                    account: pimdir.account.clone(),
                    producer: String::from(PRODUCER),
                    outbox: None,
                    copy: false,
                };
                let endpoint = PimEndpoint::new(binding, None);
                let pending = PimPending::default();
                self.bind(backend, AccountBackend::Pimdir(endpoint), pending);
            }
            #[cfg(feature = "carddav")]
            Backend::Carddav => {
                let Some(carddav) = &config.carddav else {
                    return;
                };
                let net = PimNetTables::new(backend, &carddav.tls, carddav.proxy.as_ref());
                let (binding, secret, broken) = carddav_config(carddav, net.profile);
                let endpoint = PimEndpoint::new(binding, secret.clone());
                let pending = PimPending {
                    secret,
                    net: Some(net),
                    broken,
                };
                self.bind(backend, AccountBackend::Carddav(endpoint), pending);
            }
            #[cfg(feature = "jmap")]
            Backend::Jmap => {
                let Some(jmap) = &config.jmap else {
                    return;
                };
                let net = PimNetTables::new(backend, &jmap.tls, jmap.proxy.as_ref());
                let (binding, secret, broken) = jmap_config(jmap, net.profile);
                let endpoint = PimEndpoint::new(binding, Some(secret.clone()));
                let pending = PimPending {
                    secret: Some(secret),
                    net: Some(net),
                    broken,
                };
                self.bind(backend, AccountBackend::Jmap(endpoint), pending);
            }
            #[cfg(feature = "msgraph")]
            Backend::Msgraph => {
                let Some(msgraph) = &config.msgraph else {
                    return;
                };
                let net = PimNetTables::new(backend, &msgraph.tls, msgraph.proxy.as_ref());
                let binding = MsgraphPimConfig {
                    user_id: msgraph.user_id.clone(),
                    alpn: msgraph.alpn.clone(),
                    profile: net.profile,
                };
                let secret = Some(msgraph.auth.token.clone());
                let endpoint = PimEndpoint::new(binding, secret.clone());
                let pending = PimPending {
                    secret,
                    net: Some(net),
                    broken: None,
                };
                self.bind(backend, AccountBackend::Msgraph(endpoint), pending);
            }
            #[cfg(feature = "gpeople")]
            Backend::Gpeople => {
                let Some(gpeople) = &config.gpeople else {
                    return;
                };
                let net = PimNetTables::new(backend, &gpeople.tls, gpeople.proxy.as_ref());
                let binding = GpeoplePimConfig {
                    alpn: gpeople.alpn.clone(),
                    profile: net.profile,
                };
                let secret = Some(gpeople.auth.token.clone());
                let endpoint = PimEndpoint::new(binding, secret.clone());
                let pending = PimPending {
                    secret,
                    net: Some(net),
                    broken: None,
                };
                self.bind(backend, AccountBackend::Gpeople(endpoint), pending);
            }
        }
    }

    /// Adds `binding` as `backend`, waiting for `pending`.
    #[cfg(bindings)]
    fn bind(&mut self, backend: Backend, binding: AccountBackend, pending: PimPending) {
        self.pim.push(backend.name(), binding);
        self.pending.push((backend, pending));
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

/// The binding of a `jmap` block connecting with `profile`, the secret of
/// its credential, and its error when its `server` is no address, a
/// loopback one then standing for it.
#[cfg(feature = "jmap")]
fn jmap_config(config: &JmapConfig, profile: NetProfile) -> (JmapPimConfig, Secret, Option<Error>) {
    let (auth, secret) = match config.auth.clone() {
        JmapAuthConfig::Header(header) => (JmapPimAuth::Header, header),
        JmapAuthConfig::Bearer { token } => (JmapPimAuth::Bearer, token),
        JmapAuthConfig::Basic { username, password } => (JmapPimAuth::Basic { username }, password),
    };

    let (server, broken) = match parse_jmap_server(&config.server) {
        Ok(server) => (server, None),
        Err(err) => {
            let server = Url::parse("https://localhost/").expect("a valid URL");
            (server, Some(err))
        }
    };

    let binding = JmapPimConfig {
        server,
        alpn: config.alpn.clone(),
        auth,
        identity_id: None,
        drafts_mailbox_id: None,
        sent_mailbox_id: None,
        profile,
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
}
