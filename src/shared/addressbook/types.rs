//! # Addressbook types
//!
//! The addressbook shape shared across every backend, and the partial
//! update applied to it.

use io_pim::collection::PimCollection;
use serde::{Deserialize, Serialize};

/// A collection of cards.
///
/// One shape across the backends the CLI targets: a field only some of
/// them expose stays optional, and is filled in by the ones that know it.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub struct Addressbook {
    /// Backend-specific identifier of the collection.
    pub id: String,
    /// Human-readable display name.
    pub name: String,
    /// Free-form description, when the backend exposes it.
    #[serde(default)]
    pub description: Option<String>,
    /// ASCII `#RRGGBB` color marker, when the backend exposes it.
    #[serde(default)]
    pub color: Option<String>,
    /// Whether new cards go here when no address book is named, as the
    /// server states it: JMAP `isDefault`, the Graph default Contacts
    /// folder, People's myContacts, the store's role on pimdir (STORAGE
    /// §14); `false` where the backend does not say (CardDAV, vdir).
    #[serde(default)]
    pub default: bool,
}

impl From<PimCollection> for Addressbook {
    fn from(collection: PimCollection) -> Self {
        Self {
            id: collection.id,
            name: collection.name,
            description: collection.description,
            color: collection.color,
            default: collection.default,
        }
    }
}

/// Partial update applied to an [`Addressbook`].
///
/// `None` leaves the field untouched, `Some` replaces it, and
/// `Some(None)` clears an optional field.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub struct AddressbookDiff {
    /// New display name.
    #[serde(default)]
    pub name: Option<String>,
    /// New description, `Some(None)` to clear it.
    #[serde(default)]
    pub description: Option<Option<String>>,
    /// New color marker, `Some(None)` to clear it.
    #[serde(default)]
    pub color: Option<Option<String>>,
}
