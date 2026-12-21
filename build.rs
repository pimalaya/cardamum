//! # Build script
//!
//! Sets the `network` cfg when any backend opening a connection is enabled
//! (CardDAV, JMAP, Microsoft Graph, Google People): only then does the
//! build carry the network host. Every build reads the `tls` and `proxy`
//! tables.

use std::env;

use pimalaya_cli::build::{features_env, git_envs, target_envs};

/// The backends opening a connection.
const NETWORK: &[&str] = &["CARDDAV", "JMAP", "MSGRAPH", "GPEOPLE"];

fn main() {
    features_env(include_str!("./Cargo.toml"));
    target_envs();
    git_envs();

    println!("cargo::rustc-check-cfg=cfg(network)");

    let enabled = |feature: &&str| env::var_os(format!("CARGO_FEATURE_{feature}")).is_some();

    if NETWORK.iter().any(enabled) {
        println!("cargo::rustc-cfg=network");
    }
}
