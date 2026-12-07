//! # CardDAV client
//!
//! Cardamum's HTTP host serving CardDAV, built from the account's
//! `[carddav]` block: the host implements io-webdav's [`WebdavClient`]
//! over the [`WebdavContext`] it holds.
//!
//! The block picks one of two routes: `home` is the addressbook home set
//! itself, and `server` the context root the principal and
//! addressbook-home-set walk starts from.

use std::{
    ops::{Deref, DerefMut},
    pin::pin,
};

use anyhow::{Context, Result, anyhow, bail};
use io_free::io::Io;
use io_http::{
    coroutine::{Http, HttpSendParams},
    rfc6750::bearer::HttpAuthBearer,
    rfc7617::basic::HttpAuthBasic,
    rfc8615::well_known::{http_well_known, http_well_known_request},
};
use io_webdav::{
    client::{WebdavClient, WebdavClientError, WebdavContext},
    rfc4918::{
        RESOURCETYPE, WebdavMultistatus, check_collection_id, check_resource_id,
        follow_redirects::WebdavFollowRedirectsError, propfind::webdav_propfind,
        send::WebdavSendError, summarize_body,
    },
    rfc6578::sync_collection::WebdavSyncCollectionError,
};
use log::warn;
use pimalaya_config::secret::SecretResolver;
use secrecy::{ExposeSecret, SecretString};
use url::Url;

use crate::{
    config::{AccountConfig, CarddavAuthConfig, CarddavConfig, ProxyConfig, parse_url},
    error::{self, ErrorCode, coded_cause},
    http::HttpHost,
    shared::refusal::Refusal,
};

/// Cardamum's HTTP host serving CardDAV.
pub type CarddavHost = HttpHost<WebdavContext>;

impl WebdavClient for CarddavHost {
    fn run<F, T, E>(&mut self, coroutine: F) -> Result<T, WebdavClientError>
    where
        F: Future<Output = Result<T, E>>,
        WebdavClientError: From<E>,
    {
        let coroutine = pin!(coroutine);
        Ok(self.pump(coroutine)?)
    }

    fn context(&self) -> &WebdavContext {
        &self.context
    }

    fn context_mut(&mut self) -> &mut WebdavContext {
        &mut self.context
    }
}

#[cfg(test)]
impl CarddavHost {
    /// A host over `script` addressing `base_url`, its home set `home`
    /// when given, sending no credential.
    pub fn from_parts(
        script: crate::http_script::Script,
        base_url: Url,
        home: Option<Url>,
    ) -> Self {
        let mut context = WebdavContext::new(base_url, None);
        context.addressbook_home_set = home;
        Self::scripted(script, context)
    }
}

/// CardDAV client the protocol-specific commands run against.
///
/// Derefs to cardamum's CardDAV host.
pub struct CarddavClient {
    inner: CarddavHost,
}

impl CarddavClient {
    /// Wraps a CardDAV host.
    pub fn new(inner: CarddavHost) -> Self {
        Self { inner }
    }
}

impl Deref for CarddavClient {
    type Target = CarddavHost;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl DerefMut for CarddavClient {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inner
    }
}

/// Opens the CardDAV client of the account.
///
/// Bails when the account carries no `[carddav]` block.
pub fn build_carddav_client(
    name: String,
    mut account_config: AccountConfig,
) -> Result<CarddavClient> {
    let carddav_config = account_config
        .carddav
        .take()
        .ok_or_else(|| anyhow!("CardDAV config is missing for account `{name}`"))?;
    let inner = open_carddav_client(carddav_config, &mut SecretResolver::new())?;
    Ok(CarddavClient::new(inner))
}

/// Opens a [`CarddavHost`] from a [`CarddavConfig`], resolving its
/// credential through `resolver`, so an account naming one credential
/// command from several of its backends spawns it once.
///
/// `home` skips every discovery step and connects at the first request;
/// `server` resolves the principal and addressbook-home-set from the given
/// context root.
pub fn open_carddav_client(
    config: CarddavConfig,
    resolver: &mut SecretResolver,
) -> Result<CarddavHost> {
    let CarddavConfig {
        server,
        home,
        tls,
        alpn,
        proxy,
        auth,
    } = config;

    let tls = tls.into_tls(alpn);
    let http_auth = build_auth(auth, resolver)?;
    let proxy = ProxyConfig::resolve(proxy, resolver)?;

    if let Some(home) = home {
        let mut context = WebdavContext::new(home.clone(), http_auth);
        context.addressbook_home_set = Some(home);
        return Ok(CarddavHost::new(tls, proxy, context));
    }

    let server = server.ok_or_else(|| anyhow!("CardDAV config needs `server` or `home`"))?;
    let server = parse_carddav_server(&server)?;
    let context = WebdavContext::new(server.clone(), http_auth);
    let mut host = CarddavHost::new(tls, proxy, context);

    if matches!(server.path(), "" | "/") && server.scheme() == "https" {
        probe_carddav_context_root(&mut host, &server);
    }

    host.current_user_principal()?;
    host.addressbook_home_set()?;

    Ok(host)
}

/// Sends one `PROPFIND` of depth 0 to the addressbook home set of
/// `client`, which a refused credential answers 401 or 403.
///
/// The `home` route sends nothing when built, where the `server` route
/// authenticates its discovery walk, so `account check` proves the
/// credential of a `home` block with this request. The error is
/// io-webdav's, as the walk's: the same message and the same code.
pub fn propfind_home(client: &mut CarddavHost) -> Result<(), WebdavClientError> {
    let home = client
        .context
        .addressbook_home_set
        .clone()
        .ok_or(WebdavClientError::MissingAddressbookHomeSet)?;
    let base_url = client.context.base_url.clone();
    let user_agent = client.context.user_agent.clone();
    let http_auth = client.context.http_auth.clone();

    let props = [RESOURCETYPE];
    let io = Io::<Http>::new();
    let propfind = webdav_propfind::<WebdavMultistatus, _>(
        io,
        &base_url,
        http_auth.as_ref(),
        &user_agent,
        home.path(),
        0,
        &props,
    );
    client.run(propfind).map(drop)
}

/// Probes `.well-known/carddav` on a bare-origin `server` with a GET,
/// sending no credential.
///
/// A bare origin is not necessarily the DAV context root: some servers
/// answer 404 to everything outside their DAV path.
///
/// Run on an `https` origin alone: a plain `http` port serving the DAV
/// root rarely publishes one.
///
/// Moves the host's base URL to the context-root redirect target when the
/// server publishes one over `https`. Silent: a failed probe or a response
/// without a redirect leaves the origin as-is.
///
/// The credential goes wherever the target points, so a redirect to any
/// other scheme (`http`, which would send it in clear) is ignored with a
/// warning, whoever serves the domain's web root.
fn probe_carddav_context_root(host: &mut CarddavHost, server: &Url) {
    let Ok(request) = http_well_known_request(server.as_str(), "carddav") else {
        return;
    };

    let params = HttpSendParams::new(request);
    let probe = pin!(http_well_known(Io::<Http>::new(), params));

    if let Ok(output) = host.pump(probe)
        && let Some(root) = output.redirect_url.and_then(https_only)
    {
        if let Some(warning) = origin_moved(server, &root) {
            warn!("{warning}");
        }

        host.context.base_url = root;
    }
}

/// The warning a probe moving the DAV root off the configured origin
/// gives, none when `root` stays on the origin of `server`.
///
/// The credential follows the base URL, so a move to another origin is
/// told by origin alone (scheme, host and port, never a path or a
/// userinfo).
fn origin_moved(server: &Url, root: &Url) -> Option<String> {
    let from = server.origin();
    let to = root.origin();

    if from == to {
        return None;
    }

    let from = from.ascii_serialization();
    let to = to.ascii_serialization();
    Some(format!(
        "the .well-known/carddav probe moved the DAV root from {from} to {to}, which now receives the credential"
    ))
}

/// `target` when its scheme is `https`, none otherwise.
fn https_only(target: Url) -> Option<Url> {
    if target.scheme() == "https" {
        return Some(target);
    }

    warn!("ignore the .well-known/carddav redirect to {target}: it is not https");
    None
}

/// Parses a `server` config string into a [`Url`].
///
/// Accepts a full `http` or `https` URL, a bare domain, or `domain:port`.
/// A value naming no scheme (no `://`) is read as `https://` followed by
/// it, since `url` would otherwise read the leading label of
/// `domain:port` as the scheme. A value naming a scheme is read as
/// written: one that does not parse, or names another scheme, is refused
/// rather than prefixed, which would read `https://host:99999` as the
/// host `https`. A host that is not ASCII is refused, naming its Punycode
/// form ([`parse_url`]).
pub fn parse_carddav_server(server: &str) -> Result<Url> {
    if !server.contains("://") {
        return parse_url(&format!("https://{server}"));
    }

    let url = parse_url(server)?;

    if !matches!(url.scheme(), "http" | "https") {
        bail!("Cannot read CardDAV server `{server}`: its scheme is not http nor https");
    }

    Ok(url)
}

/// Resolves the configured credential into the `Authorization` header
/// value every request carries, none for `auth = "none"`.
///
/// The credential goes through `resolver`, so a command it already
/// spawned for this account is not run again.
fn build_auth(
    auth: CarddavAuthConfig,
    resolver: &mut SecretResolver,
) -> Result<Option<SecretString>> {
    Ok(match auth {
        CarddavAuthConfig::None => None,
        CarddavAuthConfig::Basic { username, password } => {
            let password = resolver.resolve(password)?;
            let basic = HttpAuthBasic::new(username, password.expose_secret());
            Some(basic.to_authorization().into())
        }
        CarddavAuthConfig::Bearer { token } => {
            let token = resolver.resolve(token)?;
            let bearer = HttpAuthBearer::new(token.expose_secret());
            Some(bearer.to_authorization().into())
        }
    })
}

/// The status and body of an answer that refused a request, wherever
/// io-webdav surfaces it.
pub(crate) fn refused(err: &WebdavClientError) -> Option<(u16, &str)> {
    match err {
        WebdavClientError::Send(WebdavSendError::HttpStatus { status, body })
        | WebdavClientError::WebdavSyncCollection(WebdavSyncCollectionError::Send(
            WebdavSendError::HttpStatus { status, body },
        ))
        | WebdavClientError::WebdavFollowRedirects(WebdavFollowRedirectsError::HttpStatus {
            status,
            body,
        }) => Some((*status, body)),
        _ => None,
    }
}

/// The refusal of a CardDAV error in a chain, for the `carddav` commands:
/// the status the server answered and the summary of its body, else the
/// error's own text; a WebDAV server names no reason of its own.
pub(crate) fn refusal(cause: &(dyn std::error::Error + 'static)) -> Option<Refusal> {
    let err = cause.downcast_ref::<WebdavClientError>()?;
    let (status, body) = answered(err)?;
    let message = match summarize_body(body) {
        summary if summary.is_empty() => err.to_string(),
        summary => summary,
    };

    Some(Refusal {
        status: Some(status),
        reason: None,
        message,
        code: None,
        retry_after: None,
    })
}

/// The status and body of every answer refusing a request, the ones
/// io-webdav names a reason for (an unsupported report or filter, a
/// duplicate `UID`) included.
fn answered(err: &WebdavClientError) -> Option<(u16, &str)> {
    if let Some(refused) = refused(err) {
        return Some(refused);
    }

    let WebdavClientError::Send(send) = err else {
        return None;
    };

    match send {
        WebdavSendError::UnsupportedReport { status, body }
        | WebdavSendError::UnsupportedFilter { status, body }
        | WebdavSendError::DuplicateUid { status, body } => Some((*status, body)),
        _ => None,
    }
}

/// `err` under a message saying the account configures no `auth`, when
/// the server answered a request 401 (RFC 9110 §15.5.2) and `auth` sent
/// no credential; any other failure is `err` unchanged, its code kept.
pub fn unauthenticated(err: anyhow::Error, auth: &CarddavAuthConfig) -> anyhow::Error {
    let asked = |cause: &(dyn std::error::Error + 'static)| {
        cause
            .downcast_ref::<WebdavClientError>()
            .and_then(refused)
            .is_some_and(|(status, _)| status == 401)
    };

    if !matches!(auth, CarddavAuthConfig::None) || !err.chain().any(asked) {
        return err;
    }

    err.context(
        "CardDAV server answered 401: it asks for credentials, and the account configures no `auth`",
    )
}

/// The code of a CardDAV refusal in an error chain, as neverest reads
/// it.
///
/// A 507, or a body naming `quota-not-exceeded` (RFC 4331 §6), is
/// `quota-exceeded`; a 429 `rate-limited`; a 403 `permission-denied`
/// when its body names `need-privileges` (RFC 3744 §7.1.1) or no
/// precondition at all. A 400 or a 403 refusing the vCard written
/// ([`rejects_card`]) is `card-invalid`; any other 403 names a precondition
/// the written card failed (RFC 6352 §6.3.2), no matter of rights. A 412,
/// the version `--if-match` named no longer the card's, is
/// `precondition-failed`; a `no-uid-conflict` (RFC 6352 §6.3.2.1)
/// `item-duplicate`, as calendula codes a CalDAV one.
pub(crate) fn refusal_code(cause: &(dyn std::error::Error + 'static)) -> Option<ErrorCode> {
    let err = cause.downcast_ref::<WebdavClientError>()?;

    if err.is_duplicate_uid() {
        return Some(ErrorCode::ItemDuplicate);
    }

    let (status, body) = refused(err)?;
    status_code(status, body)
}

/// The code of a listing row the server answered with `status` and no
/// body, as [`refusal_code`] reads a refusal: a 403 `permission-denied`.
pub(crate) fn row_code(status: u16) -> Option<ErrorCode> {
    status_code(status, "")
}

/// The code of a refusal of `status` answered with `body`.
fn status_code(status: u16, body: &str) -> Option<ErrorCode> {
    match status {
        _ if body.contains("quota-not-exceeded") => Some(ErrorCode::QuotaExceeded),
        507 => Some(ErrorCode::QuotaExceeded),
        429 => Some(ErrorCode::RateLimited),
        403 if body.contains("need-privileges") => Some(ErrorCode::PermissionDenied),
        _ if rejects_card(status, body) => Some(ErrorCode::CardInvalid),
        403 if !names_precondition(body) => Some(ErrorCode::PermissionDenied),
        412 => Some(ErrorCode::PreconditionFailed),
        _ => None,
    }
}

/// Whether a refusal of `status` answered with `body` refuses the vCard
/// written rather than the request: a 400 or a 403 whose body names the
/// `valid-address-data` or `supported-address-data` precondition (RFC
/// 6352 §6.3.2.1), or the vCard itself (a `VCARD parse error`).
pub(crate) fn rejects_card(status: u16, body: &str) -> bool {
    let body = body.to_ascii_lowercase();
    let names_card = ["valid-address-data", "supported-address-data", "vcard"];

    matches!(status, 400 | 403) && names_card.iter().any(|name| body.contains(name))
}

/// Whether a refusal's body is a `DAV:error` element, which names the
/// precondition the request failed (RFC 4918 §16).
pub(crate) fn names_precondition(body: &str) -> bool {
    body.contains(":error") || body.contains("<error")
}

/// The failure of a request naming one card, coded `card-not-found` when
/// the server holds no such card, its message the server's: the specific
/// commands code it as the unified ones do.
pub(crate) fn card_refusal(err: WebdavClientError) -> anyhow::Error {
    match is_missing(&err) {
        true => coded_cause(err, ErrorCode::CardNotFound),
        false => err.into(),
    }
}

/// Whether a card request found no card: 404, or 410 for one gone.
pub(crate) fn is_missing(err: &WebdavClientError) -> bool {
    matches!(
        err,
        WebdavClientError::Send(WebdavSendError::HttpStatus {
            status: 404 | 410,
            ..
        })
    )
}

/// Refuses an address book id no collection can have, one io-webdav's
/// `check_collection_id` refuses (empty, or holding an empty, `.` or `..`
/// segment), before anything connects: `addressbook-not-found`, as vdir
/// refuses an id that is not one directory name, io-webdav's reason in
/// `sources`.
pub(crate) fn check_addressbook_id(id: &str) -> Result<()> {
    check_collection_id(id).map_err(|err| error::addressbook_not_found(id, err.into()))
}

/// Refuses a card id no resource of an address book can have, one
/// io-webdav's `check_resource_id` refuses, before anything connects:
/// `card-not-found`, io-webdav's reason in `sources`.
pub(crate) fn check_card_id(addressbook_id: &str, id: &str) -> Result<()> {
    check_resource_id(id).map_err(|err| error::card_not_found(addressbook_id, id, err.into()))
}

/// Refuses the name of an address book to create that no collection can
/// have, before anything connects: uncoded, as vdir refuses a new name that
/// is not one directory name, io-webdav's reason in `sources`.
pub(crate) fn check_addressbook_name(name: &str) -> Result<()> {
    if name.is_empty() {
        bail!("Addressbook name cannot be empty");
    }

    check_collection_id(name)
        .with_context(|| format!("Addressbook name `{name}` names no CardDAV collection"))
}

#[cfg(test)]
mod tests {
    use io_free::net::NetEndpoint;
    use io_webdav::client::WebdavContext;
    use secrecy::SecretString;
    use url::Url;

    use super::{
        CarddavHost, https_only, origin_moved, parse_carddav_server, probe_carddav_context_root,
        propfind_home,
    };
    use crate::http_script::{self, Script};

    #[test]
    fn a_server_naming_no_scheme_reads_as_https() {
        for (server, url) in [
            ("carddav.example.org", "https://carddav.example.org/"),
            (
                "carddav.example.org:8443",
                "https://carddav.example.org:8443/",
            ),
            ("http://127.0.0.1:8080/dav/", "http://127.0.0.1:8080/dav/"),
        ] {
            assert_eq!(parse_carddav_server(server).unwrap().as_str(), url);
        }
    }

    #[test]
    fn a_server_naming_a_scheme_is_never_prefixed() {
        for server in [
            "https://carddav.example.org:99999",
            "ftp://carddav.example.org",
        ] {
            assert!(parse_carddav_server(server).is_err(), "{server}");
        }
    }

    #[test]
    fn a_well_known_redirect_is_followed_over_https_only() {
        let https = Url::parse("https://dav.example.org/dav/").unwrap();
        let http = Url::parse("http://evil.example/dav/").unwrap();

        assert_eq!(https_only(https.clone()), Some(https));
        assert_eq!(https_only(http), None);
    }

    /// The home set answering its `PROPFIND` as a collection.
    const MULTISTATUS: &str = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:">
  <d:response>
    <d:href>/dav/</d:href>
    <d:propstat>
      <d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#;

    /// The `PROPFIND` `account check` sends a `home` block, meeting a kept
    /// connection the server closed (a keep-alive timed out), is resent once
    /// on a fresh one, which answers it.
    #[test]
    fn the_home_propfind_is_resent_after_the_server_closed_the_connection() {
        let response = || http_script::response(207, "application/xml", MULTISTATUS);
        let (script, sent) = Script::new([response(), Vec::new(), response()]);
        let base = Url::parse("https://dav.example.org/").unwrap();
        let home = base.join("/dav/").unwrap();
        let mut client = CarddavHost::from_parts(script, base, Some(home));

        propfind_home(&mut client).unwrap();
        propfind_home(&mut client).unwrap();

        let sent = sent.lock().unwrap();
        assert_eq!(sent.len(), 3);
        assert_eq!(sent[2], sent[1]);

        let request = String::from_utf8_lossy(&sent[2]);
        assert!(
            request.starts_with("PROPFIND /dav/ HTTP/1.1\r\n"),
            "{request}"
        );
    }

    /// The `.well-known/carddav` probe reaches the configured origin alone,
    /// sends no credential, and moves the base URL to a redirect target
    /// over `https`, never to one over `http`.
    #[test]
    fn the_well_known_probe_moves_the_base_url_over_https_only() {
        let server = Url::parse("https://dav.example.org/").unwrap();
        let cases = [
            (
                "https://dav.example.org/dav/",
                "https://dav.example.org/dav/",
            ),
            ("http://evil.example/dav/", "https://dav.example.org/"),
        ];

        for (location, base) in cases {
            let moved =
                format!("HTTP/1.1 301 Moved\r\nLocation: {location}\r\nContent-Length: 0\r\n\r\n");
            let (script, sent) = Script::new([moved.into_bytes()]);
            let endpoints = script.endpoints();
            let http_auth = Some(SecretString::from("Basic YWxpY2U6c2VjcmV0"));
            let context = WebdavContext::new(server.clone(), http_auth);
            let mut host = CarddavHost::scripted(script, context);

            probe_carddav_context_root(&mut host, &server);

            assert_eq!(host.context.base_url.as_str(), base, "{location}");

            let sent = sent.lock().unwrap();
            assert_eq!(sent.len(), 1, "{location}");
            let request = String::from_utf8_lossy(&sent[0]);
            assert!(
                request.starts_with("GET /.well-known/carddav HTTP/1.1\r\n"),
                "{request}"
            );
            assert!(
                !request.to_ascii_lowercase().contains("authorization"),
                "{request}"
            );

            let endpoints = endpoints.lock().unwrap();
            assert!(
                matches!(
                    endpoints.as_slice(),
                    [NetEndpoint::Tls { host, port: 443, .. }] if host == "dav.example.org"
                ),
                "{endpoints:?}"
            );
        }
    }

    #[test]
    fn a_probe_moving_to_another_origin_is_told_by_origin_alone() {
        let server = Url::parse("https://dav.example.org/").unwrap();
        let cases = [
            ("https://dav.example.org/dav/", None),
            ("https://DAV.example.org:443/dav/", None),
            (
                "https://alice:secret@other.example/dav/?token=x",
                Some("https://other.example"),
            ),
            (
                "https://dav.example.org:8443/dav/",
                Some("https://dav.example.org:8443"),
            ),
        ];

        for (root, moved) in cases {
            let root = Url::parse(root).unwrap();
            let warning = origin_moved(&server, &root);

            match moved {
                None => assert_eq!(warning, None, "{root}"),
                Some(to) => {
                    let warning = warning.unwrap();
                    assert!(warning.contains("https://dav.example.org to "), "{warning}");
                    assert!(warning.contains(to), "{warning}");
                    assert!(!warning.contains("secret"), "{warning}");
                    assert!(!warning.contains("/dav/"), "{warning}");
                    assert!(!warning.contains("token"), "{warning}");
                }
            }
        }
    }
}
