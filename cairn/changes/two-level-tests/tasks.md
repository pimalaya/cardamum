---
cairn: tasks
change: two-level-tests
---

# Tasks

Ordered so coverage never drops: the unit tests and coroutines replacing a fake-run test land before it goes, the seams go last.

- [x] Inventory the tests against GUIDELINES tests-002 and the rulings of 2026-12-14: 212 classified (D 18, U 71, O 10, I 111, K 2; H, F, C, P, G none), 99 of them through a fake today, 220 unit tests needing no line, ten seams of 263 lines (proposal.md, revised 2026-12-14)
- [ ] 0. Owner rulings Q1 to Q8 of proposal.md; record them here. The tasks below assume the categories as classified.
- [x] 1. Baseline: `cargo test --all-features` and the default features through `nix develop --command`, `CARGO_INCREMENTAL=0`, the passed and ignored counts per binary kept for the log (static count on 2026-12-14: 319 in src/, 113 in tests/ of which 19 ignored live tests).
- [x] 2. Refusals, one unit test module per protocol, errors built as each library builds them (`WebdavClientError::Send(WebdavSendError::HttpStatus { .. })`, `GpeopleSendError::Api`, `MsgraphSendError` API errors, io-jmap method, set and problem errors): src/carddav/client.rs (`refusal_code`, `card_refusal`, `unauthenticated`), src/carddav/backend.rs (`card_write_error`, `lacks_collection`, `card_error`, `addressbook_error`, `unreadable_row`, `truncated`), src/gpeople/client.rs (`google_code`, `person_refusal`), src/gpeople/backend.rs (`card_error`, `group_error`, `held`), src/msgraph/client.rs (`refusal_code`, `refusal`, `contact_refusal`, `folder_refusal`), src/jmap/error.rs (`refusal_code`, `refusal`, `request_refusal`), src/shared/refusal.rs (`print` over each reader), src/error.rs (`version_matches`, `card_changed`), src/shared/client.rs (`first_page`).
- [x] 3. Network wiring: `App::timed` becomes `net_view(profile, timeout) -> NetView`, a unit test asserting the three deadlines are `NET_TIMEOUT`.
- [x] 4. ALPN wiring: a unit test opening a `home` CardDAV block (which sends nothing) asserting `session.layer.alpn` is the block's, empty when it names none; the same for JMAP, Graph and People where they open without a request.
- [x] 5. Extract and unit test the decisions the U rows name: CardDAV `well_known_request`, `probed_root`, `probes_well_known`, `duplicate_or` and `asks_listing`, `new_addressbook`, the entries output mapping of src/carddav/report/entries.rs, `EntryRow::from`; People `dropped_warning` (no logger), `addressbook_of`, `needs_group_read`, `holds_window`, `create_group_error`, the `raw_get` URL builder, the update etag decision; JMAP `held`, `query_window` and its stop rule, `may_create_addressbook`, `created_id`, the copy and get output mappings, `next_page`; Graph `list_params`, `holds_window`, the folder mapping, the `raw_send` request builder, the listing outputs; shared `match_page`, `update_guard`. Each new test named after the behaviour of the test it replaces and failing against a broken target first. A helper several test modules need is copied into each (ruling 5).
- [x] 6. The app-owned coroutines of the O table, each driven by hand in its file's closing `mod tests` with the scenarios the table lists, production running them through `app.run`: `GpeopleCardCreate`, `GpeopleCardWrite` (and the listing's group read per Q4), `JmapCardWrite`, `JmapCardQuery` (with `needs_book_check`, `unknown_book`), `JmapCardCreate` (with `create_refusal`), `MsgraphContactWrite` (with `holds`), `MsgraphFolderWalk`, `CarddavCardUpdate`. Behaviour unchanged; the spec gains nothing user-visible.
- [x] 7. Delete the 18 D tests, each named in the log beside the test covering it, once Q1 is ruled.
- [x] 8. Delete the 71 U and 10 O fake-run tests their replacements cover, with the per-module `Script` helpers and the loopback peers of src/net.rs (233-338) and src/account/check.rs (534-591, 616-642).
- [x] 9. Remove the seams: `CarddavClient::from_parts`, `GpeopleClient::scripted_token`, `JmapClient::from_parts` and its `cfg(test)` imports, `MsgraphClient::scripted_me`, `AddressbookClient::open_msgraph` and `open_carddav`, `App::scripted`, src/http_script.rs and its `mod` line in src/main.rs, then src/net/host.rs whole with `app!` naming `io_net_std` (Q3). `grep -rn 'cfg(test)\|cfg(all(test\|cfg(not(test' src` lists test modules only.
- [x] 10. src/pimdir/backend.rs: `SCAN_BATCH` a field of `PimdirBackend` set by `new`, the multi-batch test building the backend with 7.
- [ ] 11. tests/: tests/common.rs per Q2; tests/docs.rs lints per Q6; the extra test modules per Q7.
- [ ] 12. Integration gaps (ruling 8), binary-driven, ignored unless asked, CI-only for accounts: a credentialed Fastmail suite (JMAP and CardDAV, reads and writes on a throwaway address book); write tests on Google (People groups and cards, CardDAV cards in `default`) and Microsoft (folders and contacts); a Radicale container job (CardDAV writes, 412, discovery, `home` block check) and Stalwart's CardDAV and JMAP for Contacts if it serves them; a 3proxy container in front of Radicale for the proxy table; a TLS case (a real TLS peer with a test CA). No secret printed, never Posteo.
- [x] 13. Spec: cairn/spec/packaging.md (the network catalogue over io-net-std's module directly, the live suites gaining writes and the container jobs, and a requirement that tests follow GUIDELINES tests-002: unit tests in src/ without network, integration in tests/ against real implementations, no test code in production), in a delta.md folded at landing.
- [x] 14. Gates: `cargo fmt --check`; `cargo clippy --all-targets --all-features -- -D warnings` and on the sets of the `features` job; `cargo test --all-features` and default features, counts per binary before and after, every test gone named with its reason; `cargo deny check`; cairn/verify.sh.
- [ ] 15. Log cairn/log/YYYY-MM-DD-two-level-tests.md, status `landed`, the folder moved to changes/archive/.

## Done on 2026-12-14

Tasks 1 to 10, 13 and 14 are done. Task 4: CardDAV, People and Graph open without a request and test their ALPN wiring; JMAP reads its session as it opens, so its wiring is left untested. Task 11: tests/common.rs is copied into each live suite and deleted (Q2, answered by the apps brief); the README lints (Q6) and the extra test modules (Q7) stay as they are. Task 12: Google (People cards and groups, CardDAV cards in `default`) and Microsoft (contacts and folders) write tests added in the `credentialed` modules, compiled, never run here; the rest is left (see below). Task 0 and task 15 stay with the owner: the change stays `active`.

## Decisions

- Q1 (D rows leaning on library tests): answered by the execute brief's addendum: each cover was checked to exist by name in the library's working tree on 2026-12-14, the row deleted, the pair listed under "D covers".
- Q2 (tests/common.rs): answered by the apps brief: each suite holds a `mod common` with the helpers it uses, tests/common.rs is gone.
- Q3 (src/net/host.rs): kept as a forwarding module; the `NetHost` enum is gone, `NetModule` holds io-net-std's `NetHostStd` directly. Removing the file whole stays the owner's.
- `SCAN_BATCH`: a `scan_batch` field of `PimdirBackend`, the constant 500 set by `new`, the test store setting 7.
- GUIDELINES crate-004 sweep: every `super::` became a `crate::` path and every inline-qualified item path outside a `use` became an import of the bare name (feature-gated with its item), a name clash solved by importing the parent module (`error::Error` beside anyhow's `Error`, `fmt::Display`). Three kinds stay qualified: `crate::net::host` in the `app!` invocation of src/net.rs (the macro expands it inside nested modules, so it must be absolute), the four `refusal_code` readers of `typed_code` in src/error.rs (one name in four modules: `carddav::client::refusal_code` and the like, their crate modules imported), and `pimalaya_cli::error::ItemError` in src/error.rs (the alias `ItemError` takes its name, and `error` names core's module there).
- Coroutine names: `GpeopleCardWrite` is `gpeople_card_read`, `gpeople_card_update` and `gpeople_card_delete` over `gpeople_group_resolve`; `GpeopleCardCreate` is `gpeople_card_create`; `JmapCardWrite` is `jmap_card_write` (update, or destroy when it takes no vCard) over `jmap_card_held`; `JmapCardQuery` and `JmapCardCreate` are `jmap_card_query` and `jmap_card_create` over `jmap_addressbook_held`; `MsgraphContactWrite` is `msgraph_contact_write` over `msgraph_contact_held`; `MsgraphFolderWalk` is `msgraph_folder_walk`; `CarddavCardUpdate` is `carddav_card_update`.
- The JMAP coroutines run inside `JmapClientState::run`, their anyhow result wrapped in an `Ok` so the state's dropped Event Sources are still closed first.
- TLS gap: left. A real TLS peer needs rustls as a dev-dependency and a test CA (rcgen, absent from the lock, or committed key fixtures): either changes Cargo.lock, which this change does not touch.

## D covers

- `a_redirect_comes_back_unfollowed` (src/net.rs): io-http tests/layer.rs `redirect_comes_back_as_its_response`.
- `a_redirect_is_decided_as_the_coroutine_proposes` (src/net.rs): io-http tests/layer.rs `redirect_decide_answered_with_the_proposal`.
- `a_silent_tls_peer_fails_the_connect_at_the_read_deadline` (src/net.rs): io-net-std tests/net.rs `a_silent_tls_server_fails_the_connect_within_the_deadline`.
- `a_silent_peer_fails_the_read_at_the_read_deadline` (src/net.rs): io-net-std tests/net.rs `a_silent_peer_times_the_read_out`, src/lib.rs `a_read_asking_none_times_out_under_the_read_deadline`.
- `a_peer_not_reading_fails_a_write_at_the_read_deadline` (src/net.rs): io-net-std tests/net.rs `a_peer_not_reading_fails_a_large_write_within_the_deadline`.
- `the_layer_offers_the_configured_alpn_protocols_alone` (src/net.rs): io-http src/layer.rs `endpoint_is_tcp_for_http_and_tls_offering_the_alpn_for_https`, io-net-std tests/net.rs `implicit_tls_negotiates_the_asked_alpn`; cardamum's wiring by `a_home_block_offers_its_alpn_protocols_alone`.
- `the_home_propfind_is_resent_after_the_server_closed_the_connection` (src/carddav/client.rs) and `a_raw_report_is_resent_after_the_server_closed_the_connection` (src/carddav/report/raw.rs): io-http src/layer.rs `after_error_resends_a_safe_request_lost_with_a_reused_connection`, tests/layer.rs `reused_connection_lost_before_the_response_is_retried`, io-webdav src/client.rs `a_coroutine_the_caller_runs_goes_through_the_session`.
- `a_carddav_listing_keeps_the_whole_card` (src/carddav/backend.rs): io-webdav tests/rfc6352.rs `a_card_keeps_its_address_data_whole`.
- `a_created_addressbook_prints_the_id_its_listing_shows` (src/carddav/backend.rs): io-webdav src/rfc4918.rs `a_relative_collection_id_is_percent_encoded`, `a_listed_segment_is_decoded_when_its_encoding_gives_it_back`.
- `a_card_write_lost_with_its_connection_is_not_sent_again` (src/carddav/backend.rs): io-http src/layer.rs `after_error_fails_a_write_lost_with_a_reused_connection`, src/coroutine.rs `http_send_error_finds_a_failure_never_a_refusal`.
- `an_addressbook_is_enumerated_through_a_report` (src/carddav/propfind.rs): io-webdav tests/rfc6352.rs `enum_cards_returns_etag_only_references`, `list_addressbooks_maps_addressbook_collections_only`.
- `a_card_that_is_not_utf8_reads_as_base64` (src/carddav/get.rs): src/shared/card/read.rs, test of the same name.
- `a_refused_credential_fails_a_home_check_as_a_server_one` (src/account/check.rs): tests/google.rs and tests/fastmail.rs `anonymous::carddav_account_check_refused`, and the unit test of `refusal_code`.
- `an_update_keeps_what_the_vcard_cannot_show` (src/gpeople/backend.rs): io-gpeople src/v1/rest/people/vcard/tests.rs `changed_fields_shrinks_to_the_edit`, `a_field_outside_the_mask_is_left_alone`, `an_update_keeps_the_client_data_of_others`.
- `a_next_link_off_the_graph_origin_is_refused_unsent` (src/msgraph/backend.rs) and `a_page_token_off_the_graph_origin_is_refused_unsent` (src/msgraph/cli.rs): io-msgraph tests/coroutines.rs `rejects_a_link_off_the_graph_origin`.
- `a_read_lost_with_its_connection_is_sent_again` (src/msgraph/client.rs): io-http src/layer.rs `after_error_resends_a_safe_request_lost_with_a_reused_connection`.

## Left for the owner

- Q4: People's `list_cards` reads the group through `resolve_group` (`gpeople_group_resolve` on `app.run`) before its page loop, which stays a method; no coroutine test drives the listing.
- Q5: the `client.disconnect()` before the composer, and each Graph folder command's routing through `folder_refusal` (the function itself is tested).
- Q6, Q7 as written in the proposal.
- Q8 (the U-versus-F convention): applied as written.
- Gaps: a credentialed Fastmail suite (no CI job nor secret), the Radicale, Stalwart and 3proxy container jobs (no container suite exists), the TLS case (see Decisions), the People listing scenario (Q4).
