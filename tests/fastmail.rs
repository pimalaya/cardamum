//! # Fastmail live suite
//!
//! The binary against Fastmail's JMAP and CardDAV servers, with a made-up
//! credential: the JMAP section of config.sample.toml pointed at Fastmail
//! with a bearer token, and its CardDAV section pointed at Fastmail with a
//! password, Fastmail's CardDAV server taking Basic only. Only a browser
//! consent issues a Fastmail token, so the suite is `anonymous` only and
//! touches no account.
//!
//! Run with `cargo test --test fastmail -- --ignored`.

#![cfg(all(feature = "jmap", feature = "carddav"))]

/// The helpers of the suite: the account configuration it writes, the
/// built binary run against it with an access token in its environment
/// and the backend sections of config.sample.toml.
mod common {
    use std::{
        fs,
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
}

mod anonymous {
    use std::path::{Path, PathBuf};

    use tempfile::TempDir;

    use crate::common::*;

    /// Fastmail's CardDAV host, found through its `/.well-known/carddav`.
    const CARDDAV_SERVER: &str = r#""carddav.fastmail.com""#;

    /// Fastmail's JMAP session URL.
    const JMAP_SERVER: &str = r#""https://api.fastmail.com/jmap/session""#;

    /// Writes the sample's JMAP account on Fastmail, its bearer token read
    /// through [`TOKEN_COMMAND`].
    fn write_jmap_account(dir: &Path) -> PathBuf {
        let overrides = [
            ("jmap.server", JMAP_SERVER),
            ("jmap.auth.bearer.token.command", TOKEN_COMMAND),
        ];
        write_config(dir, "fastmail", &sample_section("JMAP", &overrides))
    }

    /// Writes the sample's CardDAV account on Fastmail, the sample's user
    /// and its password read through [`TOKEN_COMMAND`].
    fn write_carddav_account(dir: &Path) -> PathBuf {
        let overrides = [
            ("carddav.server", CARDDAV_SERVER),
            ("carddav.auth.basic.password.command", TOKEN_COMMAND),
        ];
        write_config(dir, "fastmail", &sample_section("CardDAV", &overrides))
    }

    #[test]
    #[ignore = "requires network and --ignored"]
    fn jmap_account_check_refused() {
        let dir = TempDir::new().unwrap();
        let config = write_jmap_account(dir.path());

        let out = cardamum(&config, MADE_UP, &["--json", "account", "check"]);
        json_check_failure(&out, "jmap", REFUSED);
    }

    #[test]
    #[ignore = "requires network and --ignored"]
    fn jmap_addressbook_list_refused() {
        let dir = TempDir::new().unwrap();
        let config = write_jmap_account(dir.path());

        let args = ["--json", "addressbook", "list"];
        json_failure(&cardamum(&config, MADE_UP, &args), REFUSED);
    }

    #[test]
    #[ignore = "requires network and --ignored"]
    fn carddav_account_check_refused() {
        let dir = TempDir::new().unwrap();
        let config = write_carddav_account(dir.path());

        let out = cardamum(&config, MADE_UP, &["--json", "account", "check"]);
        json_check_failure(&out, "carddav", REFUSED);
    }

    #[test]
    #[ignore = "requires network and --ignored"]
    fn carddav_addressbook_list_refused() {
        let dir = TempDir::new().unwrap();
        let config = write_carddav_account(dir.path());

        let args = ["--json", "addressbook", "list"];
        json_failure(&cardamum(&config, MADE_UP, &args), REFUSED);
    }
}
