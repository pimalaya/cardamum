//! # Microsoft Graph client
//!
//! Cardamum's HTTP host serving Microsoft Graph: the host implements
//! io-msgraph's [`MsgraphClientMethods`] over the credential and the
//! mailbox owner its [`MsgraphContext`] holds.

use std::{
    ops::{Deref, DerefMut},
    pin::pin,
};

use anyhow::{Result, anyhow};
use io_msgraph::v1::{
    client::{MsgraphClient as MsgraphClientMethods, MsgraphClientError},
    send::{MSGRAPH_API_BASE, MsgraphRequest, MsgraphSendError, path_segment, user_path},
};
use pimalaya_config::secret::SecretResolver;
use pimalaya_stream::{proxy::Proxy, tls::Tls};
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;
use url::Url;

use crate::{
    config::{AccountConfig, ProxyConfig},
    error::{ErrorCode, coded_cause},
    http::HttpHost,
    shared::refusal::Refusal,
};

/// Cardamum's HTTP host serving Microsoft Graph.
pub type MsgraphHost = HttpHost<MsgraphContext>;

/// What io-msgraph's client trait reads off the host.
pub struct MsgraphContext {
    /// The `Authorization` header value every request carries (`Bearer
    /// <token>`).
    pub http_auth: SecretString,
    /// The contacts owner: `me`, a user id or a principal name.
    pub user_id: String,
}

impl MsgraphClientMethods for MsgraphHost {
    fn run<F, T, E>(&mut self, coroutine: F) -> Result<T, MsgraphClientError>
    where
        F: Future<Output = Result<T, E>>,
        MsgraphClientError: From<E>,
    {
        let coroutine = pin!(coroutine);
        Ok(self.pump(coroutine)?)
    }

    fn http_auth(&self) -> &SecretString {
        &self.context.http_auth
    }

    fn user_id(&self) -> &str {
        &self.context.user_id
    }
}

impl MsgraphHost {
    /// A host sending the bearer `token` for the contacts of `user_id`.
    ///
    /// The connection opens at the first request.
    pub fn connect(token: &SecretString, user_id: String, tls: Tls, proxy: Proxy) -> Self {
        let context = MsgraphContext {
            http_auth: SecretString::from(format!("Bearer {}", token.expose_secret())),
            user_id,
        };

        Self::new(tls, proxy, context)
    }
}

#[cfg(test)]
impl MsgraphHost {
    /// A host over `script` sending `token` for the contacts of `me`.
    pub fn scripted_me(script: crate::http_script::Script, token: &str) -> Self {
        let context = MsgraphContext {
            http_auth: SecretString::from(format!("Bearer {token}")),
            user_id: String::from("me"),
        };

        Self::scripted(script, context)
    }
}

/// The Graph host the protocol-specific commands run against.
pub struct MsgraphClient {
    inner: MsgraphHost,
}

#[cfg(test)]
impl MsgraphClient {
    /// Wraps a Graph host, as a test drives one over a script.
    pub fn over(inner: MsgraphHost) -> Self {
        Self { inner }
    }
}

impl Deref for MsgraphClient {
    type Target = MsgraphHost;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl DerefMut for MsgraphClient {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inner
    }
}

/// Opens the Graph host of the account.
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

    let token = msgraph_config.auth.token.get()?;
    let tls = msgraph_config.tls.into_tls(msgraph_config.alpn);
    let proxy = ProxyConfig::resolve(msgraph_config.proxy, &mut SecretResolver::new())?;
    let inner = MsgraphHost::connect(&token, msgraph_config.user_id, tls, proxy);

    Ok(MsgraphClient { inner })
}

/// The code of a Graph refusal in an error chain, as neverest reads it:
/// Graph's `ErrorQuotaExceeded` or a 507 is `quota-exceeded`, a 429
/// `rate-limited`, a 403 `permission-denied`.
pub(crate) fn refusal_code(cause: &(dyn std::error::Error + 'static)) -> Option<ErrorCode> {
    let MsgraphClientError::Send(send) = cause.downcast_ref::<MsgraphClientError>()? else {
        return None;
    };
    let err = send.api()?;

    match (err.status, err.code.as_str()) {
        (_, "ErrorQuotaExceeded") | (507, _) => Some(ErrorCode::QuotaExceeded),
        (429, _) => Some(ErrorCode::RateLimited),
        (403, _) => Some(ErrorCode::PermissionDenied),
        _ => None,
    }
}

/// The refusal of a Graph error in a chain, for the `msgraph` commands:
/// the status, `error.code` and `error.message` of what Graph answered.
pub(crate) fn refusal(cause: &(dyn std::error::Error + 'static)) -> Option<Refusal> {
    let err = match cause.downcast_ref::<MsgraphClientError>() {
        Some(MsgraphClientError::Send(err)) => err,
        Some(_) => return None,
        None => cause.downcast_ref::<MsgraphSendError>()?,
    };
    let err = err.api()?;

    Some(Refusal {
        status: Some(err.status),
        reason: Some(err.code.clone()).filter(|code| !code.is_empty()),
        message: err.message.clone(),
        code: None,
        retry_after: err.retry_after.map(|delay| delay.as_secs()),
    })
}

impl MsgraphClient {
    /// Sends `body` as written to the resource at `segments` under the
    /// mailbox owner with `method` (`POST`, `PATCH`), returning what Graph
    /// answered as it sent it: no key the client's model lacks is dropped
    /// on the way out nor on the way back.
    pub fn raw_send(
        &mut self,
        method: &str,
        segments: &[&str],
        body: &Value,
    ) -> Result<Value, MsgraphClientError> {
        let mut path = user_path(self.user_id()).map_err(MsgraphClientError::Send)?;

        for segment in segments {
            path.push('/');
            path.push_str(&path_segment(segment).map_err(MsgraphClientError::Send)?);
        }

        let url = Url::parse(MSGRAPH_API_BASE)
            .and_then(|base| base.join(&path))
            .map_err(|err| MsgraphClientError::Send(err.into()))?;
        let auth = self.http_auth().clone();
        let send = match method {
            "PATCH" => MsgraphRequest::patch_json(&auth, url, body),
            _ => MsgraphRequest::post_json(&auth, url, body),
        }
        .map_err(MsgraphClientError::Send)?;
        Ok(self.raw::<Value>(send)?.response)
    }

    /// The resource at `segments` under the mailbox owner (`me` or
    /// `users/<id>`), each segment percent-encoded, none naming the owner
    /// itself, as Graph sent it.
    pub fn raw_get(&mut self, segments: &[&str]) -> Result<Value, MsgraphClientError> {
        let mut path = user_path(self.user_id()).map_err(MsgraphClientError::Send)?;

        for segment in segments {
            path.push('/');
            path.push_str(&path_segment(segment).map_err(MsgraphClientError::Send)?);
        }

        let url = Url::parse(MSGRAPH_API_BASE)
            .and_then(|base| base.join(&path))
            .map_err(|err| MsgraphClientError::Send(err.into()))?;
        let auth = self.http_auth().clone();
        Ok(self.raw::<Value>(MsgraphRequest::get(&auth, url))?.response)
    }
}

/// The failure of a request naming one contact, coded `card-not-found`
/// when Graph holds no such contact, its message Graph's: the specific
/// commands code it as the unified ones do.
pub(crate) fn contact_refusal(err: MsgraphClientError) -> anyhow::Error {
    match is_missing(&err) {
        true => coded_cause(err, ErrorCode::CardNotFound),
        false => err.into(),
    }
}

/// The failure of a request naming one contact folder, coded
/// `addressbook-not-found` when Graph holds no such folder, its message
/// Graph's: the specific commands code it as the unified ones do.
pub(crate) fn folder_refusal(err: MsgraphClientError) -> anyhow::Error {
    match is_missing(&err) {
        true => coded_cause(err, ErrorCode::AddressbookNotFound),
        false => err.into(),
    }
}

/// Whether Graph refused to create a folder because its parent holds one
/// of that name already: `ErrorFolderExists`, answered on a 409.
pub(crate) fn is_folder_taken(err: &MsgraphClientError) -> bool {
    let MsgraphClientError::Send(send) = err else {
        return false;
    };

    send.api()
        .is_some_and(|err| err.code == "ErrorFolderExists")
}

/// Whether a request naming one contact or one folder found none: a 404,
/// or the 400 Graph answers an id that cannot name one
/// (`ErrorInvalidIdMalformed`).
pub(crate) fn is_missing(err: &MsgraphClientError) -> bool {
    let MsgraphClientError::Send(send) = err else {
        return false;
    };

    send.api().is_some_and(|err| {
        err.status == 404 || (err.status == 400 && err.code == "ErrorInvalidIdMalformed")
    })
}

#[cfg(test)]
mod tests {
    use pimalaya_cli::printer::CapturePrinter;
    use serde_json::json;

    use crate::{
        error::{self, ErrorCode},
        http_script::{self, Script},
        msgraph::client::MsgraphHost,
        msgraph::{
            client::MsgraphClient,
            contacts::{delete::MsgraphContactDeleteCommand, get::MsgraphContactGetCommand},
        },
    };

    /// The client over a Graph server answering `status` with an error
    /// envelope of `code`.
    fn refusing(status: u16, code: &str) -> MsgraphClient {
        let body = json!({"error": {"code": code, "message": "Refused"}}).to_string();
        let (script, _) = Script::new([http_script::response(status, "application/json", &body)]);
        let inner = MsgraphHost::scripted_me(script, "token");
        MsgraphClient { inner }
    }

    /// A specific command naming a contact Graph does not hold carries
    /// `card-not-found`, as `card read` does, Graph's message kept; another
    /// refusal keeps its own code.
    #[test]
    fn a_specific_command_on_a_missing_contact_is_coded() {
        let printer = &mut CapturePrinter::default();
        let id = String::from("AAMk");
        let missing = Some(ErrorCode::CardNotFound);

        let get = MsgraphContactGetCommand {
            contact_id: id.clone(),
        };
        let err = get
            .execute(printer, refusing(404, "ErrorItemNotFound"))
            .unwrap_err();
        assert_eq!(error::code(&err), missing, "{err:#}");
        assert!(format!("{err:#}").contains("Refused"), "{err:#}");

        let delete = |status, code| {
            let delete = MsgraphContactDeleteCommand {
                contact_id: id.clone(),
            };
            let err = delete
                .execute(&mut CapturePrinter::default(), refusing(status, code))
                .unwrap_err();
            error::code(&err)
        };
        assert_eq!(delete(404, "ErrorItemNotFound"), missing);
        assert_eq!(delete(400, "ErrorInvalidIdMalformed"), missing);
        assert_eq!(
            delete(403, "ErrorAccessDenied"),
            Some(ErrorCode::PermissionDenied)
        );
    }

    /// Every specific command naming a contact folder Graph does not hold
    /// carries `addressbook-not-found`, as `card list -k` does, Graph's
    /// message kept; another refusal keeps its own code.
    #[test]
    fn a_specific_command_on_a_missing_folder_is_coded() {
        use clap::Parser;

        use crate::msgraph::{
            contact_folders::{
                child_folders::MsgraphContactFolderChildFoldersCommand,
                delete::MsgraphContactFolderDeleteCommand, get::MsgraphContactFolderGetCommand,
                rename::MsgraphContactFolderRenameCommand,
            },
            contacts::{
                create::MsgraphContactCreateCommand, delta::MsgraphContactDeltaCommand,
                list::MsgraphContactListCommand,
            },
        };

        let run = |line: &str, status, code| {
            let args = line.split_whitespace();
            let client = refusing(status, code);
            let printer = &mut CapturePrinter::default();

            let result = match line.split_whitespace().next().unwrap() {
                "get" => MsgraphContactFolderGetCommand::parse_from(args).execute(printer, client),
                "child-folders" => MsgraphContactFolderChildFoldersCommand::parse_from(args)
                    .execute(printer, client),
                "rename" => {
                    MsgraphContactFolderRenameCommand::parse_from(args).execute(printer, client)
                }
                "delete" => {
                    MsgraphContactFolderDeleteCommand::parse_from(args).execute(printer, client)
                }
                "list" => MsgraphContactListCommand::parse_from(args).execute(printer, client),
                "create" => MsgraphContactCreateCommand::parse_from(args).execute(printer, client),
                "delta" => MsgraphContactDeltaCommand::parse_from(args).execute(printer, client),
                other => panic!("{other}"),
            };

            let err = result.unwrap_err();
            assert!(format!("{err:#}").contains("Refused"), "{line}: {err:#}");
            error::code(&err)
        };

        let missing = Some(ErrorCode::AddressbookNotFound);
        let lines = [
            "get AAMk",
            "child-folders AAMk",
            "rename AAMk Work",
            "delete AAMk",
            "list -f AAMk",
            "create -f AAMk {}",
            "delta -f AAMk",
        ];

        for line in lines {
            assert_eq!(run(line, 404, "ErrorItemNotFound"), missing, "{line}");
            assert_eq!(run(line, 400, "ErrorInvalidIdMalformed"), missing, "{line}");
            let denied = run(line, 403, "ErrorAccessDenied");
            assert_eq!(denied, Some(ErrorCode::PermissionDenied), "{line}");
        }
    }

    /// A Graph listing lifts `@odata.nextLink` into `nextPage`, `null` on
    /// the last page, and `--page-token` gets that link as it is, a link off
    /// the Graph origin refused before anything is sent; the delta's
    /// `@odata.deltaLink` ending a round stays as Graph sent it.
    #[test]
    fn a_graph_listing_pages_by_next_page() {
        use clap::Parser;
        use serde_json::Value;

        use crate::msgraph::{
            contact_folders::{
                child_folders::MsgraphContactFolderChildFoldersCommand,
                list::MsgraphContactFolderListCommand,
            },
            contacts::{delta::MsgraphContactDeltaCommand, list::MsgraphContactListCommand},
        };

        let link = "https://graph.microsoft.com/v1.0/me/contacts?$skip=1";
        let delta = "https://graph.microsoft.com/v1.0/me/contacts/delta?$deltatoken=d1";

        let run = |args: &[&str], body: Value| {
            let response = http_script::response(200, "application/json", &body.to_string());
            let (script, requests) = Script::new([response]);
            let client = MsgraphClient {
                inner: MsgraphHost::scripted_me(script, "token"),
            };
            let mut printer = CapturePrinter::default();

            let result = match args[0] {
                "list" => MsgraphContactListCommand::parse_from(args).execute(&mut printer, client),
                "folders" => {
                    MsgraphContactFolderListCommand::parse_from(args).execute(&mut printer, client)
                }
                "child-folders" => MsgraphContactFolderChildFoldersCommand::parse_from(args)
                    .execute(&mut printer, client),
                "delta" => {
                    MsgraphContactDeltaCommand::parse_from(args).execute(&mut printer, client)
                }
                other => panic!("{other}"),
            };

            let requests = requests.lock().unwrap();
            let request = requests
                .first()
                .map(|r| String::from_utf8_lossy(r).into_owned());
            (result.map(|()| printer.into_single().unwrap()), request)
        };

        for first in [
            &["list"][..],
            &["folders"],
            &["child-folders", "AAMk"],
            &["delta"],
        ] {
            let (json, _) = run(first, json!({"value": [], "@odata.nextLink": link}));
            let json = json.unwrap();
            assert_eq!(json["nextPage"], link, "{json}");
            assert!(json.get("@odata.nextLink").is_none(), "{json}");

            let next = [first[0], "--page-token", link];
            let (json, request) = run(&next, json!({"value": [], "@odata.deltaLink": delta}));
            let json = json.unwrap();
            let request = request.unwrap();
            assert!(request.starts_with("GET /v1.0/me/contacts?"), "{request}");
            assert_eq!(json["nextPage"], Value::Null, "{json}");

            let off = [
                first[0],
                "--page-token",
                "https://example.org/v1.0/me/contacts",
            ];
            let (result, request) = run(&off, json!({}));
            assert!(result.is_err(), "{off:?}");
            assert_eq!(request, None, "{off:?}");
        }

        let (json, _) = run(&["delta"], json!({"value": [], "@odata.deltaLink": delta}));
        let json = json.unwrap();
        assert_eq!(json["@odata.deltaLink"], delta, "{json}");
        assert_eq!(json["nextPage"], Value::Null, "{json}");
    }

    /// A `GET` lost with its kept connection is sent again once, on a fresh
    /// one, which answers it.
    #[test]
    fn a_read_lost_with_its_connection_is_sent_again() {
        let folders = || http_script::response(200, "application/json", r#"{"value":[]}"#);
        let (script, sent) = Script::new([folders(), Vec::new(), folders()]);
        let mut client = MsgraphClient::over(MsgraphHost::scripted_me(script, "token"));

        client.raw_get(&["contactFolders"]).unwrap();
        client.raw_get(&["contactFolders"]).unwrap();

        let sent = sent.lock().unwrap();
        assert_eq!(sent.len(), 3);
        assert_eq!(sent[2], sent[1]);
        let request = String::from_utf8_lossy(&sent[2]);
        assert!(
            request.starts_with("GET /v1.0/me/contactFolders HTTP/1.1\r\n"),
            "{request}"
        );
    }
}
