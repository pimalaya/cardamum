---
cairn: change
id: two-level-tests
status: active
created: 2026-12-14
---

# Two-level tests

## Why

GUIDELINES tests-002 (/home/soywod/code/pimalaya/.github/GUIDELINES.md, section tests, uncommitted there, current truth) and the owner's rulings 1 to 9 of 2026-12-14 (/home/soywod/code/pimalaya/io-free/cairn/changes/family-two-level-tests/proposal.md): a crate tests on two levels. Unit tests live in src/, touch no network and drive a coroutine by hand. Integration tests live in tests/ and run production code through the public interface (cardamum's binary) against real implementations: the test accounts (Google pimalaya.org, Microsoft, Fastmail; never Posteo), a real server in a local container (Stalwart, Radicale, maddy, 3proxy), the operating system (a tempdir, the binary on local files, a loopback socket to a real peer). A hand-written peer or a scripted network is a fake and goes. Production code holds no test code. An orchestration whose command order matters becomes an app-owned io-free coroutine unit tested by hand (ruling 6). In an application a helper several test modules need is copied into each (ruling 5). Integration gaps are filled (ruling 8).

Cardamum runs its CardDAV, JMAP, Graph and People backends in tests through a scripted network of its own (src/http_script.rs `Script`, swapped into the catalogue's net module under `cfg(test)`), a test constructor per client, two test-only openers on the unified client, and seven tests talking to hand-written peers on loopback sockets. This change is the inventory of those tests and seams, read on 2026-12-14 at 6a6be56 (branch `coroutine-v2`, Cargo.lock relocked and uncommitted), revised the same day under rulings 2, 5, 6, 8 and 9 and the correction on hand drivers. Nothing is changed yet.

## How the inventory was taken

- A static count of the `#[test]` attributes, every cfg included: 432, 319 in src/ and 113 in tests/ (19 of them ignored live tests).
- Every helper was read before classifying. src/http_script.rs `Script` is a net module host plugged into the `app!` catalogue (src/net/host.rs `NetHost::Script`, reached through `App::scripted`): a fake under ruling 2, not a hand driver. The listeners of src/net.rs and src/account/check.rs are hand-written peers on loopback sockets: fakes. tests/ holds no fake and no hand driver: tests/common.rs builds configurations and runs the binary for the live suites; tests/carddav_id.rs points a block at 127.0.0.1:9, where the operating system refuses the connection (no peer of the test answers).
- A D line names the covering library test as it stands in the local checkouts on 2026-12-14 (io-http, io-net-std, io-webdav, io-msgraph, io-gpeople, io-jmap; names rechecked with grep that day).

## Summary

The letter is the destination. The Via column says how the test runs today: `fake: Script` (src/http_script.rs through `App::scripted` and a client's test constructor), `fake: loopback peer` (a listener of the test module answering by hand), `-` (nothing), or the real thing it reaches.

| Category | src/ | tests/ | Total |
| --- | --- | --- | --- |
| D, duplicate | 18 | 0 | 18 |
| U, unit | 71 | 0 | 71 |
| H, hand driver in tests/ | 0 | 0 | 0 |
| F, fake to rewrite or delete | 0 | 0 | 0 |
| C, coroutine by hand | 0 | 0 | 0 |
| O, orchestration | 10 | 0 | 10 |
| P, policy | 0 | 0 | 0 |
| G, global instrument | 0 | 0 | 0 |
| I, integration | 0 | 111 | 111 |
| K, keep otherwise | 0 | 2 | 2 |
| Classified | 99 | 113 | 212 |

Rows through a fake today: 99, all in src/ (92 `fake: Script`, 7 `fake: loopback peer`). None in tests/.

The other 220 tests of src/ touch no network and no fake: about 150 pure ones in memory, about 70 on temporary local stores (pimdir stores in src/pimdir/backend.rs and src/pimdir/index.rs, vdir homes, configuration files, the composer seed file). They are unit tests under ruling 1 and need no line.

- F is empty: every fake test splits into a library behaviour (D), a decision of cardamum a pure function carries (U), or a sequence of requests cardamum writes itself (O). None tests a protocol exchange with nothing of cardamum's in it.
- C is empty: the old C rows (People's create, Graph's folder walk) are orchestrations of cardamum's own and moved to O, with the read-then-write rows whose test asserts the request sequence (no write after a refused guard, a listing after a refused create).
- P is empty on purpose: reopening a closed connection, resending a lost safe request and never resending a lost write are io-http's `HttpLayer` policy, and the deadlines are io-net-std's, so the cardamum tests of those behaviours are D. Cardamum's own share is the wiring: `App::timed` setting the three deadlines, the block's `alpn` reaching `session.layer.alpn`. Both become unit tests of pure functions (tasks).
- G is empty: src/gpeople/backend.rs `a_create_warns_of_the_properties_too_long_to_store` installs a capturing `log::set_logger` inside the unit binary today, against ruling 9. Its rewrite (U, a pure `dropped_warning`) drops the logger, so it needs no binary of its own.
- I: 19 live tests on the accounts (old L) and 92 binary runs on local files (old B); K: the two README lints of tests/docs.rs, which run no production code.

## Test code in production files (seams)

| Seam | File and lines | Lines | What removing it needs |
| --- | --- | --- | --- |
| The scripted network `Script`, `Requests`, `Endpoints`, `response` | src/http_script.rs 1-152 | 152 | every test using it rewritten or deleted (the 92 `fake: Script` rows) |
| `mod http_script` under `cfg(all(test, any(...)))` | src/main.rs 91-100 | 10 | the file above gone |
| `NetHost::Script`, its `serve` and `front` arms, the `Script` import | src/net/host.rs 21-22, 51-52, 63-64, 79-81 | 9 (82 for the file) | without `Script`, `NetModule` only forwards to io-net-std's module: `app!` names `net: io_net_std;` and src/net/host.rs goes whole (Q3); cairn/spec/packaging.md ("cardamum's net module over io-net-std's blocking one") changes with it |
| `App::scripted`, the `Script` import | src/net.rs 34-35, 108-114 | 9 | the scripted tests gone; `App::timed`'s `timeout` parameter exists for the 200 ms deadline tests (D): it becomes a pure `net_view(profile, timeout) -> NetView` a unit test covers, or folds into `build` |
| `CarddavClient::from_parts` | src/carddav/client.rs 50-66 | 17 | the scripted CardDAV tests gone |
| `GpeopleClient::scripted_token` | src/gpeople/client.rs 87-98 | 12 | the scripted People tests gone |
| `JmapClient::from_parts` and its three `cfg(test)` imports | src/jmap/client.rs 7-8, 12-13, 15-16, 52-67 | 22 | the scripted JMAP tests gone |
| `MsgraphClient::scripted_me` | src/msgraph/client.rs 123-134 | 12 | the scripted Graph tests gone |
| `AddressbookClient::open_msgraph`, `open_carddav` (`cfg(all(test, feature))`) | src/shared/client.rs 341-353 | 13 | the two tests running a unified command over a scripted backend (src/shared/card/search.rs, src/shared/card/update.rs) rewritten as unit tests of extracted functions |
| `SCAN_BATCH` of 7 under `cfg(test)` (500 under `cfg(not(test))`) | src/pimdir/backend.rs 60-66 | 7 | the batch becomes a field of `PimdirBackend` set to 500 by `PimdirBackend::new`, a test building the backend with a batch of 7 by its struct literal, so `a_streamed_listing_lists_what_the_whole_read_listed` still spans several batches |

Total: 263 test-only lines in production files, 336 with src/net/host.rs whole.

## Fakes

Inside test modules of src/ (allowed in place by tests-002, but fakes under ruling 2; they go with their tests):

| Fake | File and lines | Lines | Users |
| --- | --- | --- | --- |
| Silent and non-reading peers, inline | src/net.rs 233-305 | 73 | the three deadline tests (D) |
| `client_hello`, a peer capturing the ClientHello, and `offers` | src/net.rs 307-338 | 32 | `the_layer_offers_the_configured_alpn_protocols_alone` (D) |
| `refusing` and `read_request`, an HTTP peer answering every request with one status | src/account/check.rs 534-591 | 58 | `a_refused_credential_fails_a_home_check_as_a_server_one` (D), `a_401_without_auth_names_the_missing_auth` (U) |
| A peer reading the first byte, inline | src/account/check.rs 616-642 | 27 | `a_bare_http_origin_is_not_probed_over_tls` (U) |

The per-module helpers building a `Script` (`answering`, `scripted`, `refusing_mkcol`, `run` and the like in each test module) go with the `Script` itself.

In tests/: none. tests/common.rs (281 lines) is shared by tests/google.rs, tests/microsoft.rs and tests/fastmail.rs; it is no fake, but a test-only module several test modules share, which ruling 5 replaces by copies (Q2).

## Library tests named as covering

The D rows lean on library tests that the libraries' own inventories of 2026-12-14 reclassify (hand-driver tests stay or move to src/ per Q6 of the family change; fake-module tests are rewritten or deleted): io-http tests/layer.rs, io-webdav tests/client.rs, tests/rfc4918.rs and tests/rfc6352.rs, io-msgraph tests/coroutines.rs, io-gpeople tests/vcard.rs, io-net-std tests/net.rs. A covering test that moves keeps its name; one deleted leaves the behaviour uncovered here (Q1).

## Classification: src/ tests through a fake

### src/net.rs

| Test | Via | Cat. | Reason | Target |
| --- | --- | --- | --- | --- |
| `a_redirect_comes_back_unfollowed` | fake: Script | D | A 3xx returned as the response, nothing more sent, is io-http's layer. | delete; io-http tests/layer.rs `redirect_comes_back_as_its_response` |
| `a_redirect_is_decided_as_the_coroutine_proposes` | fake: Script | D | The layer's redirect decision is io-http's; the scripted network is never asked. | delete; io-http tests/layer.rs `redirect_decide_answered_with_the_proposal` |
| `a_silent_tls_peer_fails_the_connect_at_the_read_deadline` | fake: loopback peer | D | The connect deadline is io-net-std's, cardamum only sets it. | delete; io-net-std tests/net.rs `a_silent_tls_server_fails_the_connect_within_the_deadline`; the wiring goes to a unit test of `net_view` |
| `a_silent_peer_fails_the_read_at_the_read_deadline` | fake: loopback peer | D | The read deadline is io-net-std's. | delete; io-net-std tests/net.rs `a_silent_peer_times_the_read_out`, `a_read_asking_none_times_out_under_the_read_deadline` |
| `a_peer_not_reading_fails_a_write_at_the_read_deadline` | fake: loopback peer | D | The write deadline is io-net-std's. | delete; io-net-std tests/net.rs `a_peer_not_reading_fails_a_large_write_within_the_deadline` |
| `the_layer_offers_the_configured_alpn_protocols_alone` | fake: loopback peer | D | The endpoint carrying `layer.alpn` is io-http's, the ClientHello io-net-std's. | delete; io-http tests/layer.rs `send_keeps_one_connection_per_origin_and_profile`, io-net-std tests/net.rs `implicit_tls_negotiates_the_asked_alpn`; the wiring goes to a unit test (tasks) |

### src/carddav/client.rs

| Test | Via | Cat. | Reason | Target |
| --- | --- | --- | --- | --- |
| `the_home_propfind_is_resent_after_the_server_closed_the_connection` | fake: Script | D | Resending a safe request on a fresh connection is the session's and the layer's policy. | delete; io-webdav tests/client.rs `a_request_after_the_server_closed_goes_on_a_fresh_connection`, `a_coroutine_the_caller_runs_is_resent_too`; io-http tests/layer.rs `propfind_on_a_lost_reused_connection_is_retried` |
| `the_well_known_probe_moves_the_base_url_over_https_only` | fake: Script | U | The probe's request (the path, no credential) and the move of the base URL are cardamum's decisions; the endpoint is io-http's. | split `probe_carddav_context_root` into `well_known_request(server) -> Result<HttpRequest>` (no `Authorization`) and `probed_root(server, redirect: Option<Url>) -> Option<Url>` (with `https_only` and `origin_moved`) |

### src/carddav/backend.rs

| Test | Via | Cat. | Reason | Target |
| --- | --- | --- | --- | --- |
| `a_carddav_refusal_carries_its_code` | fake: Script | U | Maps a refusal's status and body to a code. | `crate::carddav::client::refusal_code` over `WebdavClientError::Send(WebdavSendError::HttpStatus { .. })` and `WebdavSendError::DuplicateUid { .. }` built as io-webdav builds them |
| `a_stale_version_is_a_precondition_failed` | fake: Script | U | 412 is `precondition-failed`, on an update as on a delete. | `refusal_code` and `card_error` on a 412 |
| `a_refused_vcard_keeps_the_answer_as_its_cause` | fake: Script | U | The hint wraps the server's answer, coded `card-invalid`. | `card_write_error`, `rejects_card` |
| `a_refused_write_prints_its_code_in_its_failure_object` | fake: Script | U | The failure object carries the code and the chain as written. | `card_error` on a 403, through `error::code` and `ErrorReport` |
| `a_missing_card_is_a_card_not_found` | fake: Script | U | 404 and 410 name a missing card. | `card_error`, `is_missing` |
| `an_unknown_address_book_is_not_found` | fake: Script | U | 404 on a collection is `addressbook-not-found`, a 403 stays `permission-denied`. | `addressbook_error` |
| `an_address_book_created_twice_is_a_duplicate` | fake: Script | U | A 403 or 405 `MKCOL` on a listed id is a duplicate; the test asserts no request order. | extract from `create_error` a pure `duplicate_or(id, err, listed: Option<&[CarddavAddressbook]>) -> Error` and `asks_listing(err) -> bool` |
| `a_specific_command_on_a_missing_card_is_coded` | fake: Script | U | `carddav get` and `carddav delete` code a 404 or 410. | `crate::carddav::client::card_refusal` |
| `a_carddav_listing_names_the_rows_it_could_not_read` | fake: Script | U | Each refused row and the truncation become entries; parsing the rows is io-webdav's. | `unreadable_row`, `truncated` over `WebdavUnreadableEntry` built by hand |
| `a_carddav_listing_keeps_the_whole_card` | fake: Script | D | The `&#13;` kept in the address data is io-webdav's parse. | delete; io-webdav tests/rfc6352.rs `a_card_keeps_its_address_data_whole` |
| `a_carddav_listing_prints_its_entries_on_the_first_page_only` | fake: Script | U | The entries ride the first page alone. | `crate::shared::client::first_page` (no test today) |
| `a_created_addressbook_prints_the_id_its_listing_shows` | fake: Script | D | The name sent percent-encoded and the listed id decoded are io-webdav's; the id printed is the name given. | delete; io-webdav tests/rfc4918.rs `a_relative_collection_id_is_percent_encoded`, `a_listed_segment_is_decoded_when_its_encoding_gives_it_back` |
| `a_created_addressbook_takes_the_id_given` | fake: Script | U | The id given wins over the name, the name the display name. | extract `new_addressbook(id, name, description, color) -> CarddavAddressbook` from `create_addressbook`; the body is io-webdav's (`create_addressbook_sends_the_extended_mkcol`) |
| `a_card_added_to_an_unknown_address_book_is_not_found` | fake: Script | U | A `PUT` answered 404, or 409 naming no precondition, lacks its collection. | `lacks_collection` |
| `a_card_write_lost_with_its_connection_is_not_sent_again` | fake: Script | D | A `PUT` lost on a reused connection is never resent: io-http's policy. | delete; io-http tests/layer.rs `put_and_delete_on_a_lost_reused_connection_fail_with_the_network_error`, io-webdav tests/client.rs `a_write_lost_on_a_reused_connection_is_sent_once` |

### src/carddav/cli.rs, get.rs, propfind.rs, report/

| File | Test | Via | Cat. | Reason | Target |
| --- | --- | --- | --- | --- | --- |
| src/carddav/cli.rs | `a_missing_card_is_the_result` | fake: Script | U | A refusal prints as the result, coded, exit 3. | `crate::shared::refusal::print` with the `dav_refusal` reader over `card_refusal` of a 404 |
| src/carddav/cli.rs | `a_forbidden_delete_is_the_result` | fake: Script | U | Same, a 403 `permission-denied`. | `refusal::print` over a 403 |
| src/carddav/cli.rs | `no_answer_is_a_failure` | fake: Script | U | A network failure is no refusal: nothing printed. | `refusal::print` over the `WebdavClientError` of a lost connection |
| src/carddav/get.rs | `a_card_reads_beside_its_encoding` | fake: Script | U | The output carries id, etag and the vCard beside `encoding`. | `CarddavGetOutput` serialization |
| src/carddav/get.rs | `a_card_that_is_not_utf8_reads_as_base64` | fake: Script | D | Base64 for bytes that are not UTF-8 is `CardContents::new`'s. | delete; src/shared/card/read.rs `a_card_that_is_not_utf8_reads_as_base64` |
| src/carddav/propfind.rs | `an_addressbook_is_enumerated_through_a_report` | fake: Script | D | The PROPFIND of the home set and the `getetag`-only REPORT are io-webdav's commands. | delete; io-webdav tests/rfc6352.rs `enum_cards_returns_etag_only_references`, `list_addressbooks_maps_addressbook_collections_only` |
| src/carddav/report/entries.rs | `a_query_names_the_rows_it_could_not_read` | fake: Script | U | The query output: rows, entries, `truncated`, exit 3. | extract the mapping of a card list output onto `CarddavCardEntriesOutput` (with `unreadable_row`) |
| src/carddav/report/entries.rs | `a_multiget_names_the_cards_it_could_not_read` | fake: Script | U | A missing id is a `card-not-found` row, a refused one a listing row. | the same mapping for the multiget output |
| src/carddav/report/entries.rs | `a_multiget_reading_every_card_prints_no_error` | fake: Script | U | `errors` is `[]` and the command succeeds. | the same mapping |
| src/carddav/report/raw.rs | `a_raw_report_counts_the_whole_card_on_an_encoded_path` | fake: Script | U | `dataBytes` counts the whole text; the encoded path is io-webdav's `collection_path` (`a_relative_collection_id_is_percent_encoded`). | `EntryRow::from(&WebdavResponseEntry)` |
| src/carddav/report/raw.rs | `a_raw_report_refuses_an_id_out_of_its_home` | fake: Script | U | An id out of the home set is refused before anything connects. | `check_addressbook_id`, called first by `execute` |
| src/carddav/report/raw.rs | `a_raw_report_is_resent_after_the_server_closed_the_connection` | fake: Script | D | A coroutine the caller runs on the session is resent once. | delete; io-webdav tests/client.rs `a_coroutine_the_caller_runs_is_resent_too` |
| src/carddav/report/raw.rs | `a_refused_raw_report_is_coded` | fake: Script | U | A 403 REPORT is `permission-denied`. | `error::code` over a 403 `WebdavClientError` |

### src/gpeople/

| File | Test | Via | Cat. | Reason | Target |
| --- | --- | --- | --- | --- | --- |
| backend.rs | `a_create_warns_of_the_properties_too_long_to_store` | fake: Script, and a capturing `log::set_logger` in the unit binary | U | Dropping a property too long is io-gpeople's (`stash_skips_oversized_lines`, `from_vcard_names_the_properties_it_drops`); the warning is cardamum's. | extract `dropped_warning(id, dropped) -> Option<String>`; the logger goes with the rewrite |
| backend.rs | `an_update_keeps_what_the_vcard_cannot_show` | fake: Script | D | The shrunk mask, the merge of what the vCard cannot show and the client data of others are io-gpeople's. | delete; io-gpeople tests/vcard.rs `changed_fields_shrinks_to_the_edit`, `a_field_outside_the_mask_is_left_alone`, `an_update_keeps_the_client_data_of_others` |
| backend.rs | `a_people_refusal_carries_its_code` | fake: Script | U | 403, 429 and rate-limit reasons map to codes. | `crate::gpeople::client::refusal_code` (`google_code`) over `GpeopleSendError::Api` built by hand |
| backend.rs | `a_missing_person_is_a_card_not_found` | fake: Script | U | A 404 is a missing person, or a missing group. | `card_error`, `group_error` |
| backend.rs | `an_address_book_created_twice_is_a_duplicate` | fake: Script | U | A 409 `ALREADY_EXISTS` is a duplicate. | `is_group_taken` and the create mapping, extracted as `create_group_error(name, err)` |
| backend.rs | `my_contacts_is_the_default` | fake: Script | U | myContacts first and default, user groups after, system groups skipped. | extract `addressbook_of(group) -> Option<Addressbook>` from `list_addressbooks` |
| backend.rs | `an_unknown_group_is_not_found_before_anything_is_written` | fake: Script | O | Each card verb (create, list, read, update, delete) reads the group first and sends nothing after a 404: a request order. | the first step of `GpeopleCardCreate`, `GpeopleCardWrite` and the listing (O table), scenario "unknown group"; `group_error` unit-tested as a U part |
| backend.rs | `a_create_into_a_group_adds_the_membership_or_says_what_stays` | fake: Script | O | Group read, `createContact`, then `members:modify`; a refused membership says the contact stays. | `GpeopleCardCreate` (O table) |
| backend.rs | `a_contact_of_another_group_is_not_found` | fake: Script | O | A person outside the group is not found there, and no write follows the reads. | `GpeopleCardWrite` (O table), scenario "person of another group"; `held` and `in_group` unit-tested as U parts |
| backend.rs | `my_contacts_is_never_resolved` | fake: Script | U | myContacts is never read as a group. | extract `needs_group_read(id) -> bool` from `resolve_group`; the one request is the coroutines' "myContacts" scenario |
| backend.rs | `a_page_reads_only_the_pages_it_needs` | fake: Script | U | The listing stops once it holds the skip and the window. | extract `holds_window(held, skip, take) -> bool` from `list_cards` |
| backend.rs | `a_stale_etag_is_a_failed_precondition` | fake: Script | U | 400 or 412 `FAILED_PRECONDITION` on an etag is stale, an expired sync token is not. | `google_code`, `names_stale_version` |
| client.rs | `a_specific_command_on_a_missing_person_is_coded` | fake: Script | U | The specific commands code a 404. | `person_refusal` |
| client.rs | `a_people_listing_pages_by_next_page` | fake: Script | U | `nextPageToken` prints as `nextPage`, `--page-token` sends `pageToken`. | the listing outputs' serialization and the params each command builds from its arguments |
| cli.rs | `a_refused_request_is_the_result` | fake: Script | U | A refusal prints as the result with its reason and code. | `refusal::print` with `crate::gpeople::client::refusal` |
| cli.rs | `a_missing_person_is_the_result` | fake: Script | U | The canonical status stands for a missing reason. | same |
| cli.rs | `a_single_read_prints_the_payload_as_sent` | fake: Script | U | The URL and its field masks are cardamum's; the payload prints unchanged. | extract the URL builder of `GpeopleClient::raw_get` |
| cli.rs | `an_update_sends_the_etag_the_caller_gave` | fake: Script | U | An etag in the JSON is the guard, nothing read first. | the etag decision of src/gpeople/connection/update.rs, with `update_fields_from_json` |

### src/jmap/

| File | Test | Via | Cat. | Reason | Target |
| --- | --- | --- | --- | --- | --- |
| address_book/create.rs | `a_create_prints_the_id_alone` | fake: Script | U | The receipt holds the minted id alone. | extract `created_id(out) -> Result<String>`; `IdReceipt` serialization |
| address_book/update.rs | `an_update_prints_the_id_alone` | fake: Script | U | The receipt holds the id whatever `updated` says. | the update's result mapping |
| backend.rs | `a_write_is_guarded_by_the_hash_of_the_card_it_reads` | fake: Script | O | `--if-match` compared with the read card's hash; a stale one stops after the get (one request), a matching one sets (two). | `JmapCardWrite` (O table); `error::version_matches` (no test today) unit-tested as a U part |
| backend.rs | `a_missing_card_reads_as_a_card_not_found` | fake: Script | U | `notFound` is a missing card. | extract from `held_card` a pure `held(addressbook_id, card_id, out) -> Result<JmapContactCard>` |
| backend.rs | `a_card_of_another_address_book_is_not_found` | fake: Script | U | A card outside the book's `addressBookIds` is not found there; one request, a read. | the same `held` |
| backend.rs | `an_unknown_address_book_is_not_found` | fake: Script | O | A first query failing or coming back empty is followed by an `AddressBook/get` that tells an unknown book (two requests). | `JmapCardQuery` (O table); `needs_book_check(first, queried) -> bool` and `unknown_book(id, queried) -> Error` as U parts |
| backend.rs | `the_default_address_book_is_the_one_the_server_states` | fake: Script | U | `isDefault` marks the default. | `into_addressbook` |
| backend.rs | `a_page_queries_its_window_alone` | fake: Script | U | The query asks the window alone. | extract from `list_cards` `query_window(skip, take, max_get, held) -> (position, limit)` and the stop rule |
| backend.rs | `a_page_is_read_in_chunks_the_server_takes` | fake: Script | U | `maxObjectsInGet` chunks, short answers asked again, `total` honoured. | the same two functions |
| backend.rs | `a_card_added_to_an_unknown_address_book_is_not_found` | fake: Script | O | A create refused uncoded or `notFound` is followed by an `AddressBook/get`; a book not held is `addressbook-not-found` (two requests). | `JmapCardCreate` (O table); `create_refusal(id, err, unmapped, held: bool) -> Error` as a U part |
| backend.rs | `a_refused_listing_carries_its_code` | fake: Script | U | HTTP 403 and 429 and a `forbidden` method error carry codes. | `crate::jmap::error::refusal_code` over io-jmap errors built by hand |
| backend.rs | `an_account_that_may_not_create_is_refused_before_the_set` | fake: Script | U | `mayCreateAddressBook: false` refuses before any request. | `may_create_addressbook` as a free function of the `JmapSession` |
| cli.rs | `a_method_error_is_the_result` | fake: Script | U | A method error is the refusal, its type the reason. | `refusal::print` with `crate::jmap::error::refusal` |
| cli.rs | `a_refused_destroy_is_the_result` | fake: Script | U | A SetError `forbidden` is the refusal, coded. | the same, over the destroy's SetError |
| cli.rs | `a_refused_request_is_the_result` | fake: Script | U | A problem document is the refusal, the URN stripped. | `request_refusal` |
| cli.rs | `a_copy_applied_in_part_names_both_halves` | fake: Script | U | Copies under `ids`, refusals as item errors, exit 3. | extract the copy output mapping of src/jmap/contact_card/copy.rs |
| cli.rs | `a_get_prints_the_objects_as_sent` | fake: Script | U | The objects print as the server sent them. | the get output built from the method response |
| cli.rs | `an_id_a_get_does_not_find_is_an_item_error` | fake: Script | U | `notFound` ids are item errors coded per object. | the get output mapping of `notFound` |
| contact_card/query.rs | `a_limited_query_names_its_next_page` | fake: Script | U | `nextPage` is the next position, `--page-token` the position sent. | extract `next_page(position, listed, total, limit)` beside `query_page_follows` |
| contact_card/query.rs | `a_query_prints_its_query_state` | fake: Script | U | `queryState` prints under that key. | the query output's serialization |

### src/msgraph/

| File | Test | Via | Cat. | Reason | Target |
| --- | --- | --- | --- | --- | --- |
| backend.rs | `a_graph_refusal_carries_its_code` | fake: Script | U | Quota, rate and rights map to codes. | `crate::msgraph::client::refusal_code` over `MsgraphSendError` built by hand |
| backend.rs | `an_address_book_created_twice_is_a_duplicate` | fake: Script | U | `ErrorFolderExists` is a duplicate. | `is_folder_taken` and the create mapping |
| backend.rs | `an_update_is_guarded_by_the_change_key_it_reads` | fake: Script | O | `--if-match` against the `changeKey`, quoted or not: `GET` alone when stale, `GET` then `PATCH` when it matches. | `MsgraphContactWrite` (O table); `error::version_matches` and `card_changed` as U parts |
| backend.rs | `a_delete_is_guarded_by_the_change_key_it_reads_first` | fake: Script | O | Same on a delete: `GET` alone, or `GET` then `DELETE`. | `MsgraphContactWrite` |
| backend.rs | `a_contact_of_another_folder_is_not_found` | fake: Script | O | A contact filed elsewhere is not found and no `PATCH` or `DELETE` follows; the default folder is told by a second `GET` of its children's parent. | `MsgraphContactWrite`; `holds(addressbook_id, parent, contacts_parent: Option<Option<&str>>) -> bool` extracted from `held_contact` as a U part |
| backend.rs | `a_missing_contact_is_a_card_not_found` | fake: Script | U | 404 and `ErrorInvalidIdMalformed` name a missing contact. | `is_missing`, `card_error` |
| backend.rs | `an_unknown_folder_is_not_found` | fake: Script | U | Same for a folder. | `folder_error` |
| backend.rs | `the_contacts_folder_is_the_default` | fake: Script | U | The Contacts sentinel comes first, default. | extract the folder to address book mapping of `list_addressbooks` |
| backend.rs | `every_folder_depth_is_listed` | fake: Script | O | A breadth-first walk over child folders and next links, cardamum's own loop of requests (old C). | `MsgraphFolderWalk` (O table) |
| backend.rs | `a_page_reads_only_the_pages_it_needs` | fake: Script | U | `$top` and `$skip` from the window, next links followed until held. | extract `list_params(skip, take)` and `holds_window(len, take)` |
| backend.rs | `a_next_link_off_the_graph_origin_is_refused_unsent` | fake: Script | D | A next link off the Graph origin is refused by io-msgraph's page coroutine. | delete; io-msgraph tests/coroutines.rs `rejects_a_link_off_the_graph_origin` |
| client.rs | `a_specific_command_on_a_missing_contact_is_coded` | fake: Script | U | The specific commands code a missing contact. | `contact_refusal` |
| client.rs | `a_specific_command_on_a_missing_folder_is_coded` | fake: Script | U | Seven commands code a missing folder. | `folder_refusal`; each command's use of it is code structure (Q5) |
| client.rs | `a_graph_listing_pages_by_next_page` | fake: Script | U | `@odata.nextLink` prints as `nextPage`, the delta link kept; an off-origin token is io-msgraph's refusal. | the listing outputs' serialization |
| client.rs | `a_read_lost_with_its_connection_is_sent_again` | fake: Script | D | A lost `GET` resent once is io-http's policy. | delete; io-http tests/layer.rs `every_safe_method_on_a_lost_reused_connection_is_retried`, `send_reopens_a_connection_the_server_closed` |
| cli.rs | `a_refused_request_is_the_result` | fake: Script | U | A refusal prints as the result. | `refusal::print` with `crate::msgraph::client::refusal` |
| cli.rs | `a_missing_contact_is_the_result` | fake: Script | U | Same, coded `card-not-found`. | same |
| cli.rs | `a_single_read_prints_the_payload_as_sent` | fake: Script | U | The payload prints unchanged, annotations kept. | the get commands' output from a `Value` |
| cli.rs | `a_contact_write_sends_and_prints_the_json_as_written` | fake: Script | U | The JSON goes out as written. | extract the request builder of `MsgraphClient::raw_send` |
| cli.rs | `a_page_token_off_the_graph_origin_is_refused_unsent` | fake: Script | D | io-msgraph refuses the link before sending. | delete; io-msgraph tests/coroutines.rs `rejects_a_link_off_the_graph_origin` |

### src/shared/ and src/account/

| File | Test | Via | Cat. | Reason | Target |
| --- | --- | --- | --- | --- | --- |
| src/shared/card/search.rs | `a_graph_search_matches_every_folder_depth` | fake: Script, through `AddressbookClient::open_msgraph` | U | Matching the fetched cards is cardamum's over io-pimdir's matcher; the folder walk is `MsgraphFolderWalk`. | split `matched_page` into the fetch and a pure `match_page(cards, search)` |
| src/shared/card/update.rs | `a_graph_update_without_if_match_sends_one_plain_patch` | fake: Script, through `AddressbookClient::open_msgraph` | U | The read version guards only where the backend serves `card.update.if-match`. | extract from `CardUpdateCommand::execute` `update_guard(given, read, serves_if_match) -> Option<String>` |
| src/account/check.rs | `a_bare_http_origin_is_not_probed_over_tls` | fake: loopback peer | U | Probing only a bare `https` origin is a decision. | extract `probes_well_known(server: &Url) -> bool` from `open_carddav_client` |
| src/account/check.rs | `a_refused_credential_fails_a_home_check_as_a_server_one` | fake: loopback peer | D | The live suites check a refused credential on both routes, the 403 code is `refusal_code`'s. | delete; tests/google.rs `anonymous::carddav_account_check_refused` (home route), tests/fastmail.rs `anonymous::carddav_account_check_refused` (server route), and the U test of `refusal_code` |
| src/account/check.rs | `a_401_without_auth_names_the_missing_auth` | fake: loopback peer | U | The hint on a 401 without `auth` is cardamum's. | `crate::carddav::client::unauthenticated` on a 401 built by hand |

## Orchestrations (O): app-owned coroutines

Each is an io-free coroutine cardamum owns, run by `app.run` in production and driven by hand in its file's closing `mod tests` (each yield answered in process with the library's reply, no catalogue). Each new test is named after the behaviour of the test it replaces, and fails against a broken step first.

| Coroutine | Today | Steps | Hand-driven scenarios | Replaces |
| --- | --- | --- | --- | --- |
| `GpeopleCardCreate` | src/gpeople/backend.rs `create_card` | resolve the group (`GET contactGroups/{id}`, skipped for myContacts by `needs_group_read`), `people:createContact`, `contactGroups/{id}/members:modify` (skipped for myContacts) | unknown group: one `GET`, `addressbook-not-found`, nothing written; myContacts: `createContact` alone; a group: the three requests in order; a refused membership after the create: the contact id kept and the message saying it stays in Contacts | `a_create_into_a_group_adds_the_membership_or_says_what_stays`, the create half of `an_unknown_group_is_not_found_before_anything_is_written` |
| `GpeopleCardWrite` | src/gpeople/backend.rs `get_card`, `update_card`, `delete_card` | resolve the group, `GET people/{id}` with memberships, the membership check (`held`, `in_group`), then nothing (read), `updateContact` or `deleteContact` | unknown group: one `GET`; a person of another group: `GET`s only, `card-not-found`; a held person: the write follows; myContacts: no group read | `a_contact_of_another_group_is_not_found`, the read, update and delete halves of `an_unknown_group_is_not_found_before_anything_is_written` (the list half: the group read before `list_cards`' first page, a scenario of the listing loop or a third coroutine, Q4) |
| `JmapCardWrite` | src/jmap/backend.rs `update_card`, `delete_card` | `ContactCard/get`, compare `--if-match` with the read card's hash (`version_matches`), `ContactCard/set` (update or destroy) | stale hash: one request, `precondition-failed`; matching hash: get then set; no `--if-match`: get then set | `a_write_is_guarded_by_the_hash_of_the_card_it_reads` |
| `JmapCardQuery` | src/jmap/backend.rs `list_cards` (`query_cards`) | `ContactCard/query` and `/get` in chunks; when the first query fails or comes back empty (`needs_book_check`), `AddressBook/get` | first query refused on an unknown book: two requests, `addressbook-not-found` with the refusal as its cause; empty first page on an unknown book: same; empty on a held book: empty listing; refused on a held book: the refusal uncoded | `an_unknown_address_book_is_not_found` |
| `JmapCardCreate` | src/jmap/backend.rs `create_card` | `ContactCard/set` create; on a refusal uncoded or `notFound`, `AddressBook/get` | refused and the book absent: two requests, `addressbook-not-found`, "rejected" in the chain; refused and the book held: the refusal uncoded; created: one request | `a_card_added_to_an_unknown_address_book_is_not_found` |
| `MsgraphContactWrite` | src/msgraph/backend.rs `get_card`, `update_card`, `delete_card` (`held_contact`) | `GET` the contact (`parentFolderId`, `changeKey`); for the Contacts sentinel, a second `GET` telling the default folder; the folder check (`holds`); the `changeKey` guard (`card_changed`); `PATCH` or `DELETE` | stale change key: `GET` alone, `precondition-failed`; quoted or bare matching key: `GET` then the write; a contact of another folder: no write, `card-not-found`; the default folder told by the second `GET` | `an_update_is_guarded_by_the_change_key_it_reads`, `a_delete_is_guarded_by_the_change_key_it_reads_first`, `a_contact_of_another_folder_is_not_found` |
| `MsgraphFolderWalk` | src/msgraph/backend.rs `list_addressbooks` | `GET me/contactFolders`, then each folder's `childFolders` breadth first, each level following `@odata.nextLink` until none | three depths in breadth-first order; a level split by a next link (`skip=1`); an empty level ends the walk; the Contacts sentinel first | `every_folder_depth_is_listed` |
| `CarddavCardUpdate` | src/carddav/backend.rs `update_card` (lines 222-252) | without `--if-match`, `carddav_card_read` for the ETag; `PUT` guarded by it | no `--if-match`: `GET` then a `PUT` carrying `If-Match` of the read ETag; given `--if-match`: the `PUT` alone; a 412: `precondition-failed`; a refused read: the context "Cannot read the current version" | none today (old Q7): a gap the coroutine closes |

## Classification: tests/

### Integration on the accounts (I, old L), kept

| File | Test | Via | Cat. | Reason | Target |
| --- | --- | --- | --- | --- | --- |
| tests/fastmail.rs | `anonymous::jmap_account_check_refused` | account: Fastmail | I | Made-up token against Fastmail JMAP. | keep |
| tests/fastmail.rs | `anonymous::jmap_addressbook_list_refused` | account: Fastmail | I | Same, a listing. | keep |
| tests/fastmail.rs | `anonymous::carddav_account_check_refused` | account: Fastmail | I | Made-up password against Fastmail CardDAV (server route). | keep |
| tests/fastmail.rs | `anonymous::carddav_addressbook_list_refused` | account: Fastmail | I | Same, a listing. | keep |
| tests/google.rs | `anonymous::people_account_check_refused` | account: Google | I | Made-up token against People. | keep |
| tests/google.rs | `anonymous::people_addressbook_list_refused` | account: Google | I | Same, a listing. | keep |
| tests/google.rs | `anonymous::carddav_account_check_refused` | account: Google | I | Made-up token against Google CardDAV (home route). | keep |
| tests/google.rs | `anonymous::carddav_addressbook_list_refused` | account: Google | I | Same, a listing. | keep |
| tests/google.rs | `credentialed::people_account_check` | account: Google | I | Test account, read only. | keep |
| tests/google.rs | `credentialed::people_addressbook_list` | account: Google | I | Same. | keep |
| tests/google.rs | `credentialed::people_card_list` | account: Google | I | Same. | keep |
| tests/google.rs | `credentialed::carddav_account_check` | account: Google | I | Same, CardDAV. | keep |
| tests/google.rs | `credentialed::carddav_addressbook_list` | account: Google | I | Same. | keep |
| tests/google.rs | `credentialed::carddav_card_list` | account: Google | I | Same. | keep |
| tests/microsoft.rs | `anonymous::graph_account_check_refused` | account: Microsoft | I | Made-up token against Graph. | keep |
| tests/microsoft.rs | `anonymous::graph_addressbook_list_refused` | account: Microsoft | I | Same, a listing. | keep |
| tests/microsoft.rs | `credentialed::graph_account_check` | account: Microsoft | I | Test tenant, read only. | keep |
| tests/microsoft.rs | `credentialed::graph_addressbook_list` | account: Microsoft | I | Same. | keep |
| tests/microsoft.rs | `credentialed::graph_card_list` | account: Microsoft | I | Same. | keep |

No live test writes, and Fastmail has no credentialed suite: see the gaps.

### Integration on the binary over local files (I, old B), kept

Each runs the built binary over a temporary home, a vdir home or a pimdir store (Via: binary on local files); none reaches a network except where said.

| File | Test | Cat. | Reason |
| --- | --- | --- | --- |
| tests/account.rs | `an_unknown_account_name_is_coded_account_missing` | I | Failure object of an unknown `-a`. |
| tests/account.rs | `the_name_default_is_a_name_like_any_other` | I | Account resolution by name. |
| tests/account.rs | `no_account_marked_default_is_coded_account_default_missing` | I | Failure object, no default account. |
| tests/account.rs | `several_accounts_marked_default_are_coded_account_default_several` | I | Failure object, several defaults. |
| tests/account.rs | `a_carddav_discover_key_is_an_unknown_key` | I | Config refusal, nothing connects. |
| tests/account.rs | `a_vdir_home_dir_key_is_unknown_and_root_is_read` | I | Config refusal and a vdir listing. |
| tests/account.rs | `a_unified_command_over_a_backend_left_out_is_backend_not_built` | I | Code of a backend left out of the build. |
| tests/account.rs | `account_capability_over_a_backend_left_out_is_backend_not_built` | I | Same, `account capability`. |
| tests/account.rs | `account_check_reports_a_backend_left_out_as_failed` | I | Same, `account check`. |
| tests/account.rs | `account_list_names_a_backend_left_out_apart` | I | `account list` output. |
| tests/account.rs | `a_backend_flag_naming_a_backend_left_out_names_its_feature` | I | `--backend` refusal. |
| tests/account.rs | `auto_never_skips_a_backend_left_out` | I | `auto` resolution per build, nothing connects. |
| tests/addressbook_id.rs | `a_vdir_address_book_takes_the_id_given` | I | `--id` on a vdir home. |
| tests/addressbook_id.rs | `a_backend_minting_its_ids_refuses_the_id` | I | Capability refusal before a JMAP connect. |
| tests/addressbook_not_found.rs | `every_unified_command_refuses_an_unknown_addressbook` | I | Codes over a vdir home. |
| tests/addressbook_not_found.rs | `an_addressbook_reaching_out_of_the_home_is_not_found` | I | Same, ids out of the home. |
| tests/addressbook_not_found.rs | `the_vdir_commands_refuse_an_unknown_collection` | I | Same, vdir namespace. |
| tests/addressbook_not_found.rs | `a_new_name_reaching_out_of_the_home_is_refused` | I | Same, create. |
| tests/addressbook_not_found.rs | `an_addressbook_the_home_holds_is_read_and_deleted_alone` | I | The home left untouched around it. |
| tests/capability.rs | `an_unserved_verb_is_refused_before_anything_is_touched` | I | Capability refusal over vdir. |
| tests/capability.rs | `the_account_lists_what_its_backend_serves` | I | `account capability` JSON. |
| tests/capability.rs | `the_capabilities_print_one_line_each_under_the_account` | I | Same, text. |
| tests/capability.rs | `a_backend_the_account_lacks_resolves_none` | I | `--backend` the account lacks. |
| tests/capability.rs | `a_unified_leaf_help_names_the_backends_serving_it` | I | Help text. |
| tests/carddav_id.rs | `an_addressbook_id_out_of_the_home_is_not_found` | I | Refused before connecting. |
| tests/carddav_id.rs | `a_card_id_out_of_its_addressbook_is_not_found` | I | Same, card ids. |
| tests/carddav_id.rs | `a_new_addressbook_name_out_of_the_home_is_refused` | I | Same, create. |
| tests/carddav_id.rs | `a_clean_id_goes_on_to_open_the_account` | I | Opens the account: its password command runs, then the connection to 127.0.0.1:9 is refused by the operating system (no peer of the test), exit 1. The proof is the command's marker file; the refused connect is the OS's, not a fake. |
| tests/docs.rs | `the_readme_header_block_prints_what_it_shows` | I | Runs the README's header command with the binary over a vdir home. |
| tests/duplicate.rs | `an_address_book_created_twice_is_a_duplicate` | I | Code over a vdir home. |
| tests/duplicate.rs | `a_collection_renamed_onto_another_is_a_duplicate` | I | Same, rename. |
| tests/duplicate.rs | `an_item_moved_or_copied_onto_a_same_id_item_is_a_duplicate` | I | Same, move and copy. |
| tests/exit.rs | `a_refused_command_line_under_json_prints_the_usage_failure_object` | I | Exit 2 contract. |
| tests/exit.rs | `a_refused_command_line_without_json_is_clap_rendering_on_stderr` | I | Same, text. |
| tests/exit.rs | `a_missing_default_addressbook_is_coded` | I | Failure object. |
| tests/exit.rs | `a_card_list_page_token_it_never_printed_is_coded` | I | Failure object. |
| tests/exit.rs | `a_failed_account_check_prints_its_report_and_exits_3` | I | Exit 3 contract. |
| tests/exit.rs | `a_listing_with_errors_prints_its_result_and_exits_3` | I | Same, listing. |
| tests/exit.rs | `every_protocol_command_documents_exit_status_3` | I | Help text. |
| tests/first_run.rs | `a_bare_invocation_prints_the_help_when_a_configuration_exists` | I | First-run contract. |
| tests/first_run.rs | `a_bare_invocation_prints_the_help_over_a_broken_configuration` | I | Same. |
| tests/first_run.rs | `a_bare_json_invocation_is_a_refused_command_line` | I | Same. |
| tests/first_run.rs | `a_bare_invocation_without_configuration_names_the_missing_path` | I | Same. |
| tests/first_run.rs | `a_json_caller_gets_the_missing_configuration_as_the_failure_object` | I | Same. |
| tests/first_run.rs | `a_config_path_holding_a_colon_is_one_path` | I | `-c` parsing. |
| tests/first_run.rs | `several_default_accounts_are_refused_naming_them` | I | Failure object. |
| tests/first_run.rs | `an_unknown_account_lists_the_ones_held` | I | Failure object. |
| tests/first_run.rs | `the_config_environment_variable_is_not_read` | I | Environment ignored. |
| tests/first_run.rs | `an_mcp_server_missing_its_configuration_leaves_stdout_empty` | I | MCP stdout contract. |
| tests/listing.rs | `a_card_file_that_cannot_be_read_is_an_entry_the_others_listed` | I | Listing entries over vdir. |
| tests/listing.rs | `a_card_file_that_cannot_be_read_fails_its_read_coded` | I | Same, read. |
| tests/listing.rs | `a_card_file_that_cannot_be_read_prints_on_the_first_page_alone` | I | Same, paging. |
| tests/listing.rs | `a_card_that_does_not_parse_is_an_entry_alone` | I | Same. |
| tests/listing.rs | `a_card_that_is_not_utf8_is_an_entry_alone` | I | Same. |
| tests/listing.rs | `a_card_that_does_not_parse_keeps_its_place_in_the_pages` | I | Same. |
| tests/listing.rs | `the_text_listing_prints_its_errors_last` | I | Same, text. |
| tests/mcp.rs | `initialize_tells_the_agent_how_to_use_the_tools` | I | MCP server over vdir. |
| tests/mcp.rs | `reading_tools_only_without_flags` | I | Same. |
| tests/mcp.rs | `writes_are_listed_under_allow_write` | I | Same. |
| tests/mcp.rs | `a_message_that_is_no_request_is_refused_and_the_server_goes_on` | I | Same. |
| tests/mcp.rs | `a_call_answers_the_payload_its_output_schema_describes` | I | Same. |
| tests/mcp.rs | `account_capability_answers_one_row_per_capability` | I | Same. |
| tests/mcp.rs | `a_listing_with_errors_answers_its_payload_as_a_tool_error` | I | Same. |
| tests/mcp.rs | `an_unknown_argument_is_a_tool_error` | I | Same. |
| tests/mcp.rs | `a_value_the_grammar_refuses_is_a_usage_failure` | I | Same. |
| tests/mcp.rs | `a_missing_argument_is_named_as_the_tool_takes_it` | I | Same. |
| tests/mcp.rs | `a_card_is_taken_as_text_never_as_a_local_path` | I | Same. |
| tests/mcp.rs | `an_addressbook_is_deleted_by_its_property` | I | Same. |
| tests/not_found.rs | `a_vdir_card_read_of_an_unknown_id_is_a_card_not_found` | I | Failure object over vdir. |
| tests/not_found.rs | `a_vdir_card_list_of_an_unknown_address_book_is_an_address_book_not_found` | I | Same. |
| tests/not_found.rs | `a_vdir_card_verb_on_an_event_item_is_a_card_not_found` | I | Same. |
| tests/not_found.rs | `a_pimdir_card_read_of_an_unknown_id_is_a_card_not_found` | I | Same over a pimdir store. |
| tests/not_found.rs | `a_pimdir_card_list_of_an_unknown_address_book_is_an_address_book_not_found` | I | Same. |
| tests/pimdir_refusals.rs | `the_refusals_of_a_store_carry_their_codes` | I | Codes over a pimdir store. |
| tests/pimdir_refusals.rs | `a_cancellation_no_terminal_confirms_is_refused` | I | Same. |
| tests/pimdir_refusals.rs | `the_account_is_the_one_named_or_refused` | I | Same. |
| tests/pimdir_refusals.rs | `an_existing_addressbook_is_a_duplicate_before_a_missing_capability` | I | Same. |
| tests/repl.rs | `a_session_answers_each_line_and_survives_its_failures` | I | REPL over vdir. |
| tests/repl.rs | `a_partial_outcome_keeps_the_session_client` | I | Same. |
| tests/repl.rs | `a_line_json_flag_switches_that_line_alone` | I | Same. |
| tests/repl.rs | `a_session_flag_is_refused_by_name` | I | Same. |
| tests/repl.rs | `a_comment_line_is_skipped` | I | Same. |
| tests/repl.rs | `help_goes_to_stderr_in_a_json_session` | I | Same. |
| tests/repl.rs | `what_cannot_run_in_a_session_is_refused_and_the_session_goes_on` | I | Same. |
| tests/repl.rs | `a_version_line_prints_the_version` | I | Same. |
| tests/search.rs | `a_query_matches_every_address_book_folded` | I | `card search` over vdir. |
| tests/search.rs | `the_hits_page_by_number` | I | Same. |
| tests/search.rs | `the_sort_named_name_is_title` | I | Same. |
| tests/search.rs | `a_reserved_form_is_refused_on_every_backend` | I | Same. |
| tests/search.rs | `a_label_is_a_store_term` | I | Same. |
| tests/search.rs | `a_query_vdir_cannot_answer_is_refused` | I | Same. |
| tests/search.rs | `a_hit_prints_on_one_line` | I | Same. |

### Neither level (K)

| File | Test | Via | Cat. | Reason | Target |
| --- | --- | --- | --- | --- | --- |
| tests/docs.rs | `the_readme_features_are_eight_short_bullets_at_most` | README.md read as text | K | A lint of the README: no binary, no production code runs. | Q6 |
| tests/docs.rs | `the_readme_sections_follow_the_cli_order` | README.md read as text | K | A lint of the README's section titles against a fixed list. | Q6 |

## Integration gaps (ruling 8)

Behaviours no test would cover against a real implementation once the fakes go, and what would cover them. Each runs the binary from tests/, live tests ignored unless asked and run by CI as cairn/spec/packaging.md sets for the live suites; container tests need a CI job starting the container.

| Behaviour | Covered today by | Real implementation | Notes |
| --- | --- | --- | --- |
| CardDAV writes: create, update, delete of cards and address books; a 412 on a stale ETag; a `PUT` into a missing collection; a duplicate `MKCOL` | scripted tests only | container: Radicale, and Stalwart's CardDAV; account: Fastmail CardDAV (credentialed suite to add), Google CardDAV cards in its `default` book (it cannot create one) | `CarddavCardUpdate`'s read-then-guarded-`PUT` against a real server too |
| CardDAV discovery: the `.well-known/carddav` probe and the move of the base URL, the principal walk | Fastmail anonymous refusal (server route) | container: Radicale and Stalwart (server route, the probe answered by a real server); account: Fastmail credentialed | |
| JMAP for Contacts reads and writes (RFC 9610): listing pages, guarded writes, a create into an unknown book, `mayCreateAddressBook` | anonymous refusal only | account: Fastmail (credentialed suite to add); container: Stalwart if its JMAP for Contacts serves address books | Fastmail is credentialed in the family (ruling 8) |
| Graph contact writes: create, guarded update and delete, folder create and delete, the folder walk over child folders | read-only credentialed suite | account: Microsoft test tenant, on throwaway folders | |
| People writes: create into a group and its membership, guarded update and delete, group create | read-only credentialed suite | account: Google pimalaya.org, on throwaway groups | as cairn/spec/testing/google-people.md does by hand |
| `account check` on a `home` block proving the credential with one `PROPFIND` (`propfind_home`) | anonymous 401 on Google | account: Google credentialed (home route), container: Radicale with a `home` block | |
| A proxy table (`proxy.url`, credentials resolved) reaching a server | unit tests of the refusal only | container: 3proxy in front of Radicale | |
| TLS provider and `tls.cert` on a CardDAV block | none | OS: a rustls server on a loopback socket with a test CA (a real TLS peer), or a container serving TLS | |

## Answered by the rulings

- Old Q1 and Q2 (orchestrations, no write after a refused guard): ruling 6, the ten O rows and `CarddavCardUpdate`.
- Old Q3 (the 94 binary tests): ruling 2, the binary on local files is integration; 92 are I, the two README lints are K (Q6).
- Old Q4 (tests on temporary stores): ruling 1, no network is the line; they stay unit tests in src/.
- Old Q5 (tests/carddav_id.rs connecting to 127.0.0.1:9): ruling 2, the operating system refusing the connection is a real implementation, no peer of the test answers; I.
- Old Q8 (live writes, no credentialed Fastmail): ruling 8, listed as gaps to fill.
- Test-only constructors and shared helpers across test modules: ruling 5, the helpers a rewrite needs are copied per test module.

## Questions for the owner

- Q1. Eighteen D deletions lean on library tests, several of them scripted or loopback tests the libraries' own inventories of 2026-12-14 rework (io-http tests/layer.rs, io-webdav tests/client.rs, io-net-std tests/net.rs). If a library's rework deletes one, the behaviour loses its only test: should the libraries' tasks list what cardamum leans on, or should cardamum's deletions wait for the libraries' revisions to land?
- Q2. tests/common.rs (281 lines) is a test-only module shared by the three live suites. Ruling 5 says copy it into each (about 840 lines), or does it apply to helpers that would otherwise live in production only, leaving a tests/ module shared by test binaries alone?
- Q3. Remove src/net/host.rs whole (the `app!` naming `io_net_std` directly) rather than keep a forwarding module: cairn/spec/packaging.md names "cardamum's net module over io-net-std's blocking one" and changes with it.
- Q4. People's `list_cards` also reads the group before its first page. Make it a third coroutine (`GpeopleCardList`, group read then the page loop with `holds_window`), or leave the listing's group read to `needs_group_read` and the live suite?
- Q5. Left without a test once the fakes go, beyond the gaps: the `client.disconnect()` before the composer, and each of the seven Graph folder commands routing its error through `folder_refusal` (the function itself stays tested). Accept, or one dispatch point for the Graph folder commands?
- Q6. The two README lints of tests/docs.rs run no production code: a CI step instead of a test, or keep them in tests/ as K?
- Q7. Extra top-level test modules beside the closing `mod tests` (layout of tests-002): src/cli.rs `usage_tests` (341), src/error.rs `account_tests` (485), src/account/check.rs `vdir_tests` (434) and `carddav_tests` (517), src/carddav/report/entries.rs `report_tests` (142). Merge each into its file's closing `mod tests` (feature gates moving to the items)?
- Q8. Convention taken here: a test whose substance is a cardamum mapping or decision is U (or O) even when it runs through a fake today, the fake recorded in Via; F is kept for tests with nothing of cardamum's in them (none here). Confirm, or count every fake-run test as F?
