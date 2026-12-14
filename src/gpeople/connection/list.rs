//! # Connection list command
//!
//! Lists one page of the signed-in user's contacts
//! (`people.connections.list`).

use anyhow::Result;
use clap::Parser;
use io_gpeople::v1::{
    client::GpeopleRun,
    rest::people::{
        connections::list::GpeopleConnectionListParams, vcard::GPEOPLE_PERSON_VCARD_FIELDS,
    },
};
use pimalaya_cli::{clap::args::PageTokenArg, output::Paginated, printer::Printer};

use crate::gpeople::{client::GpeopleClient, render::GpeoplePersonsOutput};

/// List the signed-in user's contacts (one People page).
///
/// Pass a `--sync-token` from a previous list for incremental sync, and
/// the `nextPage` a page printed to `--page-token` for the next one, with
/// the same other flags.
///
/// JSON output: `{"people": [<raw People person>...], "nextSyncToken",
/// "nextPage"}`, `nextPage` People's `nextPageToken`, `null` on the last
/// page.
#[derive(Debug, Parser)]
pub struct GpeopleConnectionListCommand {
    /// Maximum number of contacts in the page.
    #[arg(short = 's', long, value_name = "N")]
    pub page_size: Option<u32>,
    #[command(flatten)]
    pub page_token: PageTokenArg,
    /// Sync token from a previous list, for incremental sync.
    #[arg(long, value_name = "TOKEN")]
    pub sync_token: Option<String>,
}

impl GpeopleConnectionListCommand {
    /// The parameters of the page of connections the flags ask.
    pub(crate) fn params(&self) -> GpeopleConnectionListParams<'_> {
        GpeopleConnectionListParams {
            page_size: self.page_size,
            page_token: self.page_token.token.as_deref(),
            sync_token: self.sync_token.as_deref(),
            request_sync_token: true,
            ..Default::default()
        }
    }

    pub fn execute(self, printer: &mut impl Printer, mut client: GpeopleClient) -> Result<()> {
        let params = self.params();
        let page = client.app.gpeople_connection_list(
            &mut client.session,
            GPEOPLE_PERSON_VCARD_FIELDS,
            &params,
        )?;

        printer.out(Paginated {
            inner: GpeoplePersonsOutput {
                people: page.connections,
                next_sync_token: page.next_sync_token,
            },
            next_page: page.next_page_token,
        })
    }
}
