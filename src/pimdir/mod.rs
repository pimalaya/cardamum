//! # Pimdir
//!
//! Cardamum over a local [pimdir](https://github.com/pimalaya/pimdir)
//! store, the offline cache a sync engine fills: a SQLite index plus
//! content-addressed blobs, not a live server.
//!
//! Cardamum reads through a lock-free reader and stages its writes
//! through an enqueue-only producer (pimdir STORAGE §8), leaving the owner
//! role, which drains the queue, to the sync engine. It takes that role
//! for one write alone, `pimdir queue cancel` retracting a row, entered
//! and released inside the call as Himalaya does.
//!
//! Reads are availability-aware: a card whose body is not local lists
//! fine from its stored summary but reads as "body not fetched" rather
//! than erroring, the cue to sync. Writes are queue actions a later sync
//! applies: a staged update or removal reads back at once, a staged create
//! lists once the sync applies it, having no public id before. A staged
//! create is what `pimdir status` counts and `pimdir queue list` lists,
//! beside the writes the owner parked rather than applied.
//!
//! The vCard derivations (link id, summary, sort key) are
//! [`io_pimdir::summary`]'s, the format's own: the owner derives them
//! from the body a staged action carries, so a card staged here links and
//! summarizes exactly as one arriving through a sync.

pub mod cli;
pub mod client;
pub mod count;
pub mod error;
#[cfg(test)]
mod fixture;
pub mod index;
pub mod queue;
pub mod search;
pub mod status;
