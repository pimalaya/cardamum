---
cairn: change
id: the-app-catalogue
status: landed
created: 2026-12-09
---

# The app catalogue

## Why

Phase 6 of io-free's change the-app-catalogue (io-free cairn/changes/the-app-catalogue): every application is rewritten once onto io-free's `app!` catalogue. The libraries cardamum runs lost their std clients and their host plumbing: io-webdav, io-jmap, io-msgraph, io-gpeople and io-vdir now extend io-free's `Run` with their commands (`WebdavRun`, `JmapRun`, `MsgraphRun`, `GpeopleRun`, `VdirRun`), each lent a small session value; io-free-hosts replaces pimalaya-stream with catalogue modules, its net module deciding each connection's proxy and TLS from a `NetView`; pimalaya-config loads the configuration and resolves secrets as coroutines and ships the family's `tls` and `proxy` tables.

Cardamum 1.0.0's port of 2026-12-07 (change coroutine-v2) ran those coroutines on hosts of its own: src/http.rs `HttpHost<C>` (io-http's layer over pimalaya-stream's `NetHost`, two hand-written pump loops), src/vdir/host.rs `VdirHost` (a pump over `FsHost`, getrandom for file names), duplicated `ProxyConfig` and `TlsConfig` types in src/config.rs, and `Secret::get` called directly by the Graph and People commands.

## What

- Three catalogues, each one `app!`: src/boot.rs (fs, env, process) loads the configuration through `pimalaya_config::toml::load` and runs the secret commands, lending them the terminal; src/net.rs (cardamum's net module over io-free-hosts' blocking one, and env) serves the four network backends; src/vdir/app.rs (fs, random) serves vdir.
- src/net/host.rs, the net module: io-free-hosts' `NetHostStd` forwarded, front included, a scripted network in its place for the tests (src/http_script.rs, now a `Serve` over any `NetIo` vocabulary).
- `App::build(tls, proxy, resolver)`: the proxy password resolved first, then one profile from `pimalaya_config::net::profile_view`, the one-minute deadlines of `NET_TIMEOUT` on connect, read and write, the read buffers sized as the HTTP host sized them (16 KiB growing to 16 heads). The view lives as long as the process, one per backend opened, as neverest's.
- Each network client holds its `App` beside its library's session (`CarddavClient { app, session: WebdavSession }`, `JmapClient { app, state: JmapClientState }`, `MsgraphClient { app, session: MsgraphSession }`, `GpeopleClient { app, session: GpeopleSession }`), the configured `alpn` set on the session's layer; the `Deref` wrappers over the hosts go. Commands call the extension traits (`client.app.carddav_card_list(&mut client.session, ..)`); the coroutines no command wraps (the raw REPORT, the home `PROPFIND`, the `.well-known/carddav` probe, Graph's and People's raw sends and page links) run through `app.run` over the session's `run`.
- vdir: `VdirClient { app, root }` on `VdirRun`.
- Configuration: `ProxyConfig` and `TlsConfig` are pimalaya-config's (`net` feature), same keys; path fields marked with `shell::expanded`; `Config::load` replaced by `boot::load`, which hands a missing configuration's `ConfigMissingError` to main's welcome as before.
- Secrets: every credential, the Graph and People tokens included, resolved through the account's `SecretResolver` by `boot::secret` before the backend's catalogue is built.
- Composer: built from `CommandConfig::argv`.
- Manifest: pimalaya-stream and io-proxy dropped; io-free and io-free-hosts direct dependencies, the TLS and `vendored` features forwarding to io-free-hosts; git pins on io-free-hosts and io-socks (master) and pimalaya-config (coroutine-v2). The live suites mint their tokens through `Oauth20Run` on a catalogue of their own (net, env, time).

## User-visible differences

Forced by the libraries, said in the CHANGELOG:

- The system proxy reads `https_proxy` before `all_proxy` for an `https` server, `all_proxy` alone for a plain `http` one (io-free-hosts), where `all_proxy` came first.
- A proxy table refused reads pimalaya-config's messages, and SOCKS5 credentials outside 1 to 255 octets or an HTTP proxy username holding a colon are refused before connecting.
- A CardDAV Basic username holding a colon is refused before connecting (io-http's `HttpAuthBasic`).

Commands, output, exit codes and configuration keys are otherwise unchanged; unknown keys stay refused by serde alone.
