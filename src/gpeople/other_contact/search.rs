//! # Other contact search command
//!
//! Searches the other contacts by query string
//! (`otherContacts.search`).

use anyhow::Result;
use clap::Parser;
use io_gpeople::v1::client::GpeopleRun;
use pimalaya_cli::printer::Printer;

use crate::gpeople::{
    client::GpeopleClient, other_contact::fields::OTHER_CONTACT_FIELDS,
    render::GpeoplePersonsOutput,
};

/// Search the "other contacts" by query string.
///
/// JSON output: `{"people": [<raw People person>...]}`.
#[derive(Debug, Parser)]
pub struct GpeopleOtherContactSearchCommand {
    /// Query string matched against names, emails and phones.
    #[arg(value_name = "QUERY")]
    pub query: String,
    /// Maximum number of results.
    #[arg(short = 's', long, value_name = "N")]
    pub page_size: Option<u32>,
}

impl GpeopleOtherContactSearchCommand {
    pub fn execute(self, printer: &mut impl Printer, mut client: GpeopleClient) -> Result<()> {
        let response = client.app.gpeople_other_contact_search(
            &mut client.session,
            &self.query,
            OTHER_CONTACT_FIELDS,
            self.page_size,
        )?;
        let people = response
            .results
            .into_iter()
            .filter_map(|result| result.person)
            .collect();

        printer.out(GpeoplePersonsOutput {
            people,
            next_sync_token: None,
        })
    }
}
