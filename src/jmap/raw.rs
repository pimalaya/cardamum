//! # Raw JMAP gets
//!
//! A `Foo/get` sent through io-jmap's raw send, its objects kept as the
//! server sent them, a property io-jmap does not model included, as
//! Himalaya's `jmap` gets read theirs.

use anyhow::{Context, Result, bail};
use io_jmap::{
    client::JmapRun,
    rfc8620::{
        JMAP_CORE_CAPABILITY,
        error::JmapMethodError,
        request::{JmapRequest, JmapResponse},
    },
    rfc9610::JMAP_CONTACTS_CAPABILITY,
};
use serde_json::{Map, Value, json};

use crate::{
    error::{code::ErrorCode, item::ItemError},
    jmap::client::JmapClient,
};

/// What a `Foo/get` answered: its objects as sent, its state, and the
/// ids it found nothing for.
pub struct JmapRawList {
    /// The objects of `list`, as the server sent them.
    pub list: Vec<Value>,
    /// The `state` of the answer.
    pub state: String,
    /// The ids of `notFound`: those the get found no object for.
    pub not_found: Vec<String>,
}

impl JmapRawList {
    /// The item error of each id the get found nothing for, coded `code`,
    /// `what` naming the object in the message.
    pub fn not_found_errors(&self, code: ErrorCode, what: &str) -> Vec<ItemError> {
        self.not_found
            .iter()
            .map(|id| ItemError {
                id: Some(id.clone()),
                code: Some(code),
                error: format!("The JMAP server holds no such {what}"),
                sources: vec![String::from("notFound")],
            })
            .collect()
    }
}

/// Sends `<object>/get` of `ids` (every object when `None`) under the
/// contacts capability; a method answering `error` fails with it.
pub fn get(client: &mut JmapClient, object: &str, ids: Option<Vec<String>>) -> Result<JmapRawList> {
    let session = client.state.session.as_ref().context("No JMAP session")?;
    let account_id = session.account_for(JMAP_CONTACTS_CAPABILITY)?.to_owned();
    let args = json!({"accountId": account_id, "ids": ids});
    let request = JmapRequest {
        using: vec![
            JMAP_CORE_CAPABILITY.to_string(),
            JMAP_CONTACTS_CAPABILITY.to_string(),
        ],
        method_calls: vec![(format!("{object}/get"), args, String::from("c0"))],
        created_ids: None,
    };
    let response = client.app.jmap_raw(client.state, request)?;
    list_of(object, response)
}

/// What the server answered `response` to an `<object>/get`: its objects
/// as sent, its state and the ids it found nothing for; a method answering
/// `error` fails with it.
fn list_of(object: &str, response: JmapResponse) -> Result<JmapRawList> {
    let Some((name, args, _)) = response.method_responses.into_iter().next() else {
        bail!("The JMAP server answered no {object}/get");
    };

    if name == "error" {
        let err: JmapMethodError = serde_json::from_str(args.get())
            .with_context(|| format!("Cannot read the error of {object}/get"))?;
        return Err(err.into());
    }

    let mut get: Map<String, Value> = serde_json::from_str(args.get())
        .with_context(|| format!("Cannot read the answer to {object}/get"))?;
    let list = match get.remove("list") {
        Some(Value::Array(list)) => list,
        _ => Vec::new(),
    };
    let state = match get.remove("state") {
        Some(Value::String(state)) => state,
        _ => String::new(),
    };
    let not_found = match get.remove("notFound") {
        Some(Value::Array(ids)) => ids
            .into_iter()
            .filter_map(|id| match id {
                Value::String(id) => Some(id),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };

    Ok(JmapRawList {
        list,
        state,
        not_found,
    })
}

#[cfg(test)]
mod tests {
    use io_jmap::rfc8620::{error::JmapMethodError, request::JmapResponse};
    use serde_json::{Value, json};

    use crate::{error::code::ErrorCode, jmap::raw::list_of};

    /// The answer `response` to one method, as a server sends it.
    fn answer(response: Value) -> JmapResponse {
        let body = json!({"methodResponses": [response], "sessionState": "s"});
        serde_json::from_value(body).unwrap()
    }

    /// A get prints each object as the server sent it, a property
    /// io-jmap does not model kept.
    #[test]
    fn a_get_prints_the_objects_as_sent() {
        let objects = [
            (
                "AddressBook",
                json!({"id": "b1", "name": "Book", "xUnmodeled": 1}),
            ),
            (
                "ContactCard",
                json!({"id": "c1", "@type": "Card", "addressBookIds": {}, "xUnmodeled": 1}),
            ),
        ];

        for (object, sent) in objects {
            let get = json!({"accountId": "a1", "state": "s1", "list": [sent], "notFound": []});
            let response = answer(json!([format!("{object}/get"), get, "c0"]));
            let out = list_of(object, response).unwrap();
            assert_eq!(out.list, [sent], "{object}");
            assert_eq!(out.state, "s1", "{object}");
            assert!(out.not_found.is_empty(), "{object}");
        }
    }

    /// An id a get finds nothing for is an item error, coded as a unified
    /// read of it is, beside the objects found.
    #[test]
    fn an_id_a_get_does_not_find_is_an_item_error() {
        let cases = [
            ("ContactCard", ErrorCode::CardNotFound),
            ("AddressBook", ErrorCode::AddressbookNotFound),
        ];

        for (object, code) in cases {
            let sent = json!({"id": "c1", "name": {"full": "Jane"}});
            let get = json!({"accountId": "a1", "state": "s1", "list": [sent], "notFound": ["c9"]});
            let response = answer(json!([format!("{object}/get"), get, "c0"]));
            let out = list_of(object, response).unwrap();
            assert_eq!(out.list, [sent], "{object}");

            let errors = out.not_found_errors(code, object);
            assert_eq!(errors.len(), 1, "{object}");
            assert_eq!(errors[0].id.as_deref(), Some("c9"), "{object}");
            assert_eq!(errors[0].code, Some(code), "{object}");
        }
    }

    /// A get the server answers with a method error fails with it.
    #[test]
    fn a_method_error_fails_the_get() {
        let error = json!({"type": "invalidArguments", "description": "Bad ids."});
        let response = answer(json!(["error", error, "c0"]));
        let err = list_of("AddressBook", response).err().unwrap();
        assert!(err.downcast_ref::<JmapMethodError>().is_some(), "{err:#}");
    }
}
