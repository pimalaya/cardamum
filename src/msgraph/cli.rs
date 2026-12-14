//! # Microsoft Graph commands
//!
//! Dispatches the Graph-specific command tree, one subtree per Graph
//! resource.

use anyhow::Result;
use clap::Subcommand;
use pimalaya_cli::printer::Printer;

use crate::{
    msgraph::{
        client::{MsgraphClient, refusal as graph_refusal},
        contact_folders::cli::MsgraphContactFoldersCommand,
        contacts::cli::MsgraphContactsCommand,
        profile::cli::MsgraphProfileCommand,
        request::MsgraphRequestCommand,
    },
    shared::refusal,
};

/// Microsoft Graph-specific API.
///
/// Nested by Graph resource (contact folders, contacts, the signed-in
/// user), each command named after its Graph operation. Works with the
/// raw Graph contact model: `create` / `update` take a Graph JSON body
/// and `--json` prints the raw Graph payload.
#[derive(Debug, Subcommand)]
#[command(rename_all = "kebab-case")]
pub enum MsgraphCommand {
    #[command(subcommand, aliases = ["contact-folder", "folder", "folders"])]
    ContactFolders(MsgraphContactFoldersCommand),
    #[command(subcommand, alias = "contact")]
    Contacts(MsgraphContactsCommand),
    #[command(subcommand)]
    Profile(MsgraphProfileCommand),
    Request(MsgraphRequestCommand),
}

impl MsgraphCommand {
    pub fn execute(self, printer: &mut impl Printer, client: MsgraphClient) -> Result<()> {
        let result = match self {
            Self::ContactFolders(cmd) => cmd.execute(printer, client),
            Self::Contacts(cmd) => cmd.execute(printer, client),
            Self::Profile(cmd) => cmd.execute(printer, client),
            Self::Request(cmd) => cmd.execute(printer, client),
        };

        refusal::print(printer, &[graph_refusal], result)
    }
}

#[cfg(test)]
mod tests {
    use anyhow::Result;
    use io_msgraph::v1::send::{MsgraphApiError, MsgraphSendError};
    use pimalaya_cli::{error::partial_outcome_of, printer::CapturePrinter};
    use serde_json::{Value, json};

    use crate::{
        msgraph::{
            client::{contact_refusal, refusal as graph_refusal},
            contact_folders::render::MsgraphContactFolderGetOutput,
            contacts::render::MsgraphContactGetOutput,
            profile::get::MsgraphProfileGetOutput,
        },
        shared::refusal,
    };

    /// Ends a `msgraph` command failing with Graph's refusal of `status`
    /// and `body`, as io-msgraph builds it, as `MsgraphCommand::execute`
    /// does: its result and what it printed.
    fn end(status: u16, body: Value) -> (Result<()>, Option<Value>) {
        let mut err = MsgraphApiError::parse(status, [], body.to_string().as_bytes());
        err.method = String::from("GET");
        let err = contact_refusal(MsgraphSendError::Api(Box::new(err)));

        let mut printer = CapturePrinter::default();
        let result = refusal::print(&mut printer, &[graph_refusal], Err(err));
        (result, printer.into_single().ok())
    }

    /// A request Graph refuses is the command's result, under `refusal`,
    /// coded as a failure would be, and exits 3.
    #[test]
    fn a_refused_request_is_the_result() {
        let body = json!({"error": {"code": "ErrorAccessDenied", "message": "Access is denied."}});
        let (result, printed) = end(403, body);

        let err = result.unwrap_err();
        assert!(partial_outcome_of(&err).is_some(), "{err:#}");
        let refusal = json!({"refusal": {
            "status": 403,
            "reason": "ErrorAccessDenied",
            "message": "Access is denied.",
            "code": "permission-denied",
            "retryAfter": null,
        }});
        assert_eq!(printed, Some(refusal));
    }

    /// A contact Graph does not hold is the result too, coded
    /// `card-not-found` as the failure was.
    #[test]
    fn a_missing_contact_is_the_result() {
        let body = json!({"error": {"code": "ErrorItemNotFound", "message": "Not found."}});
        let (result, printed) = end(404, body);

        let err = result.unwrap_err();
        assert!(partial_outcome_of(&err).is_some(), "{err:#}");
        let printed = printed.unwrap();
        assert_eq!(
            printed["refusal"]["reason"], "ErrorItemNotFound",
            "{printed}"
        );
        assert_eq!(printed["refusal"]["code"], "card-not-found", "{printed}");
    }

    /// A single read prints the resource as Graph sent it, a property
    /// io-msgraph does not model and the OData annotations kept.
    #[test]
    fn a_single_read_prints_the_payload_as_sent() {
        let sent = json!({
            "@odata.etag": "W/\"1\"",
            "id": "AAMk",
            "displayName": "Ada",
            "xUnmodeled": {"kept": true},
        });

        let printed = [
            serde_json::to_value(MsgraphContactGetOutput(sent.clone())).unwrap(),
            serde_json::to_value(MsgraphContactFolderGetOutput(sent.clone())).unwrap(),
            serde_json::to_value(MsgraphProfileGetOutput(sent.clone())).unwrap(),
        ];

        for printed in printed {
            assert_eq!(printed, sent);
        }
    }
}
