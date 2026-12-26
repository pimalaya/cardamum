//! # Microsoft live suite
//!
//! The binary against Microsoft Graph. `anonymous` runs the Microsoft
//! Graph section of config.sample.toml with a made-up token, touching no
//! account. `credentialed` reads the test tenant's contacts with an
//! app-only token the suite mints through the client credentials grant
//! of a confidential registration, read from
//! `CARDAMUM_MICROSOFT_TENANT_ID`, `CARDAMUM_MICROSOFT_CLIENT_ID` and
//! `CARDAMUM_MICROSOFT_CLIENT_SECRET`; `CARDAMUM_MICROSOFT_USER` names the
//! user. It only reads.
//!
//! Run with `cargo test --test microsoft -- --ignored`. A failure never
//! shows a token: the binary reads it from its environment only.

#![cfg(feature = "msgraph")]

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

    /// [`env_var`] of each of `names`, failing the test with every one of
    /// them unset.
    pub fn require_env<const N: usize>(names: [&str; N]) -> [String; N] {
        let values = names.map(env_var);
        let unset: Vec<_> = names
            .iter()
            .zip(&values)
            .filter(|(_, value)| value.is_none())
            .map(|(name, _)| *name)
            .collect();

        assert!(
            unset.is_empty(),
            "set {} to run this test",
            unset.join(", ")
        );
        values.map(Option::unwrap)
    }
}

mod anonymous {
    use std::path::{Path, PathBuf};

    use tempfile::TempDir;

    use crate::common::*;

    /// Writes the sample's Graph account, its token read through
    /// [`TOKEN_COMMAND`].
    fn write_account(dir: &Path) -> PathBuf {
        let token = [("msgraph.auth.token.command", TOKEN_COMMAND)];
        let section = sample_section("Microsoft Graph", &token);
        write_config(dir, "microsoft", &section)
    }

    #[test]
    #[ignore = "requires network and --ignored"]
    fn graph_account_check_refused() {
        let dir = TempDir::new().unwrap();
        let config = write_account(dir.path());

        let out = cardamum(&config, MADE_UP, &["--json", "account", "check"]);
        json_check_failure(&out, "msgraph", REFUSED);
    }

    #[test]
    #[ignore = "requires network and --ignored"]
    fn graph_addressbook_list_refused() {
        let dir = TempDir::new().unwrap();
        let config = write_account(dir.path());

        let args = ["--json", "addressbook", "list"];
        json_failure(&cardamum(&config, MADE_UP, &args), REFUSED);
    }
}

mod credentialed {
    use std::{
        path::{Path, PathBuf},
        process,
        sync::{Arc, OnceLock},
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    use io_free::app;
    use io_net_std::view::NetView;
    use io_oauth::{
        client::{Oauth20Run, Oauth20Session},
        rfc6749::client_credentials::Oauth20ClientCredentialsRequestParams,
    };
    use secrecy::{ExposeSecret, SecretString};
    use tempfile::TempDir;

    use crate::common::*;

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

    /// The user read when `CARDAMUM_MICROSOFT_USER` is unset: an app-only
    /// token has no `/me`.
    const USER: &str = "microsoft@pimalaya.onmicrosoft.com";

    /// The scope of an app-only Graph token.
    const SCOPE: &str = "https://graph.microsoft.com/.default";

    /// The default Contacts folder, under the id Cardamum gives it.
    const BOOK: &str = "contacts";

    /// A Graph token of the test registration, through the client
    /// credentials grant, minted once per run.
    fn token() -> &'static str {
        static TOKEN: OnceLock<String> = OnceLock::new();

        TOKEN.get_or_init(|| {
            let [tenant, client_id, secret] = require_env([
                "CARDAMUM_MICROSOFT_TENANT_ID",
                "CARDAMUM_MICROSOFT_CLIENT_ID",
                "CARDAMUM_MICROSOFT_CLIENT_SECRET",
            ]);
            let endpoint = format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0/token");

            let timeout = Some(Duration::from_secs(60));
            let view = Config(Arc::new(NetView {
                connect_timeout: timeout,
                read_timeout: timeout,
                write_timeout: timeout,
                ..NetView::default()
            }));
            let mut app = App::new(&view);
            let mut session = Oauth20Session::new(endpoint.parse().unwrap(), client_id);
            session.client_secret = Some(SecretString::from(secret));

            let params = Oauth20ClientCredentialsRequestParams {
                scope: [SCOPE.into()].into(),
            };

            match app.oauth20_client_credentials_request(&mut session, params) {
                Ok(Ok(success)) => success.access_token.expose_secret().to_owned(),
                Ok(Err(err)) => panic!(
                    "token refused: {:?}: {:?}",
                    err.error, err.error_description
                ),
                Err(err) => panic!("token request failed: {err}"),
            }
        })
    }

    /// The user the suite reads, as a TOML string.
    fn user() -> String {
        let user = env_var("CARDAMUM_MICROSOFT_USER").unwrap_or_else(|| USER.to_owned());
        format!("\"{user}\"")
    }

    /// Writes the sample's Graph account on the test user, its token read
    /// through [`TOKEN_COMMAND`].
    fn write_account(dir: &Path) -> PathBuf {
        let user = user();
        let overrides = [
            ("msgraph.auth.token.command", TOKEN_COMMAND),
            ("msgraph.user-id", user.as_str()),
        ];

        let section = sample_section("Microsoft Graph", &overrides);
        write_config(dir, "microsoft", &section)
    }

    #[test]
    #[ignore = "requires Microsoft credentials and --ignored"]
    fn graph_account_check() {
        let dir = TempDir::new().unwrap();
        let config = write_account(dir.path());

        let out = cardamum(&config, token(), &["--json", "account", "check"]);
        assert_check(&check_report(&out, 0), "msgraph");
    }

    #[test]
    #[ignore = "requires Microsoft credentials and --ignored"]
    fn graph_addressbook_list() {
        let dir = TempDir::new().unwrap();
        let config = write_account(dir.path());

        let out = cardamum(&config, token(), &["--json", "addressbook", "list"]);
        assert_addressbooks(&json(&out, 0), BOOK);
    }

    #[test]
    #[ignore = "requires Microsoft credentials and --ignored"]
    fn graph_card_list() {
        let dir = TempDir::new().unwrap();
        let config = write_account(dir.path());

        let args = ["--json", "card", "list", "-s", "5", "-k", BOOK];
        let out = cardamum(&config, token(), &args);
        assert_cards(&json(&out, 0), BOOK, 5);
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
    fn card_round_trip(config: &Path, book: &str) {
        let name = scratch_name("card");
        let add = ["--json", "card", "add", "-k", book, "--full-name", &name];
        let added = json(&cardamum(config, token(), &add), 0);
        let id = added["id"].as_str().unwrap().to_owned();

        let read = ["--json", "card", "read", "-k", book, &id];
        let card = json(&cardamum(config, token(), &read), 0);
        assert_eq!(card["fullName"], name.as_str(), "{card}");

        let renamed = format!("{name}-renamed");
        let update = [
            "--json",
            "card",
            "update",
            "-k",
            book,
            &id,
            "--full-name",
            &renamed,
        ];
        json(&cardamum(config, token(), &update), 0);
        let card = json(&cardamum(config, token(), &read), 0);
        assert_eq!(card["fullName"], renamed.as_str(), "{card}");

        let delete = ["--json", "card", "delete", "-k", book, &id];
        json(&cardamum(config, token(), &delete), 0);
        let gone = json(&cardamum(config, token(), &read), 1);
        assert_eq!(gone["code"], "card-not-found", "{gone}");
    }

    /// Creates a throwaway address book, runs [`card_round_trip`] in it,
    /// then deletes it, after which it is listed no more.
    ///
    /// Graph moves a folder deleted to Deleted Items, where its id still
    /// answers.
    fn addressbook_round_trip(config: &Path) {
        let name = scratch_name("book");
        let create = ["--json", "addressbook", "create", &name];
        let created = json(&cardamum(config, token(), &create), 0);
        let id = created["id"].as_str().unwrap().to_owned();

        card_round_trip(config, &id);

        let listed = |id: &str| {
            let list = ["--json", "addressbook", "list"];
            let books = json(&cardamum(config, token(), &list), 0);
            books.to_string().contains(id)
        };
        assert!(listed(&id), "{id}");

        let delete = ["--json", "addressbook", "delete", &id];
        json(&cardamum(config, token(), &delete), 0);
        assert!(!listed(&id), "{id}");
    }

    #[test]
    #[ignore = "requires Microsoft credentials and --ignored"]
    fn graph_card_write() {
        let dir = TempDir::new().unwrap();
        let config = write_account(dir.path());
        card_round_trip(&config, BOOK);
    }

    #[test]
    #[ignore = "requires Microsoft credentials and --ignored"]
    fn graph_addressbook_write() {
        let dir = TempDir::new().unwrap();
        let config = write_account(dir.path());
        addressbook_round_trip(&config);
    }
}
