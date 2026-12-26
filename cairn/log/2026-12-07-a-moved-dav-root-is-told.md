---
cairn: log
change: a-moved-dav-root-is-told
landed: 2026-12-07
---

# A moved DAV root is told

The `.well-known/carddav` probe of a bare `https` `carddav.server` warns when its redirect moves the DAV root to another origin, naming the configured origin and the target's (scheme, host, port), never a path or a userinfo. The probe still follows the target, as on master, the credential going there: the owner's ruling of 2026-12-07 on question 7 of the coroutine-v2 change, which also settled 1.1.0 as the next version, the one-minute connect and write deadlines and the lost CardDAV write not sent again (recorded in this change's proposal).

Verified: `a_probe_moving_to_another_origin_is_told_by_origin_alone`; clippy over the CI feature sets, all-features tests, `cargo deny`.

## Capabilities moved

- [backends](../spec/backends.md): *CardDAV probes a bare origin before walking* warns on a move to another origin, with a scenario.
