//! # Network catalogue
//!
//! The io-free catalogue cardamum runs the coroutines of io-http,
//! io-webdav, io-jmap, io-msgraph and io-gpeople on: its net module
//! ([`host`]), io-net-std's blocking one over real sockets, and the
//! environment, where the system proxy is read.
//!
//! Each network backend builds one [`App`] from its block ([`App::build`])
//! and keeps it beside the session state its library lends to every
//! command, so that its connections outlive one command. The `App` shares
//! its view and borrows nothing.
//!
//! Every socket operation (a connect, a TLS handshake, a read asking no
//! deadline, a write) waits [`NET_TIMEOUT`] at most, as
//! cairn/spec/backends.md asks.

pub mod host;

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use anyhow::Result;
use io_free::{app, buffer::ReadBuffers};
use io_http::rfc9112::read_headers::HTTP_DEFAULT_MAX_HEADERS_LEN;
use io_net::connect::NetProfile;
use io_net_std::{
    proxy::NetProxy,
    view::{NetProfileView, NetView},
};
use pimalaya_config::{
    net::{ProxyConfig, TlsConfig, view::profile_view},
    secret::SecretResolver,
};

use crate::boot;

app! {
    net: crate::net::host;
    env: io_env_std;
}

/// How long a connect, a TLS handshake, a read or a write waits for the
/// server: one minute, each socket operation its own budget.
pub const NET_TIMEOUT: Duration = Duration::from_secs(60);

/// The size the read buffers start at, in octets.
const READ_BUFFER_SIZE: usize = 16 * 1024;

/// The size a read buffer may grow to, in octets: past the largest head.
///
/// A head too long fails in its coroutine before the buffer is full; a
/// body moves out as it is read and never needs it.
const READ_BUFFER_LIMIT: usize = 16 * HTTP_DEFAULT_MAX_HEADERS_LEN;

/// The configuration a network catalogue is built from: the view its net
/// module shares.
struct NetConfig(Arc<NetView>);

impl AsRef<Arc<NetView>> for NetConfig {
    fn as_ref(&self) -> &Arc<NetView> {
        &self.0
    }
}

impl App<'static> {
    /// The catalogue of a backend connecting with `tls` and `proxy`.
    ///
    /// An absent proxy reads the environment's at each connection. Nothing
    /// connects yet. The proxy URL is checked first, a refused one failing
    /// with its reason as the error itself, then the proxy password is
    /// resolved through `secrets`, beside a username alone, so no command
    /// runs for a table refused anyway.
    pub fn build(
        tls: &TlsConfig,
        proxy: Option<&ProxyConfig>,
        secrets: &mut SecretResolver,
    ) -> Result<Self> {
        if let Some(proxy) = proxy {
            NetProxy::from_url(&proxy.url)?;

            if proxy.username.is_some()
                && let Some(password) = &proxy.password
            {
                boot::secret(secrets, password)?;
            }
        }

        let profile = profile_view(tls, proxy, secrets)?;
        Ok(Self::timed(profile))
    }

    /// The catalogue of a profile whose every socket operation waits
    /// [`NET_TIMEOUT`] at most.
    fn timed(profile: NetProfileView) -> Self {
        let view = net_view(profile, NET_TIMEOUT);
        let mut app = Self::new(&NetConfig(Arc::new(view)));
        app.buffers = ReadBuffers::new(READ_BUFFER_SIZE, READ_BUFFER_LIMIT);
        app
    }
}

/// The view of a catalogue connecting with `profile`, its default and
/// only profile, every socket operation (a connect, a TLS handshake, a
/// read, a write) waiting `timeout` at most.
fn net_view(profile: NetProfileView, timeout: Duration) -> NetView {
    NetView {
        profiles: BTreeMap::from([(NetProfile::default(), profile)]),
        connect_timeout: Some(timeout),
        read_timeout: Some(timeout),
        write_timeout: Some(timeout),
        tls_accept: None,
    }
}

#[cfg(test)]
mod tests {
    use io_net::connect::NetProfile;
    use io_net_std::{proxy::NetProxy, view::NetProfileView};
    use pimalaya_config::{
        command::CommandConfig,
        net::{ProxyConfig, TlsConfig},
        secret::{Secret, SecretResolver},
    };

    use crate::net::{App, NET_TIMEOUT, net_view};

    /// Every socket operation of a catalogue waits [`NET_TIMEOUT`] at
    /// most, a connect and a TLS handshake as a read or a write, on the
    /// default profile alone.
    #[test]
    fn every_socket_operation_waits_the_network_timeout() {
        let profile = NetProfileView {
            proxy: NetProxy::None,
            ..NetProfileView::default()
        };

        let view = net_view(profile, NET_TIMEOUT);

        assert_eq!(view.connect_timeout, Some(NET_TIMEOUT));
        assert_eq!(view.read_timeout, Some(NET_TIMEOUT));
        assert_eq!(view.write_timeout, Some(NET_TIMEOUT));
        assert!(view.tls_accept.is_none());
        assert_eq!(view.profiles.len(), 1);
        let profile = &view.profiles[&NetProfile::default()];
        assert!(matches!(profile.proxy, NetProxy::None));
    }

    /// A proxy table whose password is a command failing if it runs.
    fn proxy(url: &str, username: Option<&str>) -> ProxyConfig {
        let command = CommandConfig::Argv {
            program: String::from("false"),
            args: Vec::new(),
        };

        ProxyConfig {
            url: url.to_owned(),
            username: username.map(str::to_owned),
            password: Some(Secret::Command(command)),
        }
    }

    /// A refused proxy URL fails with its reason as the error itself, its
    /// password command never run.
    #[test]
    fn a_refused_proxy_url_is_the_error_itself() {
        let proxy = proxy("ftp://proxy.example.org:21", Some("alice"));
        let built = App::build(
            &TlsConfig::default(),
            Some(&proxy),
            &mut SecretResolver::new(),
        );

        let Err(err) = built else {
            panic!("an ftp proxy is taken");
        };

        assert_eq!(err.chain().count(), 1, "{err:#}");
        assert!(err.to_string().contains("`ftp`"), "{err}");
    }

    /// A proxy password without a username is refused before its command
    /// runs.
    #[test]
    fn a_proxy_password_without_username_runs_no_command() {
        let proxy = proxy("socks5h://proxy.example.org:1080", None);
        let built = App::build(
            &TlsConfig::default(),
            Some(&proxy),
            &mut SecretResolver::new(),
        );

        let Err(err) = built else {
            panic!("a password without a username is taken");
        };

        assert_eq!(err.to_string(), "Proxy password requires a username");
    }
}
