//! # Vdir client
//!
//! What a `vdir` command runs on: the App and io-vdir's
//! [`VdirPimSession`] of the account's vdir backend, opened by the session
//! of the run (`crate::session`) and lent for one command. It resolves the
//! collection names to their paths under the home, and refuses what a
//! command would overwrite.

use std::fs;

use anyhow::{Error, Result};
use io_free::run::Run;
use io_vdir::{
    client::{VdirRun, error::VdirClientError},
    item::locate::VdirItemLocateError,
    path::{VdirPath, is_dir_name},
    pim::{VdirPimDomain, VdirPimSession},
};
use pimalaya_cli::error::CodedError;

use crate::{
    app::App,
    error::{code::ErrorCode, pim::report},
};

/// The vdir client every command runs against.
pub struct VdirClient<'a> {
    /// The catalogue io-vdir's commands run on.
    pub app: &'a mut App<'static>,
    /// The session they are lent: the home directory.
    pub session: &'a VdirPimSession,
}

impl VdirClient<'_> {
    /// Resolves a collection name to its path under the vdir root.
    ///
    /// A name the root holds no directory of is rejected here, io-vdir
    /// would otherwise surface a raw OS error, or remove whatever a name
    /// that is not one directory name reaches.
    pub fn collection_path(&mut self, name: &str) -> Result<VdirPath> {
        let path = self.collection_dir(name)?;
        path.ok_or_else(|| {
            let message = format!("Collection `{name}` not found");
            CodedError::new(ErrorCode::AddressbookNotFound, message).into()
        })
    }

    /// Refuses to create the collection `id` when the root already holds
    /// it, coded `addressbook-duplicate`: io-vdir creates its directory
    /// over an existing one and rewrites its metadata files.
    pub fn check_collection_absent(&mut self, id: &str) -> Result<()> {
        match self.collection_dir(id)? {
            Some(_) => {
                let message = format!("Cannot create address book `{id}`: it exists already");
                Err(CodedError::new(ErrorCode::AddressbookDuplicate, message).into())
            }
            None => Ok(()),
        }
    }

    /// Refuses to rename the collection `id` to `new_id` when the root
    /// holds `new_id` already, coded `addressbook-duplicate`: the rename
    /// would fail on a full directory with the raw OS error, and replace
    /// an empty one. A `new_id` that is not one directory name is left to
    /// io-vdir.
    pub fn check_rename_target_absent(&self, id: &str, new_id: &str) -> Result<()> {
        let target = self.session.root.join(new_id);

        if is_dir_name(new_id) && fs::symlink_metadata(target.as_str()).is_ok() {
            let message =
                format!("Cannot rename collection `{id}` to `{new_id}`: it exists already");
            return Err(CodedError::new(ErrorCode::AddressbookDuplicate, message).into());
        }

        Ok(())
    }

    /// Refuses to move or copy the item `id` into `target` when `target`
    /// holds an item of that id already, coded `item-duplicate`: io-vdir
    /// replaces the target's file, and its card would be lost.
    pub fn check_item_absent(
        &mut self,
        target: &VdirPath,
        target_name: &str,
        id: &str,
        verb: &str,
    ) -> Result<()> {
        match self.app.vdir_item_locate(target, id) {
            Ok(_) => {
                let message = format!(
                    "Cannot {verb} item `{id}` into `{target_name}`: it holds an item of that id already"
                );
                Err(CodedError::new(ErrorCode::ItemDuplicate, message).into())
            }
            Err(VdirClientError::ItemLocate(VdirItemLocateError::NotFound(_))) => Ok(()),
            Err(err) => Err(error(err)),
        }
    }

    /// The directory of the collection `id`, when `id` is one directory
    /// name naming a directory that exists.
    fn collection_dir(&mut self, id: &str) -> Result<Option<VdirPath>> {
        let session = self.session;
        let dir = self.app.run(|io| session.collection_dir(io, id));
        Ok(dir?)
    }
}

/// The failure of a command, coded as the unified ones': an item io-vdir
/// did not find in its collection is `card-not-found`, cardamum's items
/// being cards, and so is an id no item of a collection can have (`a/b`).
pub fn error(err: VdirClientError) -> Error {
    report(VdirPimDomain::Contact.error(err))
}
