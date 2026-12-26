# Contributing guide

Thank you for investing your time in contributing to Cardamum.

Whether you are a human or an AI agent, read these in order before touching the code:

1. the [Pimalaya README](https://github.com/pimalaya) for what the project is and how its repositories stack;
2. the [Pimalaya CONTRIBUTING](https://github.com/pimalaya/.github/blob/master/CONTRIBUTING.md) guide, which chains to the shared architecture and guidelines;
3. the inline header documentation, starting with src/main.rs: it is the architecture document of this crate;
4. the cairn/ folder, which follows [Cairn](https://github.com/pimalaya/cairn): spec/ is current truth, changes/ holds in-flight proposals (landed ones move to changes/archive/), and log/ is the dated history; `sh cairn/verify.sh` checks the structure.

Everything below documents only what differs from the Pimalaya standards.

## Where changes belong

Cardamum owns no protocol code. It aggregates the backends, renders the results and reads the configuration, and everything on the wire belongs to the crate that speaks that protocol: [io-webdav](https://github.com/pimalaya/io-webdav) for CardDAV, [io-jmap](https://github.com/pimalaya/io-jmap), [io-msgraph](https://github.com/pimalaya/io-msgraph), [io-gpeople](https://github.com/pimalaya/io-gpeople), [io-vdir](https://github.com/pimalaya/io-vdir) and [io-pimdir](https://github.com/pimalaya/io-pimdir).

The cross-backend layer is owned here rather than by an aggregator crate: the shared types live in src/shared, and the backends are the io-pim bindings of the protocol crates, which src/config/pim.rs builds from the configuration. A verb some backends serve with the same result joins the unified API, each binding declaring its level (`full`, `partial`, `server` or `none`), read by src/capability.rs; a concept only one protocol has, or one whose result differs, belongs to that protocol's command family.

The pimdir derivations (link id, summary, sort key, content hash) are io-pimdir's own and never reimplemented here: Neverest writes into the same store through the same crate, and a card staged by cardamum has to link and summarize exactly as one arriving through a sync.

## Feature matrix

Each backend sits behind its own cargo feature, and a network backend needs a TLS provider. The default set is every backend, `rustls-ring` and `vendored`.

| Feature       | What it pulls in                                                       |
|---------------|------------------------------------------------------------------------|
| `carddav`     | io-webdav (`client`, `pim`) on the app catalogue: the CardDAV backend  |
| `jmap`        | io-jmap (`client`, `pim`) on the app catalogue: the JMAP backend       |
| `msgraph`     | io-msgraph (`client`, `pim`) on the app catalogue: the Graph API       |
| `gpeople`     | io-gpeople (`client`, `pim`) on the app catalogue: the People API      |
| `vdir`        | io-vdir (`client`, `pim`) on the app catalogue: the vdir home          |
| `pimdir`      | io-pimdir (`client`, `pim`): the pimdir store, its own blocking client |
| `rustls-ring` | the default TLS provider, on io-net-std alone                          |
| `rustls-aws`  | Rustls with the aws-lc crypto provider, on io-net-std alone            |
| `native-tls`  | the platform TLS stack, on io-net-std alone                            |
| `vendored`    | SQLite and OpenSSL built from source rather than linked                |

A unified command runs on the backend's io-pim binding, a raw one on its library's own commands (`app.carddav_card_list(session, ..)`), both on an io-free catalogue declared with `app!` over the std host crate of each domain ([pimalaya/io-net-std](https://github.com/pimalaya/io-net-std) and its siblings io-env-std, io-fs-std, io-process-std and io-random-std): src/app.rs declares the one catalogue, on which the backends, the configuration loading and the secret commands run, its net module, which decides each connection's proxy and TLS, coming with a network feature and its random module with `carddav` and `vdir`. A client (src/client.rs) runs every backend of its account on one `App`, each network one connecting with a profile of its own (src/config/pim.rs, src/config/net.rs). The protocol crates take their `client` and `pim` features.

The unified client is fully cfg-gated, so a change touching a feature gate or an import is checked against the feature matrix before it lands, the default build hiding what a single-backend build breaks. The CI `features` job runs clippy over every set, each backend alone included; locally:

```sh
cargo clippy --all-targets --no-default-features --features rustls-ring -- -D warnings
cargo clippy --all-targets --no-default-features --features rustls-ring,carddav -- -D warnings
cargo clippy --all-targets --no-default-features --features rustls-ring,pimdir -- -D warnings
```

## Testing against a real server

Providers disagree on what they advertise and on what they then honour. The live suites (tests/google.rs, tests/microsoft.rs, tests/fastmail.rs) run in CI weekly, Mondays at 03:00 UTC, and by hand with `gh workflow run tests.yml`, never on a push: a push storm would burn the providers' quotas.

A release runs them by hand on the commit it tags. Locally, `cargo test --test google -- --ignored anonymous::` touches no account, `credentialed::` reads the test accounts and needs their secrets.

A backend change beyond them is verified by hand against a real account, `cardamum account check -a <account>` first. The reports live in [cairn/spec/testing](./cairn/spec/testing), one file per provider: never paste a secret into one.
