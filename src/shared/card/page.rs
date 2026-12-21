//! # Card page
//!
//! One page of a card listing: the cards of io-pim's listing, beside the
//! error of each one that reads as no vCard, which no backend checks.

use core::str;

use anyhow::{Error, anyhow};
use io_pim::{
    collection::{PimItem, PimItemSummary, PimItems},
    contact::PimCardSummary,
};
use vcard::tree::cst::VcardCst;

use crate::{
    error::{
        item::{ItemError, unreadable_card},
        pim::item_errors,
    },
    shared::card::Card,
};

/// One page of a card listing.
#[derive(Debug, Default)]
pub struct CardPage {
    /// The cards of the page.
    pub cards: Vec<Card>,
    /// Whether more cards follow the page.
    pub more: bool,
    /// The error of each card the page could not read, in the order met.
    pub errors: Vec<ItemError>,
}

impl From<PimItems> for CardPage {
    /// The page `listed` holds: each card whose body reads as no vCard
    /// gains an entry after the backend's, and a card with an entry is in
    /// `errors` alone.
    ///
    /// The page is cut already, so a card leaving for `errors` keeps its
    /// place and the next page starts where this one ended.
    fn from(listed: PimItems) -> Self {
        let mut errors = item_errors(listed.errors);
        let mut cards = Vec::from_iter(listed.items.into_iter().map(card));

        cards.retain(|card| {
            let id = Some(card.id.as_str());
            if errors.iter().any(|error| error.id.as_deref() == id) {
                return false;
            }

            match unreadable(&card.contents) {
                Some(err) => {
                    errors.push(unreadable_card(id, err));
                    false
                }
                None => true,
            }
        });

        Self {
            cards,
            more: listed.more,
            errors,
        }
    }
}

/// The card of `item`, previewed from its summary when its body is not
/// there.
pub fn card(item: PimItem) -> Card {
    let contents = match (item.contents, item.summary) {
        (Some(contents), _) => contents,
        (None, Some(PimItemSummary::Card(summary))) => preview(&summary),
        (None, _) => preview(&PimCardSummary::default()),
    };

    Card {
        id: item.id,
        addressbook_id: item.collection,
        etag: item.etag,
        contents,
    }
}

/// The vCard a card whose body is not local lists as, carrying what its
/// store knows of it (`UID`, `FN`, `EMAIL`), which is what makes a contact
/// list readable before the bodies are synced.
///
/// Its `UID` is a display value and never an address: two rows of one
/// listing may carry it.
fn preview(summary: &PimCardSummary) -> Vec<u8> {
    let mut out = String::from("BEGIN:VCARD\r\nVERSION:4.0\r\n");

    if let Some(uid) = &summary.uid {
        out.push_str(&format!("UID:{uid}\r\n"));
    }

    let full_name = summary
        .full_name
        .replace('\\', "\\\\")
        .replace(',', "\\,")
        .replace(';', "\\;")
        .replace('\n', "\\n");
    out.push_str(&format!("FN:{full_name}\r\n"));

    for email in &summary.emails {
        out.push_str(&format!("EMAIL:{email}\r\n"));
    }

    out.push_str("END:VCARD\r\n");
    out.into_bytes()
}

/// Why `contents` reads as no vCard: a body that is not UTF-8, that does
/// not parse, or that opens no `BEGIN:VCARD` (the parser reads any
/// `name: value` text as lines); `None` for one that does.
pub fn unreadable(contents: &[u8]) -> Option<Error> {
    if let Err(err) = str::from_utf8(contents) {
        return Some(Error::new(err).context("Cannot read the card body as UTF-8"));
    }

    match VcardCst::parse(contents) {
        Ok(cst) if cst.begin.is_some() => None,
        Ok(_) => Some(anyhow!("No BEGIN:VCARD").context("Cannot parse the card body as a vCard")),
        Err(err) => Some(Error::new(err).context("Cannot parse the card body as a vCard")),
    }
}

#[cfg(test)]
mod tests {
    use io_pim::error::{PimError, PimErrorCode};

    use crate::{error::code::ErrorCode, shared::card::page::*};

    #[test]
    fn a_body_opening_no_vcard_is_unreadable() {
        assert!(unreadable(b"hello: world\n").is_some());
        assert!(unreadable(b"BEGIN:VCARD\r\nVERSION:4.0\r\nFN:A\r\nEND:VCARD\r\n").is_none());
    }

    const CARD: &str = "BEGIN:VCARD\r\nVERSION:4.0\r\nFN:Ada\r\nEND:VCARD\r\n";

    fn item(id: &str, contents: &str) -> PimItem {
        PimItem {
            id: id.to_string(),
            collection: String::from("book"),
            contents: Some(contents.as_bytes().to_vec()),
            ..PimItem::default()
        }
    }

    /// A card of the page whose body is no vCard gains an entry, after the
    /// backend's, and a card with an entry is in `errors` alone, whether
    /// its body parses or not.
    #[test]
    fn a_card_the_page_could_not_read_is_in_its_errors_alone() {
        let text = "Cannot read the card body";
        let entry = PimError::new(PimErrorCode::CardUnreadable, text);
        let page = CardPage::from(PimItems {
            items: vec![item("1", CARD), item("2", "not a card"), item("3", CARD)],
            more: true,
            errors: vec![(Some("3".into()), entry)],
            notes: Vec::new(),
        });

        assert!(page.more);
        let ids = Vec::from_iter(page.cards.iter().map(|card| card.id.as_str()));
        assert_eq!(ids, ["1"]);
        let ids = Vec::from_iter(page.errors.iter().map(|error| error.id.clone()));
        assert_eq!(ids, [Some("3".into()), Some("2".into())]);
        let unreadable = Some(ErrorCode::CardUnreadable);
        assert!(page.errors.iter().all(|error| error.code == unreadable));
    }

    /// A card whose body is not local lists under what its store knows of
    /// it, its text escaped, and still reads as a vCard. A body that is
    /// there and empty is no preview.
    #[test]
    fn a_card_without_its_body_previews_its_summary() {
        let mut pending = item("1", "");
        pending.contents = None;
        pending.summary = Some(PimItemSummary::Card(PimCardSummary {
            uid: Some("u1".into()),
            full_name: "Doe, Jane".into(),
            emails: vec!["jane@example.org".into()],
        }));

        let previewed = card(pending.clone());
        let expected = "BEGIN:VCARD\r\nVERSION:4.0\r\nUID:u1\r\nFN:Doe\\, Jane\r\n\
                        EMAIL:jane@example.org\r\nEND:VCARD\r\n";
        assert_eq!(String::from_utf8(previewed.contents).unwrap(), expected);

        let mut empty = pending.clone();
        empty.contents = Some(Vec::new());
        assert!(card(empty).contents.is_empty());

        pending.summary = None;
        assert!(unreadable(&card(pending).contents).is_none());
    }
}
