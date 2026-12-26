//! # JMAP command tree
//!
//! Nests the JMAP commands by object type and dispatches them against a
//! connected [`JmapClient`].

use anyhow::Result;
use clap::Subcommand;
use pimalaya_cli::printer::Printer;

use crate::{
    jmap::{
        address_book::cli::JmapAddressBookCommand, client::JmapClient,
        contact_card::cli::JmapContactCardCommand, error::refusal as jmap_refusal,
        request::JmapRequestCommand, session::cli::JmapSessionCommand,
    },
    shared::refusal,
};

/// JMAP-specific API.
///
/// The JMAP core and contacts methods (RFC 8620, RFC 9610), nested by
/// JMAP object type, each command named after its JMAP method
/// (`/get`, `/query`, `/set` create/update/destroy, `/changes`,
/// `/copy`). Works with the raw JSContact model: `create` / `update`
/// take a JSContact JSON body and `--json` prints the raw JMAP payload.
#[derive(Debug, Subcommand)]
#[command(rename_all = "kebab-case")]
pub enum JmapCommand {
    #[command(subcommand, visible_aliases = ["abook", "addressbook"])]
    AddressBook(JmapAddressBookCommand),
    #[command(subcommand, visible_aliases = ["card"])]
    ContactCard(JmapContactCardCommand),
    #[command(subcommand)]
    Session(JmapSessionCommand),
    Request(JmapRequestCommand),
}

impl JmapCommand {
    pub fn execute(self, printer: &mut impl Printer, client: JmapClient) -> Result<()> {
        let result = match self {
            Self::AddressBook(cmd) => cmd.execute(printer, client),
            Self::ContactCard(cmd) => cmd.execute(printer, client),
            Self::Session(cmd) => cmd.execute(printer, client),
            Self::Request(cmd) => cmd.execute(printer, client),
        };

        refusal::print(printer, &[jmap_refusal], result)
    }
}

#[cfg(test)]
mod tests {
    use anyhow::{Error, Result};
    use io_jmap::{
        client::error::JmapClientError,
        rfc8620::{
            error::{JmapMethodError, JmapRequestError},
            send::JmapSendError,
        },
        rfc9610::contact_card::set::JmapContactCardSetItemError,
    };
    use pimalaya_cli::{error::partial_outcome_of, printer::CapturePrinter};
    use serde_json::{Value, json};

    use crate::{
        jmap::error::{refusal as jmap_refusal, set_error},
        shared::refusal,
    };

    /// Ends a `jmap` command failing with `err`, as `JmapCommand::execute`
    /// does: its result and what it printed.
    fn end(err: Error) -> (Result<()>, Option<Value>) {
        let mut printer = CapturePrinter::default();
        let result = refusal::print(&mut printer, &[jmap_refusal], Err(err));
        (result, printer.into_single().ok())
    }

    /// A method the server answers `error` is the command's result, under
    /// `refusal`, its type the reason and its description the message, no
    /// HTTP status answering it, and exits 3.
    #[test]
    fn a_method_error_is_the_result() {
        let error = json!({"type": "invalidArguments", "description": "Bad ids."});
        let error: JmapMethodError = serde_json::from_value(error).unwrap();
        let (result, printed) = end(error.into());

        let err = result.unwrap_err();
        assert!(partial_outcome_of(&err).is_some(), "{err:#}");
        let refusal = json!({"refusal": {
            "status": null,
            "reason": "invalidArguments",
            "message": "Bad ids.",
            "code": null,
            "retryAfter": null,
        }});
        assert_eq!(printed, Some(refusal));
    }

    /// The one write of a command the server refuses is the result, its
    /// SetError type the reason, coded by it.
    #[test]
    fn a_refused_destroy_is_the_result() {
        let refused = json!({"type": "forbidden"});
        let refused: JmapContactCardSetItemError = serde_json::from_value(refused).unwrap();
        let (result, printed) = end(set_error("ContactCard destroy rejected", &refused));

        let err = result.unwrap_err();
        assert!(partial_outcome_of(&err).is_some(), "{err:#}");
        let printed = printed.unwrap();
        assert_eq!(printed["refusal"]["status"], Value::Null, "{printed}");
        assert_eq!(printed["refusal"]["reason"], "forbidden", "{printed}");
        assert_eq!(printed["refusal"]["code"], "permission-denied", "{printed}");
    }

    /// A raw request the server refuses whole is the result, its problem
    /// type the reason, the URN namespace stripped.
    #[test]
    fn a_refused_request_is_the_result() {
        let error = JmapRequestError::NotRequest {
            detail: Some(String::from("No methodCalls.")),
        };
        let err = JmapClientError::Send(JmapSendError::Request { status: 400, error });
        let (result, printed) = end(err.into());

        let err = result.unwrap_err();
        assert!(partial_outcome_of(&err).is_some(), "{err:#}");
        let refusal = json!({"refusal": {
            "status": 400,
            "reason": "notRequest",
            "message": "No methodCalls.",
            "code": null,
            "retryAfter": null,
        }});
        assert_eq!(printed, Some(refusal));
    }
}
