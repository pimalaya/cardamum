---
cairn: change
id: coroutine-v2
status: landed
created: 2026-12-07
---

# Cardamum as an io-free host

## Why

The owner ruled on 2026-12-05 that an application is an io-free host and uses no std client of a family crate (io-free cairn/changes/family-migration, wave 4). Cardamum 1.0.0 drives five family libraries through blocking clients released before their port, and pumps one coroutine by hand. This plan says how it moves, in which slices, and how each is checked. It is a read-only survey of 2026-12-07: nothing was built, run or committed, and nothing is started.

Marks: [M] measured or read on 2026-12-07 at the path named, [E] estimated. Library facts were read in the `coroutine-v2` working trees at io-free 840cad1, pimalaya-stream 89f7870, io-proxy 1bd85bb, io-http 08724f7, io-webdav dd0e795, io-jmap 50b2005, io-msgraph 679362f, io-gpeople 2e46261, io-vdir 6b2d17a, io-oauth 8c407f4 and pimalaya-config 14803a0 [M]. Three of them moved during the survey (io-msgraph at 08:38, pimalaya-stream at 08:40, io-gpeople at 08:44), so every library name below is read again at step B.

## 1. Where it stands

Master is cf6a264, clean; the tag v1.0.0 is f873d6c and master differs from it by LICENSE-APACHE alone [M: `git diff --stat v1.0.0..master`]. src/ holds 31,859 lines: 22,599 of production code and 9,260 of inline test modules [M: awk over src/**/*.rs, `#[cfg(test)]` modules apart]. The manifest names no async runtime, and `rust-version` is 1.89 [M: Cargo.toml].

| Crate | Version and features [M: Cargo.toml] | Named in [M: grep] | Driven in 1.0.0 |
|---|---|---|---|
| io-webdav | 0.14.0, `std` | 12 files of src/carddav, src/script.rs | `WebdavClientStd` behind `CarddavClient` (`Deref`); `WebdavPropfind` and `WebdavReport` handed to its `run` (src/carddav/client.rs:149, src/carddav/report/raw.rs:66) |
| io-http | 0.9, no feature | src/carddav/client.rs | `Http11WellKnown` pumped by hand over `Stream::connect_tls` (lines 195 to 225), the one hand pump of the binary |
| io-jmap | 0.11.1, `std` | 19 files of src/jmap, src/config.rs | `JmapClientStd`: `connect`, then `session_get` (src/jmap/client.rs:64) |
| io-msgraph | 0.11.1, `std`, `vcard` | 12 files of src/msgraph, 2 test modules of src/shared/card | `MsgraphClientStd::connect`; `MsgraphSend` handed to `run` for the raw calls |
| io-gpeople | 0.9.1, `std`, `vcard` | 19 files of src/gpeople | `GpeopleClientStd::connect`; `GpeopleSend` handed to `run` |
| io-vdir | 0.3, `client`, `serde` | 7 files of src/vdir | the blocking struct `io_vdir::client::VdirClient`, which runs std::fs itself (src/vdir/client.rs:36) |
| io-pimdir | 1.0.0, `contact`, plus `client` and `search` under `pimdir` | 11 files | its rusqlite client: `PimdirReader`, `PimdirProducer`, `PimdirStore::open_current` for one cancellation (src/pimdir/backend.rs:479); no coroutine |
| pimalaya-stream | 0.4.1, `std` | src/config.rs, src/carddav/client.rs | the `Proxy` and `Tls` types; `Stream` for the hand pump |
| pimalaya-config | 0.6.0, `toml`, `secret` | 18 files | `TomlConfig`, `Secret`, `SecretResolver` |
| pimalaya-cli | 0.8.1, `mcp`, `prompt`, `repl`, `terminal`; `build` in build.rs | most files | printer, errors, REPL, MCP |
| io-oauth | 0.8, `std`, `jwt-bearer`, `rustls-ring`, a dev-dependency | tests/google.rs, tests/microsoft.rs | `Oauth20ClientStd` mints the tokens of two live suites; src/ names it nowhere |

So: four backends on a std client (162 lines in 23 files name a `*ClientStd*` item), one on a blocking struct, one hand pump, no client trait implemented anywhere, and no OAuth in the binary [M].

| Connector or area | Prod lines [M] | `#[test]` [M] | Moves |
|---|---|---|---|
| src/carddav | 2,347 | 42 | yes |
| src/jmap | 2,597 | 37 | yes |
| src/msgraph | 1,856 | 20 | yes |
| src/gpeople | 2,158 | 22 | yes |
| src/vdir | 1,340 | 4 | yes |
| src/pimdir | 2,959 | 80 | no |
| src/shared | 4,755 | 48 | two Graph test modules |
| src/account | 1,027 | 8 | where check.rs names a library type |
| root files | 3,560 | 42 | config.rs (one default), main.rs (header), script.rs (replaced) |

The ten unified verbs are confirmed (src/shared/client.rs:420 to 793), dispatching to one `BackendClient` at a time (line 65) over six backend.rs adapters of 3,396 prod lines together. The older figure of 2,298 lines was not reproduced [M].

CI [M: .github/workflows/tests.yml, audit.yml]: `cargo test --all-features`; clippy `--locked --all-targets -D warnings` over 11 sets (default, `--all-features`, `rustls-ring` alone, `native-tls,jmap`, `rustls-ring,vdir,pimdir`, each of the six backends with `rustls-ring`); `cargo test` on `rustls-ring,vdir`; `cargo test --test account` on `rustls-ring,carddav`; cargo deny; a `live` job over google, microsoft and fastmail, weekly and by `workflow_dispatch`.

Tests [M: grep of `#[test]`, not a run]: 303 unit tests in src/, at most 98 of them in the 20 files that script an HTTP server through src/script.rs, a `Read + Write` stream handed to a std client's `from_parts`; 113 tests in 18 files of tests/, which run the built binary: 94 offline (vdir scratch trees, pimdir scratch stores built with io-pimdir's `indexer`, refusals before any connection) and 19 ignored live ones.

Oracle assets [M]: the repository holds none, neither a command list nor a runner. Reusable: the scratch stores of tests/, the loopback `TcpListener` of src/account/check.rs, io-jmap tests/stalwart.sh (Stalwart 0.16 on loopback, announcing a reachable `STALWART_PUBLIC_URL`), io-webdav tests/stalwart.sh and tests/radicale.sh, docker and jq on this machine. A local Stalwart already served cardamum's JMAP and CardDAV measurements on 2026-11-25 (cairn/changes/card-search/tasks.md). Missing: the command list, the runner, and a way to reach Graph and People offline, their origins being constants of the libraries (`MSGRAPH_API_BASE`, `GPEOPLE_API_BASE`) that no configuration key moves.

Active change: card-search. It does not collide: its code shipped in 1.0.0 and its one open task is the answer to issue 25 [M: its tasks.md]. Its Graph test in src/shared/card/search.rs moves to the scripted network with the others.

## 2. What the libraries offer now

One HTTP host serves them all. Each HTTP crate's trait pair runs over io-http's `Http` vocabulary (`pub const IO: Io<Http>` at io-webdav src/client.rs:140, io-jmap src/client.rs:102, io-msgraph src/v1/client.rs:198, io-gpeople src/v1/client.rs:127, io-oauth src/client.rs:92), and `http_well_known` is bound by `Yields<HttpSend> + Yields<HttpRedirectDecide>` (io-http src/rfc8615/well_known.rs:139), which `Http` holds [M]. A pump over `Http` answered by `HttpLayer::answer`, itself pumped over `Net` and answered by `NetHost::answer`, as himalaya/src/http.rs, runs the coroutines of the five crates, in one instance too: the CardDAV host runs io-http's probe, then io-webdav. Only io-oauth's device flow asks more (the time requests), and cardamum runs no OAuth.

| Crate | Blocking half of the pair, and what a host gives it | Std client became | What cardamum names that is gone or renamed | Behaviour reaching cardamum |
|---|---|---|---|---|
| io-http | `HttpLayer` and the `Http` vocabulary, under `client` | `HttpClientStd` | `Http11WellKnown`, its output, `HttpCoroutine`, `HttpCoroutineState`: now `http_well_known_request`, `http_well_known`, `HttpWellKnownOutput` | one connection per origin, probed before reuse; a request lost with a reused connection sent again once for GET, HEAD, OPTIONS, TRACE, PROPFIND and REPORT only; only 301, 302, 303, 307 and 308 redirect |
| io-webdav | `WebdavClient`: `run`, `context`, `context_mut` over a `WebdavContext` (base URL, user agent, `http_auth: Option<SecretString>`, home sets) | `WebdavClientStd`, `WebdavClientStdOptions` | `WebdavClientStdError` (now `WebdavClientError`), `WebdavClientStdConnectOptions`, `WebdavAuth`, `auth()`, `connect`, `from_parts(stream, ..)`, `set_reconnect`; `WebdavPropfind` and `WebdavReport` are `webdav_propfind` and `webdav_report`; 12 methods renamed target then verb (`list_addressbooks` is `addressbook_list`) | a lost write is no longer sent again; a discovery redirect is asked of the host; a discovery followed to another origin fails `DiscoveryRelocated` |
| io-jmap | `JmapClient`: `run`, `session`, `set_session` (an `Arc<JmapSession>`), `http_auth` | `JmapClientStd` | `JmapClientStdError` (now `JmapClientError`), `send_raw` (now `raw`), the stream `connect` and `from_parts`, `JmapClientStd::default_alpn` | requests follow the origins the session names; a session over https naming an http URL is refused (`InsecureUrl`); a method's error wraps a generic `Get` or `Set` |
| io-msgraph | `MsgraphClient`: `run`, `http_auth`, `user_id` | `MsgraphClientStd`, `MsgraphClientStdOptions` | `MsgraphClientStdError`, `MsgraphClientStdConnectOptions`, `MsgraphSend` (now `MsgraphRequest` with `raw`), two `Params` types and 5 methods renamed singular (`contact_folders_list` is `contact_folder_list`) | connects at its first request; a lost GET is sent again once |
| io-gpeople | `GpeopleClient`: `run`, `http_auth` | `GpeopleClientStd`, `GpeopleClientStdOptions` | `GpeopleClientStdError`, `GpeopleClientStdConnectOptions`, `GpeopleSend` (now the `gpeople_request` builders with `raw`), `GpeopleSendOutput` (a method returns its response: 24 `.response` reads go), three `Params` types and 6 methods renamed singular | as Graph |
| io-vdir | `VdirClient` is now the trait: `run`, `root`, `random` (a `VdirRandom` per write), over io-free's `Fs` | `VdirClientStd`, with `skip_sync` | the struct and its `new`; the 13 methods used, all renamed (`store_item` is `item_store`); `VdirClientError` variants lose their `Vdir` prefix; the readable listing fails entries with `FsError`s, where they were `io::Error`s | a write flushes its file and its directory; temporary files are random-named and never replace one left behind |
| io-oauth, tests only | `Oauth20Client` | `Oauth20ClientStd::new(NetHost, endpoint, client_id)` | `connect`, `request_client_credentials` (now `client_credentials_request`), `request_jwt_bearer_grant` (now `jwt_bearer_grant_request`), the `rustls-ring` feature | none in the binary |
| pimalaya-stream | the hosts: `NetHost` (`net`), `FsHost` (`fs`), `TimeHost`, `ProcessHost`, `RandomHost` (`random`, added on 2026-12-07) | `Stream` stays under `std` | nothing: `Proxy`, `ProxyAuth`, `Tls` and the types it holds keep their shape | the proxy rules of section 3 |

The TLS features (`rustls-ring`, `rustls-aws`, `native-tls`, `vendored`) are gone from io-webdav, io-jmap, io-msgraph, io-gpeople, io-http and io-oauth: an application enables its provider on pimalaya-stream alone [M: each Cargo.toml].

Every std client method cardamum calls has a twin on the trait pair [M: the `pub fn` list of each master client against the trait in the working tree]. Three things have none:

1. The `jmap` and `jmaps` schemes. `jmap.server` documents them (src/config.rs:419) and io-jmap 0.11.1's `connect` maps them to TCP and TLS (master src/client.rs, the `"http" | "jmap"` arm). Nothing on `coroutine-v2` names them, and io-http's layer fails any scheme but `http` and `https` with `UrlUnsupportedScheme`. Cardamum's glue maps them before the session is read, or a documented value breaks.
2. `default_alpn` lives on the std clients only: src/config.rs:432 takes cardamum's own `default_http_alpn` (line 538), the same list.
3. `VdirRandom::draw` is under io-vdir's `std`. Its two fields are public arrays, which the host fills with getrandom, already a dependency (src/shared/uuid.rs:12).

Not on `coroutine-v2`, and neither blocks: io-pimdir (frozen) and pimalaya-cli (master only). pimalaya-cli 0.8.1 depends on no family crate but base64-codec: its manifest holds neither pimalaya-config, pimalaya-stream nor an io- crate, and its src/ names none of their types [M: cli/Cargo.toml, grep of cli/src]. No type crosses between it and pimalaya-config, so a released pimalaya-cli lives in one binary with pimalaya-config from its branch, as Himalaya's lock already holds them [M: himalaya/Cargo.lock, pimalaya-cli 0.8.1 from the registry beside pimalaya-config from git]. That holds for every CLI. Cardamum itself needs nothing from that branch, which only adds `CommandConfig::argv`, `SecretResolver::get` and `insert` for io-pim hosts: it keeps pimalaya-config 0.6.0 from the registry [M: `git diff master..coroutine-v2` in config, 116 lines].

## 3. The target

Blocking. Cardamum is a CLI: one command per process, or a REPL or MCP loop on one thread, with no runtime. It implements the blocking half of each pair on pimalaya-stream's blocking hosts.

| Host | File | Implements | Answered by |
|---|---|---|---|
| `HttpHost<C>` | src/http.rs, new, about 160 prod lines as Himalaya's [E] | the pump over `Http`, `HttpLayer` over `Net` | `NetHost` (pimalaya-stream `net`) |
| `CarddavHost = HttpHost<WebdavContext>` | src/carddav/client.rs | `WebdavClient`; runs `http_well_known` too | the same |
| `JmapHost = HttpHost<JmapContext>` | src/jmap/client.rs | `JmapClient` | the same |
| `MsgraphHost = HttpHost<MsgraphContext>` | src/msgraph/client.rs | `MsgraphClient` | the same |
| `GpeopleHost = HttpHost<GpeopleContext>` | src/gpeople/client.rs | `GpeopleClient` | the same |
| `VdirHost` | src/vdir/host.rs, new, about 90 lines [E] | `VdirClient` | `FsHost` (pimalaya-stream `fs`) |
| scripted network | src/http_script.rs, tests only, replaces src/script.rs | answers `Net` from canned responses | none |

The `<Proto>Client` wrappers keep their `Deref`, now onto the host, and the backends keep their constructors and method names, so src/shared/client.rs and src/account/check.rs change only where they name a library type.

- TLS and proxy: one `NetHost::new(tls, proxy)` per backend client, from that block's `tls`, `alpn` and `proxy`, profile 0 only. The unified client holds one backend at a time and `account check` builds each in turn, so no host serves two blocks and nothing stamps a profile.
- Deadlines: one constant, src/net.rs `NET_TIMEOUT` of 60 s, for the connect, each read and each write. 1.0.0 already gave each read and each write one minute (pimalaya-stream 0.4's default `Retry::Until`, stream master cairn/spec/retry.md) and armed that deadline only once the handshake was done (stream master src/stream.rs:110), so the connect and the handshake become bounded [M].
- Redirects: left to the layer, which replies each coroutine's proposal. The https-only rule of the CardDAV probe stays in src/carddav/client.rs.
- OAuth token refresh: none. Cardamum reads secrets and never refreshes one (cairn/spec/config.md, "Secrets are read, never written"). io-oauth's std client stays in the two live suites, as in Himalaya's.
- Secrets: pimalaya-config's `SecretResolver`, before the host is built, as in 1.0.0. No `ProcessHost`.
- Clock: none. No coroutine cardamum runs asks `TimeNow` or `TimeSleep` [M: grep of the five libraries]. No `TimeHost`.
- Randomness: `VdirClient::random` in src/vdir/host.rs, drawn with getrandom.
- What vdir needs of `FsHost`: the eleven requests of `VdirIo` (path meta and rename; directory read, create, remove and sync; file read, write, remove, copy and sync; io-vdir src/coroutine.rs:44), each through `FsHost::answer`. No held file, no range, no lock. Both syncs are answered for real.

Deleted: the hand pump (`run_well_known`, 31 lines), `pimalaya_stream::stream` from src/, src/script.rs (100 lines), the four `connect` calls, the 162 lines naming a std client.

Cargo.toml: `[patch.crates-io]` git pins on `coroutine-v2` for io-free, pimalaya-stream, io-proxy, io-http, io-webdav, io-jmap, io-msgraph, io-gpeople, io-vdir and io-oauth, each waiting on its library's v1.0.0 (cairn/spec/packaging.md asks the change to say what a pin waits on). io-proxy is among them because pimalaya-stream's own pin does not reach dependents. io-free becomes an optional dependency; io-http becomes optional with `client`; the libraries take `client`, not `std` (question 3); pimalaya-stream gains `net` under each HTTP feature and `fs` under `vdir`; the TLS and `vendored` features forward to pimalaya-stream alone, `vendored` to io-pimdir too; `rust-version` is 1.92. deny.toml already allows the organisation's git sources [M].

io-pimdir is kept as it is: 1.0.0 from the registry, its blocking rusqlite client behind src/pimdir, no line touched. It depends on no family crate [M: its Cargo.lock entry lists blake3, encoding_rs, fs4, ical-rs, jiff, libc, log, mime-rs, rusqlite, rustix, serde, serde_json, unicode-normalization and vcard-rs], so no crate is held twice. Two models then live in the binary: io-free hosts for five backends, and io-pimdir's client, which does its own I/O. The seam is the `BackendClient::Pimdir` arm of src/shared/client.rs; the matcher the other backends call for `card search` (`io_pimdir::search`) does no I/O.

io-pim is not proposed. Its catalogue on master holds mail capabilities only (io-pim src/mail), none of cardamum's libraries has a `pim` feature, and it would delete 0 lines [M].

Inherited differences against 1.0.0, each to be listed in the oracle's expected differences and in the CHANGELOG:

| # | Difference | From | Where it shows |
|---|---|---|---|
| 1 | An `https://` proxy URL is refused, in `proxy.url` and in the environment; 1.0.0 used it as plain HTTP CONNECT | pimalaya-stream | a failure where a connection was made |
| 2 | The first proxy variable set is the only one read, and an invalid one fails instead of falling through | pimalaya-stream | the same |
| 3 | Proxy credentials are percent-decoded, and refused when they could never authenticate | pimalaya-stream | the same |
| 4 | A CardDAV write (PUT, DELETE, PROPPATCH, MKCOL) lost with a reused connection fails with its network error, where it was sent again once; a JMAP, Graph or People GET lost that way is sent again once, where it failed; an idle connection is probed before its reuse | io-http | REPL and MCP sessions mostly |
| 5 | The connect and the TLS handshake are bounded at one minute | the host | a silent server |
| 6 | JMAP requests go to the origins the session names; a session over https naming an http URL is refused | io-jmap | a server announcing another host, or one that cannot be reached |
| 7 | Graph, People and a CardDAV `home` connect at their first request, not when the client is built | the hosts | which error wins when two are present |
| 8 | Only 301, 302, 303, 307 and 308 redirect (probe, discovery, session) | io-http | a 300 or a 305 carrying a `Location` |
| 9 | ALPN is offered under native-tls too | pimalaya-stream | the wire only |
| 10 | The `error` and `sources` text of a network or filesystem failure reads one level per message (`WebDAV send failed`, `Permission denied on path`), and URLs in errors are redacted | family ruling 14 | text only: `code` and exit status as before |
| 11 | A vdir write flushes its file and its directory, stages on random-named files and refuses a temporary file left behind | io-vdir | bulk writes are slower; a rare refusal |
| 12 | MSRV 1.89 to 1.92 | the family | packagers |

Version: by the owner's ruling of 2026-12-06 for Himalaya (io-free family-migration tasks.md, last line), rows 1 to 3 ship as security fixes and the others as changes, with no BREAKING entry, so the next release is 1.1.0. Row 4 rewrites a SHALL of cardamum's own spec, hence question 1. Proposed apart, not here: refusing a `proxy.username` and `proxy.password` that could never authenticate when the configuration loads (Himalaya did, in its src/proxy.rs), and a key to skip the vdir flush.

## 4. Steps

Each slice ends on its check. Nothing is committed without the owner's word and nothing is pushed before E. From B to E the default and `--all-features` builds do not compile, by construction: io-http's branch carries the version of its release (0.9.0), so one pin moves it under every HTTP crate at once. Each slice is therefore checked on the feature sets it has ported.

- **A. Baseline, no code change.** A1: on master, record the test names and counts (`cargo test --all-features -- --list`), clippy over the 11 CI sets, the two reduced test runs, `cargo deny check` and `cargo tree -d`. A2: write the oracle in this change's oracle/ folder: a command list of about 200 lines [E] (the ten unified verbs on each reachable backend with their refusals, every protocol command, `account check`, one piped `repl` session, one `mcp` session, the composer path), a runner in sh and jq, the fixtures, and the expected differences (the table above, as diffs). Legs: vdir (a scratch tree, diffed after the run), pimdir (a scratch store seeded as tests/ seed theirs), CardDAV and JMAP (a fresh user per binary on a loopback Stalwart, Radicale as a second CardDAV server; the 401, 404, 412 and duplicate cases), the proxy variables (a loopback listener), and Graph and People if question 2 is yes. The old binary is built from `git archive v1.0.0` with its own lock. Check: old against old is empty on every leg, so the normaliser hides only what a server assigns; old against a binary with one planted message change is not empty.
- **B. Pins and vdir.** The ten pins, the manifest of section 3, src/vdir/host.rs, the vdir adapter on the trait. Check: clippy and tests on `rustls-ring,vdir`, `rustls-ring,pimdir`, `rustls-ring,vdir,pimdir` and `rustls-ring` alone; the vdir and pimdir legs; `git diff master -- src/pimdir` empty.
- **C. The HTTP host and JMAP.** src/net.rs, src/http.rs with its own tests (a redirect comes back unfollowed; a redirect is decided as proposed; a silent TLS peer, a silent peer and a peer not reading each fail at the deadline; the ALPN offered), src/http_script.rs, JMAP on `JmapHost`, the scheme mapping. Check: clippy and tests on `rustls-ring,jmap` and `native-tls,jmap`; each deadline test fails with its setter removed; the JMAP leg.
- **D1, D2, D3, in parallel**, one agent each on disjoint files: CardDAV (src/carddav: the probe through the host, the two raw coroutines through `run`, the two resend tests rebuilt), Graph (src/msgraph, the two test modules of src/shared/card, and tests/microsoft.rs on io-oauth's new names), People (src/gpeople). Each agent builds its own feature set in its own target directory and edits no shared file; the controller owns Cargo.toml, src/http.rs, src/http_script.rs, src/config.rs, src/shared/client.rs and src/account/check.rs. Check per slice: clippy and tests on `rustls-ring` with its backend, and its leg.
- **E. Converge.** tests/google.rs, which builds only with `gpeople` and `carddav` together, follows io-oauth's new names here. Check: the whole CI matrix (11 clippy sets, the three test commands, cargo deny); `cargo tree -d` naming no family crate; no `ClientStd` in src/; the test list against A1, each test kept under its name or listed in tasks.md with its reason; the full oracle equal to the expected differences.
- **F. Fresh review**, by agents that wrote none of it, read-only on git, one per area (hosts and manifest, CardDAV, JMAP, Graph and People, vdir). Each finding is fixed with a test seen failing first, then E's checks run again.
- **G. Close.** Fold delta.md into the spec, rewrite the src/main.rs header and the feature table of CONTRIBUTING.md, CHANGELOG `[Unreleased]`, the log entry. Then ask the owner: commit, push, and the `live` job on the branch (`gh workflow run tests.yml --ref coroutine-v2`). Check: the three live providers green.
- **H. Integration**, once the libraries are merged: move the pins as step 2 of the family plan says, re-lock (`git diff Cargo.lock` touching `source` lines only), E's checks, then one squash commit on master on the owner's grant.

A1 and A2 can run in parallel, and F's reviewers too. B, C, E, G and H have one writer each. D is the only slice with parallel writers.

## 5. Stop criteria

- **S1.** A test of master (303 unit, 113 integration of which 19 ignored, by grep; A1 gives the list) dropped or renamed without its reason written in tasks.md.
- **S2.** The suite, or the oracle's `--json`, exit status or `code`, differs from 1.0.0 beyond the expected differences.
- **S3.** The five ported backends plus the new host files exceed 11,843 prod lines, 15 % above the 10,298 of master (expected about 3 % above [E]); or any line of src/pimdir changed.
- **S4.** A behaviour change missing from delta.md, or a fix without a test seen failing on the code before it.
- **S5.** No tests/alloc.rs exists here, so io-free's allocation rule has nothing to break. In its place: a `ClientStd` named in src/, a family crate listed by `cargo tree -d`, or a network host built without its three deadlines.

A criterion tripping ends the session on the last green slice, reported.

## 6. Order and prerequisites

Before the first line:

- The owner's rulings on questions 1 to 6, and a git grant for a `coroutine-v2` branch.
- The libraries' pending moves known (question 4). io-gpeople's switch onto io-google is not started: io-google exists locally at ceeadb4 with no remote, and io-gpeople at 2e46261 still holds its own send.rs of 808 lines [M].
- card-search archived: its last task is the owner's answer to issue 25.
- Docker reachable for Stalwart and Radicale. No library port is missing: the five crates cardamum drives are on `coroutine-v2` [M].

Among the applications: cardamum first after Himalaya. It is the widest HTTP case and nothing else (four HTTP crates, no socket protocol, no clock, no OAuth refresh, no daemon), so it proves one HTTP host for every HTTP crate at the lowest cost; its tree is clean and released; it takes io-pimdir's reader and producer roles and drives no engine; and what it settles is calendula's template. Then calendula, then neverest (which drives io-pimdir's coroutines, and shares the `vcard` projections of io-msgraph and io-gpeople with cardamum), then carillon, android and linux, each on a runtime of its own.

### Decided once for cardamum and calendula

Calendula has cardamum's shape: the same wrappers, the same hand pump of `Http11WellKnown` (calendula src/caldav/client.rs:164), the same src/script.rs (79 lines), the same `jmap` and `jmaps` schemes (src/jmap/client.rs:25), io-oauth in its live suites only, and io-gcal where cardamum has io-gpeople [M]. Recommended for both:

1. File layout: src/net.rs, src/http.rs, src/http_script.rs, src/vdir/host.rs, and a context with its host alias in each backend's client.rs, under the same names.
2. The HTTP host: each binary's own copy of the shape of himalaya/src/http.rs, one instance per backend client, profile 0, redirects left to the layer, ALPN from the block's `alpn`.
3. One deadline of 60 s for connect, read and write.
4. OAuth refresh: none in the binary; io-oauth's std client stays in the live suites.
5. Library features: `client` alone (question 3).
6. The `jmap` and `jmaps` mapping lives in each binary's glue.
7. vdir: always flushed; randomness as io-vdir asks for it (question 4).
8. The scripted network of the tests (question 5).
9. The oracle: one shape (folder, runner, old against old first, the expected differences, the responder of question 2), written in cardamum's step A and copied with calendula's own command list.
10. Order: cardamum, then calendula, never in parallel (question 6).
11. Version: both read the inherited differences the same way (question 1).
12. Neither pins pimalaya-config's branch.

## 7. Risks

1. **A typed error is no longer found, so a `code` turns `null` or a refusal (exit 3) becomes a failure (exit 1).** The readers downcast std client errors whose nesting moved: src/jmap/error.rs:166 to 184, src/carddav/client.rs:271 to 366, src/msgraph/client.rs:77 to 108, src/gpeople/client.rs:74 to 99, src/vdir/client.rs:151 to 167, src/vdir/backend.rs:137 to 146 (tests/listing.rs:100 counts one source). Detected by: the oracle's refusal cases per backend, and unit tests that get their error from the scripted network, never built by hand.
2. **`jmap://` and `jmaps://` servers stop working** (src/jmap/client.rs:54). Detected by: a unit test of the mapping, failing without it, and one oracle case spelling the server `jmap://`.
3. **A credential leaves its origin through a link a server gave**, now that each origin gets its own connection: the defect Himalaya's HTTP host introduced in two Graph listings and fixed before release. Cardamum's sites: src/msgraph/backend.rs:118 and 236, src/msgraph/contact_folders/list.rs:38 and child_folders.rs:47, src/msgraph/contacts/delta.rs:70, the two `request` commands, the JMAP session's URLs. All go through io-msgraph's `page_get` and `contact_delta_from_link`, which refuse a link off Graph's origin, or through an origin check of cardamum's [M]. Detected by: one test per site, a link off the origin refused with nothing sent, and the reviewer's checklist.
4. **A scripted test is weakened as it moves.** Up to 98 tests change their setup from a stream to a scripted network under the real layer; a relaxed assertion on the written bytes would hide a wire change. Detected by: S1's name list, the reviewer reading each moved test's diff (setup lines only), and the request transcript of question 2's responder.
5. **The two resend tests pass without proving the resend** (`the_home_propfind_is_resent_after_the_server_closed_the_connection` in src/carddav/client.rs and its twin in src/carddav/report/raw.rs rely on `set_reconnect`, which is gone). Detected by: a mutation recorded in tasks.md, each test failing when the script refuses a second connection.
6. **A host without a deadline blocks for ever**, the coroutines reading with none of their own. Detected by: the three deadline tests of src/http.rs, each failing with its setter removed.
7. **A single-backend build breaks while the default one is green**, the unified client being cfg-gated throughout. Detected by: clippy over every set already ported after each slice touching a shared file, and over the 11 at E.
8. **A library moves under the port** (question 4; pimalaya-stream, io-msgraph and io-gpeople moved during this survey). Detected by: the pinned revisions written in tasks.md, and each re-lock done as a slice of its own, with `git diff Cargo.lock` and an oracle run.
9. **The oracle lies**: a store shared between the two runs, or a normaliser hiding a real difference. Detected by: A2's two checks, old against old empty and the planted change seen.
10. **The live suites rot**: tests/google.rs and tests/microsoft.rs follow io-oauth's renames, are gated on their backends' features and can only be compiled here, never run. Detected by: `cargo test --all-features --no-run` from E on, and the live job before the squash.

## 8. Cost

About 0.3 unit [E]: A 0.08, B 0.03, C 0.05, D 0.08, E to G 0.06. Reasoning: 10,298 prod lines are touched by renames, not rewritten (Himalaya's IMAP adapter moved in 22 added and 13 deleted lines, and its three HTTP backends moved with their host inside one change, opened on 2026-12-05 and landed on 2026-12-06); the new code is about 330 prod lines [E]; the scripted tests keep their bodies and change their setup. A is large for its size because the oracle does not exist yet; calendula then copies it. In time: one session for A, one night for B to F with one controller and three agents in D, one session for G and the live run, and about an hour for H once the libraries are merged. Without question 2's responder, A loses about a third.

## 9. Open questions for the owner

1. **Is the next release 1.1.0?** Recommended: yes, by the reading ruled for Himalaya on 2026-12-06: the proxy refusals under Security, the rest under Changed, the lost CardDAV write included although it rewrites "A closed CardDAV connection is reopened". The other way: a 2.0.0 within weeks of 1.0.0 (2026-11-26), with the migration guide a major owes from v1 on, and the same for calendula.
2. **Does the oracle reach Graph and People through a loopback responder?** Recommended: yes. It is reached with keys that exist: `proxy.url = "http://127.0.0.1:<port>"` (the target is not loopback, so the proxy is used) and `tls.cert` trusting the responder's self-signed certificate. It answers canned responses and records the requests, so the two binaries are compared on what they print and on what they wrote. Cost: about 250 lines of test-only Rust and two dev-dependencies, rustls (already in the lock) and rcgen (new here, a dev-dependency of pimalaya-stream) [E]; calendula, neverest and carillon reuse it. The other way: for two of the four HTTP backends (4,014 prod lines), S2 rests on the scripted unit tests and on a live run needing the owner's word each time.
3. **Do the libraries come with `client` alone, where Himalaya enables `std`?** Recommended: `client` alone. Each library builds its trait pair under `client` with no std (their logs of 2026-12-06 say so), and S5 gets a mechanical check: no `std` feature of a protocol crate in `cargo tree -e normal,features`. Cost: six lines to fill `VdirRandom` by hand. The other way costs nothing to write and compiles the std clients the ruling says go unused.
4. **Start now, or after io-gpeople and io-vdir settle?** Recommended: after io-gpeople's switch onto io-google is pushed, and after a word on io-vdir's randomness: io-free gained `RandomBytes` by a ruling of 2026-12-06 that departs from ruling 3 of 2026-12-05, pimalaya-stream gained `RandomHost` on 2026-12-07, and io-vdir still takes `VdirRandom` as a parameter. The other way: start now, port People last, and pay one follow-up slice per move, each with its re-lock and oracle run (19 lines of src/gpeople/client.rs and src/gpeople/request.rs name what io-google would rename; the vdir host is about 90 lines).
5. **The scripted network of the tests: cardamum's own file, or pimalaya-tests?** Recommended: its own src/http_script.rs now (about 110 lines, as Himalaya's; calendula's would be a third). pimalaya-tests exists locally at 9fb5da5 with no remote and is never published, so it can only come as a git dev-dependency once its repository exists; its `net` host takes a list of steps, where these tests give a list of responses. The other way: wait for the repository, then rewrite the setup of up to 98 tests onto steps, about half a session more [E], and as much in calendula.
6. **Cardamum, then calendula, one after the other?** Recommended: yes, one controller each, so the twelve shared points are settled once. Calendula also holds two active changes (the-live-night-findings, window-from-the-index). The other way: in parallel, saving about a night, with two controllers settling the same points apart.
7. **A `.well-known/carddav` redirect to another https origin?** Raised by the fresh review of 2026-12-07, unchanged by the port: the probe's target becomes `base_url` and receives the credential whatever its origin, as on master, `HttpWellKnownOutput.same_origin` left unread (src/carddav/client.rs, `probe_carddav_context_root`). Option: warn, or refuse, when `same_origin` is false, as the `http` target is already ignored with a warning. Recommended: warn, which keeps the hosted providers that redirect their web root to a DAV host of their own working. The other way, refusing, breaks those accounts until the user writes the DAV URL in `server` or `home`.

## Default decisions, to confirm

Taken on 2026-12-07 so that the port could start without the owner's rulings, each one the recommendation above or the coordinator's default for the six applications. Each stands until the owner rules otherwise, and an answer the other way costs what its question says.

1. Question 1: the next release is 1.1.0, the proxy refusals under Security, the rest under Changed.
2. The connect and write deadlines of one minute become a new requirement of cairn/spec/backends.md (delta.md, "Network deadlines").
3. A CardDAV write lost on a reused connection is not sent again, following io-http; delta.md rewrites "A closed CardDAV connection is reopened".
4. Question 4: the port starts now; People is ported last, and io-gpeople's move onto io-google gets a follow-up slice of its own, with its re-lock and oracle run.
5. Question 2: the loopback responder is written here (oracle/tools, a crate of its own so cardamum gains no dev-dependency), and calendula, neverest and carillon copy it.
6. Question 3: the libraries come with `client` alone; the vdir host fills `VdirRandom` itself with getrandom.
7. Question 5: the scripted network is cardamum's own src/http_script.rs.
8. Question 6: cardamum, then calendula, never in parallel; calendula copies the names settled here (oracle/ with its sh and jq runner, src/http_script.rs, src/net.rs, src/http.rs, src/vdir/host.rs).
9. pimalaya-config stays on crates.io 0.6.0.
