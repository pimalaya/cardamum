//! # JMAP client
//!
//! What a `jmap` command runs on: the App and io-jmap's
//! [`JmapClientState`] of the account's JMAP backend, its session read
//! already, opened by the session of the run (`crate::session`) and lent
//! for one command.

use anyhow::{Result, bail};
use io_jmap::client::JmapClientState;
use url::Url;

use crate::{
    app::App,
    config::{parse_server, parse_url},
};

/// The JMAP client every command runs against.
pub struct JmapClient<'a> {
    /// The catalogue io-jmap's commands run on.
    pub app: &'a mut App<'static>,
    /// The state they are lent: the credential, the session and the
    /// connections.
    pub state: &'a mut JmapClientState,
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
