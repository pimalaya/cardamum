//! # People client
//!
//! What a `gpeople` command runs on: the App and io-gpeople's
//! [`GpeopleSession`] of the account's People backend, which holds the
//! credential, opened by the session of the run (`crate::session`) and
//! lent for one command.

use core::error::Error;

use io_free::run::Run;
use io_gpeople::{
    pim::GpeoplePimConfig,
    v1::{
        client::GpeopleSession,
        send::{GPEOPLE_API_BASE, GpeopleSendError, gpeople_request, gpeople_send},
    },
};
use io_http::rfc9110::request::HttpRequest;
use io_net::connect::NetProfile;
use serde::de::DeserializeOwned;
use serde_json::Value;
use url::Url;

use crate::{
    app::App,
    error::{code::ErrorCode, pim, report::coded_cause},
    shared::refusal::Refusal,
};

/// The People client every command runs against.
pub struct GpeopleClient<'a> {
    /// The catalogue io-gpeople's commands run on.
    pub app: &'a mut App<'static>,
    /// The session they are lent: the credential and the connections.
    pub session: &'a mut GpeopleSession,
}

impl GpeopleClient<'_> {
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

/// The code of a People refusal in an error chain, the one io-gpeople's
/// binding gives a refused capability.
pub(crate) fn refusal_code(cause: &(dyn Error + 'static)) -> Option<ErrorCode> {
    let err = cause.downcast_ref::<GpeopleSendError>()?.api()?;
    let err = GpeopleSendError::Api(Box::new(err.clone()));
    let config = GpeoplePimConfig {
        alpn: Vec::new(),
        profile: NetProfile::default(),
    };
    pim::code(config.error(err).code)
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

/// Whether a person request found no person: 404, or 410 for one gone.
pub(crate) fn is_missing(err: &GpeopleSendError) -> bool {
    matches!(err.status(), Some(404 | 410))
}

#[cfg(test)]
mod tests {
    use clap::Parser;
    use io_gpeople::v1::send::{GpeopleApiError, GpeopleSendError};
    use pimalaya_cli::output::Paginated;
    use serde_json::{Value, json};

    use crate::{
        error::{code::ErrorCode, report},
        gpeople::{
            client::{person_refusal, raw_url},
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
        assert_eq!(report::code(&err), Some(ErrorCode::CardNotFound), "{err:#}");
        assert!(format!("{err:#}").contains(found), "{err:#}");

        let err = person_refusal(refused(403, "denied"));
        assert_eq!(report::code(&err), Some(ErrorCode::PermissionDenied));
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
}
