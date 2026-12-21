---
cairn: tasks
change: on-endpoints
---

Rulings:

- [x] S1: search stays in the application (2026-12-21)
- [x] Plan reviewed from five angles, findings folded (2026-12-21)
- [x] S2 one backend per account by Himalaya's filter, S3 outputs as Himalaya, S4 Fastmail tested in the libraries (2026-12-21)

Reference:

- [x] v1.0.0 built from its tag, kept on disk (2026-12-21)
- [x] Git pins added: io-pim, io-pim-backends (without default features), io-pimdir; relocked on the heads pushed on 2026-12-21, gates green (2026-12-21)
- [x] Oracle: v1.0.0 against the branch, every difference explained in the oracle's expected.txt, in the changelog and in delta.md (2026-12-21)
- [x] Oracle: the missing cases of proposal.md, run on both (2026-12-21)

Foundation:

- [x] One `app!` catalogue, a network profile per backend (2026-12-21)
- [x] `PimError` onto Cardamum's codes, texts and `sources` (2026-12-21)
- [x] Oracle identical, but the differences the changelog lists (2026-12-21)

Contract:

- [ ] contacts-and-calendars amended (proposal.md, "What the contract must gain"), checked on paper against both pimdir adapters and the calendar types
- [x] io-pim: `collection`, `contact`, capabilities, codes (2026-12-21)
- [x] Himalaya: its own backend list, new codes; its tests and local parity unchanged (2026-12-21)

Slice on CardDAV:

- [ ] io-webdav binding, tested on Radicale and Stalwart, and in its Google and Fastmail CI suites; its variant in io-pim-backends. The CI suites of the providers wait for the push
- [x] src/config/pim.rs, src/client.rs, src/session.rs; `backend-not-built` as v1 (2026-12-21)
- [x] Unified and raw CardDAV, MCP, REPL (2026-12-21)
- [x] `account check` and `account capability` as Himalaya, pimalaya-cli pinned to git (2026-12-21)
- [x] `card search` over `card_list` (2026-12-21)
- [x] Discovery and secret command counted in a REPL session (2026-12-21)
- [x] CardDAV part of the oracle (2026-12-21)
- [ ] **Stop: owner reviews**

The others, unified and raw, their part of the oracle after each:

- [x] pimdir: account by domain, `pim` split by domain (io-maildir and io-mbox adjusted), `card_search`, queue commands kept (2026-12-21)
- [x] vdir (2026-12-21)
- [x] JMAP, the version digest identical to v1; contacts added to io-jmap's Fastmail suite, `fastmail_contacts` in its tests/pim.rs, skipped in CI on 2026-12-21: the token does not reach the contacts (2026-12-21)
- [x] Graph (2026-12-21)
- [x] People (2026-12-21)
- [x] src/shared/client.rs and the emptied adapters deleted (2026-12-21)

Landing:

- [x] Gates over the CI feature sets, whole oracle, `cargo deny check` (RUSTSEC-2026-0543, chrono unmaintained, accepted in deny.toml), `cargo install --locked` (2026-12-21)
- [x] delta.md, specs folded, log, changelog (2026-12-21)
- [x] Pushed, CI green; live suites green on Graph and People (2026-12-21)
- [ ] Live contacts on Fastmail, once `FASTMAIL_API_TOKEN` reaches them
