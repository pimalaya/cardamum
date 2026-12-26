---
cairn: delta
change: a-moved-dav-root-is-told
---

# Delta

## ADDED Requirements

None.

## MODIFIED Requirements

In cairn/spec/backends.md:

### Requirement: CardDAV probes a bare origin before walking
Because a bare origin is not necessarily the context root (Fastmail serves contacts under `/dav/` and 404s everything else), the `server` route SHALL probe `.well-known/carddav` and follow its redirect before the principal walk whenever the server names no path and its scheme is `https` (the probe opens TLS, which a plain `http` port never answers), and SHALL follow it only when its target is `https`, ignoring any other with a warning: whoever serves the domain's web root would otherwise choose where the credential goes, `http` included. A `server` naming no scheme (no `://`) SHALL read as `https://` followed by it; one naming a scheme SHALL read as written, refused when it does not parse or names another scheme than `http` or `https`, never prefixed, so `https://host:99999` is refused rather than read as the host `https`. The probe SHALL run on the account's HTTP host, as io-http's `http_well_known`, sending no credential, and SHALL read as a redirect a 301, 302, 303, 307 or 308 only. When the target leaves the origin of `carddav.server` (another scheme, host or port), the probe SHALL warn, naming both origins and nothing else of either URL, since the credential follows the base URL there.

#### Scenario: A probe moving the DAV root to another origin
- GIVEN `carddav.server = "https://example.org"` whose `.well-known/carddav` answers 301 to `https://dav.other.example/dav/`
- WHEN any CardDAV command opens the account
- THEN the walk goes on at `https://dav.other.example/dav/` as before, and a warning names `https://example.org` and `https://dav.other.example`, with no path or userinfo

## REMOVED Requirements

None.
