---
cairn: tasks
change: the-app-catalogue
---

# Tasks

- [x] src/boot.rs: the bootstrap catalogue, `load` and `secret`
- [x] src/net.rs and src/net/host.rs: the network catalogue, `App::build`, the net module and its scripted twin; src/http.rs removed, its tests moved
- [x] src/vdir/app.rs: the vdir catalogue; src/vdir/host.rs removed
- [x] CardDAV, JMAP, Microsoft Graph and Google People on their extension traits, each client an `App` beside its session
- [x] vdir on `VdirRun`
- [x] Configuration on pimalaya-config's `net` tables and loader, secrets through one resolver, the composer from `argv`
- [x] Manifest, pins and features; the live suites on `Oauth20Run`
- [x] Tests: 314 unit and 88 integration passing, 19 live ignored, as before
- [x] fmt, clippy over the CI feature sets, rustdoc
- [x] README checked, CONTRIBUTING, CHANGELOG, spec folded, log
