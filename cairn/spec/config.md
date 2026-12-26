---
cairn: spec
capability: config
status: current
---

# Configuration

Configuration is loaded by pimalaya-config from a TOML file. The schema ([config.rs](../../src/config.rs)) is multi-account: a top-level block of shared options plus named `[accounts.<name>]` blocks, each carrying one or more backend sub-blocks. The full field reference lives in [config.sample.toml](../../config.sample.toml).

### Requirement: Canonical paths and overrides
Without `-c/--config`, the configuration SHALL load every existing canonical path as a layer, in this order: `$XDG_CONFIG_HOME/cardamum/config.toml`, `$HOME/.config/cardamum/config.toml`, `$HOME/.cardamumrc`, each deep-merged on top of the ones before, paths naming the same file read once. `-c/--config` SHALL replace the canonical paths entirely. It MAY be repeated: the first path is the base and the next ones are deep-merged on top, in order. Each occurrence SHALL be one path, never split on a delimiter, and no environment variable SHALL be read for it.

### Requirement: Account resolution is explicit or default
`cli::resolve_account` SHALL load the configuration through pimalaya-config's `TomlConfig::load` and take the account through its `take_account`: the one named by `-a`, `default` being a name like any other, else, when `-a` is absent or empty, the one marked `default = true`. A config that exists but lacks the requested account, or has no default, is a hard error naming the fix. When no configuration is found at all, a command needing one SHALL fail with a `ConfigMissingError` naming the path it looked at (the first `-c` path, else the default location) and pointing at the documented sample, unless a person meets the welcome instead. Cardamum SHALL NOT prompt to create a configuration, nor write one.

### Requirement: Account resolution failures name what is missing
Each of the three ways account resolution fails SHALL name what is missing and what to do about it: a missing configuration names the path it looked for, a missing named account lists the accounts the configuration does hold (and, for the name `default`, says to omit `-a` to take the account marked default), and a missing default names both ways of picking one. An account not taken SHALL carry its code under `--json`, read from pimalaya-config's `AccountError`: `account-missing` (`Missing`), `account-default-missing` (`NoDefault`) and `account-default-several` (`SeveralDefaults`).

#### Scenario: `-a default` names an account
- GIVEN `[accounts.a]` marked `default = true` and no account named `default`
- WHEN `cardamum --json -a default account capability` runs
- THEN it exits 1, its failure object coded `account-missing`, its error saying to omit `-a`

### Requirement: One backend block per backend
Each account block SHALL carry at most one sub-block per backend (`vdir`, `pimdir`, `carddav`, `jmap`, `msgraph`, `gpeople`), each deserialized with `deny_unknown_fields` when its backend is compiled in. An account may declare several, and `--backend` picks between them (see [backends.md](backends.md)).

### Requirement: An unknown key is refused
Every table of the configuration, the root and each account included, SHALL refuse a key it does not know, failing the load with the key's name, so a typo is an error rather than a silently ignored option. The block of a backend the build leaves out SHALL load unread, so one file serves every build; a command reaching that backend fails coded `backend-not-built` (see [backends.md](backends.md), "A backend left out of the build is named"). A key inside such a block is not checked by that build. The account's `tls` and `proxy` tables SHALL be read in every build, one with no network backend included, so every build refuses a malformed one alike.

#### Scenario: A typo in an account
- GIVEN `[accounts.example]` holding `defualt = true`
- WHEN the configuration is loaded
- THEN it fails naming the unknown field `defualt`

### Requirement: Secrets are read, never written
A credential field SHALL be a pimalaya-config `Secret`: a raw value in the file, or a command whose stdout is the secret (an argv array for a known keyring provider or token broker, a string for a shell command). Cardamum only ever reads a secret; it never stores, refreshes or issues one. An OAuth 2.0 token therefore comes from an external broker such as Ortie, and a missing secret surfaces when the account is tested.

### Requirement: A credential command is spawned once per account
The backends of one account SHALL resolve their credentials and their proxy passwords through io-pim's `pim_secret_resolve` and one `PimMemo`, which the session holds and lends to a client for the time of a command (src/session.rs), so each distinct command is spawned once and its value handed to every field naming it. `account check` reaches every configured backend, so an account naming one `pass` entry from its `carddav` and `jmap` tables would otherwise pay two key unlocks for one entry, and the reconnection that follows a composer keeps the memo. A secret a server refuses SHALL be forgotten, so an account of two backends sharing one may run its command again after the first is refused.

Distinctness SHALL be the command as the configuration wrote it: a shell line and the argv spelling that runs it are two commands, since reading one as the other means guessing what the configuration meant. A raw secret resolves to itself, having nothing to spawn.

The memo SHALL live no longer than the account a session loaded: it holds plaintext, so a failed command clears it with that account ("A session keeps its connections and drops them on a failure", backends).

### Requirement: Path fields are shell-expanded
A configuration field naming a filesystem path SHALL expand `~` and environment variables as the loader deserializes the value (pimalaya-config's `shell::expanded`, the variables read through `App::local`), never at a call site, so a path written home-relative resolves against the real home rather than the current directory and no reader of the field can forget. An optional path SHALL carry `serde(default)` alongside its deserializer, an absent key never reaching it.

### Requirement: The vdir home is `vdir.root`
An account's `vdir` block SHALL name the vdir home, the directory holding one address book per immediate subdirectory, in `root`, its `~` and environment variables expanded as it is read ("Path fields are shell-expanded"), as `pimdir.root` names a store. `vdir.home-dir`, the key v0.3 read, SHALL be refused as any unknown key is (serde's `unknown field`), with no sentence of its own. A build without `vdir` loads the block unread.

#### Scenario: A v0.3 vdir home
- GIVEN an account holding `vdir.home-dir = "~/Contacts"`
- WHEN `cardamum --json addressbook list` runs
- THEN it exits 1, ``unknown field `home-dir` `` in `sources`

#### Scenario: The same home under `root`
- GIVEN an account holding `vdir.root = "~/Contacts"`
- WHEN the configuration is loaded
- THEN the vdir home is the Contacts directory of the user's home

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

### Requirement: The composer is a command, not a library
`card.composer` SHALL name a command, at the top level and per account, rather than cardamum linking one editor in. What crosses the boundary is a path to a file holding vCard bytes, so the value can be tCard today and a graphical editor tomorrow, and cardamum learns no projection, no TOML and no editor.

It SHALL be a pimalaya-config `CommandConfig`, taking the shell line and the argv list every other command field takes. The command must block until the edit is done, which the documentation SHALL say, since a graphical editor returning immediately is the way this fails in practice.

### Requirement: TLS is set per account and per backend
Every network backend block SHALL take a `tls` table spelled as pimalaya-config's toml.md writes it (*Every binary spells its TLS table alike*) and as Himalaya's: `provider` (`rustls` or `native-tls`), `rustls.crypto` (`aws` or `ring`), `cert` (a PEM certificate to trust) and `client` (`cert` and `key`, a PEM client certificate and its PEM private key, PKCS#8 under native-tls, both required once `client` is given), each optional, its paths shell-expanded. An account MAY carry a `tls` table of the same keys, which each network backend's `tls` SHALL take from, field by field, for what it leaves unset, `client` as one so a certificate is never paired with another table's key. A key the table does not read SHALL be refused by serde's `deny_unknown_fields` alone.

#### Scenario: A backend table over the account's
- GIVEN an account holding `tls.provider = "native-tls"`, `tls.cert = "/ca.pem"` and `tls.client`, and its `carddav.tls.cert = "/dav.pem"`
- WHEN the configuration is loaded
- THEN that backend runs native-tls trusting `/dav.pem` and presenting the account's client certificate, and every other network backend of the account native-tls trusting `/ca.pem`

### Requirement: A proxy is set per account and per backend
An account's `proxy` SHALL apply to every network backend of that account (CardDAV, JMAP, Microsoft Graph, Google People) whose own block names no `proxy`, and a backend's own `proxy` SHALL win over it. With neither, the connection SHALL read the first of `all_proxy` and `https_proxy` that is set, lowercase before uppercase, an empty value counting as unset, honouring `no_proxy`; a value that is not a proxy URL SHALL fail the connection naming the variable, never fall through to the next one or to a direct connection. The tables are pimalaya-config's `ProxyConfig` and `TlsConfig`, projected onto io-net-std's net view, which decides each connection's route.

`proxy.url` SHALL take `socks5://`, `socks5h://` or `http://`. `https://` SHALL be refused, in `proxy.url` and in the environment alike, TLS to a proxy not being supported. The credentials of a proxy URL SHALL be percent-decoded, and refused when they could never authenticate (a SOCKS5 username without a password, a SOCKS5 username or password outside 1 to 255 octets, an HTTP username holding a colon). `proxy.username` and `proxy.password` SHALL override the URL's user info, the password being a secret like any credential; a password without a username SHALL be rejected. The URL SHALL be checked first, a refused one failing with its reason as the error itself, and the password SHALL be resolved only beside a username, so no secret command runs for a refused table.

#### Scenario: An https proxy in the environment
- GIVEN `https_proxy=https://proxy.corp:3128` and an account naming no `proxy`
- WHEN a command reaches a network backend
- THEN it fails naming `https_proxy` and that TLS to the proxy is not supported, nothing connected

### Requirement: A missing configuration meets a person with the welcome
When no configuration exists at the first `-c` path or the default location, and stderr is a terminal with `--json` off, a bare `cardamum`, every command resolving an account and `account list` SHALL print pimalaya-cli's welcome on stderr and exit 1, printing nothing on stdout. The welcome SHALL frame Cardamum in one sentence, name the missing path, give the commands creating it from config.sample.toml (copied from share/doc/cardamum next to the binary when it is installed, downloaded with `curl` otherwise), invite the reader to edit it, and give the `addressbook list` command carrying the `-c` paths. Otherwise the missing-configuration error SHALL stand, as the failure object under `--json`.

### Requirement: A bare invocation shows the help
A bare `cardamum` SHALL print the help when a configuration exists, a broken one included, its error left to the first command reading it. Without one it SHALL fail as a command resolving an account does, the welcome or the error. Nothing prompts. Under `--json` it SHALL fail coded `usage-invalid`, exit 2, without reading the configuration (pimalaya-cli `clap::meet_bare_invocation`).

### Requirement: One default account
Resolving the default account SHALL fail, naming them sorted, when several accounts are marked `default = true` once the configuration is loaded, layers and `-c` files merged. An account named with `-a` SHALL still resolve.

### Requirement: No colour is configured
The configuration SHALL hold no colour and no table shape. The tables v0.3 read for them (`table` at the root and in an account, the top-level `account`, `addressbook.list` and `card.list.table`) SHALL be refused as any unknown key is (serde's `unknown field`), with no sentence of their own.

#### Scenario: A v0.3 table preset
- GIVEN a configuration holding `table.preset`
- WHEN it is loaded
- THEN it fails with ``unknown field `table` ``

### Requirement: CardDAV resolves no domain
`carddav.discover`, the key v0.3 read, SHALL be refused as any unknown key is (serde's `unknown field`); `carddav.server` names the server (Fastmail's `https://carddav.fastmail.com/dav/`) and `carddav.home` the address book home on Google. A build without `carddav` loads the block unread.

#### Scenario: A v0.3 discover route
- GIVEN an account holding `carddav.discover = "fastmail.com"`
- WHEN a command loads the configuration
- THEN it fails with ``unknown field `discover` ``

### Requirement: A CardDAV account names its ALPN identifiers
`carddav.alpn` SHALL list the ALPN protocol identifiers offered during the TLS handshake, `["http/1.1"]` by default, as `jmap`, `msgraph` and `gpeople` do. The identifiers are offered under rustls and native-tls alike, and an empty list offers none.

### Requirement: One sample configuration, with a section per backend
config.sample.toml SHALL take Himalaya's shape: one `[accounts.example]` table with `default = true` active, then each key commented on its own line as `#key = value`, a tab and a one-line note, an alternative value in brackets at the end of the note, and an alternative auth as its own paragraph. The account keys come first (card, addressbook, `proxy` and `tls` as flat keys), then one section per backend under a one-line heading (CardDAV, JMAP, Microsoft Graph, Google People, vdir, pimdir), the per-backend `alpn`, `tls` and `proxy` keys shown once under a Network heading. Provider settings live in the README's recipes. A test SHALL parse the sample as written and once per rank fully uncommented, each field taking its value of that rank and a replacing paragraph standing in for the one above it from rank 2, through the loader `-c` uses, `example` resolving as the default account and, uncommented, declaring a backend.

### Requirement: A JMAP server names its scheme
`jmap.server` SHALL take the schemes `http`, `https`, `jmap` and `jmaps`. Cardamum SHALL read `jmap` as `http` and `jmaps` as `https` before the session is read, the host, the port and the path kept, and SHALL refuse any other scheme naming the four allowed. A `jmap` or `jmaps` server naming no host SHALL be refused before anything is sent, and a host that is not ASCII with the Punycode hint `https` gives.

#### Scenario: A server spelled with the JMAP scheme
- GIVEN an account holding `jmap.server = "jmaps://mail.example.org"`
- WHEN a command reaches JMAP
- THEN the session is read at `https://mail.example.org/.well-known/jmap`
