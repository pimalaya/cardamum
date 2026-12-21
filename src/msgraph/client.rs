//! # Microsoft Graph client
//!
//! The catalogue beside io-msgraph's [`MsgraphSession`], built from
//! the account's `[msgraph]` block: every command runs on the catalogue,
//! lent the session, which holds the credential and the mailbox owner.

use core::error::Error;

use anyhow::{Result, anyhow};
use io_free::run::Run;
use io_msgraph::v1::{
    client::MsgraphSession,
    page::{MsgraphPage, msgraph_page_get},
    send::{
        MSGRAPH_API_BASE, MsgraphRequest, MsgraphSendError, MsgraphSendOutput, msgraph_send,
        path_segment, user_path,
    },
};
use pimalaya_config::secret::SecretResolver;
use secrecy::{ExposeSecret, SecretString};
use serde::de::DeserializeOwned;
use serde_json::Value;
use url::Url;

use crate::{
    app::App,
    config::{
        AccountConfig, MsgraphConfig,
        net::{MSGRAPH_PROFILE, base, endpoint_add},
    },
    error::{ErrorCode, coded_cause},
    shared::refusal::Refusal,
};

/// The Graph client every command runs against.
pub struct MsgraphClient {
    /// The catalogue io-msgraph's commands run on.
    pub app: App<'static>,
    /// The session they are lent: the credential, the contacts owner and
    /// the connections.
    pub session: MsgraphSession,
}

impl MsgraphClient {
    /// Opens the client of a `[msgraph]` block, its credentials resolved
    /// through `resolver` first. The connection opens at the first
    /// request.
    pub fn open(config: MsgraphConfig, resolver: &mut SecretResolver) -> Result<Self> {
        let mut app = App::open(base());
        let token = app.run(|io| resolver.resolve(io, &config.auth.token))?;
        let proxy = config.proxy.as_ref();
        endpoint_add(&mut app, MSGRAPH_PROFILE, &config.tls, proxy, resolver)?;

        let http_auth = SecretString::from(format!("Bearer {}", token.expose_secret()));
        let mut session = MsgraphSession::new(http_auth);
        session.profile = MSGRAPH_PROFILE;
        session.user_id = config.user_id;
        session.layer.alpn = config.alpn;

        Ok(Self { app, session })
    }

    /// Sends `request` as written, returning what Graph answered.
    pub fn raw<T: DeserializeOwned>(
        &mut self,
        request: MsgraphRequest,
    ) -> Result<MsgraphSendOutput<T>, MsgraphSendError> {
        let Self { app, session } = self;
        app.run(|io| session.run(io, async |http, _, _| msgraph_send(http, request).await))
    }

    /// Gets the page of `T` an `@odata.nextLink` or an `@odata.deltaLink`
    /// names, asking for at most `max_page_size` items when given.
    pub fn page_get<T: DeserializeOwned>(
        &mut self,
        link: &str,
        max_page_size: Option<u32>,
    ) -> Result<MsgraphSendOutput<MsgraphPage<T>>, MsgraphSendError> {
        let Self { app, session } = self;
        app.run(|io| {
            session.run(io, async |http, auth, _| {
                msgraph_page_get(http, auth, link, max_page_size).await
            })
        })
    }

    /// Sends `body` as written to the resource at `segments` under the
    /// mailbox owner with `method` ([`raw_request`]), returning what Graph
    /// answered as it sent it: no key the client's model lacks is dropped
    /// on the way out nor on the way back.
    pub fn raw_send(
        &mut self,
        method: &str,
        segments: &[&str],
        body: &Value,
    ) -> Result<Value, MsgraphSendError> {
        let session = &self.session;
        let send = raw_request(&session.http_auth, &session.user_id, method, segments, body)?;
        Ok(self.raw::<Value>(send)?.response)
    }

    /// The resource at `segments` under the mailbox owner (`me` or
    /// `users/<id>`), each segment percent-encoded, none naming the owner
    /// itself, as Graph sent it.
    pub fn raw_get(&mut self, segments: &[&str]) -> Result<Value, MsgraphSendError> {
        let mut path = user_path(&self.session.user_id)?;

        for segment in segments {
            path.push('/');
            path.push_str(&path_segment(segment)?);
        }

        let url = Url::parse(MSGRAPH_API_BASE).and_then(|base| base.join(&path))?;
        let request = MsgraphRequest::get(&self.session.http_auth, url);
        Ok(self.raw::<Value>(request)?.response)
    }
}

/// The request sending `body` as written, with `method` (`PATCH`, else
/// `POST`), to the resource at `segments` under the mailbox owner
/// `user_id` (`me` or `users/<id>`), each segment percent-encoded, sending
/// `http_auth`.
fn raw_request(
    http_auth: &SecretString,
    user_id: &str,
    method: &str,
    segments: &[&str],
    body: &Value,
) -> Result<MsgraphRequest, MsgraphSendError> {
    let mut path = user_path(user_id)?;

    for segment in segments {
        path.push('/');
        path.push_str(&path_segment(segment)?);
    }

    let url = Url::parse(MSGRAPH_API_BASE).and_then(|base| base.join(&path))?;

    match method {
        "PATCH" => MsgraphRequest::patch_json(http_auth, url, body),
        _ => MsgraphRequest::post_json(http_auth, url, body),
    }
}

/// Opens the Graph client of the account.
///
/// Bails when the account declares no `[msgraph]` block.
pub fn build_msgraph_client(
    name: String,
    mut account_config: AccountConfig,
) -> Result<MsgraphClient> {
    let msgraph_config = account_config
        .msgraph
        .take()
        .ok_or_else(|| anyhow!("Microsoft Graph config is missing for account `{name}`"))?;

    MsgraphClient::open(msgraph_config, &mut SecretResolver::new())
}

/// The code of a Graph refusal in an error chain, as neverest reads it:
/// Graph's `ErrorQuotaExceeded` or a 507 is `quota-exceeded`, a 429
/// `rate-limited`, a 403 `permission-denied`.
pub(crate) fn refusal_code(cause: &(dyn Error + 'static)) -> Option<ErrorCode> {
    let err = cause.downcast_ref::<MsgraphSendError>()?.api()?;

    match (err.status, err.code.as_str()) {
        (_, "ErrorQuotaExceeded") | (507, _) => Some(ErrorCode::QuotaExceeded),
        (429, _) => Some(ErrorCode::RateLimited),
        (403, _) => Some(ErrorCode::PermissionDenied),
        _ => None,
    }
}

/// The refusal of a Graph error in a chain, for the `msgraph` commands:
/// the status, `error.code` and `error.message` of what Graph answered.
pub(crate) fn refusal(cause: &(dyn Error + 'static)) -> Option<Refusal> {
    let err = cause.downcast_ref::<MsgraphSendError>()?.api()?;

    Some(Refusal {
        status: Some(err.status),
        reason: Some(err.code.clone()).filter(|code| !code.is_empty()),
        message: err.message.clone(),
        code: None,
        retry_after: err.retry_after.map(|delay| delay.as_secs()),
    })
}

/// The failure of a request naming one contact, coded `card-not-found`
/// when Graph holds no such contact, its message Graph's: the specific
/// commands code it as the unified ones do.
pub(crate) fn contact_refusal(err: MsgraphSendError) -> anyhow::Error {
    match is_missing(&err) {
        true => coded_cause(err, ErrorCode::CardNotFound),
        false => err.into(),
    }
}

/// The failure of a request naming one contact folder, coded
/// `addressbook-not-found` when Graph holds no such folder, its message
/// Graph's: the specific commands code it as the unified ones do.
pub(crate) fn folder_refusal(err: MsgraphSendError) -> anyhow::Error {
    match is_missing(&err) {
        true => coded_cause(err, ErrorCode::AddressbookNotFound),
        false => err.into(),
    }
}

/// Whether Graph refused to create a folder because its parent holds one
/// of that name already: `ErrorFolderExists`, answered on a 409.
pub(crate) fn is_folder_taken(err: &MsgraphSendError) -> bool {
    err.api().is_some_and(|err| err.code == "ErrorFolderExists")
}

/// Whether a request naming one contact or one folder found none: a 404,
/// or the 400 Graph answers an id that cannot name one
/// (`ErrorInvalidIdMalformed`).
pub(crate) fn is_missing(err: &MsgraphSendError) -> bool {
    err.api().is_some_and(|err| {
        err.status == 404 || (err.status == 400 && err.code == "ErrorInvalidIdMalformed")
    })
}

#[cfg(test)]
mod tests {
    use io_msgraph::v1::send::{MsgraphApiError, MsgraphSendError};
    use pimalaya_cli::output::Paginated;
    use pimalaya_config::secret::SecretResolver;
    use secrecy::SecretString;
    use serde_json::{Value, json};

    use crate::{
        config::MsgraphConfig,
        error::{self, ErrorCode},
        msgraph::{
            client::{MsgraphClient, contact_refusal, folder_refusal, raw_request},
            contact_folders::render::MsgraphContactFoldersOutput,
            contacts::{delta::MsgraphContactDeltaOutput, render::MsgraphContactsOutput},
        },
    };

    /// Graph's refusal of a request with `status` and an error envelope of
    /// `code`, as io-msgraph builds it.
    fn refused(status: u16, code: &str) -> MsgraphSendError {
        let body = json!({"error": {"code": code, "message": "Refused"}}).to_string();
        let mut err = MsgraphApiError::parse(status, [], body.as_bytes());
        err.method = String::from("GET");
        MsgraphSendError::Api(Box::new(err))
    }

    /// A specific command naming a contact Graph does not hold carries
    /// `card-not-found`, as `card read` does, Graph's message kept; another
    /// refusal keeps its own code.
    #[test]
    fn a_specific_command_on_a_missing_contact_is_coded() {
        let missing = Some(ErrorCode::CardNotFound);

        let err = contact_refusal(refused(404, "ErrorItemNotFound"));
        assert_eq!(error::code(&err), missing, "{err:#}");
        assert!(format!("{err:#}").contains("Refused"), "{err:#}");

        let code = |status, code| error::code(&contact_refusal(refused(status, code)));
        assert_eq!(code(400, "ErrorInvalidIdMalformed"), missing);
        assert_eq!(
            code(403, "ErrorAccessDenied"),
            Some(ErrorCode::PermissionDenied)
        );
    }

    /// A specific command naming a contact folder Graph does not hold
    /// carries `addressbook-not-found`, as `card list -k` does, Graph's
    /// message kept; another refusal keeps its own code.
    #[test]
    fn a_specific_command_on_a_missing_folder_is_coded() {
        let missing = Some(ErrorCode::AddressbookNotFound);

        for (status, code) in [(404, "ErrorItemNotFound"), (400, "ErrorInvalidIdMalformed")] {
            let err = folder_refusal(refused(status, code));
            assert_eq!(error::code(&err), missing, "{code}: {err:#}");
            assert!(format!("{err:#}").contains("Refused"), "{err:#}");
        }

        let err = folder_refusal(refused(403, "ErrorAccessDenied"));
        assert_eq!(error::code(&err), Some(ErrorCode::PermissionDenied));
    }

    /// A Graph listing lifts `@odata.nextLink` into `nextPage`, `null` on
    /// the last page; the delta's `@odata.deltaLink` ending a round stays
    /// as Graph sent it.
    #[test]
    fn a_graph_listing_pages_by_next_page() {
        let link = "https://graph.microsoft.com/v1.0/me/contacts?$skip=1";
        let delta = "https://graph.microsoft.com/v1.0/me/contacts/delta?$deltatoken=d1";
        let next_page = |next: Option<&str>| next.map(String::from);

        let pages = |next: Option<&str>| {
            let contacts = Paginated {
                inner: MsgraphContactsOutput {
                    contacts: Vec::new(),
                },
                next_page: next_page(next),
            };
            let folders = Paginated {
                inner: MsgraphContactFoldersOutput {
                    folders: Vec::new(),
                },
                next_page: next_page(next),
            };
            let changes = Paginated {
                inner: MsgraphContactDeltaOutput {
                    contacts: Vec::new(),
                    delta_link: next.is_none().then(|| delta.to_owned()),
                },
                next_page: next_page(next),
            };

            [
                serde_json::to_value(contacts).unwrap(),
                serde_json::to_value(folders).unwrap(),
                serde_json::to_value(changes).unwrap(),
            ]
        };

        for json in pages(Some(link)) {
            assert_eq!(json["nextPage"], link, "{json}");
            assert!(json.get("@odata.nextLink").is_none(), "{json}");
        }

        for json in pages(None) {
            assert_eq!(json["nextPage"], Value::Null, "{json}");
        }

        let [_, _, changes] = pages(None);
        assert_eq!(changes["@odata.deltaLink"], delta, "{changes}");
    }

    /// A contact create or update sends the JSON as written, a key
    /// io-msgraph's model lacks included, to the resource its segments
    /// name, each one percent-encoded.
    #[test]
    fn a_contact_write_sends_and_prints_the_json_as_written() {
        let auth = SecretString::from("Bearer token");
        let body = json!({"displayName": "Ada", "xUnmodeled": {"kept": true}});
        let writes: [(&str, &[&str], &str); 2] = [
            ("POST", &["contacts"], "/v1.0/me/contacts"),
            ("PATCH", &["contacts", "AA/Mk"], "/v1.0/me/contacts/AA%2FMk"),
        ];

        for (method, segments, path) in writes {
            let send = raw_request(&auth, "me", method, segments, &body).unwrap();
            assert_eq!(send.request.method.to_string(), method);
            assert_eq!(send.request.url.path(), path, "{method}");
            let sent: Value = serde_json::from_slice(&send.request.body).unwrap();
            assert_eq!(sent, body, "{method}");
        }
    }

    /// A block opens its client offering its ALPN protocols alone, none
    /// when it names none, without a request.
    #[test]
    fn a_block_offers_its_alpn_protocols_alone() {
        for (alpn, offered) in [("[]", Vec::new()), ("[\"h2\"]", vec![String::from("h2")])] {
            let block = format!("auth.token.raw = \"token\"\nalpn = {alpn}\n");
            let config: MsgraphConfig = toml::from_str(&block).unwrap();

            let client = MsgraphClient::open(config, &mut SecretResolver::new()).unwrap();

            assert_eq!(client.session.layer.alpn, offered);
        }
    }
}
