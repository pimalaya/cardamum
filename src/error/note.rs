//! # PIM notes
//!
//! What a backend did beside a success, as io-pim gives it ([`PimNote`])
//! and as cardamum tells it: a property the server kept is data the command
//! prints ([`kept`]), the rest goes to the log ([`log()`]).

use io_pim::collection::PimNote;
use log::{debug, warn};

use crate::backend::Backend;

/// The properties the update dropped and the server kept anyway, by name.
pub fn kept(notes: &[PimNote]) -> Vec<String> {
    let kept = notes.iter().filter_map(|note| match note {
        PimNote::Kept(name) => Some(name.clone()),
        _ => None,
    });
    kept.collect()
}

/// Logs `notes`, those `backend` gives of a write of the card `id` when it
/// is known: a warning for what the card lost or a queued write does in
/// part ([`warns`]), the rest at debug.
pub fn log(backend: Backend, id: Option<&str>, notes: &[PimNote]) {
    let (warned, rest): (Vec<_>, Vec<_>) =
        notes.iter().cloned().partition(|note| warns(backend, note));

    for warning in warnings(id, &warned) {
        warn!("{warning}");
    }

    for note in rest {
        if !matches!(note, PimNote::Kept(_)) {
            debug!("backend note: {note:?}");
        }
    }
}

/// Whether `note` of `backend` is a warning. A property too long for
/// Microsoft Graph is none, as in cardamum 1.0.0.
fn warns(backend: Backend, note: &PimNote) -> bool {
    match note {
        PimNote::Partial(_) => true,
        PimNote::TooLong(_) => backend.name() != "msgraph",
        _ => false,
    }
}

/// The warnings `notes` give: the properties too long for the server, in
/// one, then what each queued write does in part, as the store words it.
fn warnings(id: Option<&str>, notes: &[PimNote]) -> Vec<String> {
    let mut long = Vec::new();
    let mut partial = Vec::new();

    for note in notes {
        match note {
            PimNote::TooLong(name) => long.push(name.as_str()),
            PimNote::Partial(text) => partial.push(text.clone()),
            _ => continue,
        }
    }

    if long.is_empty() {
        return partial;
    }

    let card = id.map_or(String::from("card"), |id| format!("card `{id}`"));
    let long = long.join(", ");
    partial.insert(
        0,
        format!("{card} stored without {long}: too long for the server"),
    );
    partial
}

#[cfg(test)]
mod tests {
    use crate::error::note::*;

    /// The properties too long for the server read in one warning naming
    /// the card, a queued write's in the store's words, and one the server
    /// kept is data.
    #[test]
    fn notes_read_as_warnings_and_kept_properties() {
        let notes = [
            PimNote::TooLong("PHOTO".into()),
            PimNote::Kept("NOTE".into()),
            PimNote::Partial("carddav: no colour".into()),
            PimNote::TooLong("KEY".into()),
        ];

        assert_eq!(kept(&notes), ["NOTE"]);
        assert_eq!(
            warnings(Some("c1"), &notes),
            [
                "card `c1` stored without PHOTO, KEY: too long for the server",
                "carddav: no colour",
            ]
        );
        assert!(warnings(Some("c1"), &[]).is_empty());
    }

    #[cfg(all(feature = "gpeople", feature = "msgraph"))]
    #[test]
    fn a_property_too_long_warns_on_every_backend_but_graph() {
        let long = PimNote::TooLong("PHOTO".into());
        assert!(warns(Backend::Gpeople, &long));
        assert!(!warns(Backend::Msgraph, &long));
        assert!(warns(Backend::Msgraph, &PimNote::Partial("half".into())));
        assert!(!warns(Backend::Gpeople, &PimNote::Kept("NOTE".into())));
    }
}
