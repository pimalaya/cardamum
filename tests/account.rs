//! # Account and backend resolution
//!
//! The built binary's failure object for an account it cannot take, for
//! an unknown key, and for a backend the build leaves out: its block
//! loads, so one file serves every build, but a command reaching it fails
//! coded `backend-not-built`, naming the cargo feature. The second half
//! runs on a reduced build, such as `cargo test --no-default-features
//! --features rustls-ring,vdir --test account`.

use std::{
    fs,
    path::Path,
    process::{Command, Output, Stdio},
};
#[cfg(feature = "jmap")]
use std::{
    io::{BufRead, BufReader, Write},
    net::{SocketAddr, TcpListener},
    thread,
};

use serde_json::Value;
#[cfg(feature = "jmap")]
use serde_json::json;
use tempfile::TempDir;

/// Runs the binary under `--json` with `args` over the configuration
/// `toml`, in a home of its own, its stdin closed.
fn run(home: &Path, toml: &str, args: &[&str]) -> Output {
    let config = home.join("config.toml");
    fs::write(&config, toml).unwrap();

    Command::new(env!("CARGO_BIN_EXE_cardamum"))
        .args(["--json", "-c", config.to_str().unwrap()])
        .args(args)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home)
        .env_remove("XDG_CONFIG_DIRS")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// What `output` printed, once it exited with `status`.
fn printed(output: &Output, status: i32) -> Value {
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(status), "{stdout}");
    serde_json::from_str(&stdout).unwrap()
}

#[test]
fn an_unknown_account_name_is_coded_account_missing() {
    let home = TempDir::new().unwrap();
    let toml = "[accounts.a]\ndefault = true\n";

    let output = run(home.path(), toml, &["-a", "nope", "account", "capability"]);
    let json = printed(&output, 1);
    assert_eq!(json["code"], "account-missing", "{json}");
}

#[test]
fn the_name_default_is_a_name_like_any_other() {
    let home = TempDir::new().unwrap();
    let toml = "[accounts.a]\ndefault = true\n";

    let output = run(
        home.path(),
        toml,
        &["-a", "default", "account", "capability"],
    );
    let json = printed(&output, 1);
    let error = json["error"].as_str().unwrap();
    assert_eq!(json["code"], "account-missing", "{json}");
    assert!(error.contains("omit `-a`"), "{error}");
}

#[test]
fn no_account_marked_default_is_coded_account_default_missing() {
    let home = TempDir::new().unwrap();
    let toml = "[accounts.a]\n[accounts.b]\n";

    let output = run(home.path(), toml, &["account", "capability"]);
    let json = printed(&output, 1);
    assert_eq!(json["code"], "account-default-missing", "{json}");
}

#[test]
fn several_accounts_marked_default_are_coded_account_default_several() {
    let home = TempDir::new().unwrap();
    let toml = "[accounts.a]\ndefault = true\n[accounts.b]\ndefault = true\n";

    let output = run(home.path(), toml, &["account", "capability"]);
    let json = printed(&output, 1);
    assert_eq!(json["code"], "account-default-several", "{json}");
}

/// A CardDAV block still naming the removed `discover` route is refused as
/// an unknown key, as serde refuses any other.
#[cfg(feature = "carddav")]
#[test]
fn a_carddav_discover_key_is_an_unknown_key() {
    let home = TempDir::new().unwrap();
    let toml = "[accounts.a]\ndefault = true\n\
                carddav.discover = \"fastmail.com\"\n\
                carddav.auth = \"none\"\n";

    let output = run(home.path(), toml, &["account", "capability"]);
    let json = printed(&output, 1);
    let error = json["sources"][0].as_str().unwrap();
    assert!(error.contains("unknown field `discover`"), "{error}");
}

/// A vdir block naming its home `home-dir`, as v0.3 did, is refused as an
/// unknown key; the same path under `root` lists the home.
#[cfg(feature = "vdir")]
#[test]
fn a_vdir_home_dir_key_is_unknown_and_root_is_read() {
    let home = TempDir::new().unwrap();
    let contacts = home.path().join("contacts");
    fs::create_dir_all(contacts.join("family")).unwrap();

    let toml = format!("[accounts.a]\ndefault = true\nvdir.home-dir = {contacts:?}\n");
    let output = run(home.path(), &toml, &["addressbook", "list"]);
    let json = printed(&output, 1);
    let error = json["sources"][0].as_str().unwrap();
    assert!(error.contains("unknown field `home-dir`"), "{error}");

    let toml = format!("[accounts.a]\ndefault = true\nvdir.root = {contacts:?}\n");
    let output = run(home.path(), &toml, &["addressbook", "list"]);
    let json = printed(&output, 0);
    assert_eq!(json["addressbooks"][0]["id"], "family", "{json}");
}

/// An account over the People backend alone, which the build leaves out.
#[cfg(not(feature = "gpeople"))]
const GPEOPLE: &str = "[accounts.a]\ndefault = true\n\
                       gpeople.auth.token.raw = \"token\"\n\
                       proxy.url = \"socks5h://localhost:1080\"\n";

/// Asserts `json` is the failure of reaching the People backend.
#[cfg(not(feature = "gpeople"))]
fn assert_gpeople_not_built(json: &Value) {
    let error = json["error"].as_str().unwrap();
    assert_eq!(json["code"], "backend-not-built", "{json}");
    assert!(error.contains("`--features gpeople`"), "{error}");
}

#[cfg(not(feature = "gpeople"))]
#[test]
fn a_unified_command_over_a_backend_left_out_is_backend_not_built() {
    let home = TempDir::new().unwrap();

    let output = run(home.path(), GPEOPLE, &["addressbook", "list"]);
    assert_gpeople_not_built(&printed(&output, 1));

    let output = run(home.path(), GPEOPLE, &["card", "list", "-k", "book"]);
    assert_gpeople_not_built(&printed(&output, 1));
}

#[cfg(not(feature = "gpeople"))]
#[test]
fn account_capability_over_a_backend_left_out_is_backend_not_built() {
    let home = TempDir::new().unwrap();

    let output = run(home.path(), GPEOPLE, &["account", "capability"]);
    assert_gpeople_not_built(&printed(&output, 1));
}

#[cfg(not(feature = "gpeople"))]
#[test]
fn account_check_reports_a_backend_left_out_as_failed() {
    let home = TempDir::new().unwrap();

    let output = run(home.path(), GPEOPLE, &["account", "check"]);
    assert_eq!(output.status.code(), Some(3));
    let lines = serde_json::Deserializer::from_slice(&output.stdout).into_iter::<Value>();
    let lines: Vec<Value> = lines.map(Result::unwrap).collect();
    let [event, json] = &lines[..] else {
        panic!("not an event and a result: {lines:?}");
    };
    assert_eq!(event["event"], "backend-checked", "{event}");
    assert_eq!(event["code"], "backend-not-built", "{event}");
    assert_eq!(
        json["accounts"][0]["backends"][0]["backend"], "gpeople",
        "{json}"
    );
    assert_eq!(json["accounts"][0]["backends"][0]["ok"], false, "{json}");
    assert_eq!(
        json["accounts"][0]["backends"][0]["code"], "backend-not-built",
        "{json}"
    );
}

/// `backends` holds the built backends alone, each a `--backend` value,
/// the ones left out in `notBuilt`, the text marking them in one cell.
#[cfg(all(feature = "vdir", not(feature = "gpeople")))]
#[test]
fn account_list_names_a_backend_left_out_apart() {
    use serde_json::json;

    let home = TempDir::new().unwrap();
    let toml = format!("{GPEOPLE}vdir.root = \"/nonexistent\"\n");

    let output = run(home.path(), &toml, &["account", "list"]);
    let json = printed(&output, 0);
    let account = &json["accounts"][0];
    assert_eq!(account["backends"], json!(["vdir"]), "{json}");
    assert_eq!(account["notBuilt"], json!(["gpeople"]), "{json}");

    let config = home.path().join("config.toml");
    let output = Command::new(env!("CARGO_BIN_EXE_cardamum"))
        .args(["-c", config.to_str().unwrap(), "account", "list"])
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .env_remove("XDG_CONFIG_DIRS")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "{text}");
    assert!(text.contains("vdir,gpeople (not built)"), "{text}");
}

#[cfg(not(feature = "gpeople"))]
#[test]
fn a_backend_flag_naming_a_backend_left_out_names_its_feature() {
    let home = TempDir::new().unwrap();

    let args = ["--backend", "gpeople", "account", "capability"];
    let output = run(home.path(), GPEOPLE, &args);
    let json = printed(&output, 2);
    let error = json["error"].as_str().unwrap();
    assert_eq!(json["code"], "usage-invalid", "{json}");
    assert!(error.contains("`--features gpeople`"), "{error}");
}

/// The backend `auto` resolves to is the same in every build: a build
/// leaving the first one out fails rather than take the next, which
/// `--backend` still picks.
#[cfg(all(not(feature = "vdir"), feature = "carddav"))]
#[test]
fn auto_never_skips_a_backend_left_out() {
    let home = TempDir::new().unwrap();
    let toml = "[accounts.a]\ndefault = true\nvdir.root = \"/nonexistent\"\n\
                carddav.server = \"https://example.org\"\n\
                carddav.auth = \"none\"\n";

    let output = run(home.path(), toml, &["account", "capability"]);
    let json = printed(&output, 1);
    assert_eq!(json["code"], "backend-not-built", "{json}");

    let args = ["--backend", "carddav", "account", "capability"];
    let output = run(home.path(), toml, &args);
    let json = printed(&output, 0);
    assert_eq!(json["capabilities"][0]["backends"][0], "carddav", "{json}");
}

/// Serves a JMAP session naming an API nothing listens on, whatever the
/// request, and returns its address.
#[cfg(feature = "jmap")]
fn jmap_session_without_api() -> SocketAddr {
    let api = "http://127.0.0.1:1/";
    let session = json!({
        "username": "alice",
        "accounts": {},
        "primaryAccounts": { "urn:ietf:params:jmap:contacts": "A" },
        "capabilities": { "urn:ietf:params:jmap:core": {} },
        "apiUrl": api,
        "downloadUrl": api,
        "uploadUrl": api,
        "eventSourceUrl": api,
        "state": "0",
    });
    let session = session.to_string();
    let answer = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{session}",
        session.len()
    );

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let head = BufReader::new(&stream).lines().map_while(Result::ok);
            head.take_while(|line| !line.is_empty()).for_each(drop);
            let _ = stream.write_all(answer.as_bytes());
        }
    });

    addr
}

/// A JMAP session naming an API out of reach fails the check, as it fails
/// every command.
#[cfg(feature = "jmap")]
#[test]
fn account_check_fails_on_a_jmap_api_out_of_reach() {
    let home = TempDir::new().unwrap();
    let toml = format!(
        "[accounts.a]\ndefault = true\n\
         jmap.server = \"http://{}/session\"\n\
         jmap.auth.bearer.token.raw = \"x\"\n",
        jmap_session_without_api()
    );

    let output = run(home.path(), &toml, &["account", "check"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(3), "{stdout}");

    let report: Value = serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
    let row = &report["accounts"][0]["backends"][0];
    assert_eq!(row["ok"], false, "{report}");
    assert!(
        row["error"].as_str().unwrap().contains("127.0.0.1:1"),
        "{report}"
    );
}
