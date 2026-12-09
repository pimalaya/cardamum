//! # AddressBook destroy command
//!
//! Destroys an AddressBook, optionally with the cards it holds.

use anyhow::Result;
use clap::Parser;
use io_jmap::{client::JmapRun, rfc9610::address_book::set::JmapAddressBookSetArgs};
use pimalaya_cli::printer::Printer;

use crate::{
    jmap::{client::JmapClient, error::set_error},
    shared::receipt::IdReceipt,
};

/// Destroy a JMAP AddressBook (`AddressBook/set` destroy).
///
/// JSON output: `{"id"}`.
#[derive(Debug, Parser)]
pub struct JmapAddressBookDestroyCommand {
    /// AddressBook id.
    #[arg(value_name = "ID")]
    pub id: String,
    /// Also destroy the ContactCards it contains (RFC 9610 §2.3).
    #[arg(long)]
    pub remove_contents: bool,
}

impl JmapAddressBookDestroyCommand {
    pub fn execute(self, printer: &mut impl Printer, mut client: JmapClient) -> Result<()> {
        let args = JmapAddressBookSetArgs {
            destroy: Some(vec![self.id.clone()]),
            on_destroy_remove_contents: Some(self.remove_contents),
            ..Default::default()
        };
        let out = client.app.jmap_address_book_set(&mut client.state, args)?;

        if let Some(err) = out.not_destroyed.into_values().next() {
            return Err(set_error("AddressBook destroy rejected", &err));
        }

        printer.out(IdReceipt {
            id: self.id,
            done: "AddressBook destroyed",
        })
    }
}
