//! # JMAP
//!
//! The `jmap` commands (RFC 8620) and their contacts ones (RFC 9610). The
//! unified ones run on io-jmap's binding (`crate::config::pim`), which
//! converts between ContactCards and vCards.

pub mod address_book;
pub mod cli;
pub mod client;
pub mod contact_card;
pub mod error;
pub mod input;
pub mod raw;
pub mod render;
pub mod request;
pub mod session;
pub mod set;
