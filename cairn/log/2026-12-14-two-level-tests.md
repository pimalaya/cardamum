---
cairn: log
change: two-level-tests
landed: 2026-12-14
---

# Two-level tests

The family's two-level test rule (io-free cairn/changes/family-two-level-tests) applied to cardamum: unit tests in src/ drive the app's coroutines by hand, integration tests in tests/ run on real things, and production keeps no test seam. The change stays `active`: tasks 0 and 15 and questions Q3 to Q7 wait on the owner (cairn/changes/two-level-tests/tasks.md).

## What landed

- Seams removed: src/http_script.rs (whole), `App::scripted`, the `NetHost::Script` variant (src/net/host.rs now holds io-net-std's `NetHostStd` directly), the two JMAP `from_parts`, `scripted_token`, `scripted_me`, `open_carddav` and `open_msgraph` test openers, the `cfg(test)` on `SCAN_BATCH` (now a `scan_batch` field of `PimdirBackend`) and the loopback peers of the old network tests.
- Ordered orchestrations became app-owned io-free coroutines tested by hand: People (`gpeople_group_resolve`, `gpeople_card_read`, `gpeople_card_create`, `gpeople_card_update`, `gpeople_card_delete`), JMAP (`jmap_card_query`, `jmap_addressbook_held`, `jmap_card_held`, `jmap_card_create`, `jmap_card_write`), Graph (`msgraph_folder_walk`, `msgraph_contact_held`, `msgraph_contact_write`) and CardDAV (`carddav_card_update`). Their pure decisions are free functions with their own tests.
- CLI-level tests that went through a scripted host now test the function that builds the request or prints the result (`raw_url`, `raw_request`, `list_of`, `copy_receipt`, `params`, `refusal::print`).
- tests/common.rs is gone: each live suite holds a `mod common` with the helpers it uses.
- Live write tests added and compiled, never run here: Google `people_card_write`, `people_addressbook_write`, `carddav_card_write`; Microsoft `graph_card_write`, `graph_addressbook_write`.
- ALPN wiring tested per backend opening without a request: CardDAV, People, Graph.
- GUIDELINES crate-004 sweep: no `super::` and no inline-qualified macro or item path left outside a `use`, but for the three kinds listed under Decisions in the change's tasks.md.

## Counts

Unit tests: 317 to 310 with all features, 312 to 310 with default features. Live suites (ignored): google 10 to 13, microsoft 5 to 7, fastmail 4. The empty tests/common.rs binary is gone. Every other integration binary is unchanged.

## Disappeared tests

- Moved, same name: `a_401_without_auth_names_the_missing_auth` and `a_bare_http_origin_is_not_probed_over_tls` (src/account/check.rs to src/carddav/client.rs); `a_carddav_listing_prints_its_entries_on_the_first_page_only` (src/carddav/backend.rs to src/shared/client.rs); `a_single_read_prints_the_payload_as_sent` (src/gpeople/cli.rs to src/gpeople/client.rs); `an_update_sends_the_etag_the_caller_gave` (src/gpeople/cli.rs to src/gpeople/connection/update.rs); `a_copy_applied_in_part_names_both_halves` (src/jmap/cli.rs to src/jmap/contact_card/copy.rs); `a_get_prints_the_objects_as_sent` and `an_id_a_get_does_not_find_is_an_item_error` (src/jmap/cli.rs to src/jmap/raw.rs); `a_contact_write_sends_and_prints_the_json_as_written` (src/msgraph/cli.rs to src/msgraph/client.rs).
- Deleted as D rows, each with the library test that covers it: the 18 tests listed under "D covers" in cairn/changes/two-level-tests/tasks.md.

## Capabilities moved

- packaging: the requirement "Tests on two levels" added; the live suites requirement covers the throwaway writes and drops the shared tests/ module; the net module text names src/net/host.rs holding io-net-std's blocking host.
