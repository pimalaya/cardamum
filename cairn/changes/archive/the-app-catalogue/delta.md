---
cairn: delta
change: the-app-catalogue
---

# Delta

## ADDED Requirements

### Requirement: Cardamum runs on io-free's app catalogue
Cardamum SHALL run every command of io-http, io-webdav, io-jmap, io-msgraph, io-gpeople and io-vdir on a catalogue it declares with io-free's `app!`, calling the library's extension traits (`WebdavRun`, `JmapRun`, `MsgraphRun`, `GpeopleRun`, `VdirRun`) or `app.run` for a coroutine no command wraps, and SHALL write no pump loop and build no host by hand. src/boot.rs declares the bootstrap catalogue (io-free-hosts' fs, env and process modules), on which the configuration loads (`pimalaya_config::toml::load`) and the secret commands run, lending them the terminal; src/net.rs the network catalogue (cardamum's net module over io-free-hosts' blocking one, and env), one `App` per network backend opened, built from the `NetView` of the backend's block (one profile from its `tls` and `proxy` tables through `pimalaya_config::net::profile_view`, the deadlines of "Network deadlines") and kept beside the session state its library lends to every command; src/vdir/app.rs the vdir catalogue (fs and random). The secrets a backend names (its credential and its proxy password) SHALL be resolved into the account's `SecretResolver` before its catalogue is built. src/ SHALL name no std client of a family crate, and a build SHALL take those crates with their `client` feature alone; the live suites mint their tokens through io-oauth's `Oauth20Run` on a catalogue of their own. io-pimdir is apart: cardamum keeps its 1.x blocking client, which does its own I/O. A family crate SHALL appear once in a build's dependency graph.

#### Scenario: A CardDAV-only build takes the client halves
- GIVEN `--no-default-features --features rustls-ring,carddav`
- WHEN `cargo tree -e normal,features` and `cargo tree -d` run
- THEN io-webdav and io-http show `client` and no `std`, and no family crate is listed twice

### Requirement: TLS provider features reach io-free-hosts alone
`rustls-ring`, `rustls-aws` and `native-tls` SHALL forward to io-free-hosts alone, the protocol crates declaring no TLS feature. `vendored` SHALL forward to io-free-hosts and io-pimdir.

### Requirement: The HTTP layer keeps one connection per origin and follows no redirect itself
The HTTP layer of each backend's session state SHALL keep at most one idle connection per origin and SHALL check it before reusing it, opening another when the server closed it. It SHALL hand a 3xx back to the coroutine that sent the request and never follow it itself, and SHALL decide a redirect a coroutine asks about as that coroutine proposes: the JMAP session discovery follows one with the credential within its origin and stops at another, the CardDAV discoveries stop, the `.well-known/carddav` probe reports its target. Only a 301, 302, 303, 307 or 308 whose `Location` resolves is a redirect.

#### Scenario: A REPL session outliving its connection
- GIVEN a REPL session whose CardDAV server closed the idle connection
- WHEN the next command writes a card
- THEN the layer finds the connection closed before writing, opens another and sends the write once

## MODIFIED Requirements

### Requirement: Network backends
CardDAV, JMAP, Microsoft Graph and Google People SHALL each call their library's commands (`WebdavRun`, `JmapRun`, `MsgraphRun`, `GpeopleRun`) on the backend's network catalogue, lent its session state (`WebdavSession`, `JmapClientState`, `MsgraphSession`, `GpeopleSession`). CardDAV reuses io-webdav's addressbook and card verbs over the resolved addressbook home set. JMAP reuses io-jmap's RFC 9610 `AddressBook` and `ContactCard` methods. Microsoft Graph maps contact folders, at every depth (each folder's `childFolders` listed in turn, every page read), to addressbooks, keyed by folder id and named by display name, over io-msgraph's `contact_folders` / `contacts` surface. Google People maps contact groups to addressbooks over io-people's `contactGroups` / `gpeople` surface.

### Requirement: Local storage backends
vdir SHALL call io-vdir's `VdirRun` commands on the vdir catalogue; pimdir SHALL adapt io-pimdir's blocking client. vdir stores each addressbook as an immediate subdirectory of `vdir.root` and each card as a `.vcf` file inside it, byte-faithfully. The unified card verbs (`card read`, `update`, `delete`) SHALL act on a `.vcf` item alone: an id naming an `.ics` item the collection also holds is `card-not-found`, as is an id no item can have (`a/b`), never read as a card, rewritten beside a `.vcf` or removed. A listed file opening no `BEGIN:VCARD` SHALL be a `card-unreadable` entry, not a row of nulls. pimdir is an offline cache a sync engine populates through io-pimdir, which holds both the store and the engine, and follows the cache requirements below.

### Requirement: The connection is opened by the call that needs it
`AddressbookClient` SHALL select its backend from the configuration without connecting, and open the connection on the first call that needs one. A command that never reaches the network therefore never opens a socket, and a command that runs a composer holds none open while the editor is up.

That last case is why the rule exists rather than being an optimization. A server closes an idle connection, and an editor session lasts minutes: a write landing after one reads the end of a socket whose far side is gone, and reports `unexpected end of file` for a card that is perfectly good. `card add -i` connects for the first time when it creates, after the editor has exited.

A command that must read before the editor SHALL drop that connection before spawning the composer, so the write after it opens a fresh one. `card update -i` is the only such command: it reads the card to seed the editor with it.

A catalogue SHALL open no connection when it is built. A protocol command on Graph, on People or on a `carddav.home` therefore connects at its first request; JMAP and a `carddav.server` send their discovery when the client is built.

### Requirement: A request lost with a reused connection is sent again only when it is safe
Every request of a network backend SHALL run on its catalogue: a command of the library's extension trait, or `app.run` over the session's own `run` for a request no command wraps (the `carddav report raw` REPORT, the `PROPFIND` `account check` sends a `carddav.home`, Graph's and People's raw sends and page links). A request whose reused connection is lost before any byte of its response SHALL be sent again once on a new connection when its method is safe (GET, HEAD, OPTIONS, TRACE, PROPFIND, REPORT), on CardDAV, JMAP, Graph and People alike. A write (PUT, DELETE, PROPPATCH, MKCOL, POST, PATCH) lost that way SHALL be written once and fail with the network error that lost it: its first attempt may have landed. No command SHALL write to or read from a connection by hand.

#### Scenario: A card write lost with its connection
- GIVEN a CardDAV server closing the connection as a `PUT` arrives on it
- WHEN `cardamum card update` sends that `PUT`
- THEN the command fails with the network error, the `PUT` written once

#### Scenario: A raw report after the server closed the connection
- GIVEN a CardDAV home set `/dav/` whose server closed the connection the client holds
- WHEN `cardamum --json carddav report raw "My Book" '<x/>'` runs
- THEN the REPORT is sent on that connection, then the same request on a fresh one, whose multistatus prints, where the command failed with `reached unexpected EOF`

### Requirement: Network deadlines
The network catalogue SHALL bound the connect to each resolved address, the TLS handshake, each read and each write at one minute, from one constant, src/net.rs `NET_TIMEOUT`, set as the deadlines of every `NetView` it builds. A deadline passing SHALL fail the command, and nothing SHALL be sent again for it.

#### Scenario: A server that accepts and never answers
- GIVEN a JMAP server accepting the connection and sending nothing
- WHEN a command reaches it
- THEN the command fails about one minute later, exit 1

### Requirement: CardDAV probes a bare origin before walking
Because a bare origin is not necessarily the context root (Fastmail serves contacts under `/dav/` and 404s everything else), the `server` route SHALL probe `.well-known/carddav` and follow its redirect before the principal walk whenever the server names no path and its scheme is `https` (the probe opens TLS, which a plain `http` port never answers), and SHALL follow it only when its target is `https`, ignoring any other with a warning: whoever serves the domain's web root would otherwise choose where the credential goes, `http` included. A `server` naming no scheme (no `://`) SHALL read as `https://` followed by it; one naming a scheme SHALL read as written, refused when it does not parse or names another scheme than `http` or `https`, never prefixed, so `https://host:99999` is refused rather than read as the host `https`. The probe SHALL run on the account's network catalogue, as io-http's `http_well_known` through the CardDAV session, sending no credential, and SHALL read as a redirect a 301, 302, 303, 307 or 308 only. When the target leaves the origin of `carddav.server` (another scheme, host or port), the probe SHALL warn, naming both origins and nothing else of either URL, since the credential follows the base URL there.

#### Scenario: A probe moving the DAV root to another origin
- GIVEN `carddav.server = "https://example.org"` whose `.well-known/carddav` answers 301 to `https://dav.other.example/dav/`
- WHEN any CardDAV command opens the account
- THEN the walk goes on at `https://dav.other.example/dav/` as before, and a warning names `https://example.org` and `https://dav.other.example`, with no path or userinfo

### Requirement: A DAV server may ask for no credentials
`CarddavAuthConfig` SHALL carry a credential-less variant alongside Basic and Bearer, spelled `auth = "none"`, which emits no `Authorization` header. `carddav.auth` SHALL be optional, a block naming none reading as `auth = "none"`: a server asking for no credential (Radicale with `auth = none`, a server behind a VPN or an authenticating reverse proxy) needs no key for it, as carillon reads its DAV blocks. A Basic `username` holding a colon SHALL be refused before anything is sent, the Basic credentials unable to carry it (RFC 7617 §2).

A server answering a request 401 to a block sending no credential SHALL fail with a message saying so, "CardDAV server answered 401: it asks for credentials, and the account configures no `auth`", above io-webdav's `WebDAV server returned HTTP 401`, on every command reaching CardDAV (the unified ones, the `carddav` namespace and `account check`), its code unchanged (`null`). A block naming a credential the server refuses fails as before, without the sentence.

#### Scenario: A block with no auth
- GIVEN an account whose `[carddav]` block names `server` and no `auth`
- WHEN the configuration is loaded
- THEN it loads, and every request goes without an `Authorization` header

#### Scenario: A server asking for credentials a block does not give
- GIVEN an account whose `[carddav]` block names no `auth`, its server answering 401
- WHEN `cardamum --json account check` runs
- THEN the `carddav` row is `ok: false`, `code` `null`, its `error` saying the server asks for credentials and the account configures no `auth`

### Requirement: A proxy is set per account and per backend
An account's `proxy` SHALL apply to every network backend of that account (CardDAV, JMAP, Microsoft Graph, Google People) whose own block names no `proxy`, and a backend's own `proxy` SHALL win over it. With neither, the connection SHALL read the first proxy variable that is set, `https_proxy` then `all_proxy` for an `https` server, `all_proxy` alone for a plain `http` one, lowercase before uppercase, an empty value counting as unset, honouring `no_proxy` and never proxying a loopback server; a value that is not a proxy URL SHALL fail the connection naming the variable, never fall through to the next one or to a direct connection. The tables are pimalaya-config's `ProxyConfig` and `TlsConfig`, projected onto io-free-hosts' net view, which decides each connection's route.

`proxy.url` SHALL take `socks5://`, `socks5h://` or `http://`. `https://` SHALL be refused, in `proxy.url` and in the environment alike, TLS to a proxy not being supported. The credentials of a proxy URL SHALL be percent-decoded, and refused when they could never authenticate (a SOCKS5 username without a password, a SOCKS5 username or password outside 1 to 255 octets, an HTTP username holding a colon). `proxy.username` and `proxy.password` SHALL override the URL's user info, the password being a secret like any credential; a password without a username SHALL be rejected.

#### Scenario: An https proxy in the environment
- GIVEN `https_proxy=https://proxy.corp:3128` and an account naming no `proxy`
- WHEN a command reaches a network backend
- THEN it fails naming `https_proxy` and that TLS to the proxy is not supported, nothing connected

### Requirement: Path fields are shell-expanded
A configuration field naming a filesystem path SHALL expand `~` and environment variables as the loader deserializes the value (pimalaya-config's `shell::expanded`, the variables read through the bootstrap catalogue), never at a call site, so a path written home-relative resolves against the real home rather than the current directory and no reader of the field can forget. An optional path SHALL carry `serde(default)` alongside its deserializer, an absent key never reaching it.

## REMOVED Requirements

### Requirement: Cardamum is an io-free host
Replaced by *Cardamum runs on io-free's app catalogue*: no host of cardamum's own is left.

### Requirement: TLS provider features reach pimalaya-stream alone
Replaced by *TLS provider features reach io-free-hosts alone*: pimalaya-stream is no longer a dependency.

### Requirement: The HTTP host keeps one connection per origin and follows no redirect itself
Replaced by *The HTTP layer keeps one connection per origin and follows no redirect itself*: the layer lives in each library's session state.
