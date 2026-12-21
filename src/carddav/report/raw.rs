//! # Raw report command
//!
//! Sends an arbitrary XML REPORT body to an addressbook and renders the
//! multistatus it answers.

use std::{
    fmt, fs,
    io::{Read, stdin},
    path::PathBuf,
};

use anyhow::{Context, Result, anyhow, bail};
use clap::Parser;
use io_free::run::Run;
use io_webdav::{
    client::error::WebdavClientError,
    rfc4918::{
        GETETAG, WebdavMultistatus, WebdavResponseEntry, collection_path, report::webdav_report,
    },
    rfc6352::addressbook::ADDRESS_DATA,
};
use pimalaya_cli::{columns::Columns, printer::Printer, sanitize, session::check_stdin};
use schemars::JsonSchema;
use serde::Serialize;

use crate::{
    carddav::{check::check_addressbook_id, client::CarddavClient},
    error::code::ErrorCode,
};

/// Run a REPORT with an arbitrary XML body against an addressbook.
///
/// The escape hatch for the `addressbook-query`,
/// `addressbook-multiget` and `sync-collection` variants the typed
/// subcommands do not cover. The XML body comes from a file, inline, or
/// `-` for stdin, and the parsed multistatus is printed.
///
/// JSON output: `{"responses": [{"href", "status", "etag",
/// "dataBytes"}], "syncToken"}`.
#[derive(Debug, Parser)]
pub struct CarddavReportRawCommand {
    /// Identifier of the addressbook to run the REPORT against.
    #[arg(value_name = "ADDRESSBOOK")]
    pub addressbook_id: String,
    /// XML REPORT body: a file path, raw XML, or `-` for stdin.
    #[arg(value_name = "XML")]
    pub xml: String,
    /// `Depth` header (0 or 1).
    #[arg(long, default_value_t = 1)]
    pub depth: u8,
}

impl CarddavReportRawCommand {
    /// Runs the REPORT on the address book's path, built as io-webdav
    /// builds it for its own requests: an id addressing another collection
    /// is refused first, a relative one percent-encoded.
    ///
    /// The client runs it as it runs its own requests, resending it once on
    /// a fresh connection when the server closed this one.
    pub fn execute(self, printer: &mut impl Printer, client: CarddavClient) -> Result<()> {
        check_addressbook_id(&self.addressbook_id)?;
        let body = read_xml(&self.xml)?;

        let CarddavClient { app, session } = client;
        let home = session
            .addressbook_home_set
            .clone()
            .ok_or_else(|| anyhow!("Addressbook home-set is not resolved"))?;
        let path = collection_path(home.path(), &self.addressbook_id);
        let depth = self.depth;

        let multistatus = app.run(|io| {
            session.run(io, async |http, base, auth, ua| {
                webdav_report::<WebdavMultistatus, _>(http, base, auth, ua, &path, depth, body)
                    .await
            })
        });
        let multistatus = multistatus.map_err(WebdavClientError::from)?;

        printer.out(CarddavReportRawOutput {
            sync_token: multistatus.sync_token,
            responses: multistatus.responses.iter().map(EntryRow::from).collect(),
        })
    }
}

/// Reads the XML body from stdin (`-`), a file, or the value itself.
///
/// An existing path is read from disk, otherwise a value starting with
/// `<` is taken as inline XML.
fn read_xml(source: &str) -> Result<Vec<u8>> {
    if source == "-" {
        check_stdin(ErrorCode::StdinTaken)?;
        let mut buf = Vec::new();
        stdin()
            .read_to_end(&mut buf)
            .context("Read REPORT body from stdin error")?;
        return Ok(buf);
    }

    let path = PathBuf::from(source);
    if path.is_file() {
        return fs::read(&path)
            .with_context(|| format!("Read REPORT body from `{}` error", path.display()));
    }

    if source.trim_start().starts_with('<') {
        return Ok(source.as_bytes().to_vec());
    }

    bail!("Source `{source}` is neither a readable file nor XML");
}

/// Multistatus a raw REPORT answered.
#[derive(Clone, Debug, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CarddavReportRawOutput {
    /// One entry per multistatus response.
    pub responses: Vec<EntryRow>,
    /// The `sync-token` the multistatus carried, when it carried one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_token: Option<String>,
}

/// One multistatus response: href, status, ETag and body size.
#[derive(Clone, Debug, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EntryRow {
    /// The response href.
    pub href: String,
    /// Its status code, when the response carried one.
    pub status: Option<u16>,
    /// Its `getetag` property, unquoted.
    pub etag: Option<String>,
    /// Size of its `address-data` property, in bytes: the whole card, its
    /// final line break included.
    pub data_bytes: usize,
}

impl From<&WebdavResponseEntry> for EntryRow {
    fn from(entry: &WebdavResponseEntry) -> Self {
        Self {
            href: entry.href.clone(),
            status: entry.status,
            etag: entry
                .text(GETETAG)
                .map(|raw| raw.trim_matches('"').to_string()),
            // NOTE: `text` trims the final CRLF; the property keeps it whole.
            data_bytes: entry
                .prop(ADDRESS_DATA)
                .map(|prop| prop.text.len())
                .unwrap_or(0),
        }
    }
}

impl fmt::Display for CarddavReportRawOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.responses.is_empty() {
            let mut columns = Columns::new(["STATUS", "DATA-BYTES", "ETAG", "HREF"]);

            for entry in &self.responses {
                let status = entry.status.map(|s| s.to_string()).unwrap_or_default();
                let etag = entry.etag.as_deref().map(sanitize::text);

                columns.push([
                    status,
                    entry.data_bytes.to_string(),
                    etag.map(|etag| etag.into_owned()).unwrap_or_default(),
                    sanitize::text(&entry.href).into_owned(),
                ]);
            }

            write!(f, "{columns}")?;
        }

        if let Some(token) = &self.sync_token {
            if !self.responses.is_empty() {
                writeln!(f)?;
            }

            writeln!(f, "sync-token: {}", sanitize::text(token))?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use anyhow::Error;
    use io_webdav::{
        client::error::WebdavClientError,
        rfc4918::{parse_multistatus, send::WebdavSendError},
    };
    use pimalaya_cli::error::code_of;

    use crate::{
        carddav::{check::check_addressbook_id, report::raw::EntryRow},
        error::{code::ErrorCode, report::code},
    };

    /// The card the server answers, each line ending in a CRLF.
    const CARD: &str = "BEGIN:VCARD\r\nVERSION:4.0\r\nUID:c1\r\nFN:Jane\r\nEND:VCARD\r\n";

    /// A multistatus answering [`CARD`], each CR escaped as iCloud and
    /// Fastmail escape it.
    const MULTISTATUS: &str = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:carddav">
  <d:response>
    <d:href>/dav/My%20Book/c1.vcf</d:href>
    <d:propstat>
      <d:prop>
        <d:getetag>"e1"</d:getetag>
        <c:address-data>BEGIN:VCARD&#13;
VERSION:4.0&#13;
UID:c1&#13;
FN:Jane&#13;
END:VCARD&#13;
</c:address-data>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#;

    /// The size printed is the whole card's, its final CRLF included, the
    /// href and the ETag as served, unquoted.
    #[test]
    fn a_raw_report_counts_the_whole_card_on_an_encoded_path() {
        let multistatus = parse_multistatus(MULTISTATUS).unwrap();
        let row = EntryRow::from(&multistatus.responses[0]);

        assert_eq!(row.data_bytes, CARD.len());
        assert_eq!(row.href, "/dav/My%20Book/c1.vcf");
        assert_eq!(row.etag.as_deref(), Some("e1"));
        assert_eq!(row.status, None);
    }

    /// An id addressing the home set, its parent or the server root is
    /// refused `addressbook-not-found`, which `execute` checks before
    /// anything connects.
    #[test]
    fn a_raw_report_refuses_an_id_out_of_its_home() {
        for id in ["..", "", "/", ".", "a/../..", "%2e%2e", "a//b"] {
            let err = check_addressbook_id(id).unwrap_err();

            assert_eq!(
                code_of(&err),
                Some(ErrorCode::AddressbookNotFound),
                "{id:?}"
            );
            assert_eq!(err.to_string(), format!("Addressbook `{id}` not found"));
        }

        assert!(check_addressbook_id("My Book").is_ok());
    }

    /// A REPORT the server refuses carries the code of its refusal, as every
    /// CardDAV request does: a 403 naming no precondition is
    /// `permission-denied`, its message io-webdav's.
    #[test]
    fn a_refused_raw_report_is_coded() {
        let body = String::from("Forbidden");
        let refused = WebdavClientError::Send(WebdavSendError::HttpStatus { status: 403, body });
        let err = Error::from(refused);

        assert_eq!(code(&err), Some(ErrorCode::PermissionDenied), "{err:#}");
        assert!(err.to_string().contains("403"), "{err:#}");
    }
}
