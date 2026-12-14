//! # GET command
//!
//! Fetches the raw vCard bytes of one card with a WebDAV `GET`.

use core::fmt;

use anyhow::Result;
use clap::Parser;
use io_webdav::client::WebdavRun;
use pimalaya_cli::{output::Bytes, printer::Printer};
use schemars::JsonSchema;
use serde::Serialize;

use crate::{
    carddav::client::{CarddavClient, card_refusal},
    shared::card::read::{CardContents, CardEncoding},
};

/// GET a card: its raw vCard bytes plus the server ETag.
///
/// JSON output: `{"id", "etag", "contents", "encoding"}`, `contents` the
/// vCard text (`encoding` `utf-8`) or the base64 of bytes that are not
/// UTF-8 (`encoding` `base64`).
#[derive(Debug, Parser)]
pub struct CarddavGetCommand {
    /// Identifier of the parent addressbook.
    #[arg(value_name = "ADDRESSBOOK")]
    pub addressbook_id: String,
    /// Card resource id (its href last path segment).
    #[arg(value_name = "CARD-ID")]
    pub card_id: String,
}

impl CarddavGetCommand {
    pub fn execute(self, printer: &mut impl Printer, mut client: CarddavClient) -> Result<()> {
        let body = client
            .app
            .carddav_card_read(&mut client.session, &self.addressbook_id, &self.card_id)
            .map_err(card_refusal)?;

        let contents = CardContents::new(body.data);

        // NOTE: a card that is not UTF-8 goes out as its bytes in text,
        // as `card build` hands one over.
        if contents.encoding == CardEncoding::Base64 && !printer.is_json() {
            let mime = String::from("text/vcard");
            return printer.out_bytes(Bytes {
                data: contents.bytes,
                mime,
            });
        }

        printer.out(CarddavGetOutput {
            id: self.card_id,
            etag: body.etag,
            contents,
        })
    }
}

/// A fetched card: its raw vCard bytes and the server ETag.
#[derive(Clone, Debug, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CarddavGetOutput {
    /// Card resource id, its href last path segment.
    pub id: String,
    /// The server ETag, when it sent one.
    pub etag: Option<String>,
    /// The raw vCard, as text or as base64.
    #[serde(flatten)]
    pub contents: CardContents,
}

impl fmt::Display for CarddavGetOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", String::from_utf8_lossy(&self.contents.bytes))
    }
}

#[cfg(test)]
mod tests {
    use crate::{carddav::get::CarddavGetOutput, shared::card::read::CardContents};

    /// The vCard travels beside `encoding`, as every vCard string does
    /// (pimalaya-cli output.md, "Bytes are never raw under JSON").
    #[test]
    fn a_card_reads_beside_its_encoding() {
        let card = "BEGIN:VCARD\r\nVERSION:4.0\r\nFN:Ada\r\nEND:VCARD\r\n";
        let output = CarddavGetOutput {
            id: String::from("c1.vcf"),
            etag: Some(String::from("e1")),
            contents: CardContents::new(card.as_bytes().to_vec()),
        };
        let json = serde_json::to_value(&output).unwrap();

        assert_eq!(json["id"], "c1.vcf", "{json}");
        assert_eq!(json["etag"], "e1", "{json}");
        assert_eq!(json["contents"], card, "{json}");
        assert_eq!(json["encoding"], "utf-8", "{json}");
    }
}
