//! # Folder delete command
//!
//! Deletes a contact folder and everything it holds.

use anyhow::Result;
use clap::Parser;
use io_msgraph::v1::client::MsgraphRun;
use pimalaya_cli::printer::Printer;

use crate::{
    msgraph::client::{MsgraphClient, folder_refusal},
    shared::receipt::IdReceipt,
};

/// Delete a contact folder and every contact it contains.
///
/// JSON output: `{"id"}`.
#[derive(Debug, Parser)]
pub struct MsgraphContactFolderDeleteCommand {
    /// Folder id.
    #[arg(value_name = "FOLDER-ID")]
    pub folder_id: String,
}

impl MsgraphContactFolderDeleteCommand {
    pub fn execute(self, printer: &mut impl Printer, mut client: MsgraphClient) -> Result<()> {
        client
            .app
            .msgraph_contact_folder_delete(&mut client.session, &self.folder_id)
            .map_err(folder_refusal)?;

        printer.out(IdReceipt {
            id: self.folder_id,
            done: "Contact folder deleted",
        })
    }
}
