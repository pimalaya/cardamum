---
cairn: delta
change: on-endpoints
---

## MODIFIED Requirements

What a user of v1.0.0 sees change with the move, one line each. The requirements themselves are folded into the spec (backends, commands, config, packaging, projection, repl). The changelog marks the first two as breaking.

### Outputs

- `account capability` names `backends`, a list, in place of `backend` (S3), as do the description and the output schema of the MCP tool `account_capability`, the only tool that changes.
- `account check` prints an event per backend, `backend-checked` under `--json`, `Checking <backend>…` on a terminal, before its result, whose text is a count followed by the failed backends (S3). The JSON of the result is unchanged, and `json-schema` gains the schema of the event, `cardamum-account-check.events`.
- The details of the capability tables are cut to 50 characters at most, `address book` for `addressbook` in them: `account capability`, the `Backends:` footer of `--help` (the default build included: `card delete`, `addressbook create`) and the refusals quoting them (C3).
- A build leaving backends out names the ones it carries alone, in `--help` and in `account capability` (R5).

### Sessions (REPL and MCP)

- The account is loaded once, a secret command runs once and each backend connects once per client (one for the unified commands, one for the raw ones) while the commands succeed, where every raw command did it all again.
- A failed command forgets the account, its secrets and the raw connections, so a corrected file is read again as in v1. A file changed or deleted while every command succeeds is not: a moved `default` no longer switches the account.
- A raw command runs on a kept connection and secret: a token rotated, or a connection lost during a write, fails that one command, as it already failed a unified one.
- A JMAP, Graph or People command goes on, on a new connection, after the server closed the idle one, writes included, where it failed.
- An account of two backends sharing one secret may run its command again after the first backend is refused, a refused secret being forgotten.

### Errors

- A refused connection reads `HTTP send failed: cannot connect`, then `Network request failed`, `connect <address>` and its cause (`Connection refused (os error 111)`) in `sources`, where it read `connect <address>` first: the address is one level of the chain.
- A JMAP session read refused with 403 or 429 is coded `permission-denied` or `rate-limited`, where it printed `null`.
- A 401 from a CardDAV block without `auth`, met by the write that follows a composer, shows under `Cannot edit vCard ..`.
- A refusal naming a quota beside the invalid vCard is coded `quota-exceeded` and loses the hint on the vCard, which v1 added to any 400 or 403 naming one.
- A pimdir store whose address books cannot be listed for an SQLite reason reads `List pimdir accounts`, coded, where it read `List pimdir collections`, uncoded.
- A JMAP card listing whose request is lost names `ContactCard/query failed`, where it named the `AddressBook/get` that followed on the dead connection. That request now goes out on a new one.
- A JMAP block with both a wrong `server` and a wrong proxy reports the proxy first.
- A Google person stored without a property too long, then refused by its group, warns `card stored without ..` where the warning named the id.

The foundation (step 2 of proposal.md) changed the texts of the network, proxy, secret and timeout errors, those of a vdir filesystem failure (`Vdir filesystem request on <path> failed`, its cause in `sources`) and those of JMAP, Graph and People, now one level per message. Before connecting, it refuses a username holding a colon, SOCKS5 credentials of a wrong length, a proxy named `https://` and a first proxy variable of the environment that is no proxy URL. See the changelog, Unreleased.
