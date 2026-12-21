//! # Capabilities
//!
//! What each backend serves of the unified API.
//!
//! A capability is io-pim's ([`PimCapability`]), named after the unified
//! command it stands for, `<noun>.<verb>` (`card.delete`), or
//! `<noun>.<verb>.<argument>` for a flag of that command a backend may
//! not serve (`card.delete.if-match`). Its level comes from the rows each
//! library declares, the search aside: cardamum matches the cards itself
//! on a backend holding no index, so it declares that row ([`support`]).
//!
//! A verb a backend does not serve fails before connecting, with the
//! `capability-missing` code. The `--help` the rows annotate names the
//! backends the build carries.

use anyhow::Result;
#[cfg(bindings)]
use io_pim::capability::PimCapabilities;
use io_pim::capability::{PimCapability, PimSupport, pim_capability_support};
use pimalaya_cli::{capability::CapabilityLevel, error::CodedError};

use crate::{backend::Backend, error::code::ErrorCode};

use PimCapability as C;

/// Every capability of the unified API, in the order the listings print
/// them.
pub const ALL: [PimCapability; 16] = [
    C::AddressbookList,
    C::AddressbookCreate,
    C::AddressbookCreateId,
    C::AddressbookUpdate,
    C::AddressbookDelete,
    C::AddressbookUpdateDescription,
    C::AddressbookUpdateColor,
    C::CardList,
    C::CardRead,
    C::CardSearch,
    C::CardSearchSort,
    C::CardAdd,
    C::CardUpdate,
    C::CardDelete,
    C::CardUpdateIfMatch,
    C::CardDeleteIfMatch,
];

/// The backends the help names, in its order.
const HELP: &[Backend] = &[
    #[cfg(feature = "carddav")]
    Backend::Carddav,
    #[cfg(feature = "jmap")]
    Backend::Jmap,
    #[cfg(feature = "msgraph")]
    Backend::Msgraph,
    #[cfg(feature = "gpeople")]
    Backend::Gpeople,
    #[cfg(feature = "vdir")]
    Backend::Vdir,
    #[cfg(feature = "pimdir")]
    Backend::Pimdir,
];

/// How cardamum searches a backend holding no index: every card of the
/// scope read and matched.
const SEARCH_MATCHED: PimSupport =
    PimSupport::Partial("matched by cardamum, pimdir-only terms refused");

/// Why only an index orders by relevance.
const NO_RELEVANCE: PimSupport = PimSupport::None("relevance is the pimdir index's own ranking");

/// The rows the library of `backend` declares.
fn declared(backend: Backend) -> &'static [(PimCapability, PimSupport)] {
    match backend {
        Backend::Auto => &[],
        #[cfg(feature = "carddav")]
        Backend::Carddav => {
            use io_webdav::pim::carddav::CarddavPimConfig;

            CarddavPimConfig::CAPABILITIES
        }
        #[cfg(feature = "jmap")]
        Backend::Jmap => {
            use io_jmap::pim::JmapPimConfig;

            JmapPimConfig::CAPABILITIES
        }
        #[cfg(feature = "msgraph")]
        Backend::Msgraph => {
            use io_msgraph::pim::MsgraphPimConfig;

            MsgraphPimConfig::CAPABILITIES
        }
        #[cfg(feature = "gpeople")]
        Backend::Gpeople => {
            use io_gpeople::pim::GpeoplePimConfig;

            GpeoplePimConfig::CAPABILITIES
        }
        #[cfg(feature = "pimdir")]
        Backend::Pimdir => {
            use io_pimdir::client::pim::PimdirPimConfig;

            PimdirPimConfig::CAPABILITIES
        }
        #[cfg(feature = "vdir")]
        Backend::Vdir => {
            use io_vdir::pim::VdirPimConfig;

            VdirPimConfig::CAPABILITIES
        }
    }
}

/// How `backend` serves `capability`, `none` for a row its library leaves
/// out.
///
/// The search of a library declaring none is cardamum's own.
pub fn support(backend: Backend, capability: PimCapability) -> PimSupport {
    let declared = pim_capability_support(declared(backend), capability);
    declared.unwrap_or(match capability {
        C::CardSearch => SEARCH_MATCHED,
        C::CardSearchSort => NO_RELEVANCE,
        _ => PimSupport::None("not declared"),
    })
}

/// The level of `support`, as the help and `account capability` print it.
pub fn level(support: PimSupport) -> CapabilityLevel {
    match support {
        PimSupport::Full => CapabilityLevel::Full,
        PimSupport::Partial(_) => CapabilityLevel::Partial,
        PimSupport::Server(_) => CapabilityLevel::Server,
        PimSupport::None(_) => CapabilityLevel::None,
    }
}

/// Fails with `capability-missing` on the first of `capabilities` that
/// `backend` does not serve, naming it and why, before anything connects.
pub fn require(backend: Backend, capabilities: &[PimCapability]) -> Result<()> {
    for capability in capabilities {
        if let PimSupport::None(detail) = support(backend, *capability) {
            let message = format!("The {backend} backend does not serve `{capability}`: {detail}");
            return Err(CodedError::new(ErrorCode::CapabilityMissing, message).into());
        }
    }

    Ok(())
}

/// The capabilities a unified leaf reaches, flag-dependent ones included.
const LEAVES: &[(&str, &str, &[PimCapability])] = &[
    ("addressbook", "list", &[C::AddressbookList]),
    (
        "addressbook",
        "create",
        &[
            C::AddressbookCreate,
            C::AddressbookCreateId,
            C::AddressbookUpdateDescription,
            C::AddressbookUpdateColor,
        ],
    ),
    (
        "addressbook",
        "update",
        &[
            C::AddressbookUpdate,
            C::AddressbookUpdateDescription,
            C::AddressbookUpdateColor,
        ],
    ),
    ("addressbook", "delete", &[C::AddressbookDelete]),
    ("card", "list", &[C::CardList]),
    ("card", "read", &[C::CardRead]),
    ("card", "search", &[C::CardSearch, C::CardSearchSort]),
    ("card", "add", &[C::CardAdd]),
    ("card", "update", &[C::CardUpdate, C::CardUpdateIfMatch]),
    ("card", "delete", &[C::CardDelete, C::CardDeleteIfMatch]),
];

/// Whether `backend` serves the leaf `group leaf` at all, its first
/// capability being the verb itself. A leaf the tables do not list
/// reaches no backend, so it is served.
pub fn serves(backend: Backend, group: &str, leaf: &str) -> bool {
    let leaf = LEAVES
        .iter()
        .find(|(known_group, known_leaf, _)| *known_group == group && *known_leaf == leaf);

    leaf.and_then(|(_, _, capabilities)| capabilities.first())
        .is_none_or(|capability| support(backend, *capability).is_served())
}

/// The `--help` footer of `group leaf`: for each capability it reaches,
/// the backends declaring it by level, then what each detail says.
///
/// Generated from the tables, so it never drifts from what the commands
/// enforce. Empty for a leaf reaching no backend, or in a build carrying
/// none.
pub fn help(group: &str, leaf: &str) -> String {
    let Some((_, _, capabilities)) = LEAVES
        .iter()
        .find(|(known_group, known_leaf, _)| *known_group == group && *known_leaf == leaf)
    else {
        return String::new();
    };

    if HELP.is_empty() {
        return String::new();
    }

    let mut help = String::from("Backends:");

    for capability in *capabilities {
        let mut levels: Vec<(CapabilityLevel, Vec<&str>)> = Vec::new();
        let mut details: Vec<(&str, Vec<&str>)> = Vec::new();

        for backend in HELP {
            let support = support(*backend, *capability);
            group_by(&mut levels, level(support), backend.name());

            if let Some(detail) = support.note() {
                group_by(&mut details, detail, backend.name());
            }
        }

        let levels: Vec<String> = levels
            .into_iter()
            .map(|(level, backends)| format!("{level} on {}", backends.join(", ")))
            .collect();

        help.push_str(&format!("\n  {capability}: {}", levels.join("; ")));

        for (detail, backends) in details {
            help.push_str(&format!("\n    {}: {detail}", backends.join(", ")));
        }
    }

    help
}

/// Pushes `item` under `key`, opening the group on first sight so the
/// groups keep the order they were met in.
fn group_by<K: PartialEq>(groups: &mut Vec<(K, Vec<&'static str>)>, key: K, item: &'static str) {
    match groups.iter_mut().find(|(known, _)| *known == key) {
        Some((_, items)) => items.push(item),
        None => groups.push((key, vec![item])),
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "carddav")]
    use pimalaya_cli::error::code_of;

    use crate::capability::*;

    /// Every backend of the build declares every capability, so `account
    /// capability` and the help never fall back to "not declared".
    #[test]
    fn every_backend_declares_every_capability() {
        for backend in Backend::COMPILED {
            for capability in ALL {
                let support = support(*backend, capability);
                let undeclared = PimSupport::None("not declared");
                assert_ne!(support, undeclared, "{backend} {capability}");
            }
        }
    }

    /// A detail fits the column `account capability` prints it in.
    #[test]
    fn every_detail_holds_in_fifty_characters() {
        for backend in Backend::COMPILED {
            for capability in ALL {
                let detail = support(*backend, capability).note().unwrap_or_default();
                assert!(
                    detail.chars().count() <= 50,
                    "{backend} {capability}: {detail}"
                );
            }
        }
    }

    #[cfg(feature = "carddav")]
    #[test]
    fn an_unserved_verb_is_refused_with_its_code_and_reason() {
        let search = [C::CardSearch, C::CardSearchSort];
        let err = require(Backend::Carddav, &search).unwrap_err();
        let code = code_of::<ErrorCode>(&err);
        assert_eq!(code, Some(ErrorCode::CapabilityMissing));
        let message = err.to_string();
        assert!(message.contains("`card.search.sort`"), "{message}");
        assert!(message.contains("pimdir index's own"), "{message}");

        let update = [C::CardUpdate, C::CardUpdateIfMatch];
        assert!(require(Backend::Carddav, &update).is_ok());
    }

    /// The help names the backends of the build alone, by level, with what
    /// each detail says.
    #[cfg(bindings)]
    #[test]
    fn the_help_names_the_backends_the_build_carries() {
        let help = help("card", "delete");
        assert!(help.starts_with("Backends:\n  card.delete: "), "{help}");
        for backend in Backend::COMPILED {
            assert!(help.contains(backend.name()), "{help}");
        }
    }

    #[cfg(all(
        feature = "carddav",
        not(any(
            feature = "jmap",
            feature = "msgraph",
            feature = "gpeople",
            feature = "vdir",
            feature = "pimdir"
        ))
    ))]
    #[test]
    fn the_help_groups_backends_by_level() {
        let expected = "\
Backends:
  card.delete: full on carddav
  card.delete.if-match: partial on carddav
    carddav: the server may ignore it, as iCloud does";
        assert_eq!(help("card", "delete"), expected);
    }
}
