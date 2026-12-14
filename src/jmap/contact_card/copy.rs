//! # ContactCard copy command
//!
//! Copies ContactCards from another account of the same JMAP server.

use std::collections::BTreeMap;

use anyhow::Result;
use clap::Parser;
use io_jmap::{
    client::JmapRun,
    rfc9610::contact_card::copy::{JmapContactCardCopyArgs, JmapContactCardCopyOutput},
};
use pimalaya_cli::printer::Printer;

use crate::jmap::{client::JmapClient, set::JmapSetReceipt};

/// Copy ContactCards from another JMAP account (`ContactCard/copy`).
///
/// The cards land in the AddressBooks of this account that
/// `--to-address-book` names.
///
/// JSON output: `{"ids", "errors"}`, the ids of the copies made, then
/// one item error per card the server refused, keyed by the id given;
/// a refused card exits 3.
#[derive(Debug, Parser)]
pub struct JmapContactCardCopyCommand {
    /// ContactCard id(s) in the source account.
    #[arg(value_name = "CARD-ID", required = true)]
    pub ids: Vec<String>,
    /// Source account id to copy from.
    #[arg(long, value_name = "ACCOUNT-ID")]
    pub from_account: String,
    /// Destination AddressBook id(s) in this account; repeatable.
    #[arg(long, value_name = "ADDRESS-BOOK", required = true)]
    pub to_address_book: Vec<String>,
}

impl JmapContactCardCopyCommand {
    pub fn execute(self, printer: &mut impl Printer, mut client: JmapClient) -> Result<()> {
        let address_book_ids: BTreeMap<String, bool> = self
            .to_address_book
            .into_iter()
            .map(|id| (id, true))
            .collect();

        let cards: BTreeMap<String, JmapContactCardCopyArgs> = self
            .ids
            .into_iter()
            .map(|id| {
                let args = JmapContactCardCopyArgs {
                    id: id.clone(),
                    address_book_ids: address_book_ids.clone(),
                };
                (id, args)
            })
            .collect();

        let out = client
            .app
            .jmap_contact_card_copy(&mut client.state, self.from_account, cards)?;

        copy_receipt(out).print(printer)
    }
}

/// The receipt of a copy the server answered `out`: the ids of the copies
/// made, an item error per card it refused, keyed by the id given.
fn copy_receipt(out: JmapContactCardCopyOutput) -> JmapSetReceipt {
    let ids: Vec<String> = out
        .created
        .into_values()
        .filter_map(|card| card.id)
        .collect();
    JmapSetReceipt::new("ContactCards copied", ids, out.not_created)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use io_jmap::rfc9610::contact_card::{JmapContactCard, copy::JmapContactCardCopyOutput};
    use pimalaya_cli::{error::partial_outcome_of, printer::CapturePrinter};
    use serde_json::json;

    use crate::jmap::contact_card::copy::copy_receipt;

    /// A copy the server applies in part names both halves: the copies
    /// made under `ids`, an item error per card refused, exit 3.
    #[test]
    fn a_copy_applied_in_part_names_both_halves() {
        let copied = json!({"id": "n1", "addressBookIds": {}, "@type": "Card"});
        let copied: JmapContactCard = serde_json::from_value(copied).unwrap();
        let refused = serde_json::from_value(json!({"type": "notFound"})).unwrap();
        let out = JmapContactCardCopyOutput {
            new_state: String::from("s2"),
            created: BTreeMap::from([(String::from("c1"), copied)]),
            not_created: BTreeMap::from([(String::from("c2"), refused)]),
        };

        let mut printer = CapturePrinter::default();
        let err = copy_receipt(out).print(&mut printer).unwrap_err();
        assert!(partial_outcome_of(&err).is_some(), "{err:#}");
        let printed = printer.into_single().unwrap();
        assert_eq!(printed["ids"], json!(["n1"]), "{printed}");
        assert_eq!(printed["errors"][0]["id"], "c2", "{printed}");
        assert_eq!(printed["errors"][0]["code"], "card-not-found", "{printed}");
    }
}
