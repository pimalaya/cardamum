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
- [ ] Git pins added: io-pim, io-pim-backends (without default features), io-pimdir; relock on the heads pushed on 2026-12-21; gates green
- [ ] Oracle: v1.0.0 against the branch, every difference explained in this folder
- [ ] Oracle: the missing cases of proposal.md, run on both

Foundation:

- [x] One `app!` catalogue, a network profile per backend (2026-12-21)
- [ ] `PimError` onto Cardamum's codes, texts and `sources`
- [ ] Oracle identical

Contract:

- [ ] contacts-and-calendars amended (proposal.md, "What the contract must gain"), checked on paper against both pimdir adapters and the calendar types
- [ ] io-pim: `collection`, `contact`, capabilities, codes
- [ ] Himalaya: its own backend list, new codes; its tests and local parity unchanged

Slice on CardDAV:

- [ ] io-webdav binding, tested on Radicale and Stalwart, and in its Google and Fastmail CI suites; its variant in io-pim-backends
- [ ] src/config/pim.rs, src/client.rs, src/session.rs; `backend-not-built` as v1
- [ ] Unified and raw CardDAV, MCP, REPL
- [ ] `account check` and `account capability` as Himalaya, pimalaya-cli pinned to git
- [ ] `card search` over `card_list`
- [ ] Discovery and secret command counted in a REPL session
- [ ] CardDAV part of the oracle
- [ ] **Stop: owner reviews**

The others, unified and raw, their part of the oracle after each:

- [ ] pimdir: account by domain, `pim` split by domain (io-maildir and io-mbox adjusted), `card_search`, queue commands kept
- [ ] vdir
- [ ] JMAP, the version digest identical to v1; contacts added to io-jmap's Fastmail suite
- [ ] Graph
- [ ] People
- [ ] src/shared/client.rs and the emptied adapters deleted

Landing:

- [ ] Gates over the CI feature sets, `cargo deny`, `cargo install --locked`, whole oracle
- [ ] delta.md, specs folded, log, changelog
- [ ] Push with the owner's grant, live suites in CI
