//! # Connection update command
//!
//! Updates a contact from a raw People person JSON body
//! (`people.updateContact`).

use anyhow::{Context, Result};
use clap::Parser;
use io_gpeople::v1::{
    client::GpeopleRun,
    rest::people::{GpeoplePerson, vcard::GPEOPLE_PERSON_VCARD_FIELDS},
};
use pimalaya_cli::printer::Printer;

use crate::gpeople::{
    client::{GpeopleClient, person_refusal},
    input::{PersonJsonArg, update_fields_from_json},
    render::GpeoplePersonOutput,
};

/// Update a contact from a raw People person JSON body.
///
/// The update mask is derived from the JSON's top-level keys. The etag
/// the JSON names guards the write; without one, the current etag is
/// fetched to guard it.
///
/// JSON output: the raw People person after the update.
#[derive(Debug, Parser)]
pub struct GpeopleConnectionUpdateCommand {
    /// Person id (the segment after `people/`).
    #[arg(value_name = "PERSON-ID")]
    pub person_id: String,
    /// The person JSON body: a file path, inline JSON, or `-`.
    #[command(flatten)]
    pub json: PersonJsonArg,
}

impl GpeopleConnectionUpdateCommand {
    pub fn execute(self, printer: &mut impl Printer, mut client: GpeopleClient) -> Result<()> {
        let value = self.json.read()?;
        let fields = update_fields_from_json(&value);
        let mut person: GpeoplePerson =
            serde_json::from_value(value).context("Invalid People person JSON")?;

        let resource_name = format!("people/{}", self.person_id);

        if reads_etag(&person) {
            person.etag = client
                .app
                .gpeople_person_get(
                    &mut client.session,
                    &resource_name,
                    GPEOPLE_PERSON_VCARD_FIELDS,
                    &[],
                )
                .map_err(person_refusal)?
                .etag;
        }

        person.resource_name = resource_name;

        let updated = client
            .app
            .gpeople_contact_update(
                &mut client.session,
                &person,
                &fields,
                GPEOPLE_PERSON_VCARD_FIELDS,
                &[],
            )
            .map_err(person_refusal)?;

        printer.out(GpeoplePersonOutput(updated))
    }
}

/// Whether an update reads the person's current etag first: when the JSON
/// names none, the etag it names otherwise guarding the write as given.
fn reads_etag(person: &GpeoplePerson) -> bool {
    person.etag.is_empty()
}

#[cfg(test)]
mod tests {
    use io_gpeople::v1::rest::people::{GpeoplePerson, GpeoplePersonField};
    use serde_json::{Value, json};

    use crate::gpeople::{connection::update::reads_etag, input::update_fields_from_json};

    /// An update whose JSON names an etag sends that etag as its guard,
    /// reading nothing first, so a person changed since the caller read it
    /// is refused rather than overwritten; without one, the current etag
    /// is read.
    #[test]
    fn an_update_sends_the_etag_the_caller_gave() {
        let given: Value = json!({"etag": "%Mine", "names": [{"givenName": "Jane"}]});
        assert_eq!(update_fields_from_json(&given), [GpeoplePersonField::Names]);
        let person: GpeoplePerson = serde_json::from_value(given).unwrap();
        assert!(!reads_etag(&person));
        assert_eq!(person.etag, "%Mine");

        let bare: GpeoplePerson = serde_json::from_value(json!({"names": []})).unwrap();
        assert!(reads_etag(&bare));
    }
}
