//! # Google People
//!
//! The `gpeople` commands ([`cli`]). The unified ones run on io-gpeople's
//! binding (`crate::config::pim`).

pub mod cli;
pub mod client;
pub mod connection;
pub mod contact_group;
pub mod input;
pub mod other_contact;
pub mod profile;
pub mod render;
pub mod request;
