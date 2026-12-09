//! # Folder create command
//!
//! Creates a contact folder from its display name.

use anyhow::Result;
use clap::Parser;
use io_msgraph::v1::{client::MsgraphRun, rest::users::contact_folders::MsgraphContactFolder};
use pimalaya_cli::printer::Printer;

use crate::msgraph::{client::MsgraphClient, contact_folders::render::MsgraphContactFolderOutput};

/// Create a contact folder.
///
/// JSON output: the raw Graph folder object the server created.
#[derive(Debug, Parser)]
pub struct MsgraphContactFolderCreateCommand {
    /// Display name of the folder to create.
    #[arg(value_name = "NAME")]
    pub name: String,
}

impl MsgraphContactFolderCreateCommand {
    pub fn execute(self, printer: &mut impl Printer, mut client: MsgraphClient) -> Result<()> {
        let folder = MsgraphContactFolder {
            display_name: self.name,
            ..Default::default()
        };
        let created = client
            .app
            .msgraph_contact_folder_create(&mut client.session, &folder)?
            .response;

        printer.out(MsgraphContactFolderOutput(created))
    }
}
