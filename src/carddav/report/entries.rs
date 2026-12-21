//! # Card entries
//!
//! The card list the `query` and `multiget` REPORT commands print.

use std::fmt;

use io_webdav::{rfc4918::typed::WebdavUnreadableEntry, rfc6352::card::CarddavCardEntry};
use pimalaya_cli::{columns::Columns, error::ItemErrors, sanitize};
use schemars::JsonSchema;
use serde::Serialize;
use vcard::{
    prop::{VcardPropKind, VcardPropName},
    tree::cst::VcardCst,
    value::VcardValue,
};

use crate::{error::item::ItemError, shared::card::read::CardContents};

/// Cards returned by a `query` or `multiget` REPORT.
///
/// The text lists ids, ETags and formatted names, then the errors; the
/// raw vCard body rides in `contents` for `--json`.
#[derive(Clone, Debug, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CarddavCardEntriesOutput {
    /// The cards the REPORT returned.
    #[serde(rename = "cards")]
    pub rows: Vec<EntryRow>,
    /// Whether the server truncated the result, more cards matching than
    /// it returned.
    pub truncated: bool,
    /// The error of each card the server answered without its data, in
    /// the order met.
    pub errors: Vec<ItemError>,
}

impl CarddavCardEntriesOutput {
    /// The output of a REPORT returning `cards` and the rows `unreadable`
    /// the server answered without the card's data, each read by `row`.
    pub fn of(
        cards: impl IntoIterator<Item = CarddavCardEntry>,
        truncated: bool,
        unreadable: Vec<WebdavUnreadableEntry>,
        row: fn(WebdavUnreadableEntry) -> ItemError,
    ) -> Self {
        Self {
            rows: cards.into_iter().map(EntryRow::from).collect(),
            truncated,
            errors: unreadable.into_iter().map(row).collect(),
        }
    }
}

/// One returned card: its id, ETag and raw vCard body.
#[derive(Clone, Debug, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EntryRow {
    /// Card resource id, the last segment of its href, percent-decoded when the
    /// decoding encodes back to it.
    pub id: String,
    /// The server ETag, when it sent one.
    pub etag: Option<String>,
    /// The raw vCard, as text or as base64.
    #[serde(flatten)]
    pub contents: CardContents,
    /// The first `FN` of the vCard, for the text output only.
    #[serde(skip)]
    pub fn_value: Option<String>,
}

impl From<CarddavCardEntry> for EntryRow {
    fn from(entry: CarddavCardEntry) -> Self {
        Self {
            fn_value: formatted_name(&entry.data),
            contents: CardContents::new(entry.data),
            id: entry.id,
            etag: entry.etag,
        }
    }
}

impl fmt::Display for CarddavCardEntriesOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.rows.is_empty() {
            let mut columns = Columns::new(["ID", "ETAG", "FN"]);

            for entry in &self.rows {
                let text = |value: &Option<String>| match value {
                    Some(value) => sanitize::text(value).into_owned(),
                    None => String::new(),
                };

                columns.push([
                    sanitize::text(&entry.id).into_owned(),
                    text(&entry.etag),
                    text(&entry.fn_value),
                ]);
            }

            write!(f, "{columns}")?;
        }

        if self.truncated {
            if !self.rows.is_empty() {
                writeln!(f)?;
            }

            writeln!(f, "The server truncated the result: more cards match.")?;
        }

        let mut errors = ItemErrors::default();

        for error in &self.errors {
            errors.push(error);
        }

        // NOTE: the blank line parts the errors from what printed above,
        // so none leads an output holding the errors alone.
        match self.rows.is_empty() && !self.truncated {
            true => write!(f, "{errors}"),
            false => errors.write_after(f),
        }
    }
}

/// Decodes the first `FN` of a vCard, unescaped.
fn formatted_name(data: &[u8]) -> Option<String> {
    let cst = VcardCst::parse(data).ok()?;

    cst.decode()
        .properties
        .into_iter()
        .find_map(|prop| match (prop.name, prop.value) {
            (VcardPropName::Kind(VcardPropKind::Fn), VcardValue::Text(text)) => {
                Some(text.0.into_owned())
            }
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use crate::carddav::report::entries::formatted_name;

    #[test]
    fn decodes_the_first_formatted_name() {
        let card = b"BEGIN:VCARD\r\nVERSION:4.0\r\nFN;LANGUAGE=en:Doe\\, John\r\nFN:Other\r\nEND:VCARD\r\n";
        assert_eq!(formatted_name(card).as_deref(), Some("Doe, John"));
    }

    #[test]
    fn has_no_formatted_name_without_fn() {
        let card = b"BEGIN:VCARD\r\nVERSION:4.0\r\nEND:VCARD\r\n";
        assert_eq!(formatted_name(card), None);
    }
}

#[cfg(test)]
mod report_tests {
    use anyhow::anyhow;
    use io_webdav::{
        rfc4918::{WebdavPropFailure, typed::WebdavUnreadableEntry},
        rfc6352::card::CarddavCardEntry,
    };
    use pimalaya_cli::error::partial_outcome_of;
    use serde_json::{Value, json};

    use crate::{
        carddav::{
            error::unreadable_row,
            report::{
                entries::{CarddavCardEntriesOutput, EntryRow},
                multiget::multiget_row,
            },
        },
        error::item::{ItemError, partial_when},
        shared::card::read::CardContents,
    };

    const CARD: &str = "BEGIN:VCARD\r\nVERSION:4.0\r\nUID:c1\r\nFN:Jane\r\nEND:VCARD\r\n";

    /// The card `c1.vcf` a REPORT returned whole.
    fn c1() -> CarddavCardEntry {
        CarddavCardEntry {
            id: String::from("c1.vcf"),
            href: String::from("/dav/book/c1.vcf"),
            etag: Some(String::from("e1")),
            data: CARD.as_bytes().to_vec(),
        }
    }

    /// A row of `id` the server answered with `status`, refusing
    /// `failures`.
    fn unread(id: &str, status: Option<u16>, failures: &[(&str, u16)]) -> WebdavUnreadableEntry {
        WebdavUnreadableEntry {
            id: id.to_owned(),
            href: format!("/dav/book/{id}"),
            status,
            failures: failures
                .iter()
                .map(|(property, status)| WebdavPropFailure {
                    status: *status,
                    property: String::from(*property),
                })
                .collect(),
        }
    }

    /// The JSON `output` prints and the exit status its command ends with:
    /// 0, or the status of its partial outcome.
    fn run(output: CarddavCardEntriesOutput) -> (Value, i32) {
        let status = match partial_when(&output.errors) {
            Ok(()) => 0,
            Err(err) => partial_outcome_of(&err)
                .expect("a partial outcome")
                .status(),
        };
        (serde_json::to_value(&output).unwrap(), status)
    }

    /// The `(id, code, error, sources)` of each entry of `json`'s errors.
    fn entries(json: &Value) -> Vec<Value> {
        let errors = json["errors"].as_array().unwrap();
        let fields = |entry: &Value| {
            let keys = ["id", "code", "error", "sources"];
            Value::Array(keys.iter().map(|key| entry[key].clone()).collect())
        };
        errors.iter().map(fields).collect()
    }

    /// Each row a query answered without the card's data is an entry, as
    /// `card list` codes it; the truncation stays `truncated`, no entry,
    /// since a query `--limit` cuts on purpose.
    #[test]
    fn a_query_names_the_rows_it_could_not_read() {
        let unreadable = vec![
            unread("c2.vcf", Some(403), &[]),
            unread("c3.vcf", None, &[("address-data", 403)]),
            unread("c4.vcf", None, &[]),
        ];
        let output = CarddavCardEntriesOutput::of(vec![c1()], true, unreadable, unreadable_row);
        let (json, status) = run(output);

        assert_eq!(json["cards"][0]["id"], "c1.vcf");
        assert_eq!(json["cards"].as_array().unwrap().len(), 1);
        assert_eq!(json["truncated"], true);
        assert_eq!(
            entries(&json),
            [
                json!([
                    "c2.vcf",
                    "permission-denied",
                    "The server refused the card with status 403",
                    []
                ]),
                json!([
                    "c3.vcf",
                    "permission-denied",
                    "The server refused the card data",
                    ["address-data (403)"]
                ]),
                json!([
                    "c4.vcf",
                    "card-unreadable",
                    "The server sent the card without its data",
                    []
                ]),
            ]
        );
        assert_eq!(status, 3);
    }

    /// An id the server does not hold is `card-not-found`, a refused one
    /// reads as a listing row.
    #[test]
    fn a_multiget_names_the_cards_it_could_not_read() {
        let unreadable = vec![
            unread("c2.vcf", Some(403), &[]),
            unread("c9.vcf", Some(404), &[]),
        ];
        let output = CarddavCardEntriesOutput::of(vec![c1()], false, unreadable, multiget_row);
        let (json, status) = run(output);

        assert_eq!(json["cards"][0]["id"], "c1.vcf");
        assert_eq!(json["cards"].as_array().unwrap().len(), 1);
        assert_eq!(
            entries(&json),
            [
                json!([
                    "c2.vcf",
                    "permission-denied",
                    "The server refused the card with status 403",
                    []
                ]),
                json!([
                    "c9.vcf",
                    "card-not-found",
                    "The server holds no such card, status 404",
                    []
                ]),
            ]
        );
        assert_eq!(status, 3);
    }

    /// Every card read: `errors` is `[]` and the command succeeds, each
    /// vCard beside its `encoding`.
    #[test]
    fn a_multiget_reading_every_card_prints_no_error() {
        let output = CarddavCardEntriesOutput::of(vec![c1()], false, Vec::new(), multiget_row);
        let (json, status) = run(output);

        assert_eq!(json["cards"][0]["contents"], CARD, "{json}");
        assert_eq!(json["cards"][0]["encoding"], "utf-8", "{json}");
        assert_eq!(json["errors"], json!([]));
        assert_eq!(status, 0);
    }

    fn row() -> EntryRow {
        EntryRow {
            id: String::from("c1.vcf"),
            etag: Some(String::from("e1")),
            contents: CardContents::new(Vec::new()),
            fn_value: Some(String::from("Jane")),
        }
    }

    /// The errors print last, after the table, the truncation and one
    /// blank line.
    #[test]
    fn the_errors_print_last_after_one_blank_line() {
        let output = CarddavCardEntriesOutput {
            rows: vec![row()],
            truncated: true,
            errors: vec![ItemError::new(Some("c2.vcf"), &anyhow!("Refused"))],
        };

        let expected = "\
ID      ETAG  FN
c1.vcf  e1    Jane

The server truncated the result: more cards match.

Error:  c2.vcf  -  Refused
";
        assert_eq!(output.to_string(), expected);
    }

    /// No blank line leads the errors when nothing prints above them.
    #[test]
    fn errors_alone_print_without_a_leading_blank_line() {
        let output = CarddavCardEntriesOutput {
            rows: Vec::new(),
            truncated: false,
            errors: vec![ItemError::new(Some("c9.vcf"), &anyhow!("Gone"))],
        };

        assert_eq!(output.to_string(), "Error:  c9.vcf  -  Gone\n");
    }
}
