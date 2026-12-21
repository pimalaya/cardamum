//! # CardDAV client
//!
//! The catalogue beside io-webdav's [`WebdavSession`], built from
//! the account's `[carddav]` block: every command runs on the catalogue,
//! lent the session.
//!
//! The block picks one of two routes: `home` is the addressbook home set
//! itself, and `server` the context root the principal and
//! addressbook-home-set walk starts from.

use core::error::Error;

use anyhow::{Context, Result, anyhow, bail};
use io_free::run::Run;
use io_http::{
    coroutine::HttpSendParams,
    rfc6750::bearer::HttpAuthBearer,
    rfc7617::basic::HttpAuthBasic,
    rfc8615::well_known::{http_well_known, http_well_known_request},
    rfc9110::request::HttpRequest,
};
use io_webdav::{
    client::{WebdavRun, WebdavSession, error::WebdavClientError},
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
    app::App,
    config::{
        AccountConfig, CarddavAuthConfig, CarddavConfig,
        net::{CARDDAV_PROFILE, base, endpoint_add},
        parse_url,
    },
    error::{self, ErrorCode, coded_cause},
    shared::refusal::Refusal,
};

/// The CardDAV client every command runs against.
pub struct CarddavClient {
    /// The catalogue io-webdav's commands run on.
    pub app: App<'static>,
    /// The session they are lent: the base URL, the credential, the
    /// discovery caches and the connections.
    pub session: WebdavSession,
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
    open_carddav_client(carddav_config, &mut SecretResolver::new())
}

/// Opens a [`CarddavClient`] from a [`CarddavConfig`], resolving its
/// credentials through `resolver` first, so an account naming one
/// credential command from several of its backends spawns it once.
///
/// `home` skips every discovery step and connects at the first request;
/// `server` resolves the principal and addressbook-home-set from the given
/// context root.
pub fn open_carddav_client(
    config: CarddavConfig,
    resolver: &mut SecretResolver,
) -> Result<CarddavClient> {
    let CarddavConfig {
        server,
        home,
        tls,
        alpn,
        proxy,
        auth,
    } = config;

    let mut app = App::open(base());
    let http_auth = build_auth(auth, &mut app, resolver)?;
    endpoint_add(&mut app, CARDDAV_PROFILE, &tls, proxy.as_ref(), resolver)?;

    if let Some(home) = home {
        let mut session = WebdavSession::new(home.clone(), http_auth);
        session.profile = CARDDAV_PROFILE;
        session.addressbook_home_set = Some(home);
        session.layer.alpn = alpn;
        return Ok(CarddavClient { app, session });
    }

    let server = server.ok_or_else(|| anyhow!("CardDAV config needs `server` or `home`"))?;
    let server = parse_carddav_server(&server)?;
    let mut session = WebdavSession::new(server.clone(), http_auth);
    session.profile = CARDDAV_PROFILE;
    session.layer.alpn = alpn;
    let mut client = CarddavClient { app, session };

    if probes_well_known(&server) {
        probe_carddav_context_root(&mut client, &server);
    }

    client
        .app
        .webdav_current_user_principal(&mut client.session)?;
    client
        .app
        .carddav_addressbook_home_set(&mut client.session)?;

    Ok(client)
}

/// Whether a `server` block is probed for `.well-known/carddav` first: a
/// bare origin, naming no path, over `https` alone, since the probe opens
/// TLS, which a plain `http` port never answers.
fn probes_well_known(server: &Url) -> bool {
    matches!(server.path(), "" | "/") && server.scheme() == "https"
}

/// Sends one `PROPFIND` of depth 0 to the addressbook home set of
/// `client`, which a refused credential answers 401 or 403.
///
/// The `home` route sends nothing when built, where the `server` route
/// authenticates its discovery walk, so `account check` proves the
/// credential of a `home` block with this request. The error is
/// io-webdav's, as the walk's: the same message and the same code.
pub fn propfind_home(client: &mut CarddavClient) -> Result<(), WebdavClientError> {
    let CarddavClient { app, session } = client;
    let home = session.addressbook_home_set.clone();
    let home = home.ok_or(WebdavClientError::MissingAddressbookHomeSet)?;

    let props = [RESOURCETYPE];
    let multistatus = app.run(|io| {
        session.run(io, async |http, base, auth, ua| {
            webdav_propfind::<WebdavMultistatus, _>(http, base, auth, ua, home.path(), 0, &props)
                .await
        })
    });

    multistatus.map(drop).map_err(Into::into)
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
/// Moves the session's base URL to the context-root redirect target when
/// the server publishes one over `https`. Silent: a failed probe or a
/// response without a redirect leaves the origin as-is.
///
/// The credential goes wherever the target points, so a redirect to any
/// other scheme (`http`, which would send it in clear) is ignored with a
/// warning, whoever serves the domain's web root.
fn probe_carddav_context_root(client: &mut CarddavClient, server: &Url) {
    let Some(request) = well_known_request(server) else {
        return;
    };

    let CarddavClient { app, session } = client;
    let probe = app.run(|io| {
        session.run(io, async |http, _, _, _| {
            http_well_known(http, HttpSendParams::new(request)).await
        })
    });

    let redirect = probe.ok().and_then(|output| output.redirect_url);

    if let Some(root) = probed_root(server, redirect) {
        session.base_url = root;
    }
}

/// The `GET` of `.well-known/carddav` on the origin of `server`, carrying
/// no credential, none when `server` names no URL a probe can go to.
fn well_known_request(server: &Url) -> Option<HttpRequest> {
    http_well_known_request(server.as_str(), "carddav").ok()
}

/// The base URL a probe of `server` answered with `redirect` moves the
/// session to: the redirect target over `https`, none over any other
/// scheme or without a redirect.
///
/// A move off the origin of `server` is warned of ([`origin_moved`]).
fn probed_root(server: &Url, redirect: Option<Url>) -> Option<Url> {
    let root = https_only(redirect?)?;

    if let Some(warning) = origin_moved(server, &root) {
        warn!("{warning}");
    }

    Some(root)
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
/// The credential goes through `resolver`, its command run on `app`, so a
/// command it already spawned for this account is not run again.
fn build_auth(
    auth: CarddavAuthConfig,
    app: &mut App<'static>,
    resolver: &mut SecretResolver,
) -> Result<Option<SecretString>> {
    Ok(match auth {
        CarddavAuthConfig::None => None,
        CarddavAuthConfig::Basic { username, password } => {
            let password = app.run(|io| resolver.resolve(io, &password))?;
            let basic = HttpAuthBasic::new(username, password)?;
            Some(basic.to_authorization().into())
        }
        CarddavAuthConfig::Bearer { token } => {
            let token = app.run(|io| resolver.resolve(io, &token))?;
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
pub(crate) fn refusal(cause: &(dyn Error + 'static)) -> Option<Refusal> {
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
    let asked = |cause: &(dyn Error + 'static)| {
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
pub(crate) fn refusal_code(cause: &(dyn Error + 'static)) -> Option<ErrorCode> {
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
    use anyhow::Error;
    use io_webdav::{client::error::WebdavClientError, rfc4918::send::WebdavSendError};
    use pimalaya_config::{
        net::TlsConfig,
        secret::{Secret, SecretResolver},
    };
    use secrecy::SecretString;
    use url::Url;

    use crate::{
        carddav::client::{
            https_only, open_carddav_client, origin_moved, parse_carddav_server, probed_root,
            probes_well_known, unauthenticated, well_known_request,
        },
        config::{CarddavAuthConfig, CarddavConfig},
        error::code,
    };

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

    /// The `.well-known/carddav` probe reaches the configured origin alone,
    /// sends no credential, and moves the base URL to a redirect target
    /// over `https`, never to one over `http`.
    #[test]
    fn the_well_known_probe_moves_the_base_url_over_https_only() {
        let server = Url::parse("https://dav.example.org/").unwrap();

        let request = well_known_request(&server).unwrap();
        assert_eq!(request.method, "GET");
        assert_eq!(
            request.url.as_str(),
            "https://dav.example.org/.well-known/carddav"
        );
        let names = request.headers.iter().map(|(name, _)| name.to_lowercase());
        assert!(!names.into_iter().any(|name| name == "authorization"));

        let cases = [
            (
                Some("https://dav.example.org/dav/"),
                Some("https://dav.example.org/dav/"),
            ),
            (Some("http://evil.example/dav/"), None),
            (None, None),
        ];

        for (location, moved) in cases {
            let redirect = location.map(|location| Url::parse(location).unwrap());
            let root = probed_root(&server, redirect);
            assert_eq!(root.as_ref().map(Url::as_str), moved, "{location:?}");
        }
    }

    /// Opening a `home` block sends nothing and offers the block's ALPN
    /// protocols alone, none when it names none.
    #[test]
    fn a_home_block_offers_its_alpn_protocols_alone() {
        for alpn in [Vec::new(), vec![String::from("h2")]] {
            let config = CarddavConfig {
                server: None,
                home: Some(Url::parse("https://dav.example.org/dav/").unwrap()),
                tls: TlsConfig::default(),
                alpn: alpn.clone(),
                proxy: None,
                auth: CarddavAuthConfig::None,
            };

            let client = open_carddav_client(config, &mut SecretResolver::new()).unwrap();

            assert_eq!(client.session.layer.alpn, alpn);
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

    /// A bare `http` origin is not probed for `.well-known/carddav`: the
    /// probe opens TLS, which a plain port never answers. A bare `https`
    /// origin is, an origin naming a path is not.
    #[test]
    fn a_bare_http_origin_is_not_probed_over_tls() {
        for (server, probed) in [
            ("http://127.0.0.1:8080/", false),
            ("https://dav.example.org/", true),
            ("https://dav.example.org", true),
            ("https://dav.example.org/dav/", false),
        ] {
            let server = Url::parse(server).unwrap();
            assert_eq!(probes_well_known(&server), probed, "{server}");
        }
    }

    /// A 401 to a block with no `auth` says the account configures none,
    /// still uncoded; any other refusal, or a block sending a credential,
    /// keeps the error as it was.
    #[test]
    fn a_401_without_auth_names_the_missing_auth() {
        let refused = |status| {
            let body = String::new();
            let err = WebdavClientError::Send(WebdavSendError::HttpStatus { status, body });
            Error::from(err)
        };
        let bearer = CarddavAuthConfig::Bearer {
            token: Secret::Raw(SecretString::from("made-up")),
        };

        let err = unauthenticated(refused(401), &CarddavAuthConfig::None);
        assert_eq!(code(&err), None, "{err:#}");
        let message = format!("{err:#}");
        assert!(
            message.contains("answered 401: it asks for credentials")
                && message.contains("the account configures no `auth`")
                && message.contains("HTTP 401"),
            "{message}"
        );

        let err = unauthenticated(refused(401), &bearer);
        assert!(!format!("{err:#}").contains("no `auth`"), "{err:#}");

        let err = unauthenticated(refused(403), &CarddavAuthConfig::None);
        assert!(!format!("{err:#}").contains("no `auth`"), "{err:#}");
    }
}
