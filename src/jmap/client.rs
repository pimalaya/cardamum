//! # JMAP client
//!
//! Cardamum's HTTP host serving JMAP: the host implements io-jmap's
//! [`JmapClientMethods`] over the credential and the session its
//! [`JmapContext`] holds, the session already discovered.

use std::{
    ops::{Deref, DerefMut},
    pin::pin,
    sync::Arc,
};

use anyhow::{Result, anyhow, bail};
use io_jmap::{
    client::{JmapClient as JmapClientMethods, JmapClientError},
    rfc8620::session::JmapSession,
};
use pimalaya_config::secret::SecretResolver;
use pimalaya_stream::{proxy::Proxy, tls::Tls};
use secrecy::SecretString;
use url::Url;

use crate::{
    config::{AccountConfig, ProxyConfig, parse_server, parse_url},
    http::HttpHost,
    jmap::backend::jmap_http_auth,
};

/// Cardamum's HTTP host serving JMAP.
pub type JmapHost = HttpHost<JmapContext>;

/// What io-jmap's client trait reads off the host.
pub struct JmapContext {
    /// The `Authorization` header value every request carries.
    pub http_auth: SecretString,
    /// The session the methods address, once read, shared with the
    /// coroutines running against it.
    pub session: Option<Arc<JmapSession>>,
}

impl JmapClientMethods for JmapHost {
    fn run<F, T, E>(&mut self, coroutine: F) -> Result<T, JmapClientError>
    where
        F: Future<Output = Result<T, E>>,
        JmapClientError: From<E>,
    {
        let coroutine = pin!(coroutine);
        Ok(self.pump(coroutine)?)
    }

    fn session(&self) -> Option<&Arc<JmapSession>> {
        self.context.session.as_ref()
    }

    fn set_session(&mut self, session: Arc<JmapSession>) {
        self.context.session = Some(session);
    }

    fn http_auth(&self) -> &SecretString {
        &self.context.http_auth
    }
}

impl JmapHost {
    /// Reads the session at `url`, a base URL for `/.well-known/jmap`
    /// discovery or a direct session endpoint, over a new host.
    pub fn connect(
        url: &Url,
        http_auth: SecretString,
        tls: Tls,
        proxy: Proxy,
    ) -> Result<Self, JmapClientError> {
        let context = JmapContext {
            http_auth,
            session: None,
        };

        let mut host = Self::new(tls, proxy, context);
        host.session_get(url)?;
        Ok(host)
    }
}

#[cfg(test)]
impl JmapHost {
    /// A host over `script` addressing `session` with `http_auth`.
    pub fn from_parts(
        script: crate::http_script::Script,
        http_auth: SecretString,
        session: JmapSession,
    ) -> Self {
        let context = JmapContext {
            http_auth,
            session: Some(Arc::new(session)),
        };

        Self::scripted(script, context)
    }
}

/// A JMAP host with a live session.
pub struct JmapClient {
    inner: JmapHost,
}

#[cfg(test)]
impl JmapClient {
    /// Wraps a JMAP host whose session is already set.
    pub fn new(inner: JmapHost) -> Self {
        Self { inner }
    }
}

impl Deref for JmapClient {
    type Target = JmapHost;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl DerefMut for JmapClient {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inner
    }
}

/// Opens the JMAP host and fetches its session.
///
/// Bails when the account declares no `[jmap]` block.
pub fn build_jmap_client(name: String, mut account_config: AccountConfig) -> Result<JmapClient> {
    let jmap_config = account_config
        .jmap
        .take()
        .ok_or_else(|| anyhow!("JMAP config is missing for account `{name}`"))?;

    let mut resolver = SecretResolver::new();
    let http_auth = jmap_http_auth(jmap_config.auth, &mut resolver)?;
    let url = parse_jmap_server(&jmap_config.server)?;
    let tls = jmap_config.tls.into_tls(jmap_config.alpn);
    let proxy = ProxyConfig::resolve(jmap_config.proxy, &mut resolver)?;
    let inner = JmapHost::connect(&url, http_auth, tls, proxy)?;

    Ok(JmapClient { inner })
}

/// The URL of the `jmap.server` key: a bare authority over `https`, the
/// `jmap` and `jmaps` schemes standing for `http` and `https`.
pub fn parse_jmap_server(server: &str) -> Result<Url> {
    let url = parse_server(server, "https", &["http", "https", "jmap", "jmaps"])?;

    let scheme = match url.scheme() {
        "jmap" => "http",
        "jmaps" => "https",
        _ => return Ok(url),
    };

    if url.host_str().is_none_or(str::is_empty) {
        bail!("Invalid JMAP server `{server}`: it names no host");
    }

    let rest = &url.as_str()[url.scheme().len()..];
    parse_url(&format!("{scheme}{rest}"))
}

#[cfg(test)]
mod tests {
    use crate::jmap::client::parse_jmap_server;

    /// The `jmap` and `jmaps` schemes stand for `http` and `https`, port,
    /// path and query kept, a host required and refused in Unicode as
    /// `https` refuses it; the others pass as they are.
    #[test]
    fn the_jmap_schemes_map_onto_http() {
        let cases = [
            ("jmap://127.0.0.1:8080", "http://127.0.0.1:8080/"),
            ("jmaps://jmap.example.org", "https://jmap.example.org/"),
            (
                "jmaps://jmap.example.org:8443/jmap/session?x=1",
                "https://jmap.example.org:8443/jmap/session?x=1",
            ),
            ("jmap.example.org", "https://jmap.example.org/"),
            ("http://jmap.example.org/", "http://jmap.example.org/"),
        ];

        for (server, url) in cases {
            assert_eq!(parse_jmap_server(server).unwrap().as_str(), url, "{server}");
        }

        for server in ["jmap:///jmap/session", "jmaps:///"] {
            let err = parse_jmap_server(server).unwrap_err();
            assert!(err.to_string().contains("names no host"), "{server}: {err}");
        }

        let err = parse_jmap_server("jmaps://exämple.org").unwrap_err();
        assert!(err.to_string().contains("Punycode"), "{err}");
    }
}
