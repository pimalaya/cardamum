//! # Card update command
//!
//! Rewrites an existing card, from a vCard source, from field flags, from
//! the composer, or from any combination of the three, and reports the
//! properties the server would not let go.

use core::fmt;

use anyhow::{Result, bail};
use clap::Parser;
use io_pim::capability::PimCapability;
use pimalaya_cli::{printer::Printer, sanitize};
use schemars::JsonSchema;
use serde::Serialize;

use crate::client::Client;
use crate::shared::{
    arg::{AddressbookIdArg, CardComposerArgs},
    card::{composer::CardComposer, fields::CardFieldsArgs, vcard::read_source},
};

/// Rewrite an existing vCard.
///
/// The source, the field flags and `-i` stack: the source replaces the
/// card's bytes, the flags set the properties they name on it, and `-i`
/// opens the result in the composer. With no source the card is read from
/// the backend first, and the version it answered guards the write on a
/// backend taking a guard.
///
/// JSON output: `{"id", "keptProperties", "queued"}`, the second listing
/// what the update dropped and the server kept anyway, the third whether a
/// sync engine applies it later.
#[derive(Debug, Parser)]
pub struct CardUpdateCommand {
    /// Addressbook holding the card.
    #[command(flatten)]
    pub addressbook: AddressbookIdArg,
    /// Gate the update on this ETag, as returned by a previous read.
    ///
    /// The update only lands if the server still holds that version (RFC
    /// 9110 `If-Match`), which is how a concurrent write is caught. With
    /// no source the command sends the ETag it read when this is omitted,
    /// on a backend taking one.
    #[arg(long, value_name = "ETAG")]
    pub if_match: Option<String>,
    /// The composer the card is refined in before it is written.
    #[command(flatten)]
    pub composer: CardComposerArgs,
    /// The properties the command sets on the card.
    #[command(flatten)]
    pub fields: CardFieldsArgs,
    /// Card to update, as `card list` reports it.
    ///
    /// This is the backend's own id, not the vCard `UID`, which names no
    /// card on its own.
    #[arg(value_name = "CARD-ID")]
    pub card_id: String,
    /// vCard replacing the current contents: a path to a file, raw vCard
    /// contents, or `-` for stdin. Omit to start from the stored card.
    #[arg(value_name = "VCARD")]
    pub vcard: Option<String>,
}

impl CardUpdateCommand {
    pub fn execute(self, printer: &mut impl Printer, client: &mut Client) -> Result<()> {
        let mut capabilities = vec![PimCapability::CardUpdate];
        if self.if_match.is_some() {
            capabilities.push(PimCapability::CardUpdateIfMatch);
        }
        client.require(&capabilities)?;

        if self.vcard.is_none() && self.fields.is_empty() && !self.composer.interactive {
            bail!("Nothing to update; give a vCard, a field flag, or -i to edit the card");
        }

        let addressbook_id = client.account.addressbook_id(self.addressbook.id)?;

        // NOTE: reading the card to start from also gives the version it
        // is being changed from, so an edit that took a minute cannot
        // silently overwrite a write that landed during it.
        let (base, etag) = match &self.vcard {
            Some(source) => (read_source(source)?, None),
            None => {
                let card = client.get_card(&addressbook_id, &self.card_id)?;
                (card.contents, card.etag)
            }
        };

        let serves_if_match = client.serves(PimCapability::CardUpdateIfMatch);
        let read = etag.is_some() && self.if_match.is_none();
        let if_match = update_guard(self.if_match, etag, serves_if_match);
        let read = read.then_some(&base[..]);
        let seeded = self.fields.apply(&base)?;

        if !self.composer.interactive {
            let outcome = client.update_card(
                &addressbook_id,
                &self.card_id,
                &seeded,
                if_match.as_deref(),
                read,
            )?;

            return printer.out(CardUpdateOutput::Applied(CardUpdatedOutput {
                id: self.card_id,
                kept_properties: outcome.kept_properties,
                queued: client.queues_writes(),
            }));
        }

        let composer = CardComposer {
            command: client.account.card_composer(self.composer.composer)?,
        };

        // NOTE: reading the card is the one thing that has to happen
        // before the editor, so its connection is dropped here rather than
        // left idle for the minutes an edit takes: a server closes such a
        // connection, and the update below opens a fresh one.
        client.close();

        let Some(draft) = composer.edit(printer, &seeded)? else {
            return printer.out(CardUpdateOutput::Abandoned {});
        };

        let updated = client.update_card(
            &addressbook_id,
            &self.card_id,
            &draft.contents,
            if_match.as_deref(),
            read,
        );

        let outcome = draft.finish(updated)?;

        printer.out(CardUpdateOutput::Applied(CardUpdatedOutput {
            id: self.card_id,
            kept_properties: outcome.kept_properties,
            queued: client.queues_writes(),
        }))
    }
}

/// The version guarding an update: the one `given` (`--if-match`), else
/// the one the read of the card reports, `read`, when the backend serves
/// `card.update.if-match`; a backend taking no version guard would refuse,
/// as one, a version its read reports.
fn update_guard(
    given: Option<String>,
    read: Option<String>,
    serves_if_match: bool,
) -> Option<String> {
    given.or(read.filter(|_| serves_if_match))
}

/// What `card update` prints, which is whether it wrote anything.
///
/// Untagged, so the write serializes exactly as it would on its own. The
/// second shape is reachable through `-i` alone, which `--json` refuses
/// to run.
#[derive(Clone, Debug, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum CardUpdateOutput {
    /// The card the backend updated.
    Applied(CardUpdatedOutput),
    /// Nothing, the edit having been abandoned: an empty object rather
    /// than null, so every payload of the command is a JSON object.
    Abandoned {},
}

impl fmt::Display for CardUpdateOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Applied(out) => out.fmt(f),
            Self::Abandoned {} => writeln!(f, "Card not updated"),
        }
    }
}

/// The card the backend updated, and what it would not let go.
#[derive(Clone, Debug, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CardUpdatedOutput {
    /// Backend-specific identifier of the updated card.
    pub id: String,
    /// Names of the vCard properties the update dropped and the server
    /// kept anyway, empty on a backend that can clear everything.
    pub kept_properties: Vec<String>,
    /// Whether a sync engine applies the write later rather than now.
    pub queued: bool,
}

impl fmt::Display for CardUpdatedOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.queued {
            true => write!(
                f,
                "Card `{}` update queued; the next sync applies it",
                sanitize::text(&self.id)
            )?,
            false => write!(
                f,
                "Card `{}` successfully updated",
                sanitize::text(&self.id)
            )?,
        }

        // NOTE: the write landed, but not all of it: saying so beats a
        // clean success for a card that kept what the vCard dropped.
        if !self.kept_properties.is_empty() {
            write!(
                f,
                ", except {}, which the server will not let go",
                self.kept_properties.join(", ")
            )?;
        }

        writeln!(f)
    }
}

#[cfg(test)]
mod tests {
    use crate::shared::card::update::update_guard;

    /// An update with no `--if-match` on a backend serving no version
    /// guard (Graph) sends one plain write: the version its read reports
    /// stays off the write rather than refusing it; a backend serving the
    /// guard takes it, and `--if-match` always wins.
    #[test]
    fn a_graph_update_without_if_match_sends_one_plain_patch() {
        let read = || Some(String::from("k1"));
        let given = || Some(String::from("k0"));

        assert_eq!(update_guard(None, read(), false), None);
        assert_eq!(update_guard(None, read(), true), read());
        assert_eq!(update_guard(given(), read(), true), given());
        assert_eq!(update_guard(given(), read(), false), given());
        assert_eq!(update_guard(None, None, true), None);
    }
}
