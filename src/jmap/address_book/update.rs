//! # AddressBook update command
//!
//! Renames an AddressBook or changes its description.

use std::collections::BTreeMap;

use anyhow::Result;
use clap::Parser;
use io_jmap::{
    client::JmapRun,
    rfc9610::address_book::set::{
        JmapAddressBookSetArgs, JmapAddressBookSetOutput, JmapAddressBookUpdate,
    },
};
use pimalaya_cli::printer::Printer;

use crate::{
    jmap::{client::JmapClient, error::set_error},
    shared::receipt::IdReceipt,
};

/// Update a JMAP AddressBook (`AddressBook/set` update).
///
/// JSON output: `{"id"}`, the id of the AddressBook updated.
#[derive(Debug, Parser)]
pub struct JmapAddressBookUpdateCommand {
    /// AddressBook id.
    #[arg(value_name = "ID")]
    pub id: String,
    /// New name.
    #[arg(short, long, value_name = "TEXT")]
    pub name: Option<String>,
    /// New description.
    #[arg(short, long, value_name = "TEXT")]
    pub description: Option<String>,
}

impl JmapAddressBookUpdateCommand {
    pub fn execute(self, printer: &mut impl Printer, mut client: JmapClient) -> Result<()> {
        let update = BTreeMap::from([(
            self.id.clone(),
            JmapAddressBookUpdate {
                name: self.name,
                description: self.description.map(Some),
                ..Default::default()
            },
        )]);
        let args = JmapAddressBookSetArgs {
            update: Some(update),
            ..Default::default()
        };
        let out = client.app.jmap_address_book_set(&mut client.state, args)?;

        printer.out(updated_receipt(self.id, out)?)
    }
}

/// The receipt of the AddressBook `id` an `AddressBook/set` answered
/// `out` updated: the id alone, whatever `updated` states, as the reply
/// states only the properties the server changed beyond the update (RFC
/// 8620 §5.3); an update it refused fails with its SetError.
fn updated_receipt(id: String, out: JmapAddressBookSetOutput) -> Result<IdReceipt> {
    if let Some(err) = out.not_updated.into_values().next() {
        return Err(set_error("AddressBook update rejected", &err));
    }

    Ok(IdReceipt {
        id,
        done: "AddressBook updated",
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use io_jmap::rfc9610::address_book::{JmapAddressBook, set::JmapAddressBookSetOutput};
    use serde_json::{Value, json};

    use crate::jmap::address_book::update::updated_receipt;

    /// An update prints the id alone, whatever the server answers: the
    /// `/set` reply states only the properties the server changed beyond
    /// the update (RFC 8620 §5.3), `null` or an object, so the others are
    /// not known to be what a default says.
    #[test]
    fn an_update_prints_the_id_alone() {
        for updated in [Value::Null, json!({}), json!({"sortOrder": 3})] {
            let book: Option<JmapAddressBook> = serde_json::from_value(updated.clone()).unwrap();
            let out = JmapAddressBookSetOutput {
                new_state: String::from("s2"),
                created: BTreeMap::new(),
                updated: BTreeMap::from([(String::from("b7"), book)]),
                destroyed: Vec::new(),
                not_created: BTreeMap::new(),
                not_updated: BTreeMap::new(),
                not_destroyed: BTreeMap::new(),
            };

            let receipt = updated_receipt(String::from("b7"), out).unwrap();
            let json = serde_json::to_value(receipt).unwrap();
            assert_eq!(json, json!({"id": "b7"}), "{updated}");
        }
    }
}
