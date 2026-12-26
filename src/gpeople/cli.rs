//! # Google People commands
//!
//! Dispatches the People command tree to the resource module owning
//! each command.

use anyhow::Result;
use clap::Subcommand;
use pimalaya_cli::printer::Printer;

use crate::{
    gpeople::{
        client::{GpeopleClient, refusal as people_refusal},
        connection::cli::GpeopleConnectionCommand,
        contact_group::cli::GpeopleContactGroupCommand,
        other_contact::cli::GpeopleOtherContactCommand,
        profile::cli::GpeopleProfileCommand,
        request::GpeopleRequestCommand,
    },
    shared::refusal,
};

/// Google People-specific API.
///
/// Nested by People resource (contact groups, connections, other
/// contacts, the signed-in user), each command named after its People
/// operation. Works with the raw People model: `create` / `update` take
/// a People person JSON body and `--json` prints the raw People payload.
#[derive(Debug, Subcommand)]
#[command(rename_all = "kebab-case")]
pub enum GpeopleCommand {
    #[command(subcommand, alias = "contact-group", visible_aliases = ["group", "groups"])]
    ContactGroups(GpeopleContactGroupCommand),
    #[command(subcommand, alias = "connection", visible_aliases = ["people", "contacts"])]
    Connections(GpeopleConnectionCommand),
    #[command(subcommand, alias = "other-contact", visible_alias = "other")]
    OtherContacts(GpeopleOtherContactCommand),
    #[command(subcommand)]
    Profile(GpeopleProfileCommand),
    Request(GpeopleRequestCommand),
}

impl GpeopleCommand {
    pub fn execute(self, printer: &mut impl Printer, client: GpeopleClient) -> Result<()> {
        let result = match self {
            Self::ContactGroups(cmd) => cmd.execute(printer, client),
            Self::Connections(cmd) => cmd.execute(printer, client),
            Self::OtherContacts(cmd) => cmd.execute(printer, client),
            Self::Profile(cmd) => cmd.execute(printer, client),
            Self::Request(cmd) => cmd.execute(printer, client),
        };

        refusal::print(printer, &[people_refusal], result)
    }
}

#[cfg(test)]
mod tests {
    use anyhow::Result;
    use io_gpeople::v1::send::{GpeopleApiError, GpeopleSendError};
    use pimalaya_cli::{error::partial_outcome_of, printer::CapturePrinter};
    use serde_json::{Value, json};

    use crate::{
        gpeople::client::{person_refusal, refusal as people_refusal},
        shared::refusal,
    };

    /// Ends a `gpeople` command failing with People's refusal of `status`
    /// and `body`, as io-gpeople builds it, as `GpeopleCommand::execute`
    /// does: its result and what it printed.
    fn end(status: u16, body: Value) -> (Result<()>, Option<Value>) {
        let mut err = GpeopleApiError::parse(status, body.to_string().as_bytes());
        err.method = String::from("GET");
        let err = person_refusal(GpeopleSendError::Api(Box::new(err)));

        let mut printer = CapturePrinter::default();
        let result = refusal::print(&mut printer, &[people_refusal], Err(err));
        (result, printer.into_single().ok())
    }

    /// A request People refuses is the command's result, under `refusal`,
    /// its first reason the provider's name for it, coded as a failure
    /// would be, and exits 3.
    #[test]
    fn a_refused_request_is_the_result() {
        let body = json!({"error": {
            "code": 403,
            "message": "The caller does not have permission",
            "status": "PERMISSION_DENIED",
            "errors": [{"reason": "forbidden", "message": "denied"}],
        }});
        let (result, printed) = end(403, body);

        let err = result.unwrap_err();
        assert!(partial_outcome_of(&err).is_some(), "{err:#}");
        let refusal = json!({"refusal": {
            "status": 403,
            "reason": "forbidden",
            "message": "The caller does not have permission",
            "code": "permission-denied",
            "retryAfter": null,
        }});
        assert_eq!(printed, Some(refusal));
    }

    /// A person People does not hold is the result too, coded
    /// `card-not-found` as the failure was, its canonical status standing
    /// for the reason it names none of.
    #[test]
    fn a_missing_person_is_the_result() {
        let body = json!({"error": {
            "code": 404,
            "message": "Requested entity was not found.",
            "status": "NOT_FOUND",
        }});
        let (result, printed) = end(404, body);

        let err = result.unwrap_err();
        assert!(partial_outcome_of(&err).is_some(), "{err:#}");
        let printed = printed.unwrap();
        assert_eq!(printed["refusal"]["reason"], "NOT_FOUND", "{printed}");
        assert_eq!(printed["refusal"]["code"], "card-not-found", "{printed}");
    }
}
