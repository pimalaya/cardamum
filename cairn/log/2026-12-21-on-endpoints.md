---
cairn: log
change: on-endpoints
landed: 2026-12-21
---

# Every backend on io-pim's endpoints

Cardamum runs its unified and raw commands on io-pim's endpoints over the backends of io-pim-backends, as Himalaya does (io-pim cairn/changes/the-family-on-endpoints). CardDAV came first, in e3950af "refactor: run CardDAV on io-pim's endpoints"; vdir, pimdir, JMAP, Microsoft Graph and Google People followed. The protocol logic of the six adapters lives in the libraries; src went from 31859 lines at v1.0.0 to about 25900.

## What landed

- Configuration: src/config/pim.rs translates each block by hand into the binding of its library. A block that cannot be translated keeps its place and fails the commands reaching it, once its secret is resolved, as v1 did.
- Clients: src/client.rs holds one App and the backends of an account as endpoints. src/session.rs keeps two of them, the unified one on the backend picked and the raw one on every backend, with the account and the secrets. A failed command forgets the account, the secrets and the raw client, a partial outcome of a unified command keeping everything.
- Unified commands: src/shared/run.rs calls io-pim's `PimRun` and converts its types; src/error/pim.rs maps its codes, src/error/note.rs its notes. `card search` stays here over `CardList`, but on pimdir, which answers from its index through `CardSearch`.
- Raw commands: each src/<proto>/client.rs is a view on the App and the session of the endpoint, on which the command calls the library's own.
- `account check` prints an event per backend and `account capability` names `backends`, both through pimalaya-cli.
- Removed: src/shared/client.rs, the backend.rs of the six protocols, src/jmap/project.rs and the direct dependencies they needed. The cfg `bindings` joins `network` in build.rs.

## Decisions

- The configuration is read again after a failure and not while everything succeeds. Reading it at each raw line, as v1 did, would run the secret commands and connect as often as v1.
- A property too long for Microsoft Graph, which the binding reports and v1 did not, goes to the log at debug.
- A raw command on CardDAV, Graph or People takes its code from its binding (`CarddavPimConfig::error_code`, `MsgraphPimConfig::error_code`, `GpeoplePimConfig::error_code`), the same as v1's: src/msgraph/client.rs and src/gpeople/client.rs hold no table of their own. A JMAP SetError takes its from `JmapPimConfig::set_error_code`, src/jmap/error.rs keeping the code of a `notFound` and the prose the raw commands print.

## Checks

- clippy `--all-targets -D warnings` and the tests on the eleven sets of the `features` job: 337 tests by default and with all features (249 unit, 88 integration), 83 with `rustls-ring` alone, 112 with `native-tls,jmap`, 254 with `vdir,pimdir`, then 132 (carddav), 112 (jmap), 104 (msgraph), 98 (gpeople), 162 (vdir) and 178 (pimdir). The builds of the local backends carry no network crate, `cargo doc` is clean under `-D warnings`.
- Tests of the tag changed with the outputs: two of tests/account.rs, and tests/capability.rs, tests/mcp.rs and tests/exit.rs. `writes_are_listed_under_their_flag_alone` (src/mcp.rs) failed at v1.0.0 already in a build without a backend, which has no `card_search`: the name is now expected in the other builds alone.
- The oracle against v1.0.0, its 19 legs, raw writes added to `dropped` and `lost`: 3607 cases, 695 differences, all explained in its expected.txt, the same on two runs. 129 were the branch's before this change (io-free, see the changelog). Of this one: 518 cases where the rulings on `account check`, `account capability` and the details are the only difference, 28 of help pages, schemas and MCP tool lists saying the same (of the tools, `account_capability` alone), and 32 lists of requests where a REPL opens less often, every other request unchanged.
- Openings in a REPL, v1.0.0 then now: six raw commands run the secret 6 times then once; the mixed session of the `secrets` leg, a composer included, 9 then 7 on Radicale, 7 then 5 on Stalwart (CardDAV and JMAP), 6 then 5 on Graph and People.
- `cargo deny check` fails on RUSTSEC-2026-0543, chrono being unmaintained: io-pim, io-pimdir, io-jmap and io-msgraph bring it, v1.0.0 had none.
- Nothing ran against a real account or a provider.

## Left open

- The git pins of the family, which Cargo.toml patches by path, the push and the live suites, waiting on the owner's grant.
- The first run of io-jmap's `fastmail_contacts`, by its CI.

Capabilities moved: [backends](../spec/backends.md) (the contract in place of the adapters, "A session keeps its connections and drops them on a failure" added), [commands](../spec/commands.md) (`account check`, `account capability`, the dispatch), [config](../spec/config.md) (one memo per session), [packaging](../spec/packaging.md) (features, the one catalogue, the tests), [projection](../spec/projection.md) and [repl](../spec/repl.md). The visible changes are in the change's delta.md.
