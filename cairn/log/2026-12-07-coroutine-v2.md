---
cairn: log
change: coroutine-v2
landed: 2026-12-07
---

# Coroutine v2

Cardamum is an io-free host: every coroutine of io-http, io-webdav, io-jmap, io-msgraph, io-gpeople and io-vdir runs on a host of its own over pimalaya-stream's `NetHost` and `FsHost` (src/http.rs `HttpHost<C>`, src/vdir/host.rs `VdirHost`, one deadline in src/net.rs), each implementing its library's client trait, so the adapters kept their calls. No std client of a family crate is left in src/; io-oauth's stays in the live suites. The family crates are taken from their `coroutine-v2` branches by `[patch.crates-io]` git pins, io-proxy among them, each waiting on its library's 1.0.0 release; pimalaya-config stays on crates.io 0.6.0. io-pimdir 1.x is apart and unchanged: its blocking client does its own I/O, and no line of src/pimdir moved.

## What landed

- Pins on io-free 840cad1, pimalaya-stream 89f7870, io-proxy 1bd85bb, io-http d720c51, io-webdav dd0e795, io-jmap ab3114b, io-msgraph 679362f, io-gpeople 2e46261, io-vdir e2bfa30 and io-oauth 1f3d5a0; the libraries with `client` alone; the TLS features forwarding to pimalaya-stream alone; MSRV 1.92.
- vdir on `VdirHost`, its random bytes drawn with getrandom and every sync flushed.
- The HTTP host (Himalaya's shape): io-http's layer over `NetHost`, one connection per origin, redirects decided as each coroutine proposes, the connect, handshake, read and write bounded at one minute; the scripted network of the tests in src/http_script.rs, src/script.rs removed.
- JMAP on `JmapHost`, the `jmap` and `jmaps` schemes mapped in cardamum's glue, a host required before the mapping and a Unicode host given the Punycode hint.
- CardDAV on `CarddavHost`: the `.well-known/carddav` probe through the host, sending no credential and following an `https` target alone; `webdav_propfind` and `webdav_report` through `run`.
- Microsoft Graph on `MsgraphHost` and Google People on `GpeopleHost`, the raw sends on the libraries' request builders.
- The live suites mint their tokens through `Oauth20ClientStd::new` over a `NetHost` bounded at one minute.
- The oracle of the change (its oracle/ folder): 306 cases over nine legs, run by sh and jq against a loopback Stalwart, Radicale and a TLS-terminating `CONNECT` responder for Graph and People.
- The findings of two fresh reviews, each with a test failing without its fix.

Verified on 2026-12-07: the 11 clippy sets of the CI clean; `cargo test --all-features` 401 passed, 19 ignored (the live suites, compiled, not run), all 408 tests of master kept under their names; the two reduced runs green. The full oracle against 1.0.0 differs only as the inherited differences say: five proxy cases (an `https` proxy and an invalid first variable refused, three of them exit 0 becoming 1, SOCKS5 credentials refused at parse), and texts with the same exit and `code` (two silent servers, a refused CardDAV redirect, five unreadable vdir files); five CardDAV listings of randomly minted ids differ by order alone, both sorted by id. `cargo deny` fails on RUSTSEC-2026-0649 (serde_json 1.0.154), which master's lock shares.

## Capabilities moved

- [packaging](../spec/packaging.md): the introduction (an io-free host); added *Cardamum is an io-free host*, *TLS provider features reach pimalaya-stream alone*, *Minimum Rust version*.
- [backends](../spec/backends.md): the introduction, *Network backends* and *Local storage backends* on the client traits; *account check proves a CardDAV home* (the `home` route opens no connection before its first request); *CardDAV probes a bare origin before walking* (on the host, no credential, five redirect statuses); *The connection is opened by the call that needs it* (a host connects at its first request); *A closed CardDAV connection is reopened* replaced by *A request lost with a reused connection is sent again only when it is safe*; added *Network deadlines*, *The HTTP host keeps one connection per origin and follows no redirect itself*, *A credential stays on its server's origins*, *A vdir write is flushed and staged*.
- [config](../spec/config.md): *A proxy is set per account and per backend* (the first variable alone, an invalid one failing, `https` refused, credentials decoded and checked); *A CardDAV account names its ALPN identifiers* (under both providers); added *A JMAP server names its scheme*.

## Left open

- D3b: io-gpeople's move onto io-google, once io-google has a remote, with its re-lock and oracle run.
- The commit, the push of a `coroutine-v2` branch and the live CI job, waiting on the owner's git grant; then the integration on master once the libraries are released.
- The owner's questions of the proposal, 1 to 7, the defaults of 2026-12-07 standing meanwhile; question 7 is the `.well-known/carddav` redirect to another `https` origin, which receives the credential as on master.
- RUSTSEC-2026-0649: serde_json 1.0.154 in this lock and in master's, fixed from 1.0.157, not bumped here.
- Two comments for the owner: the NOTE of src/account/check.rs saying the `home` route connects without a request, now false, and the NOTE of `open_carddav_client` on the `.well-known/carddav` probe, lost in the rewrite; the no-inline-comments hook keeps the controller from touching either.
