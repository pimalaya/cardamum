//! # Build script
//!
//! Sets the `bindings` cfg when any backend is enabled: only then does an
//! account hold endpoints, and the search its matcher.
//!
//! Sets the `network` cfg when any backend opening a connection is enabled
//! (CardDAV, JMAP, Microsoft Graph, Google People): only then does the
//! build carry the network host. Every build reads the `tls` and `proxy`
//! tables.

use std::env;

use pimalaya_cli::build::{features_env, git_envs, target_envs};

/// The backends, each bound to io-pim by its library.
const BINDINGS: &[&str] = &["CARDDAV", "JMAP", "MSGRAPH", "GPEOPLE", "VDIR", "PIMDIR"];

/// The backends opening a connection.
const NETWORK: &[&str] = &["CARDDAV", "JMAP", "MSGRAPH", "GPEOPLE"];

fn main() {
    features_env(include_str!("./Cargo.toml"));
    target_envs();
    git_envs();

    println!("cargo::rustc-check-cfg=cfg(bindings)");
    println!("cargo::rustc-check-cfg=cfg(network)");

    let enabled = |feature: &&str| env::var_os(format!("CARGO_FEATURE_{feature}")).is_some();

    if BINDINGS.iter().any(enabled) {
        println!("cargo::rustc-cfg=bindings");
    }

    if NETWORK.iter().any(enabled) {
        println!("cargo::rustc-cfg=network");
    }
}
