//! # Google live suite
//!
//! The binary against the People API and Google's CardDAV server.
//! `anonymous` runs a made-up token, touching no account. `credentialed`
//! reads the test Workspace's contacts with a token the suite mints for a
//! service account acting as `CARDAMUM_GOOGLE_SERVICE_ACCOUNT_SUBJECT`
//! (RFC 7523 section 2.1), its key read from
//! `CARDAMUM_GOOGLE_SERVICE_ACCOUNT_KEY` or the file
//! `CARDAMUM_GOOGLE_SERVICE_ACCOUNT_KEY_FILE` names. It only reads.
//!
//! Both accounts are sections of config.sample.toml: Google People, and
//! CardDAV with its bearer token and its address book home on Google, the
//! subject's in `credentialed`.
//!
//! Run with `cargo test --test google -- --ignored`. A failure never shows
//! a token: the binary reads it from its environment only.

#![cfg(all(feature = "gpeople", feature = "carddav"))]

/// The helpers of the suite: the account configuration it writes, the
/// built binary run against it with an access token in its environment
/// and the backend sections of config.sample.toml.
mod common {
    use std::{
        env, fs,
        path::{Path, PathBuf},
        process::{Command, Output, Stdio},
    };

    use serde_json::Value;

    /// The variable the binary reads its access token from.
    pub const TOKEN_VAR: &str = "CARDAMUM_TEST_TOKEN";

    /// The token command of every account the suites write: the token
    /// reaches the binary through its environment, never its arguments nor
    /// its configuration.
    pub const TOKEN_COMMAND: &str = r#"["printenv", "CARDAMUM_TEST_TOKEN"]"#;

    /// A token no provider ever issued.
    pub const MADE_UP: &str = "made-up";

    /// What Cardamum says of a request a provider refuses, whichever the
    /// backend.
    pub const REFUSED: &str = "HTTP 401";

    /// Writes a configuration in `dir` holding `name` as the default
    /// account, made of `lines`, and returns its path.
    pub fn write_config(dir: &Path, name: &str, lines: &str) -> PathBuf {
        let config = dir.join("config.toml");
        let account = format!("[accounts.{name}]\ndefault = true\n{lines}\n");
        fs::write(&config, account).unwrap();
        config
    }

    /// Runs the built binary against `config`, `token` in its environment,
    /// the configuration's directory as its home and its stdin closed.
    pub fn cardamum(config: &Path, token: &str, args: &[&str]) -> Output {
        let home = config.parent().unwrap();

        Command::new(env!("CARGO_BIN_EXE_cardamum"))
            .arg("-c")
            .arg(config)
            .args(args)
            .env(TOKEN_VAR, token)
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home)
            .env_remove("XDG_CONFIG_DIRS")
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    /// What a run shows when an assertion fails: its exit code, its stdout,
    /// where failures are printed, and its stderr. The token is in neither,
    /// the binary reading it from its environment only.
    pub fn failure(out: &Output) -> String {
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let code = out.status.code();
        format!("exit {code:?}, stdout: {stdout}, stderr: {stderr}")
    }

    /// The JSON a `--json` run printed, failing unless it exited with
    /// `code`.
    pub fn json(out: &Output, code: i32) -> Value {
        assert_eq!(out.status.code(), Some(code), "{}", failure(out));
        serde_json::from_slice(&out.stdout).unwrap_or_else(|err| panic!("{err}: {}", failure(out)))
    }

    /// The failure object a `--json` run printed, failing unless it exited
    /// with 1 and its message holds `refusal`.
    pub fn json_failure(out: &Output, refusal: &str) -> Value {
        let error = json(out, 1);
        let message = error["error"].as_str().unwrap_or_default();
        assert!(message.contains(refusal), "{error}");
        assert!(error["sources"].is_array(), "{error}");
        error
    }

    /// The report of a `--json` `account check` run, failing unless it exited
    /// with `code` after one `backend-checked` event a backend.
    pub fn check_report(out: &Output, code: i32) -> Value {
        assert_eq!(out.status.code(), Some(code), "{}", failure(out));
        let lines = serde_json::Deserializer::from_slice(&out.stdout).into_iter();
        let mut lines: Vec<Value> = lines.map(Result::unwrap).collect();
        let report = lines.pop().unwrap();

        let backends = report["accounts"][0]["backends"].as_array().unwrap();
        assert_eq!(lines.len(), backends.len(), "{lines:?}");
        for (event, backend) in lines.iter().zip(backends) {
            assert_eq!(event["event"], "backend-checked", "{event}");
            assert_eq!(event["backend"], backend["backend"], "{event}");
            assert_eq!(event["code"], backend["code"], "{event}");
        }
        report
    }

    /// The report a `--json` `account check` run printed, failing unless it
    /// exited with 3, the partial outcome, and names `backend` as failed for
    /// `refusal`.
    pub fn json_check_failure(out: &Output, backend: &str, refusal: &str) -> Value {
        let report = check_report(out, 3);
        let backends = report["accounts"][0]["backends"].as_array().unwrap();
        let check = backends.iter().find(|check| check["backend"] == backend);
        let check = check.unwrap_or_else(|| panic!("{backend} not checked: {report}"));
        let message = check["error"].as_str().unwrap_or_default();
        assert_eq!(check["ok"], false, "{report}");
        assert!(message.contains(refusal), "{report}");
        report
    }

    /// Fails unless `report` is the `account check` output of one backend,
    /// `backend`, that answered.
    pub fn assert_check(report: &Value, backend: &str) {
        let backends = report["accounts"][0]["backends"].as_array().unwrap();
        assert_eq!(backends.len(), 1, "{report}");
        assert_eq!(backends[0]["backend"], backend, "{report}");
        assert_eq!(backends[0]["ok"], true, "{report}");
        assert!(backends[0]["error"].is_null(), "{report}");
    }

    /// Fails unless `list` is an `addressbook list` output whose
    /// addressbooks are each of the shape the binary prints, `id` among
    /// them.
    pub fn assert_addressbooks(list: &Value, id: &str) {
        let books = list["addressbooks"].as_array().unwrap();

        for (i, book) in books.iter().enumerate() {
            let description = &book["description"];
            let color = &book["color"];

            assert!(book["id"].is_string(), "addressbook {i}: no string id");
            assert!(book["name"].is_string(), "addressbook {i}: no string name");
            assert!(book["default"].is_boolean(), "addressbook {i}: no default");
            assert!(
                description.is_string() || description.is_null(),
                "addressbook {i}: description neither a string nor null"
            );
            assert!(
                color.is_string() || color.is_null(),
                "addressbook {i}: color neither a string nor null"
            );
        }

        let ids: Vec<_> = books.iter().filter_map(|b| b["id"].as_str()).collect();
        assert!(ids.contains(&id), "no addressbook {id} among {ids:?}");
    }

    /// Fails unless `list` is a `card list` output of at most `size` cards
    /// of `book`, each of the shape the binary prints. A failure names the
    /// faulty member, never its value: a card is personal data.
    pub fn assert_cards(list: &Value, book: &str, size: usize) {
        let cards = list["cards"].as_array().unwrap();
        let count = cards.len();
        let next = &list["nextPage"];

        assert!(count <= size, "{count} cards");
        assert!(next.is_string() || next.is_null(), "nextPage: {next}");

        for (i, card) in cards.iter().enumerate() {
            assert!(card["id"].is_string(), "card {i}: no string id");
            assert_eq!(card["addressbookId"], book, "card {i}: addressbookId");

            for key in ["fnValue", "email", "tel"] {
                assert!(card.get(key).is_none(), "card {i}: {key} printed");
            }

            for key in ["etag", "uid", "fullName"] {
                let value = &card[key];
                let valid = value.is_string() || value.is_null();
                assert!(valid, "card {i}: {key} neither a string nor null");
            }

            for key in ["emails", "phones", "organizationUnits"] {
                assert!(card[key].is_array(), "card {i}: {key} not an array");
            }
        }
    }

    /// The section `name` of config.sample.toml, from its `# name` heading to
    /// the next, uncommented: the first line setting each field, a secret's
    /// later alternative and a paragraph offering another auth left out, the
    /// latter taken instead when `overrides`, each set to its value, name it.
    pub fn sample_section(name: &str, overrides: &[(&str, &str)]) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("config.sample.toml");
        let sample = fs::read_to_string(path).unwrap();
        let heading = format!("# {name}");

        let lines = sample.lines().skip_while(|line| *line != heading).skip(1);
        let lines: Vec<_> = lines.take_while(|line| !line.starts_with("# ")).collect();
        let mut kept: Vec<Vec<(&str, &str)>> = Vec::new();

        for paragraph in lines.split(|line| line.is_empty()) {
            let code: Vec<_> = paragraph
                .iter()
                .filter_map(|line| sample_code(line))
                .collect();

            let Some((first, _)) = code.first() else {
                continue;
            };

            let table = sample_table(first);
            let other = kept
                .iter()
                .position(|p| p.iter().any(|(key, _)| sample_table(key) == table));
            let named = code
                .iter()
                .any(|(key, _)| overrides.iter().any(|(k, _)| k == key));

            match other {
                None => kept.push(code),
                Some(i) if named => kept[i] = code,
                Some(_) => {}
            }
        }

        let mut fields = Vec::new();
        let mut section = String::new();

        for (key, code) in kept.into_iter().flatten() {
            let secret = key.strip_suffix(".raw").or(key.strip_suffix(".command"));
            let field = secret.unwrap_or(key);

            if fields.contains(&field) {
                continue;
            }

            fields.push(field);

            match overrides.iter().find(|(k, _)| *k == key) {
                Some((key, value)) => section.push_str(&format!("{key} = {value}\n")),
                None => section.push_str(&format!("{code}\n")),
            }
        }

        assert!(
            !section.is_empty(),
            "no {name} section in config.sample.toml"
        );
        section
    }

    /// The key and the code of a sample line, one `#` and its comment off,
    /// none for prose.
    fn sample_code(line: &str) -> Option<(&str, &str)> {
        let code = line.split('\t').next().unwrap_or_default();
        let code = code.strip_prefix('#').unwrap_or(code);
        let (key, _) = code.split_once(" = ")?;
        Some((key, code))
    }

    /// The first two segments of `key`, the table two auths share
    /// (`jmap.auth`).
    fn sample_table(key: &str) -> &str {
        let end = key.match_indices('.').nth(1).map_or(key.len(), |(i, _)| i);
        &key[..end]
    }

    /// The environment variable `name`, an empty value counting as unset,
    /// since a workflow maps a missing secret to an empty one.
    pub fn env_var(name: &str) -> Option<String> {
        env::var(name).ok().filter(|value| !value.is_empty())
    }

    /// The content of the file the `{name}_FILE` variable names, or else of
    /// the variable `name`.
    pub fn env_content(name: &str) -> Option<String> {
        match env_var(&format!("{name}_FILE")) {
            Some(path) => Some(fs::read_to_string(path).unwrap()),
            None => env_var(name),
        }
    }
}

use std::path::{Path, PathBuf};

use crate::common::*;

/// Writes the sample's Google People account, its token read through
/// [`TOKEN_COMMAND`].
fn write_people_account(dir: &Path) -> PathBuf {
    let token = [("gpeople.auth.token.command", TOKEN_COMMAND)];
    write_config(dir, "google", &sample_section("Google People", &token))
}

/// Writes the sample's CardDAV account on Google, its bearer token read
/// through [`TOKEN_COMMAND`] and its address book home `user`'s,
/// `alice@gmail.com` by default.
fn write_carddav_account(dir: &Path, user: Option<&str>) -> PathBuf {
    let user = user.unwrap_or("alice@gmail.com");
    let home = format!("\"https://www.googleapis.com/carddav/v1/principals/{user}/lists\"");
    let overrides = [
        ("carddav.auth.bearer.token.command", TOKEN_COMMAND),
        ("carddav.home", home.as_str()),
    ];
    write_config(dir, "google", &sample_section("CardDAV", &overrides))
}

mod anonymous {
    use tempfile::TempDir;

    use crate::{common::*, write_carddav_account, write_people_account};

    #[test]
    #[ignore = "requires network and --ignored"]
    fn people_account_check_refused() {
        let dir = TempDir::new().unwrap();
        let config = write_people_account(dir.path());

        let out = cardamum(&config, MADE_UP, &["--json", "account", "check"]);
        json_check_failure(&out, "gpeople", REFUSED);
    }

    #[test]
    #[ignore = "requires network and --ignored"]
    fn people_addressbook_list_refused() {
        let dir = TempDir::new().unwrap();
        let config = write_people_account(dir.path());

        let args = ["--json", "addressbook", "list"];
        json_failure(&cardamum(&config, MADE_UP, &args), REFUSED);
    }

    #[test]
    #[ignore = "requires network and --ignored"]
    fn carddav_account_check_refused() {
        let dir = TempDir::new().unwrap();
        let config = write_carddav_account(dir.path(), None);

        let out = cardamum(&config, MADE_UP, &["--json", "account", "check"]);
        json_check_failure(&out, "carddav", REFUSED);
    }

    #[test]
    #[ignore = "requires network and --ignored"]
    fn carddav_addressbook_list_refused() {
        let dir = TempDir::new().unwrap();
        let config = write_carddav_account(dir.path(), None);

        let args = ["--json", "addressbook", "list"];
        json_failure(&cardamum(&config, MADE_UP, &args), REFUSED);
    }
}

mod credentialed {
    use std::{
        collections::BTreeSet,
        path::Path,
        process,
        sync::{Arc, OnceLock},
        thread,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    use io_free::app;
    use io_net_std::view::NetView;
    use io_oauth::{
        client::{Oauth20Run, Oauth20Session},
        rfc7523::{
            assertion::{Oauth20JwtBearerClaims, Oauth20JwtBearerKey},
            auth_grant::Oauth20JwtBearerGrantRequestParams,
        },
    };
    use secrecy::ExposeSecret;
    use serde_json::Value;
    use tempfile::TempDir;

    use crate::{common::*, write_carddav_account, write_people_account};

    app! {
        net: io_net_std;
        env: io_env_std;
        time: io_time_std;
    }

    /// The configuration of the catalogue: the view its net module shares.
    struct Config(Arc<NetView>);

    impl AsRef<Arc<NetView>> for Config {
        fn as_ref(&self) -> &Arc<NetView> {
            &self.0
        }
    }

    /// The user acted as when `CARDAMUM_GOOGLE_SERVICE_ACCOUNT_SUBJECT` is
    /// unset.
    const SUBJECT: &str = "google@pimalaya.org";

    /// The scopes of the People API and of CardDAV. The delegation grants
    /// both, and one scope it does not grant fails the whole request.
    const SCOPES: [&str; 2] = [
        "https://www.googleapis.com/auth/contacts",
        "https://www.googleapis.com/auth/carddav",
    ];

    /// The variable holding the service account key.
    const KEY_VAR: &str = "CARDAMUM_GOOGLE_SERVICE_ACCOUNT_KEY";

    /// The People addressbook every contact belongs to.
    const PEOPLE_BOOK: &str = "myContacts";

    /// The one addressbook Google's CardDAV server exposes.
    const CARDDAV_BOOK: &str = "default";

    /// The user the service account acts as.
    fn subject() -> String {
        env_var("CARDAMUM_GOOGLE_SERVICE_ACCOUNT_SUBJECT").unwrap_or_else(|| SUBJECT.to_owned())
    }

    /// A token of the service account acting as [`subject`], minted once
    /// per run. A failure never shows the key, nor what it signed.
    fn token() -> &'static str {
        static TOKEN: OnceLock<String> = OnceLock::new();

        TOKEN.get_or_init(|| {
            let Some(key) = env_content(KEY_VAR) else {
                panic!("set {KEY_VAR} or {KEY_VAR}_FILE to run this test");
            };
            let key: Value = serde_json::from_str(&key)
                .unwrap_or_else(|_| panic!("{KEY_VAR} is not a service account key"));
            let (Some(email), Some(pem), Some(endpoint)) = (
                key["client_email"].as_str(),
                key["private_key"].as_str(),
                key["token_uri"].as_str(),
            ) else {
                panic!("{KEY_VAR} is not a service account key");
            };
            let signer = Oauth20JwtBearerKey::from_pkcs8_pem(pem)
                .unwrap_or_else(|_| panic!("{KEY_VAR} holds no PKCS#8 key"));

            let timeout = Some(Duration::from_secs(60));
            let view = Config(Arc::new(NetView {
                connect_timeout: timeout,
                read_timeout: timeout,
                write_timeout: timeout,
                ..NetView::default()
            }));
            let mut app = App::new(&view);
            let mut session = Oauth20Session::new(endpoint.parse().unwrap(), email);

            let subject = subject();
            let claims = Oauth20JwtBearerClaims {
                iss: email.into(),
                sub: Some(subject.as_str().into()),
                scope: SCOPES.map(Into::into).into(),
                ..Default::default()
            };
            let validity = Duration::from_secs(600);
            let assertion = session
                .jwt_bearer_assertion_sign(&signer, claims, None, validity)
                .unwrap_or_else(|_| panic!("cannot sign the assertion"));

            let params = Oauth20JwtBearerGrantRequestParams {
                assertion,
                scope: BTreeSet::new(),
            };

            match app.oauth20_jwt_bearer_grant_request(&mut session, params) {
                Ok(Ok(success)) => success.access_token.expose_secret().to_owned(),
                Ok(Err(err)) => panic!(
                    "token refused: {:?}: {:?}",
                    err.error, err.error_description
                ),
                Err(err) => panic!("token request failed: {err}"),
            }
        })
    }

    #[test]
    #[ignore = "requires Google credentials and --ignored"]
    fn people_account_check() {
        let dir = TempDir::new().unwrap();
        let config = write_people_account(dir.path());

        let out = cardamum(&config, token(), &["--json", "account", "check"]);
        assert_check(&check_report(&out, 0), "gpeople");
    }

    #[test]
    #[ignore = "requires Google credentials and --ignored"]
    fn people_addressbook_list() {
        let dir = TempDir::new().unwrap();
        let config = write_people_account(dir.path());

        let out = cardamum(&config, token(), &["--json", "addressbook", "list"]);
        assert_addressbooks(&json(&out, 0), PEOPLE_BOOK);
    }

    #[test]
    #[ignore = "requires Google credentials and --ignored"]
    fn people_card_list() {
        let dir = TempDir::new().unwrap();
        let config = write_people_account(dir.path());

        let args = ["--json", "card", "list", "-s", "5", "-k", PEOPLE_BOOK];
        let out = cardamum(&config, token(), &args);
        assert_cards(&json(&out, 0), PEOPLE_BOOK, 5);
    }

    #[test]
    #[ignore = "requires Google credentials and --ignored"]
    fn carddav_account_check() {
        let dir = TempDir::new().unwrap();
        let config = write_carddav_account(dir.path(), Some(&subject()));

        let out = cardamum(&config, token(), &["--json", "account", "check"]);
        assert_check(&check_report(&out, 0), "carddav");
    }

    #[test]
    #[ignore = "requires Google credentials and --ignored"]
    fn carddav_addressbook_list() {
        let dir = TempDir::new().unwrap();
        let config = write_carddav_account(dir.path(), Some(&subject()));

        let out = cardamum(&config, token(), &["--json", "addressbook", "list"]);
        assert_addressbooks(&json(&out, 0), CARDDAV_BOOK);
    }

    #[test]
    #[ignore = "requires Google credentials and --ignored"]
    fn carddav_card_list() {
        let dir = TempDir::new().unwrap();
        let config = write_carddav_account(dir.path(), Some(&subject()));

        let args = ["--json", "card", "list", "-s", "5", "-k", CARDDAV_BOOK];
        let out = cardamum(&config, token(), &args);
        assert_cards(&json(&out, 0), CARDDAV_BOOK, 5);
    }

    /// A name no other run takes, for the throwaway address books and
    /// cards a write test creates and deletes.
    fn scratch_name(what: &str) -> String {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        format!("cardamum-live-{what}-{}-{nanos}", process::id())
    }

    /// Adds a card to `book`, reads it, renames it, reads the new name back,
    /// then deletes it, after which a read of it is `card-not-found`.
    ///
    /// Its name is written with each of `flags`.
    fn card_round_trip(config: &Path, book: &str, flags: &[&str]) {
        let name = scratch_name("card");
        let named = |name| flags.iter().flat_map(move |flag| [*flag, name]);

        let mut add = vec!["--json", "card", "add", "-k", book];
        add.extend(named(&name));
        let added = json(&cardamum(config, token(), &add), 0);
        let id = added["id"].as_str().unwrap().to_owned();

        let read = ["--json", "card", "read", "-k", book, &id];
        let card = json(&cardamum(config, token(), &read), 0);
        assert_eq!(card["fullName"], name.as_str(), "{card}");

        let renamed = format!("{name}-renamed");
        let mut update = vec!["--json", "card", "update", "-k", book, &id];
        update.extend(named(&renamed));
        json(&cardamum(config, token(), &update), 0);
        let card = json(&cardamum(config, token(), &read), 0);
        assert_eq!(card["fullName"], renamed.as_str(), "{card}");

        let delete = ["--json", "card", "delete", "-k", book, &id];
        json(&cardamum(config, token(), &delete), 0);
        let gone = json(&cardamum(config, token(), &read), 1);
        assert_eq!(gone["code"], "card-not-found", "{gone}");
    }

    /// Creates a throwaway address book, runs [`card_round_trip`] in it,
    /// then deletes it, after which a listing of it is
    /// `addressbook-not-found`, Google serving it a moment longer at times.
    fn addressbook_round_trip(config: &Path) {
        let name = scratch_name("book");
        let create = ["--json", "addressbook", "create", &name];
        let created = json(&cardamum(config, token(), &create), 0);
        let id = created["id"].as_str().unwrap().to_owned();

        card_round_trip(config, &id, &["--full-name"]);

        let delete = ["--json", "addressbook", "delete", &id];
        json(&cardamum(config, token(), &delete), 0);
        let list = ["--json", "card", "list", "-k", &id];
        let mut out = cardamum(config, token(), &list);
        for _ in 0..30 {
            if out.status.code() != Some(0) {
                break;
            }
            thread::sleep(Duration::from_secs(1));
            out = cardamum(config, token(), &list);
        }
        let gone = json(&out, 1);
        assert_eq!(gone["code"], "addressbook-not-found", "{gone}");
    }

    #[test]
    #[ignore = "requires Google credentials and --ignored"]
    fn people_card_write() {
        let dir = TempDir::new().unwrap();
        let config = write_people_account(dir.path());
        card_round_trip(&config, PEOPLE_BOOK, &["--full-name"]);
    }

    #[test]
    #[ignore = "requires Google credentials and --ignored"]
    fn people_addressbook_write() {
        let dir = TempDir::new().unwrap();
        let config = write_people_account(dir.path());
        addressbook_round_trip(&config);
    }

    /// Google refuses over CardDAV a card without `N`, which vCard 4.0
    /// leaves optional, and answers the `FN` it makes of it.
    #[test]
    #[ignore = "requires Google credentials and --ignored"]
    fn carddav_card_write() {
        let dir = TempDir::new().unwrap();
        let config = write_carddav_account(dir.path(), Some(&subject()));
        card_round_trip(&config, CARDDAV_BOOK, &["--full-name", "--family-name"]);
    }
}
