---
cairn: log
change: no-user-visible-change
landed: 2026-12-09
---

# No user-visible change from the app catalogue

The owner ruled the app catalogue internal machinery (io-free cairn/changes/the-app-catalogue, journal "Owner rulings after the run"): cardamum follows io-free 84df986, io-free-hosts fe5300a and pimalaya-config 1db01d3, and gives back what its port of 2026-12-09 changed.

- The environment's proxy is read as before (first of `all_proxy`, `ALL_PROXY`, `https_proxy`, `HTTPS_PROXY` for every target), io-free-hosts having restored it: the CHANGELOG entry saying otherwise is gone, the Security entry and spec/config.md name `all_proxy` before `https_proxy` again.
- No `NetView` is leaked: src/net/host.rs serves an `Arc<NetView>` (`NetHostStd` borrows nothing), src/net.rs builds each backend's `App<'static>` from a `NetConfig(Arc<NetView>)`, and the live suites (tests/google.rs, tests/microsoft.rs) from a `Config` of their own. The port's open point (one view leaked per backend opened) is closed.
- A `-c` path that is not UTF-8 is read as spelled: `boot::load` hands `toml::load` `FsPath`s built by `fs_path_from_std` (`a_configuration_path_that_is_not_utf8_loads`, red against the lossy conversion).
- A proxy table is checked as before: the URL first, a refused one failing with io-free-hosts' reason as the error itself rather than under pimalaya-config's `Invalid proxy url`, then the password command run beside a username alone, so a password without a username fails `Proxy password requires a username` without running it (`a_refused_proxy_url_is_the_error_itself`, `a_proxy_password_without_username_runs_no_command`, both red against the port). The CHANGELOG no longer announces pimalaya-config's messages.

Kept by ruling: a Basic username holding a colon, an HTTP proxy username holding a colon (RFC 7617) and SOCKS5 credentials outside 1 to 255 octets (RFC 1929) are refused before connecting. Left to the owner at io-free-hosts' level: its proxy messages are capitalised (`Proxy url ...` where pimalaya-stream wrote `proxy url ...`) and a malformed URL is described by its own parser rather than the url crate.

Tests, `--all-features`: 402 passed and 19 ignored before, 405 and 19 after. Clippy `-D warnings` passes over the eleven sets of the `features` job, and its two test jobs pass.

Capabilities moved: config (the environment's proxy order, the proxy table's checks), packaging (the shared view).
