//! # People client
//!
//! The catalogue beside io-gpeople's [`GpeopleSession`], built from
//! the account's `[gpeople]` block: every command runs on the catalogue,
//! lent the session, which holds the credential.

use core::error::Error;

use anyhow::{Result, anyhow};
use io_free::run::Run;
use io_gpeople::v1::{
    client::GpeopleSession,
    send::{GPEOPLE_API_BASE, GpeopleApiError, GpeopleSendError, gpeople_request, gpeople_send},
};
use io_http::rfc9110::request::HttpRequest;
use pimalaya_config::secret::SecretResolver;
use secrecy::{ExposeSecret, SecretString};
use serde::de::DeserializeOwned;
use serde_json::Value;
use url::Url;

use crate::{
    app::App,
    config::{
        AccountConfig, GpeopleConfig,
        net::{GPEOPLE_PROFILE, base, endpoint_add},
    },
    error::{ErrorCode, coded_cause},
    shared::refusal::Refusal,
};

/// The People client every command runs against.
pub struct GpeopleClient {
    /// The catalogue io-gpeople's commands run on.
    pub app: App<'static>,
    /// The session they are lent: the credential and the connections.
    pub session: GpeopleSession,
}

impl GpeopleClient {
    /// Opens the client of a `[gpeople]` block, its credentials resolved
    /// through `resolver` first. The connection opens at the first
    /// request.
    pub fn open(config: GpeopleConfig, resolver: &mut SecretResolver) -> Result<Self> {
        let mut app = App::open(base());
        let token = app.run(|io| resolver.resolve(io, &config.auth.token))?;
        let proxy = config.proxy.as_ref();
        endpoint_add(&mut app, GPEOPLE_PROFILE, &config.tls, proxy, resolver)?;

        let http_auth = SecretString::from(format!("Bearer {}", token.expose_secret()));
        let mut session = GpeopleSession::new(http_auth);
        session.profile = GPEOPLE_PROFILE;
        session.layer.alpn = config.alpn;

        Ok(Self { app, session })
    }

    /// Sends `request` as written, returning what People answered.
    pub fn raw<T: DeserializeOwned>(
        &mut self,
        request: HttpRequest,
    ) -> Result<T, GpeopleSendError> {
        let Self { app, session } = self;
        app.run(|io| session.run(io, async |http, _| gpeople_send(http, request).await))
    }

    /// The resource `<collection>/<id>`, queried by `pairs`, as People
    /// sent it, the id one percent-encoded segment ([`raw_url`]).
    pub fn raw_get(
        &mut self,
        collection: &str,
        id: &str,
        pairs: &[(&str, String)],
    ) -> Result<Value, GpeopleSendError> {
        let url = raw_url(collection, id, pairs)?;
        let request = gpeople_request(&self.session.http_auth, "GET", url)?;
        self.raw::<Value>(request)
    }
}

/// The URL of the resource `<collection>/<id>` of the People API, queried
/// by `pairs`, the id one percent-encoded segment; an id naming no
/// resource (empty, `.` or `..`) is refused.
fn raw_url(collection: &str, id: &str, pairs: &[(&str, String)]) -> Result<Url, GpeopleSendError> {
    if matches!(id, "" | "." | "..") {
        let err = format!("Resource name {collection}/{id:?} names no resource");
        return Err(GpeopleSendError::InvalidRequest(err));
    }

    let mut url = Url::parse(GPEOPLE_API_BASE)?;
    url.path_segments_mut()
        .map_err(|()| GpeopleSendError::InvalidRequest(GPEOPLE_API_BASE.into()))?
        .pop_if_empty()
        .push(collection)
        .push(id);
    url.query_pairs_mut()
        .extend_pairs(pairs.iter().map(|(key, value)| (*key, value.as_str())));

    Ok(url)
}

/// Opens the People client of the account.
///
/// Bails when the account has no `[gpeople]` block.
pub fn build_gpeople_client(
    name: String,
    mut account_config: AccountConfig,
) -> Result<GpeopleClient> {
    let gpeople_config = account_config
        .gpeople
        .take()
        .ok_or_else(|| anyhow!("Google People config is missing for account `{name}`"))?;

    GpeopleClient::open(gpeople_config, &mut SecretResolver::new())
}

/// The code of a People refusal in an error chain ([`google_code`]).
pub(crate) fn refusal_code(cause: &(dyn Error + 'static)) -> Option<ErrorCode> {
    match cause.downcast_ref::<GpeopleSendError>()? {
        GpeopleSendError::Api(err) => google_code(err),
        _ => None,
    }
}

/// The refusal of a People error in a chain, for the `gpeople` commands:
/// the status, the first reason (else the canonical status) and the
/// message of what People answered.
pub(crate) fn refusal(cause: &(dyn Error + 'static)) -> Option<Refusal> {
    let err = cause.downcast_ref::<GpeopleSendError>()?.api()?;
    let reason = err.reasons.first().or(err.google_status.as_ref());

    Some(Refusal {
        status: Some(err.status),
        reason: reason.cloned(),
        message: err.message.clone(),
        code: None,
        retry_after: None,
    })
}

/// The failure of a request naming one person, coded `card-not-found`
/// when People holds no such person, its message People's: the specific
/// commands code it as the unified ones do.
pub(crate) fn person_refusal(err: GpeopleSendError) -> anyhow::Error {
    match is_missing(&err) {
        true => coded_cause(err, ErrorCode::CardNotFound),
        false => err.into(),
    }
}

/// Whether People refused to create a contact group because the user
/// holds one of that name already: the 409 contactGroups.create answers a
/// duplicate name.
pub(crate) fn is_group_taken(err: &GpeopleSendError) -> bool {
    err.status() == Some(409)
}

/// Whether a person request found no person: 404, or 410 for one gone.
pub(crate) fn is_missing(err: &GpeopleSendError) -> bool {
    matches!(err.status(), Some(404 | 410))
}

/// The code of a Google refusal, neverest's (its src/throttle.rs): a 429,
/// or a 403 naming a rate limit or a quota, is `rate-limited`; any other
/// 403 `permission-denied`. A 412, or a `FAILED_PRECONDITION` naming no
/// expired sync token, is `precondition-failed`: People answers the
/// stale `etag` of an update so (400 `FAILED_PRECONDITION`).
fn google_code(err: &GpeopleApiError) -> Option<ErrorCode> {
    match err.status {
        429 => Some(ErrorCode::RateLimited),
        403 if names_rate_limit(err) => Some(ErrorCode::RateLimited),
        403 => Some(ErrorCode::PermissionDenied),
        412 => Some(ErrorCode::PreconditionFailed),
        _ if names_stale_version(err) => Some(ErrorCode::PreconditionFailed),
        _ => None,
    }
}

/// Whether a Google refusal says the version a write carries is stale:
/// `FAILED_PRECONDITION` or the `failedPrecondition` reason, unless it
/// names an expired sync token, refused the same way.
fn names_stale_version(err: &GpeopleApiError) -> bool {
    let failed = err.google_status.as_deref() == Some("FAILED_PRECONDITION")
        || err
            .reasons
            .iter()
            .any(|reason| reason == "failedPrecondition");
    let expired = err
        .detail_reasons
        .iter()
        .any(|reason| reason == "EXPIRED_SYNC_TOKEN")
        || squeeze(&err.message).contains("synctoken");

    failed && !expired
}

/// Whether a Google refusal names a rate limit or a quota, by reason or
/// by message: the 403 neverest's `google_refusal` reads as a daily
/// quota, a per-minute one or a burst.
fn names_rate_limit(err: &GpeopleApiError) -> bool {
    let has_reason = |reason: &str| {
        err.reasons
            .iter()
            .chain(&err.detail_reasons)
            .any(|r| r == reason)
    };

    let mut text = err.message.clone();
    for reason in err.reasons.iter().chain(&err.detail_reasons) {
        text.push(' ');
        text.push_str(reason);
    }
    let squeezed = squeeze(&text);

    let daily = has_reason("dailyLimitExceeded")
        || ((squeezed.contains("dailylimit") || squeezed.contains("perday"))
            && !squeezed.contains("unauthenticated"));
    let minute = squeezed.contains("perminute") || squeezed.contains("per100seconds");
    let rate = err.google_status.as_deref() == Some("RESOURCE_EXHAUSTED")
        || [
            "rateLimitExceeded",
            "userRateLimitExceeded",
            "quotaExceeded",
            "RATE_LIMIT_EXCEEDED",
        ]
        .into_iter()
        .any(has_reason)
        || squeezed.contains("ratelimitexceeded")
        || squeezed.contains("quotaexceeded");

    daily || minute || rate
}

/// The ASCII letters and digits of a text, lowercased.
fn squeeze(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

#[cfg(test)]
mod tests {
    use clap::Parser;
    use io_gpeople::v1::send::{GpeopleApiError, GpeopleSendError};
    use pimalaya_cli::output::Paginated;
    use pimalaya_config::secret::SecretResolver;
    use serde_json::{Value, json};

    use crate::{
        config::GpeopleConfig,
        error::{self, ErrorCode},
        gpeople::{
            client::{GpeopleClient, person_refusal, raw_url},
            connection::list::GpeopleConnectionListCommand,
            contact_group::list::GpeopleContactGroupListCommand,
            other_contact::list::GpeopleOtherContactListCommand,
            render::{GpeopleContactGroupsOutput, GpeoplePersonsOutput},
        },
    };

    /// People's refusal of a request with `status` and `message`, as
    /// io-gpeople builds it.
    fn refused(status: u16, message: &str) -> GpeopleSendError {
        let body = json!({"error": {"code": status, "message": message}}).to_string();
        let mut err = GpeopleApiError::parse(status, body.as_bytes());
        err.method = String::from("GET");
        GpeopleSendError::Api(Box::new(err))
    }

    /// A specific command naming a person People does not hold carries
    /// `card-not-found`, as `card read` does, People's message kept.
    #[test]
    fn a_specific_command_on_a_missing_person_is_coded() {
        let found = "Requested entity was not found.";

        let err = person_refusal(refused(404, found));
        assert_eq!(error::code(&err), Some(ErrorCode::CardNotFound), "{err:#}");
        assert!(format!("{err:#}").contains(found), "{err:#}");

        let err = person_refusal(refused(403, "denied"));
        assert_eq!(error::code(&err), Some(ErrorCode::PermissionDenied));
    }

    /// A People listing lifts `nextPageToken` into `nextPage`, `null` on
    /// the last page, the sync token staying as People sent it, and
    /// `--page-token` sends `nextPage` back as the `pageToken`.
    #[test]
    fn a_people_listing_pages_by_next_page() {
        let args = ["list", "--page-token", "t2"];
        let connections = GpeopleConnectionListCommand::parse_from(args);
        assert_eq!(connections.params().page_token, Some("t2"));
        let others = GpeopleOtherContactListCommand::parse_from(args);
        assert_eq!(others.params().page_token, Some("t2"));
        let groups = GpeopleContactGroupListCommand::parse_from(args);
        assert_eq!(groups.params().page_token, Some("t2"));
        let first = GpeopleConnectionListCommand::parse_from(["list"]);
        assert_eq!(first.params().page_token, None);

        let people = |next_page: Option<&str>| {
            let output = Paginated {
                inner: GpeoplePersonsOutput {
                    people: Vec::new(),
                    next_sync_token: Some(String::from("s1")),
                },
                next_page: next_page.map(String::from),
            };
            serde_json::to_value(output).unwrap()
        };
        let groups = |next_page: Option<&str>| {
            let output = Paginated {
                inner: GpeopleContactGroupsOutput {
                    groups: Vec::new(),
                    next_sync_token: None,
                },
                next_page: next_page.map(String::from),
            };
            serde_json::to_value(output).unwrap()
        };

        for json in [people(Some("t2")), groups(Some("t2"))] {
            assert_eq!(json["nextPage"], "t2", "{json}");
            assert!(json.get("nextPageToken").is_none(), "{json}");
        }

        let json = people(None);
        assert_eq!(json["nextPage"], Value::Null, "{json}");
        assert_eq!(json["nextSyncToken"], "s1", "{json}");
    }

    /// A single read asks the resource `<collection>/<id>` with the fields
    /// it asks, the id one percent-encoded segment, and refuses an id
    /// naming no resource.
    #[test]
    fn a_single_read_prints_the_payload_as_sent() {
        let fields = [("personFields", String::from("names,emailAddresses"))];
        let url = raw_url("people", "c9", &fields).unwrap();
        assert_eq!(
            url.as_str(),
            "https://people.googleapis.com/v1/people/c9?personFields=names%2CemailAddresses"
        );

        let url = raw_url("contactGroups", "a/b", &[]).unwrap();
        assert_eq!(url.path(), "/v1/contactGroups/a%2Fb");

        for id in ["", ".", ".."] {
            assert!(raw_url("people", id, &[]).is_err(), "{id:?}");
        }
    }

    /// A block opens its client offering its ALPN protocols alone, none
    /// when it names none, without a request.
    #[test]
    fn a_block_offers_its_alpn_protocols_alone() {
        for (alpn, offered) in [("[]", Vec::new()), ("[\"h2\"]", vec![String::from("h2")])] {
            let block = format!("auth.token.raw = \"token\"\nalpn = {alpn}\n");
            let config: GpeopleConfig = toml::from_str(&block).unwrap();

            let client = GpeopleClient::open(config, &mut SecretResolver::new()).unwrap();

            assert_eq!(client.session.layer.alpn, offered);
        }
    }
}
