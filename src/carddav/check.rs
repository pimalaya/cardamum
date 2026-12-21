//! # CardDAV id checks
//!
//! The ids and the names no CardDAV resource can have, refused before
//! anything connects, by the unified commands (`crate::shared::run`) as by
//! the `carddav` ones: io-webdav's checks, under cardamum's codes.

use anyhow::Result;
use io_webdav::pim::carddav::{
    carddav_addressbook_id_check, carddav_addressbook_name_check, carddav_card_id_check,
};

use crate::error::pim::report;

/// Refuses an address book id no collection can have (empty, or holding an
/// empty, `.` or `..` segment): `addressbook-not-found`, as vdir refuses an
/// id that is not one directory name.
pub fn check_addressbook_id(id: &str) -> Result<()> {
    carddav_addressbook_id_check(id).map_err(report)
}

/// Refuses an address book id no collection can have, then a card id no
/// resource of one can have: `card-not-found`.
pub fn check_card_id(addressbook_id: &str, id: &str) -> Result<()> {
    carddav_card_id_check(addressbook_id, id).map_err(report)
}

/// Refuses the name of an address book to create that no collection can
/// have: uncoded, as vdir refuses a new name that is not one directory
/// name.
pub fn check_addressbook_name(name: &str) -> Result<()> {
    carddav_addressbook_name_check(name).map_err(report)
}
