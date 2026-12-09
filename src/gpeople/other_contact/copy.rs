//! # Other contact copy command
//!
//! Copies an other contact into the user's contacts
//! (`otherContacts.copyOtherContactToMyContactsGroup`).

use anyhow::Result;
use clap::Parser;
use io_gpeople::v1::{client::GpeopleRun, rest::people::vcard::GPEOPLE_PERSON_VCARD_FIELDS};
use pimalaya_cli::printer::Printer;

use crate::gpeople::{
    client::GpeopleClient, other_contact::fields::OTHER_CONTACT_COPY_FIELDS,
    render::GpeoplePersonOutput,
};

/// Copy an other contact into the user's contacts.
///
/// JSON output: the raw People person now in `myContacts`.
#[derive(Debug, Parser)]
pub struct GpeopleOtherContactCopyCommand {
    /// Other-contact resource name (`otherContacts/<id>`), as shown in
    /// the ID column of `other-contacts list`.
    #[arg(value_name = "RESOURCE-NAME")]
    pub resource_name: String,
}

impl GpeopleOtherContactCopyCommand {
    pub fn execute(self, printer: &mut impl Printer, mut client: GpeopleClient) -> Result<()> {
        let person = client.app.gpeople_other_contact_copy(
            &mut client.session,
            &self.resource_name,
            OTHER_CONTACT_COPY_FIELDS,
            GPEOPLE_PERSON_VCARD_FIELDS,
            &[],
        )?;

        printer.out(GpeoplePersonOutput(person))
    }
}
