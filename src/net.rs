//! # Network catalogue
//!
//! The io-free catalogue cardamum runs the coroutines of io-http,
//! io-webdav, io-jmap, io-msgraph and io-gpeople on: its net module
//! ([`host`]), io-free-hosts' blocking one over real sockets, and the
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
use io_free::{buffer::ReadBuffers, net::connect::NetProfile};
use io_free_hosts::net::{
    proxy::NetProxy,
    view::{NetProfileView, NetView},
};
use io_http::rfc9112::read_headers::HTTP_DEFAULT_MAX_HEADERS_LEN;
use pimalaya_config::{
    net::{ProxyConfig, TlsConfig, profile_view},
    secret::SecretResolver,
};

#[cfg(test)]
use crate::http_script::Script;

io_free::app! {
    net: crate::net::host;
    env: io_free_hosts::env::std;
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
                crate::boot::secret(secrets, password)?;
            }
        }

        let profile = profile_view(tls, proxy, secrets)?;
        Ok(Self::timed(profile, NET_TIMEOUT))
    }

    /// The catalogue of a profile whose every socket operation waits
    /// `timeout` at most.
    fn timed(profile: NetProfileView, timeout: Duration) -> Self {
        let view = NetView {
            profiles: BTreeMap::from([(NetProfile::default(), profile)]),
            connect_timeout: Some(timeout),
            read_timeout: Some(timeout),
            write_timeout: Some(timeout),
            tls_accept: None,
        };

        let mut app = Self::new(&NetConfig(Arc::new(view)));
        app.buffers = ReadBuffers::new(READ_BUFFER_SIZE, READ_BUFFER_LIMIT);
        app
    }

    /// A catalogue whose network is `script`.
    #[cfg(test)]
    pub fn scripted(script: Script) -> Self {
        let mut app = Self::timed(NetProfileView::default(), NET_TIMEOUT);
        app.modules.net.host = host::NetHost::Script(script);
        app
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader, Read},
        net::TcpListener,
        pin::pin,
        sync::mpsc,
        thread,
        time::Duration,
    };

    use io_free::{io::Io, net::NetError, run::Run};
    use io_free_hosts::net::{proxy::NetProxy, view::NetProfileView};
    use io_http::{
        client::HttpRun,
        coroutine::{
            Http, HttpRedirectDecideParams, HttpRedirectDecision, HttpSendError,
            http_redirect_decide,
        },
        layer::{HttpLayer, http_layer},
        rfc9110::{request::HttpRequest, status::HttpStatusCode},
    };
    use pimalaya_config::{
        command::CommandConfig,
        net::{ProxyConfig, TlsConfig},
        secret::{Secret, SecretResolver},
    };
    use url::Url;

    use crate::{http_script::Script, net::App};

    /// The timeout the deadline tests give every socket operation.
    const DEADLINE: Duration = Duration::from_millis(200);

    /// A catalogue connecting directly, waiting [`DEADLINE`] at most.
    fn direct() -> App<'static> {
        let profile = NetProfileView {
            proxy: NetProxy::None,
            ..NetProfileView::default()
        };

        App::timed(profile, DEADLINE)
    }

    /// Sends `request` off the test's thread through a catalogue waiting
    /// [`DEADLINE`] at most, `None` when it is still blocked 10 s later.
    fn send(request: HttpRequest) -> Option<Result<(), HttpSendError>> {
        let (tx, rx) = mpsc::channel();

        thread::spawn(move || {
            let mut app = direct();
            let mut layer = HttpLayer::default();
            let _ = tx.send(app.http_send(&mut layer, request).map(|_| ()));
        });

        rx.recv_timeout(Duration::from_secs(10)).ok()
    }

    /// A 3xx comes back to the coroutine as its response, nothing more
    /// sent.
    #[test]
    fn a_redirect_comes_back_unfollowed() {
        let response = "HTTP/1.1 302 Found\r\nLocation: https://other.example/\r\n\
                        Content-Length: 0\r\n\r\n";
        let (script, requests) = Script::new(vec![response.as_bytes().to_vec()]);
        let mut app = App::scripted(script);
        let mut layer = HttpLayer::default();

        let url = Url::parse("https://example.com/").unwrap();
        let output = app.http_send(&mut layer, HttpRequest::get(url));

        assert_eq!(output.unwrap().status, HttpStatusCode(302));
        assert_eq!(requests.lock().unwrap().len(), 1);
    }

    /// The layer decides each redirect as the coroutine proposes, whatever
    /// the origin.
    #[test]
    fn a_redirect_is_decided_as_the_coroutine_proposes() {
        let (script, requests) = Script::new(Vec::new());
        let mut app = App::scripted(script);
        let mut layer = HttpLayer::default();
        let proposals = [
            HttpRedirectDecision::Stop,
            HttpRedirectDecision::FollowWithoutAuth,
            HttpRedirectDecision::FollowWithAuth,
        ];

        for proposed in proposals {
            for same_origin in [true, false] {
                let params = HttpRedirectDecideParams {
                    status: HttpStatusCode(302),
                    method: String::from("GET"),
                    from: Url::parse("https://example.com/").unwrap(),
                    to: Url::parse("https://other.example/").unwrap(),
                    same_origin,
                    proposed,
                };

                let layer = &mut layer;
                let decided = app.run(|io| async move {
                    let decide = pin!(http_redirect_decide(Io::<Http>::new(), params));
                    http_layer(io, decide, layer).await
                });

                assert_eq!(decided, proposed);
            }
        }

        assert!(requests.lock().unwrap().is_empty());
    }

    /// A server accepting the connection and never answering the
    /// ClientHello fails the request once the deadline passed.
    #[test]
    fn a_silent_tls_peer_fails_the_connect_at_the_read_deadline() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();

        thread::spawn(move || {
            let (_stream, _) = listener.accept().unwrap();
            thread::sleep(Duration::from_secs(30));
        });

        let url = Url::parse(&format!("https://127.0.0.1:{port}/")).unwrap();
        let res = send(HttpRequest::get(url));
        let err = res.expect("connect still blocked 10 s after a 200 ms deadline");
        let err = err.unwrap_err();

        assert!(
            matches!(err, HttpSendError::Connect(NetError::TimedOut)),
            "{err:?}"
        );
    }

    /// A server reading the head and never answering fails the request
    /// once the deadline passed.
    #[test]
    fn a_silent_peer_fails_the_read_at_the_read_deadline() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();

        thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            thread::sleep(Duration::from_secs(30));
        });

        let url = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
        let res = send(HttpRequest::get(url));
        let err = res.expect("read still blocked 10 s after a 200 ms deadline");
        let err = err.unwrap_err();

        assert!(
            matches!(err, HttpSendError::Net(NetError::TimedOut)),
            "{err:?}"
        );
    }

    /// A server that stops reading fails a large upload once the deadline
    /// passed.
    #[test]
    fn a_peer_not_reading_fails_a_write_at_the_read_deadline() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();

        thread::spawn(move || {
            let (_stream, _) = listener.accept().unwrap();
            thread::sleep(Duration::from_secs(30));
        });

        let url = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
        let request = HttpRequest {
            method: String::from("POST"),
            ..HttpRequest::get(url).body(vec![b'x'; 64 << 20])
        };
        let res = send(request);
        let err = res.expect("upload still writing 10 s after a 200 ms deadline");
        let err = err.unwrap_err();

        assert!(
            matches!(err, HttpSendError::Net(NetError::TimedOut)),
            "{err:?}"
        );
    }

    /// The ClientHello a layer offering `alpn` sends, read by a peer that
    /// answers nothing.
    fn client_hello(alpn: Vec<String>) -> Vec<u8> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();

        let peer = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut hello = vec![0; 5];
            stream.read_exact(&mut hello).unwrap();
            let len = usize::from(u16::from_be_bytes([hello[3], hello[4]]));
            hello.resize(5 + len, 0);
            stream.read_exact(&mut hello[5..]).unwrap();
            hello
        });

        let url = Url::parse(&format!("https://127.0.0.1:{port}/")).unwrap();
        let mut app = direct();
        let mut layer = HttpLayer::default();
        layer.alpn = alpn;
        let _ = app.http_send(&mut layer, HttpRequest::get(url));

        peer.join().unwrap()
    }

    /// Whether `hello` offers the ALPN protocol `id`, its length first.
    fn offers(hello: &[u8], id: &str) -> bool {
        let mut entry = vec![id.len() as u8];
        entry.extend_from_slice(id.as_bytes());
        hello.windows(entry.len()).any(|window| window == entry)
    }

    /// The layer offers the configured ALPN protocols alone, none when the
    /// configuration names none, as 1.0.0 did.
    #[test]
    fn the_layer_offers_the_configured_alpn_protocols_alone() {
        let hello = client_hello(Vec::new());
        assert!(!offers(&hello, "http/1.1"));

        let hello = client_hello(vec![String::from("h2")]);
        assert!(offers(&hello, "h2"));
        assert!(!offers(&hello, "http/1.1"));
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
