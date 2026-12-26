---
cairn: change
id: on-endpoints
status: active
created: 2026-12-21
---

# Cardamum on io-pim's endpoints

Second version, 2026-12-21, after five reviews (Cardamum's code, Calendula's code, the contract, v1 compatibility, order and scope). What they changed is at the end.

## Goal

Cardamum at the level Himalaya reached on 2026-12-21 (owner, same day):

- the same structure: endpoints, two clients in one session, no hand-written client per protocol;
- compatible with v1.0.0, compared with the git tag itself, never with master nor the head of a branch;
- every library pinned to git and locked, `cargo install --locked` working from the branch;
- CI green, the live suites of Google, Microsoft and Fastmail included.

Calendula follows (calendula cairn/changes/on-endpoints). The family plan is io-pim cairn/changes/the-family-on-endpoints, the contract io-pim cairn/changes/contacts-and-calendars.

## Target

- One `app!` catalogue in place of three (src/boot.rs, src/net.rs, src/vdir/app.rs), with one network profile per backend.
- src/config/pim.rs translates an account's blocks by hand into io-pim-backends' `Backend`.
- src/client.rs and src/session.rs hold two clients, one for the unified commands and one for the raw ones. A raw line of the REPL stops reconnecting and running the secret command again.
- src/error/ maps a `PimError` onto Cardamum's codes, texts and `sources`.
- Gone: src/shared/client.rs, and in each protocol what the binding now does.
- Kept: commands, outputs, the composer, the query parsing, the card search over a listing, the queue commands.

## One backend per account

The unified client holds the one backend `auto` or `--backend` picks, in the order of v1.0.0 (vdir, pimdir, CardDAV, JMAP, Graph, People). The raw client and `account check` hold them all.

R1 ruled the opposite, a capability running on the first backend serving it, as Himalaya. Three of the five reviews found, each on its own, that it breaks v1 here:

- With pimdir then CardDAV, `addressbook create` would run on the server and print a server id, and the next `card add -k <id>` would look for it in the store. v1's help promises that "the reported id is the one later commands address the addressbook by".
- With vdir then pimdir, `card search` would leave the vdir for the store, whose ids `card read` does not find in the vdir.
- Both follow from every backend serving the listing: apart from create and search, nothing ever falls through, so the rule gains almost nothing.

It costs no layer of its own: Himalaya's `AccountBackends::of(config, filter)` (src/config/pim.rs) already builds the backends a filter allows, so the unified client passes it the kind picked in place of none. The owner accepts no reimplementation of a backend for this (2026-12-21): if the slice shows more than that choice is needed, R1 applies and the break is accepted.

Mail differs: sending has no backend of its own on IMAP, so falling through to SMTP is what makes an account work.

When the first configured backend is not compiled in, the command fails `backend-not-built` as in v1, and `account check` reports it as a failed row. Himalaya skips it in both places: that part is not copied.

## Card search

`card search` stays in Cardamum (S1, accepted 2026-12-21; a better home may be looked for later).

- pimdir answers from its index, through `card_search` of io-pim, the query passed as written: io-pim takes no query type, since io-pimdir depends on io-pim. Cardamum parses it first, to draw a refusal, with the same io-pimdir parser.
- Any other backend is searched by src/shared/card/search.rs as today, over `card_list`: the match needs every card in scope at once (`person:` hits a card sharing an address with another hit).
- `account capability` keeps printing `partial` there: Cardamum adds that row.

## What the contract must gain

To write into contacts-and-calendars before the first binding. Items marked C come from the calendar review and are settled now, the `collection` types being shared:

- `PimCollectionCreated`: the id the backend assigned.
- The search output: items, next page token, `complete`, errors; the page number and the token in its params.
- `PimItems`: the id of an error optional; `more` counts places, an unreadable item holding one; the errors of a whole collection on the first page alone.
- `PimItemAdded` and `PimItemUpdated`: what the backend left out or kept (People's properties too long, C: the lines Google and Graph cannot hold), as data, the application wording the warning.
- C: the update takes the contents its version was read with, which Graph needs to tell its own late change of a `changeKey` from a conflict.
- C: an item may carry the store's summary instead of contents.
- The JMAP version is the BLAKE3 digest v1 prints, computed by the binding, so a saved `--if-match` still holds.
- `Unsupported` before any I/O is false today: an endpoint opens its session first. Either `PimRun` checks the support after routing, or the scenario is reworded.
- `pim_unserved!` is not needed for the enum to build: it leaves the critical path. The traits are never gated in io-pim; a binding gates its own implementation and rows.

In the libraries:

- **io-pimdir** resolves the account of a session among the mail accounts alone. It must take the domain of the capability called, or a store with two mail accounts and one of contacts, fine in v1, fails as ambiguous. Its `pim` feature is split by domain; io-maildir and io-mbox then ask for `mail`.
- **Himalaya** matches `BackendKind` and `PimErrorCode` with no wildcard and lists `BackendKind::ALL` in its `--backend`: a new variant breaks its build and would show `carddav` in its help. It gets a list of its own and a commit of its own, before its next relock.

## Method

1. **The oracle first.** cairn/changes/archive/coroutine-v2/oracle already compares two Cardamum binaries: 306 cases on Radicale, Stalwart, an HTTPS responder for Graph and People, vdir, pimdir, the proxy, the REPL and MCP. It ran on 2026-12-07 against cf6a264, not the tag, and not since the app catalogue and the split of io-free. It is run with the binary of the tag v1.0.0 against the current branch before any code moves.
2. **The foundation.** The single catalogue comes before any binding: an endpoint needs a process module, which the network catalogue lacks. Then the profiles and the error mapping. Nothing visible changes, the oracle says so.
3. **One full slice on CardDAV**: contract, binding, both clients, session, unified and raw commands, `account check`, REPL. **Stop for the owner's review.** In Himalaya the session and the secrets were what was redone most, so they are reviewed here and not at the end.
4. **The other backends**, one at a time: pimdir (the most likely to move the contract), vdir, JMAP, Graph, People. Its part of the oracle after each, the whole at the slice and at landing.

No hybrid client: the final one is written once. Until its backend has moved, a backend is out of the feature sets the branch builds, which the cargo features already allow. The branch is not pushed in that state.

## Parity

What the oracle lacks and gains before the slice:

- text output, most cases being `--json` alone; stderr, captured but never compared;
- the values it hides (entity tags, order): an etag listed equals the one read and is accepted by `--if-match`, and the order is checked by itself;
- the requests sent to CardDAV and JMAP, through a logging proxy: methods, `If-Match`, count; the state left on the server, read with curl;
- every ordered pair of backends in one account;
- how many times the secret command runs in one session, the composer's disconnection included;
- a reused connection the server dropped.

Rules: binaries and results on disk and not in /tmp; ports under 32768; a pause between connections to Stalwart; a case that connected on neither side counts as not run. `GIT_DESCRIBE` and `GIT_REV` are set on both sides.

The tests of the tag stay as they are: an edit to a non-live file of tests/ is a visible change and needs a ruling, but for the changes listed below. The feature sets `rustls-ring,vdir` and `rustls-ring,carddav` run after each backend, as they alone hold the tests on builds leaving a backend out. Unit tests move with their code.

What local servers cannot show: iCloud ignoring `If-Match` on a delete, Fastmail refusing a create, throttling, the real ids of Graph and Google. tests/fastmail.rs only holds refusals of a wrong token; Fastmail with a real account is tested in the libraries, which the owner finds enough (2026-12-21): CardDAV and CalDAV in io-webdav, but mail alone in io-jmap. The contacts binding adds its case to io-jmap's Fastmail suite, whose token may need the contacts scope.

## Expected visible changes

- The details of `account capability` cut to 50 characters (C3).
- In a build leaving backends out, `--help` and `account capability` show the compiled ones alone (R5). One test of the tag, `a_unified_leaf_help_names_the_backends_serving_it`, changes with it. The default build lists the same backends, its `--help` details shortened as those of `account capability` (`card delete`, `addressbook create`).
- A REPL runs a secret command and connects less often.
- `account capability` names `backends`, a list, in place of `backend`, and `account check` prints an event per backend before its result, as Himalaya (owner, 2026-12-21). The tests of the tag reading them (capability.rs, account.rs, mcp.rs, exit.rs) follow; the changelog marks both as Himalaya's does. If Himalaya reverts one, so does Cardamum.

Any other difference is a defect of the move.

## Kept, easy to lose

- `PartialOutcome` keeps the client open; Himalaya drops it on any error, so one unreadable card would cost a reconnection.
- The composer closes the session and not the secrets.
- The refusal of a CardDAV 401 without `auth`, worded from the error of io-webdav, which a `PimError` hides: the binding words it.
- The ids refused before connecting; the duplicate checked on pimdir before the capability; the probes of `account check` (a `PROPFIND` on `home`, a listing for Graph and People, the producer of pimdir), an open session proving none of them.
- MCP lists its tools from the backend picked.
- What the raw commands take from the adapters: `status` and the queue in pimdir, the name checks of vdir, the refusals and checks of CardDAV, the paging of Graph and People. It moves to the raw modules and is not deleted.

## Rulings, 2026-12-21

- **S1.** Card search stays in the application.
- **S2.** One backend per account for the unified commands, as v1, on the condition that no backend is reimplemented for it: it is the filter Himalaya has.
- **S3.** `account check` and `account capability` as Himalaya.
- **S4.** No Fastmail account in the CI of the applications: the libraries test it, io-jmap gaining contacts.

## Risks

- **A refused call closes its session** in io-pim: with a CardDAV `server`, each refused `If-Match` may repeat the discovery in a REPL. Counted at the slice.
- **The contract** costs every binding when it moves: pimdir comes second for that reason.
- **two-level-tests**, still open, rewrites tests this change relies on: resumed after.

## What the reviews changed

The catalogue, the session and the raw commands went from last to first; the hybrid client is gone; the routing went back to v1; the existing oracle replaces a new harness; the contract gained the list above; Himalaya's own edit and the missing git pins are written down.

## The run of 2026-12-21

Owner's GO on 2026-12-21, with three changes: the whole plan runs without stopping for a review after the first slice (a reviewer that did not write the code and the oracle against v1.0.0 stand in for it, at every slice); Cargo.toml reads the family by local path meanwhile, so `cargo install --locked`, the CI and the live suites wait for the git pins; commits are local and unsigned, nothing is pushed.
