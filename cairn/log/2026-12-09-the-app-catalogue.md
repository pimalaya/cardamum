---
cairn: log
change: the-app-catalogue
landed: 2026-12-09
---

# The app catalogue

Phase 6 of io-free's change the-app-catalogue (io-free cairn/changes/the-app-catalogue): cardamum runs every library command on catalogues it declares with io-free's `app!` over io-free-hosts' modules, with no host, pump loop or proxy glue of its own. Built against the local, unpushed io-free 0862350, io-free-hosts 880ffdd, io-socks a023914, io-http 3f87dde, io-oauth 8b3e4f7, io-webdav 604aef0, io-jmap 93ef78e, io-msgraph 128061c, io-gpeople 105a317, io-vdir 349bb00, io-pimdir 545a1cc and pimalaya-config 26c6d69, through `--config` path patches; Cargo.toml pins io-free-hosts and io-socks on master and pimalaya-config on `coroutine-v2`, and Cargo.lock holds the path entries of that build until the relock after the push.

## What landed

- src/boot.rs: the bootstrap catalogue (fs, env, process), `boot::load` over `pimalaya_config::toml::load` and `boot::secret` over `SecretResolver::resolve`, the terminal lent to a secret command.
- src/net.rs: the network catalogue (src/net/host.rs, io-free-hosts' `NetHostStd` forwarded front included, a scripted network in its place under test; env), `App::build` resolving the proxy password then projecting the block's `tls` and `proxy` through `pimalaya_config::net::profile_view` onto a `NetView` with the `NET_TIMEOUT` deadlines, the read buffers sized as before. src/http.rs (378 lines) is gone, its seven tests moved onto the catalogue.
- src/vdir/app.rs: the vdir catalogue (fs, random); src/vdir/host.rs (78 lines) is gone.
- `CarddavClient`, `JmapClient`, `MsgraphClient` and `GpeopleClient` hold their `App` beside `WebdavSession`, `JmapClientState`, `MsgraphSession` and `GpeopleSession`, `alpn` set on the session's layer; every command calls the extension traits, the raw sends and page links run through `app.run` over the session's `run`. `VdirClient` holds its `App` beside the root.
- src/config.rs: the duplicated `ProxyConfig` and `TlsConfig` (about 210 lines) replaced by pimalaya-config's; path fields on `shell::expanded`, the expansion tests loading a file through `boot::load`.
- Secrets: the Graph and People tokens go through the account's resolver like every other credential (`Secret::get` is gone); the proxy password is resolved before the catalogue is built.
- The composer runs `CommandConfig::argv`, the path appended to an argv composer and interpolated into a shell one as before.
- The live suites mint their tokens through `Oauth20Run` on a catalogue of their own (net, env, time).

Visible differences, all forced by the libraries: the system proxy reads `https_proxy` before `all_proxy` for an `https` server and `all_proxy` alone for a plain `http` one; proxy tables refuse with pimalaya-config's messages and refuse SOCKS5 credentials outside 1 to 255 octets and an HTTP username holding a colon; a CardDAV Basic username holding a colon is refused before connecting.

Verified on 2026-12-09: `cargo test --all-features` 314 unit and 88 integration tests passing, 19 live ignored, the same counts as before; clippy `--all-targets -D warnings` clean on all features, `rustls-ring` alone, each backend alone with `rustls-ring` and no feature; rustdoc clean; `cargo tree -d` lists no family crate twice.

## Capabilities moved

- [packaging](../spec/packaging.md): the introduction; *Cardamum is an io-free host* replaced by *Cardamum runs on io-free's app catalogue*; *TLS provider features reach pimalaya-stream alone* replaced by *TLS provider features reach io-free-hosts alone*.
- [backends](../spec/backends.md): the introduction, *Network backends*, *Local storage backends*, *The connection is opened by the call that needs it*, *A request lost with a reused connection is sent again only when it is safe*, *Network deadlines*, *CardDAV probes a bare origin before walking*; *The HTTP host keeps one connection per origin and follows no redirect itself* replaced by *The HTTP layer keeps one connection per origin and follows no redirect itself*.
- [config](../spec/config.md): *A DAV server may ask for no credentials* (a Basic username holding a colon refused), *A proxy is set per account and per backend* (the system proxy order, the credentials refused, pimalaya-config's tables), *Path fields are shell-expanded* (by the loader).

## Left open

- The relock and the CI run once io-free, io-free-hosts, io-socks, the libraries and pimalaya-config are pushed; io-socks has no remote yet.
- The `NetView` of each opened backend lives for the process (`Box::leak`), one per opening: a REPL reopening a backend after each failure keeps one more small view each time.
