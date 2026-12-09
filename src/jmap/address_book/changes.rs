//! # AddressBook changes command
//!
//! Lists the AddressBooks created, updated and destroyed since a state
//! token.

use anyhow::Result;
use clap::Parser;
use io_jmap::{client::JmapRun, rfc9610::address_book::changes::JmapAddressBookChangesOptions};
use pimalaya_cli::printer::Printer;

use crate::jmap::{client::JmapClient, render::JmapChangesOutput};

/// The AddressBooks changed since a state (`AddressBook/changes`).
///
/// JSON output: `{"created", "updated", "destroyed", "newState",
/// "hasMoreChanges"}`.
#[derive(Debug, Parser)]
pub struct JmapAddressBookChangesCommand {
    /// State token from a previous `get` (its `state`) or `changes`.
    #[arg(value_name = "SINCE-STATE")]
    pub since_state: String,
}

impl JmapAddressBookChangesCommand {
    pub fn execute(self, printer: &mut impl Printer, mut client: JmapClient) -> Result<()> {
        let out = client.app.jmap_address_book_changes(
            &mut client.state,
            self.since_state,
            JmapAddressBookChangesOptions::default(),
        )?;

        printer.out(JmapChangesOutput {
            created: out.created,
            updated: out.updated,
            destroyed: out.destroyed,
            new_state: out.new_state,
            has_more_changes: out.has_more_changes,
        })
    }
}
