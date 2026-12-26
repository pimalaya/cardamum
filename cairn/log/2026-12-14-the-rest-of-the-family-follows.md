---
cairn: log
change: the-rest-of-the-family-follows
landed: 2026-12-14
---

# On the split core

Cardamum's part of io-free's change the-rest-of-the-family-follows (io-free cairn/changes/the-rest-of-the-family-follows), after Himalaya's on the-core-knows-no-request: io-free names no request any more, the requests live in one crate per domain (io-net, io-fs, io-env, io-process, io-random, io-time) and the hosts in one crate per domain and runtime (io-net-std, io-fs-std, io-env-std, io-process-std, io-random-std, io-time-std). io-free-hosts leaves the manifest. Nothing a user sees changes.

## What landed

- Cargo.toml: io-free-hosts out; io-fs, io-env-std, io-fs-std and io-process-std in, io-env, io-net and io-net-std behind the four network features where they enabled io-free-hosts' `net`, io-random-std behind `vdir` where it enabled its `random`; io-net-std and io-time-std as dev-dependencies for the live suites' catalogue. The `rustls-ring`, `rustls-aws`, `native-tls` and `vendored` features forward to io-net-std where they forwarded to io-free-hosts. Every family crate of the graph is pinned by git in `[patch.crates-io]`: io-free, the domains (io-env, io-fs, io-net, io-notify, io-process, io-random, io-time), the std hosts and io-socks on master, io-http, io-oauth, io-webdav, io-jmap, io-msgraph, io-gpeople, io-vdir and pimalaya-config on coroutine-v2.
- The catalogues: src/boot.rs names `io_fs_std`, `io_env_std` and `io_process_std`, src/net.rs `io_env_std` beside its own net module, src/vdir/app.rs `io_fs_std` and `io_random_std`, the live suites (tests/google.rs, tests/microsoft.rs) `io_net_std`, `io_env_std` and `io_time_std`.
- src/net/host.rs: the net module wraps io-net-std's `NetHostStd`, its slot is `io_net::NetSlot`, and `EnvGet` comes from io-env.
- src/http_script.rs: the test network takes its types from io-net, `Handle` from io-free's buffers, records a read through `io_net::NetAnswer`, and no longer forgets a closed stream's buffer by hand: io-free's pump does it as it hands the close out.
- Imports: `io_free::net::*` became `io_net::*`, `io_free::fs::path::FsPath` and `FsError` `io_fs::path::FsPath` and `io_fs::FsError`, `io_free_hosts::net::view` and `proxy` `io_net_std::view` and `proxy`; `fs_path_from_std` comes from io-fs-std.
- Docs naming io-free-hosts (src/main.rs, src/net.rs, src/net/host.rs, src/vdir/app.rs, CONTRIBUTING.md, the CHANGELOG's TLS feature, catalogue and vdir error entries) name the new crates.

## Checks

- Tests against the reference tree (e5ee588, built on the pre-split sources of io-free 6888fc1, io-free-hosts 94a82b2, io-http 8cb932f, io-oauth 1579703, io-socks 2b07101, io-jmap 1332337, io-msgraph e20068a, io-webdav 09fed30, io-gpeople 0ce4230, io-vdir dc79deb and pimalaya-config d8a1701): 317 unit and 88 integration tests passed, 19 live ignored, by default and with all features; 77 unit and 79 integration with `--no-default-features --features rustls-ring,vdir`; 10 in tests/account.rs with `rustls-ring,carddav`. The same names and outcomes on both sides. Clippy with `-D warnings` clean on the eleven sets of the `features` job, `cargo doc` clean under `-D warnings`, `cargo deny check` passes.
- Outputs against the reference binary (both built in debug with the default features): 699 offline runs, every `--help`, `-h` and `help` of the 116 nodes of the command tree, the version, the completion, manual and JSON Schema generators (to stdout and to a directory), the missing, broken and refused configurations, usage errors, `account list`, `check` and `capability`, the CardDAV and JMAP backends against a closed loopback port, a refused proxy and a failing secret command, the unified commands over a vdir home and a pimdir store (list, read, search, build, add, update, delete, addressbook create, update and delete, an unreadable directory), the vdir collection and item commands, the pimdir status, search, count and queue commands, a REPL and an MCP session, in text and `--json`, each flow from a fresh store. Every stdout, stderr and exit code is identical once the values generated per run are masked (the UUIDs of new cards and items and the order of listings sorting them, a staging file's random suffix, the pimdir store id and queue timestamps), and the build's git line (the reference was built from an archive). Two runs of the reference differ in those same values.
- Nothing ran against a real account, a provider or the user's configuration.

Capabilities moved: none (packaging and config name the new crates).
