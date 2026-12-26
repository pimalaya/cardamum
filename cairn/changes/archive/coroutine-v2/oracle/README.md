---
cairn: change
id: coroutine-v2
part: oracle
---

# The oracle of coroutine-v2

Two cardamum binaries run the same command list on fresh state, and what they print and send is compared: the released one and the migrated one, case by case (exit status, `--json` output, `code`), plus every request the Graph and People backends send. A difference is either one of the expected differences below or a defect.

## Running it

Build the tools once, then start the servers, run each binary, normalize both runs and compare:

```sh
nix develop /path/to/cardamum --command cargo build --manifest-path oracle/tools/Cargo.toml
export ORACLE_STATE=/some/dir ORACLE_TOOLS=/path/to/tools/target/debug
oracle/servers.sh up
oracle/run.sh old-binary runs/old
oracle/run.sh new-binary runs/new
oracle/normalize.sh runs/old
oracle/normalize.sh runs/new
oracle/compare.sh runs/old runs/new
oracle/servers.sh down
```

`run.sh BINARY OUTDIR LEG...` runs the named legs alone. Ports default to 18580 (Stalwart), 18581 (Radicale), 18582 (responder) and 18583 (silent server), each movable through `ORACLE_*_PORT`; the containers are named after `ORACLE_PREFIX`. Docker, jq and curl are needed.

## What it holds

- servers.sh: a Stalwart 0.16 (JMAP, CardDAV) and a Radicale (CardDAV) on loopback, and a fresh user on both per run.
- run.sh: the runner. Each run gets its own user, vdir tree (copied from fixtures/vdir), pimdir store (made by tools' `seed-pimdir`), responder and silent server; the proxy variables of the caller are cleared.
- config.toml: the accounts every leg uses, filled in by run.sh.
- legs/: the command lists, 306 cases. vdir (the unified verbs, the vdir commands and the tree after them), pimdir (a store read and queued into), jmap and carddav (both servers, refusals, a wrong password, a refused redirect, 404, 409 and 412), msgraph and gpeople (through the responder), proxy (the proxy variables and keys), session (a piped REPL and an MCP exchange, over vdir and JMAP), deadline (a server that accepts and never writes, over TLS and over plain HTTP; a minute or more each).
- tools/: `responder`, a loopback HTTP `CONNECT` proxy that terminates TLS with a CA of its own and answers fixtures/routes (Graph and People live on fixed origins no key moves; the accounts reach it through `proxy.url` and trust it through `tls.cert`), logging each request; `seed-pimdir`; `silent`.
- normalize.sh and normalize.jq: what a run or a server assigns is hidden (the run's paths and user, UUIDs, long hex digests, timestamps, Stalwart's numeric entity tags and account ids, the order of members named at random), nothing else.
- compare.sh: `diff -ru` of two normalized runs.

## Checks of the oracle itself

- Old against old, on 2026-12-07: the released binary run twice gives an empty diff over the 306 cases and the request log.
- A planted change is seen: a build of master whose vdir `addressbook-not-found` sentence was changed differs in exactly the two cases that print it, nothing else.

## Expected differences

Each row of the proposal's table of inherited differences, and what the full run of 2026-12-07 (master against the migrated binary, all features) showed for it. 20 of the 307 normalized files differ, each one below; the 287 others are identical, the Graph and People legs and their request log included.

| Row | Difference | Cases, as measured |
|---|---|---|
| 1 | An `https://` proxy URL is refused | px-https-scheme: exit 0 becomes 1, `invalid https_proxy` in `sources`; px-key-https: still exit 1, its text the refusal where it was the refused connection to the proxy |
| 2 | The first proxy variable set is the only one read, an invalid one fails | px-invalid-first, px-noscheme-first: exit 0 becomes 1, `invalid all_proxy` in `sources`; the request log loses the three `GET /v1.0/me` rows 1.0.0 sent through the next variable (with px-https-scheme's) |
| 3 | Proxy credentials are percent-decoded, refused when they could never authenticate | px-socks-nopass: still exit 1, refused at parse (`SOCKS5 password empty`) where 1.0.0 failed connecting; px-key-creds identical (the responder ignores credentials) |
| 4 | A CardDAV write lost on a reused connection fails; a lost GET is sent again | none: no server here drops a kept connection; unit tests of D1 cover the resend |
| 5 | The connect and the TLS handshake are bounded at one minute | dl-tls, dl-plain: both binaries give up after a minute, same exit and `code`; only the text differs (row 10) |
| 6 | JMAP follows the session's origins | none: the loopback Stalwart names its own origin |
| 7 | Graph, People and a CardDAV `home` connect at their first request | none visible |
| 8 | Only 301, 302, 303, 307 and 308 redirect | cd-bare-list, cd-bare-discover: same exit and `code`, `WebDAV server returned unexpected redirect to <url>` for `WebDAV server redirected to <url> during a non-redirectable operation` |
| 9 | ALPN offered under native-tls | none: the oracle builds rustls |
| 10 | Error text one level per message | the five vdir unreadable-file cases (`Permission denied on path` under `Vdir filesystem request on <path> failed`), and the texts of rows 5 and 8; same exit and `code` everywhere |
| 11 | vdir writes flushed, staged on random names | none visible: the vdir tree after the leg is identical |
| 12 | MSRV 1.92 | none |

Not a difference: cd-rd-card-list, cd-rd-card-list-page, cd-rd-query-defined, cd-sd-card-list and cd-sd-card-list-page list two cards whose ids the binary mints at random and both binaries sort by id, so which comes first, and which fills a one-card page, changes from run to run (both runs checked sorted). A limit of the oracle: a CardDAV listing of minted ids is compared on its content only.
