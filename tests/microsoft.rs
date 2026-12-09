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

mod common;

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
        sync::{Arc, OnceLock},
        time::Duration,
    };

    use io_free_hosts::net::view::NetView;
    use io_oauth::{
        client::{Oauth20Run, Oauth20Session},
        rfc6749::client_credentials::Oauth20ClientCredentialsRequestParams,
    };
    use secrecy::{ExposeSecret, SecretString};
    use tempfile::TempDir;

    use crate::common::*;

    io_free::app! {
        net: io_free_hosts::net::std;
        env: io_free_hosts::env::std;
        time: io_free_hosts::time::std;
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
        assert_check(&json(&out, 0), "msgraph");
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
}
