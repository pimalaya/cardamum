//! # AddressBook create command
//!
//! Creates an AddressBook and prints the id the server minted.

use std::collections::BTreeMap;

use anyhow::{Result, anyhow};
use clap::Parser;
use io_jmap::{
    client::JmapRun,
    rfc9610::address_book::set::{
        JmapAddressBookCreate, JmapAddressBookSetArgs, JmapAddressBookSetOutput,
    },
};
use pimalaya_cli::printer::Printer;

use crate::{
    jmap::{client::JmapClient, error::set_error},
    shared::receipt::IdReceipt,
};

/// Create a JMAP AddressBook (`AddressBook/set` create).
///
/// JSON output: `{"id"}`, the id the server minted.
#[derive(Debug, Parser)]
pub struct JmapAddressBookCreateCommand {
    /// Name of the AddressBook.
    #[arg(value_name = "NAME")]
    pub name: String,
    /// Optional long-form description.
    #[arg(short, long, value_name = "TEXT")]
    pub description: Option<String>,
}

impl JmapAddressBookCreateCommand {
    pub fn execute(self, printer: &mut impl Printer, mut client: JmapClient) -> Result<()> {
        let create = BTreeMap::from([(
            "c0".to_string(),
            JmapAddressBookCreate {
                name: Some(self.name),
                description: self.description,
                ..Default::default()
            },
        )]);
        let args = JmapAddressBookSetArgs {
            create: Some(create),
            ..Default::default()
        };
        let out = client.app.jmap_address_book_set(&mut client.state, args)?;

        printer.out(IdReceipt {
            id: created_id(out)?,
            done: "AddressBook created",
        })
    }
}

/// The id the server minted for the AddressBook an `AddressBook/set`
/// answered `out` created, the receipt holding nothing else; a create it
/// refused fails with its SetError.
fn created_id(out: JmapAddressBookSetOutput) -> Result<String> {
    if let Some(err) = out.not_created.into_values().next() {
        return Err(set_error("AddressBook create rejected", &err));
    }

    out.created
        .into_values()
        .next()
        .and_then(|created| created.id)
        .ok_or_else(|| anyhow!("AddressBook create returned no id"))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use io_jmap::rfc9610::address_book::{JmapAddressBook, set::JmapAddressBookSetOutput};
    use serde_json::json;

    use crate::{jmap::address_book::create::created_id, shared::receipt::IdReceipt};

    /// A create prints the id the server minted and nothing else: the
    /// `/set` reply states only the properties the server chose (RFC 8620
    /// §5.3), so the others are not known to be what a default says.
    #[test]
    fn a_create_prints_the_id_alone() {
        let created: JmapAddressBook = serde_json::from_value(json!({"id": "b7"})).unwrap();
        let out = JmapAddressBookSetOutput {
            new_state: String::from("s2"),
            created: BTreeMap::from([(String::from("c0"), created)]),
            updated: BTreeMap::new(),
            destroyed: Vec::new(),
            not_created: BTreeMap::new(),
            not_updated: BTreeMap::new(),
            not_destroyed: BTreeMap::new(),
        };

        let receipt = IdReceipt {
            id: created_id(out).unwrap(),
            done: "AddressBook created",
        };
        assert_eq!(serde_json::to_value(receipt).unwrap(), json!({"id": "b7"}));
    }
}
