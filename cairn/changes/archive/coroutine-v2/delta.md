---
cairn: delta
change: coroutine-v2
---

# Delta

What the migration adds to, rewrites in and removes from cairn/spec, as planned on 2026-12-07. Each entry names its spec file. Nothing here is folded until the code lands, and an entry resting on an open question of the proposal says so.

## ADDED Requirements

### Requirement: Cardamum is an io-free host
Belongs to cairn/spec/packaging.md.

Cardamum SHALL run every coroutine of io-http, io-webdav, io-jmap, io-msgraph, io-gpeople and io-vdir on a host of its own. src/http.rs `HttpHost` runs io-http's `HttpLayer` over pimalaya-stream's `NetHost` and implements `WebdavClient`, `JmapClient`, `MsgraphClient` and `GpeopleClient` over the context each backend gives it. src/vdir/host.rs `VdirHost` implements `VdirClient` over pimalaya-stream's `FsHost`, drawing the random bytes of each write itself. src/ SHALL name no std client of a family crate, and a build SHALL take those crates with their `client` feature and without `std` (question 3 of the proposal). io-oauth's std client MAY stay in the live suites, which mint their tokens with it. io-pimdir is apart: cardamum keeps its 1.x blocking client, which does its own I/O. A family crate SHALL appear once in a build's dependency graph.

#### Scenario: A CardDAV-only build
- GIVEN `--no-default-features --features rustls-ring,carddav`
- WHEN `cargo tree -e normal,features` and `cargo tree -d` run
- THEN io-webdav and io-http show `client` and no `std`, and no family crate is listed twice

### Requirement: TLS provider features reach pimalaya-stream alone
Belongs to cairn/spec/packaging.md.

`rustls-ring`, `rustls-aws` and `native-tls` SHALL forward to pimalaya-stream alone, the protocol crates declaring no TLS feature. `vendored` SHALL forward to pimalaya-stream and io-pimdir.

### Requirement: Minimum Rust version
Belongs to cairn/spec/packaging.md.

`rust-version` SHALL be 1.92, the family's single MSRV.

### Requirement: Network deadlines
Belongs to cairn/spec/backends.md.

Every network host SHALL bound the connect to each resolved address, the TLS handshake, each read and each write at one minute, from one constant, src/net.rs `NET_TIMEOUT`. A deadline passing SHALL fail the command, and nothing SHALL be sent again for it.

#### Scenario: A server that accepts and never answers
- GIVEN a JMAP server accepting the connection and sending nothing
- WHEN a command reaches it
- THEN the command fails about one minute later, exit 1

### Requirement: The HTTP host keeps one connection per origin and follows no redirect itself
Belongs to cairn/spec/backends.md.

The HTTP host SHALL keep at most one idle connection per origin and SHALL check it before reusing it, opening another when the server closed it. It SHALL hand a 3xx back to the coroutine that sent the request and never follow it itself, and SHALL decide a redirect a coroutine asks about as that coroutine proposes: the JMAP session discovery follows one with the credential within its origin and stops at another, the CardDAV discoveries stop, the `.well-known/carddav` probe reports its target. Only a 301, 302, 303, 307 or 308 whose `Location` resolves is a redirect.

#### Scenario: A REPL session outliving its connection
- GIVEN a REPL session whose CardDAV server closed the idle connection
- WHEN the next command writes a card
- THEN the host finds the connection closed before writing, opens another and sends the write once

### Requirement: A credential stays on its server's origins
Belongs to cairn/spec/backends.md.

A credential SHALL go only to the origin the configuration names and to the origins that server's own session names. JMAP sends to `jmap.server`, then to the origins of the session it read there, a session read over `https` and naming another scheme being refused. Microsoft Graph and Google People send to their API origin alone: a page link, a delta link or a `request` URL off it SHALL be refused before anything is sent. CardDAV sends to the origin of `carddav.server` or `carddav.home`, or to the `https` target its `.well-known/carddav` probe was redirected to, and a discovery that would go on at another origin SHALL fail naming it.

#### Scenario: A Graph page link naming another host
- GIVEN Graph answering a folder listing whose `@odata.nextLink` names another host
- WHEN `cardamum addressbook list` runs
- THEN it fails, and nothing was sent to that host

### Requirement: A vdir write is flushed and staged
Belongs to cairn/spec/backends.md.

A card or a metadata file the vdir backend writes SHALL be staged on a temporary file named after fresh random bytes, flushed, renamed, and its directory flushed, before the write is reported done. A temporary file left behind SHALL never be replaced: the write fails naming it. A directory flush that fails SHALL fail the write although the item is already renamed in place, as io-vdir reports it, so a `card add` retried after such a failure, its id minted anew, may store the card twice.

### Requirement: A JMAP server names its scheme
Belongs to cairn/spec/config.md.

`jmap.server` SHALL take the schemes `http`, `https`, `jmap` and `jmaps`. Cardamum SHALL read `jmap` as `http` and `jmaps` as `https` before the session is read, the host, the port and the path kept, and SHALL refuse any other scheme naming the four allowed.

#### Scenario: A server spelled with the JMAP scheme
- GIVEN an account holding `jmap.server = "jmaps://mail.example.org"`
- WHEN a command reaches JMAP
- THEN the session is read at `https://mail.example.org/.well-known/jmap`

## MODIFIED Requirements

### The introduction of packaging.md
Belongs to cairn/spec/packaging.md.

"it drives the sans-I/O io-* libraries through their blocking `*Std` clients" becomes: it is an io-free host, running the libraries' coroutines on hosts of its own built on pimalaya-stream's `NetHost` and `FsHost`.

### The introduction of backends.md
Belongs to cairn/spec/backends.md.

"Each backend is a `<Proto>Client` wrapper over the io-* `*Std` client" becomes: a `<Proto>Client` wrapper over cardamum's own host, which implements the library's client trait (for pimdir, over the store handle, as before).

### Requirement: Network backends
Belongs to cairn/spec/backends.md.

"SHALL each adapt their io-* high-level client" becomes: SHALL each call the methods of their library's client trait (`WebdavClient`, `JmapClient`, `MsgraphClient`, `GpeopleClient`), implemented on cardamum's HTTP host. The rest stands.

### Requirement: Local storage backends
Belongs to cairn/spec/backends.md.

"vdir and pimdir SHALL adapt io-vdir and io-pimdir" becomes: vdir SHALL call io-vdir's `VdirClient` trait, implemented on `VdirHost`; pimdir SHALL adapt io-pimdir's blocking client. The rest stands.

### Requirement: A closed CardDAV connection is reopened
Belongs to cairn/spec/backends.md. Retitled: A request lost with a reused connection is sent again only when it is safe.

Every request of a network backend SHALL run through the host: a method of the library's client trait, or the trait's `run` for a request it has no method for (the `carddav report raw` REPORT, the `PROPFIND` `account check` sends a `carddav.home`). A request whose reused connection is lost before any byte of its response SHALL be sent again once on a new connection when its method is safe (GET, HEAD, OPTIONS, TRACE, PROPFIND, REPORT), on CardDAV, JMAP, Graph and People alike. A write (PUT, DELETE, PROPPATCH, MKCOL, POST, PATCH) lost that way SHALL be written once and fail with the network error that lost it: its first attempt may have landed. No command SHALL write to or read from a connection by hand. The scenario "A raw report after the server closed the connection" stands, a REPORT being safe.

#### Scenario: A card write lost with its connection
- GIVEN a CardDAV server closing the connection as a `PUT` arrives on it
- WHEN `cardamum card update` sends that `PUT`
- THEN the command fails with the network error, the `PUT` written once, where 1.0.0 sent it again

### Requirement: The connection is opened by the call that needs it
Belongs to cairn/spec/backends.md.

Added to it: a host opens no connection when it is built. A protocol command on Graph, on People or on a `carddav.home` therefore connects at its first request, where 1.0.0 connected when the client was built; JMAP and a `carddav.server` still send their discovery when the client is built. The composer rule stands.

### Requirement: account check proves a CardDAV home
Belongs to cairn/spec/backends.md.

"The `home` route connects without a request" becomes: the `home` route sends nothing, and opens no connection, until its first request. The `PROPFIND` stays the check's alone.

### Requirement: CardDAV probes a bare origin before walking
Belongs to cairn/spec/backends.md.

Added to it: the probe runs on the account's HTTP host, as io-http's `http_well_known`, and reads as a redirect a 301, 302, 303, 307 or 308 only. The https-only rule and the `server` parsing stand.

### Requirement: A proxy is set per account and per backend
Belongs to cairn/spec/config.md.

The environment sentence becomes: with neither, the connection SHALL read the first of `all_proxy` and `https_proxy` that is set, lowercase before uppercase, an empty value counting as unset, honouring `no_proxy`; a value that is not a proxy URL SHALL fail the connection naming the variable, never fall through to the next one or to a direct connection. Added to the URL sentence: `https://` SHALL be refused, in `proxy.url` and in the environment alike, TLS to a proxy not being supported; the credentials of a proxy URL SHALL be percent-decoded, and refused when they could never authenticate (a SOCKS5 username without a password).

#### Scenario: An https proxy in the environment
- GIVEN `https_proxy=https://proxy.corp:3128` and an account naming no `proxy`
- WHEN a command reaches a network backend
- THEN it fails naming `https_proxy` and that TLS to the proxy is not supported, nothing connected

### Requirement: A CardDAV account names its ALPN identifiers
Belongs to cairn/spec/config.md.

Added to it: the identifiers are offered under rustls and native-tls alike, and an empty list offers none.

## REMOVED Requirements

None. Every requirement the migration makes false is rewritten above, and io-pimdir's requirements do not move.
