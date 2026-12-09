//! # JMAP client
//!
//! The network catalogue beside io-jmap's [`JmapClientState`], built from
//! the account's `[jmap]` block, the session already discovered: every
//! command runs on the catalogue, lent the state.

#[cfg(test)]
use std::sync::Arc;

use anyhow::{Result, anyhow, bail};
use io_jmap::client::{JmapClientState, JmapRun};
#[cfg(test)]
use io_jmap::rfc8620::session::JmapSession;
use pimalaya_config::secret::SecretResolver;
#[cfg(test)]
use secrecy::SecretString;
use url::Url;

use crate::{
    config::{AccountConfig, JmapConfig, parse_server, parse_url},
    jmap::backend::jmap_http_auth,
    net::App,
};

/// A JMAP client with a live session.
pub struct JmapClient {
    /// The catalogue io-jmap's commands run on.
    pub app: App<'static>,
    /// The state they are lent: the credential, the session and the
    /// connections.
    pub state: JmapClientState,
}

impl JmapClient {
    /// Opens the client of a `[jmap]` block, its credentials resolved
    /// through `resolver` first, and reads its session: at the block's
    /// `server`, a base URL for `/.well-known/jmap` discovery or a direct
    /// session endpoint.
    pub fn open(config: JmapConfig, resolver: &mut SecretResolver) -> Result<Self> {
        let http_auth = jmap_http_auth(config.auth, resolver)?;
        let url = parse_jmap_server(&config.server)?;
        let mut app = App::build(&config.tls, config.proxy.as_ref(), resolver)?;

        let mut state = JmapClientState::new(http_auth);
        state.http.alpn = config.alpn;
        app.jmap_session_get(&mut state, &url)?;

        Ok(Self { app, state })
    }
}

#[cfg(test)]
impl JmapClient {
    /// A client over `script` addressing `session` with `http_auth`.
    pub fn from_parts(
        script: crate::http_script::Script,
        http_auth: SecretString,
        session: JmapSession,
    ) -> Self {
        let mut state = JmapClientState::new(http_auth);
        state.session = Some(Arc::new(session));

        Self {
            app: App::scripted(script),
            state,
        }
    }
}

/// Opens the JMAP client and fetches its session.
///
/// Bails when the account declares no `[jmap]` block.
pub fn build_jmap_client(name: String, mut account_config: AccountConfig) -> Result<JmapClient> {
    let jmap_config = account_config
        .jmap
        .take()
        .ok_or_else(|| anyhow!("JMAP config is missing for account `{name}`"))?;

    JmapClient::open(jmap_config, &mut SecretResolver::new())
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
