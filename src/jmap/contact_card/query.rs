//! # ContactCard query command
//!
//! Searches the ContactCards of the account, then fetches the ones the
//! search matched.

use anyhow::Result;
use clap::Parser;
use io_jmap::{
    client::JmapRun,
    rfc9610::contact_card::query::{JmapContactCardFilter, JmapContactCardQueryOptions},
};
use pimalaya_cli::{clap::args::PageTokenArg, output::Paginated, printer::Printer};

use crate::{
    error::page_token_invalid,
    jmap::{client::JmapClient, render::JmapContactCardsOutput},
};

/// Query JMAP ContactCards (`ContactCard/query` + `/get`).
///
/// JMAP pages by position: pass the `nextPage` a page printed to
/// `--page-token` for the next one, with the same other flags.
///
/// JSON output: `{"list": [<raw JMAP ContactCard>...], "queryState",
/// "nextPage"}`, `nextPage` the position the next page starts at, `null`
/// on the last page.
#[derive(Debug, Parser)]
pub struct JmapContactCardQueryCommand {
    /// Restrict to cards in this AddressBook.
    #[arg(short = 'k', long, value_name = "ADDRESS-BOOK")]
    pub in_address_book: Option<String>,
    /// Free-text match against any text in the card.
    #[arg(long, value_name = "TEXT")]
    pub text: Option<String>,
    /// Maximum number of cards to return.
    #[arg(short = 'l', long, value_name = "N")]
    pub limit: Option<u64>,
    #[command(flatten)]
    pub page_token: PageTokenArg,
}

impl JmapContactCardQueryCommand {
    pub fn execute(self, printer: &mut impl Printer, mut client: JmapClient) -> Result<()> {
        let opts = self.options()?;
        let out = client
            .app
            .jmap_contact_card_query(&mut client.state, opts)?;

        let listed = (out.cards.len() + out.not_found.len()) as u64;
        let next_page = next_page(out.position, listed, out.total, self.limit);

        printer.out(Paginated {
            inner: JmapContactCardsOutput {
                cards: out
                    .cards
                    .iter()
                    .map(serde_json::to_value)
                    .collect::<Result<_, _>>()?,
                state: None,
                query_state: Some(out.query_state),
                errors: None,
            },
            next_page,
        })
    }

    /// The query the flags ask: `--page-token` read back as the position
    /// a page printed as its `nextPage`.
    fn options(&self) -> Result<JmapContactCardQueryOptions> {
        let position = match &self.page_token.token {
            Some(token) => Some(
                token
                    .parse::<u64>()
                    .map_err(|_| page_token_invalid(token))?,
            ),
            None => None,
        };

        let filter = JmapContactCardFilter {
            in_address_book: self.in_address_book.clone(),
            text: self.text.clone(),
            ..Default::default()
        };

        Ok(JmapContactCardQueryOptions {
            filter: Some(filter),
            position,
            limit: self.limit,
            ..Default::default()
        })
    }
}

/// The `nextPage` of a query answering `listed` ids from `position`: the
/// position the next page starts at while one follows
/// ([`query_page_follows`]), none on the last page.
fn next_page(position: u64, listed: u64, total: Option<u64>, limit: Option<u64>) -> Option<String> {
    let next = position + listed;
    query_page_follows(total, listed, next, limit).then(|| next.to_string())
}

/// Whether a page follows the one a query answered with `listed` ids,
/// the next one starting at `next`: below the query's `total`, else while
/// the page came back as full as `limit` asked; never after an empty page.
fn query_page_follows(total: Option<u64>, listed: u64, next: u64, limit: Option<u64>) -> bool {
    if listed == 0 {
        return false;
    }

    match total {
        Some(total) => next < total,
        None => limit.is_some_and(|limit| listed >= limit),
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;
    use serde_json::{Value, json};

    use crate::jmap::{
        contact_card::query::{JmapContactCardQueryCommand, next_page, query_page_follows},
        render::JmapContactCardsOutput,
    };

    /// A query `--limit` stops prints the position the next page starts
    /// at as `nextPage`, which `--page-token` sends back as the position;
    /// the last page prints `null`.
    #[test]
    fn a_limited_query_names_its_next_page() {
        assert_eq!(next_page(0, 2, Some(3), Some(2)).as_deref(), Some("2"));
        assert_eq!(next_page(2, 1, Some(3), Some(2)), None);

        let args = ["query", "--limit", "2", "--page-token", "2"];
        let cmd = JmapContactCardQueryCommand::try_parse_from(args).unwrap();
        let opts = cmd.options().unwrap();
        assert_eq!((opts.position, opts.limit), (Some(2), Some(2)));

        let args = ["query", "--page-token", "two"];
        let cmd = JmapContactCardQueryCommand::try_parse_from(args).unwrap();
        assert!(cmd.options().is_err());
    }

    /// A query prints its `queryState` under that key, never under the
    /// `state` a get prints and `contact-card changes` takes.
    #[test]
    fn a_query_prints_its_query_state() {
        let output = JmapContactCardsOutput {
            cards: vec![json!({"id": "c1"})],
            state: None,
            query_state: Some(String::from("q1")),
            errors: None,
        };
        let json: Value = serde_json::to_value(output).unwrap();
        assert_eq!(json["queryState"], "q1", "{json}");
        assert!(json.get("state").is_none(), "{json}");
    }

    /// A page follows below the total, or, with none, after a full page;
    /// never after the last one nor after an empty one.
    #[test]
    fn a_page_follows_until_the_total() {
        assert!(query_page_follows(Some(5), 2, 2, Some(2)));
        assert!(!query_page_follows(Some(4), 2, 4, Some(2)));
        assert!(query_page_follows(None, 2, 2, Some(2)));
        assert!(!query_page_follows(None, 1, 1, Some(2)));
        assert!(!query_page_follows(None, 3, 3, None));
        assert!(!query_page_follows(Some(5), 0, 2, Some(2)));
    }
}
