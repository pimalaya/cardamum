---
cairn: spec
capability: packaging
status: current
---

# Packaging

Cardamum is an application, the top layer of the Pimalaya stack: it is an io-free application, running the sans-I/O io-* libraries' commands on catalogues it declares with io-free's `app!` over the std host crate of each domain (io-net-std, io-env-std, io-fs-std, io-process-std, io-random-std), and renders their results, the CLI plumbing and the TOML configuration coming from pimalaya-cli and pimalaya-config.

### Requirement: Released dependencies, patched only while unreleased
Dependencies SHALL name released versions. A `[patch.crates-io]` entry is allowed only while a needed change rides unreleased upstream, the cairn change adding it SHALL say what it waits on (Cargo.toml carrying no comment in its dependency or patch sections), and it SHALL be dropped as that crate publishes.

### Requirement: The sample ships beside the binary
Packages and release archives SHALL install config.sample.toml as share/doc/cardamum/config.sample.toml, where the welcome finds it, and install.sh SHALL copy it under its prefix.

### Requirement: Dependencies name their features
Every dependency, build and dev ones included, SHALL take `default-features = false` and name the features its items need, and the manifest SHALL list no dependency the code does not name.

### Requirement: Dependency checks pass clean
`cargo deny check` SHALL pass its advisories, bans, licences and sources checks over the release targets deny.toml lists, the licences allowed being the ones the tree carries.

### Requirement: Hosts are ASCII
A server or proxy URL with a special scheme (`http`, `https`) SHALL be refused when its host is not ASCII, its Punycode form working: IDNA goes through `idna_adapter` 1.0.0, without the ICU4X crates. A CardDAV `server` or `home` and a JMAP `server` SHALL be refused naming the host and the way out, "Host `bücher.de` is not ASCII: write it in its Punycode form (xn--...)": `home` when the configuration loads, `server` when the account connects. A CardDAV `server` failing to parse that way SHALL never be prefixed with `https://`, which would read `https` as its host.

#### Scenario: An internationalised CardDAV server
- GIVEN an account holding `carddav.server = "https://bücher.example/dav/"`
- WHEN a command reaches CardDAV
- THEN it fails naming `bücher.example` as not ASCII and its Punycode form as the way out, sending nothing

### Requirement: Feature-gated backends
Every backend SHALL sit behind its own cargo feature (`carddav`, `jmap`, `msgraph`, `gpeople`, `vdir`, `pimdir`), so a build ships only the protocols it needs. A protocol command and its backend adapter compile only when its feature is on; the unified command tree compiles in every build.

### Requirement: Only the pimdir backend links SQLite
The `pimdir` feature SHALL take io-pimdir's `client`, `search` and `contact`; `carddav`, `jmap`, `msgraph`, `gpeople` and `vdir` SHALL take its `contact` alone (the card matcher, no SQLite, no mail or calendar parser). The tests take its `indexer` as a dev-dependency, so no release binary carries the index refresh, and take rusqlite to mark a store or an index with another format version.

#### Scenario: A CardDAV-only build
- GIVEN `--no-default-features --features rustls-ring,carddav`
- WHEN `cargo tree -e normal -i rusqlite` runs
- THEN no package matches

### Requirement: Every backend builds alone
clippy `--all-targets -D warnings` SHALL pass on the default build, all features, `rustls-ring` with no backend, `native-tls,jmap`, `rustls-ring,vdir,pimdir` and each backend alone with `rustls-ring`, checked in CI.

### Requirement: Live provider suites
tests/google.rs, tests/microsoft.rs and tests/fastmail.rs SHALL run the built binary against Google (People, CardDAV), Microsoft Graph and Fastmail (JMAP, CardDAV), ignored unless asked: `anonymous::` with a made-up token, `credentialed::` on the test accounts with tokens the suite mints, in the cardamum repository once its secrets exist: Google and Microsoft read, and write only throwaway cards and address books each test creates and deletes (Google CardDAV writes cards in `default` alone), Fastmail anonymous only. Each suite holds its own helpers; tests/ holds no module shared between test binaries. CI SHALL run them weekly (Mondays 03:00 UTC, the family's slot for cardamum) and by hand (`gh workflow run tests.yml`), never on a push, and a release SHALL run them by hand on the commit it tags; the offline jobs run on every push. A token SHALL reach the binary through its environment only, and no assertion SHALL print a card's value.

### Requirement: Cardamum runs on io-free's app catalogue
Cardamum SHALL run every command of io-http, io-webdav, io-jmap, io-msgraph, io-gpeople and io-vdir on a catalogue it declares with io-free's `app!`, calling the library's extension traits (`WebdavRun`, `JmapRun`, `MsgraphRun`, `GpeopleRun`, `VdirRun`) or `app.run` for a coroutine no command wraps, and SHALL write no pump loop and build no host by hand. src/boot.rs declares the bootstrap catalogue (io-fs-std, io-env-std and io-process-std), on which the configuration loads (`pimalaya_config::toml::load`) and the secret commands run, lending them the terminal; src/net.rs the network catalogue (cardamum's net module, src/net/host.rs, holding io-net-std's blocking one, and io-env-std), one `App` per network backend opened, built from the `NetView` of the backend's block (one profile from its `tls` and `proxy` tables through `pimalaya_config::net::profile_view`, the deadlines of "Network deadlines"), which the `App` shares (`Arc<NetView>`) rather than borrows, and kept beside the session state its library lends to every command; src/vdir/app.rs the vdir catalogue (io-fs-std and io-random-std). The secrets a backend names (its credential and its proxy password) SHALL be resolved into the account's `SecretResolver` before its catalogue is built. src/ SHALL name no std client of a family crate, and a build SHALL take those crates with their `client` feature alone; the live suites mint their tokens through io-oauth's `Oauth20Run` on a catalogue of their own. io-pimdir is apart: cardamum keeps its 1.x blocking client, which does its own I/O. A family crate SHALL appear once in a build's dependency graph.

#### Scenario: A CardDAV-only build takes the client halves
- GIVEN `--no-default-features --features rustls-ring,carddav`
- WHEN `cargo tree -e normal,features` and `cargo tree -d` run
- THEN io-webdav and io-http show `client` and no `std`, and no family crate is listed twice

### Requirement: Tests on two levels
Cardamum's tests SHALL follow GUIDELINES tests-002 on two levels. Unit tests SHALL live in the closing `mod tests` of the file they test, reach no network, and test cardamum's own decisions and mappings as pure functions, errors built the way the libraries build them; an orchestration whose order of requests matters SHALL be an app-owned io-free coroutine (`gpeople_card_create`, `gpeople_card_update`, `jmap_card_write`, `jmap_card_query`, `jmap_card_create`, `msgraph_contact_write`, `msgraph_folder_walk`, `carddav_card_update` and their reads), which production runs through `app.run` and its unit test drives by hand at io-http's `Http` vocabulary, each request answered with a canned response. Integration tests SHALL live in tests/ and run the built binary against real implementations only: local files, the operating system, the provider accounts of the live suites. Production code SHALL hold no test seam: no scripted network, no test-only constructor, opener or variant, no `cfg(test)` item outside a closing test module. A behaviour a library owns SHALL be tested in that library, not in cardamum.

### Requirement: TLS provider features reach io-net-std alone
`rustls-ring`, `rustls-aws` and `native-tls` SHALL forward to io-net-std alone, weakly, the protocol crates declaring no TLS feature: a provider SHALL build no network host in a build without a network backend. `vendored` SHALL forward, weakly, to io-net-std and io-pimdir. pimalaya-config SHALL come with its `net` feature, the `tls` and `proxy` tables, in every build, and with `net-std`, their projection onto io-net-std, only from the network backend features. The `features` job of .github/workflows/tests.yml SHALL fail when a build of the local backends with a TLS provider (`rustls-ring,vdir`, `rustls-ring,pimdir`, `rustls-ring,vdir,pimdir`) has io-net-std, io-http, io-socks, rustls or native-tls among its normal dependencies.

### Requirement: Minimum Rust version
`rust-version` SHALL be 1.92, the family's single MSRV.

