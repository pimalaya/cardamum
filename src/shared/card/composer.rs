//! # Card composer
//!
//! The command a card is edited through, and the temporary file it is
//! handed.
//!
//! Cardamum writes the vCard to a file, spawns the configured command on
//! its path with every stream inherited, and reads the file back once the
//! command exits. Nothing is captured, which is the whole point: a
//! composer spawning an editor would otherwise hand it a pipe instead of
//! the terminal, and the editor hangs or writes where nothing reads.

use std::{
    env::temp_dir,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
};

use anyhow::{Context, Error, Result, anyhow, bail};
use log::{debug, info};
use pimalaya_cli::{
    error::CodedError, file::private_options, printer::Printer, prompt, session, shell::quote,
};
use pimalaya_config::command::CommandConfig;

use crate::{
    error::code::ErrorCode,
    shared::{card::vcard::check, uuid::uuid_v4},
};

/// The command a card is edited through.
pub struct CardComposer {
    /// The configured command, spawned on the path of the vCard.
    pub command: CommandConfig,
}

impl CardComposer {
    /// Edits `seed` in the composer and hands back what it wrote.
    ///
    /// The editor is the decision: a card that came back changed is the
    /// card, and one the composer emptied or handed back untouched is an
    /// edit given up on, which `None` reports. Nothing is asked after it,
    /// so a composer owning its own save and discard is not second-
    /// guessed by a menu, and a plain editor keeps the meaning its own
    /// quit already has.
    ///
    /// Nothing is written here: the draft comes back for the caller to
    /// write, which is what keeps the network out of the editor's way.
    pub fn edit(&self, printer: &mut impl Printer, seed: &[u8]) -> Result<Option<CardDraft>> {
        // NOTE: the composer inherits this process' stdout, where it would
        // interleave with the JSON payload, and a consumer reading that
        // output has no terminal to edit in either.
        if printer.is_json() {
            bail!("Cannot run a composer under --json; pass the vCard explicitly instead");
        }

        // NOTE: a session reads its commands off the terminal the editor
        // would take, and pimalaya-cli installs no Ctrl-C handler, so an
        // interrupted editor would end the session with it.
        if session::in_session() {
            let message = "Cannot run a composer inside a session; pass the vCard or the field \
                           flags instead";
            return Err(CodedError::new(ErrorCode::StdinTaken, message).into());
        }

        let path = temp_dir().join(format!("cardamum-{}.vcf", uuid_v4()?));
        info!("seeding the composer with {} bytes in {path:?}", seed.len());
        seed_file(&path, seed)?;

        let mut draft = CardDraft {
            path,
            contents: Vec::new(),
        };

        loop {
            let status = self.spawn(&draft.path)?;

            if !status.success() {
                // NOTE: a composer exiting non-zero is a person saying no,
                // so the file goes with it rather than piling up in the
                // temporary directory.
                draft.remove();
                bail!("Composer exited with {status}, leaving the card untouched");
            }

            let contents = fs::read(&draft.path)
                .with_context(|| format!("Cannot read vCard {:?}", draft.path))?;

            if contents.is_empty() {
                debug!("composer emptied the file");
                draft.remove();
                return Ok(None);
            }

            if contents == seed {
                // NOTE: a composer handing back the bytes it was given is
                // a person who quit without writing, which is the only
                // way a plain editor has of saying no.
                debug!("composer left the card untouched");
                draft.remove();
                return Ok(None);
            }

            draft.contents = contents;

            // NOTE: cardamum checks what it is about to write, whichever
            // composer wrote it: a plain editor happily hands back a card
            // missing its `FN`, and something has to refuse it.
            let violations = check(&draft.contents);

            if !violations.is_empty() {
                println!("What the composer wrote is not a valid vCard:\n");

                for violation in &violations {
                    println!("  {violation}");
                }

                println!();

                match prompt::bool("Re-edit the card?", true) {
                    Ok(true) => continue,
                    Ok(false) => return Err(draft.keep(anyhow!(violations.join(", ")))),
                    Err(err) => return Err(draft.keep(err.into())),
                }
            }

            return Ok(Some(draft));
        }
    }

    /// Spawns the composer on `path`, inheriting every stream.
    fn spawn(&self, path: &Path) -> Result<ExitStatus> {
        let (argv, appended) = match &self.command {
            // NOTE: a shell invoked as `sh -c <line> <path>` binds the path
            // to `$0` rather than passing it on, so a shell composer takes
            // it interpolated into the line instead.
            CommandConfig::Shell(line) => {
                let line = format!("{line} {}", quote(&path.to_string_lossy()));
                (CommandConfig::Shell(line).argv(), None)
            }
            CommandConfig::Argv { .. } => (self.command.argv(), Some(path)),
        };

        let Some((program, args)) = argv.split_first() else {
            bail!("Cannot spawn composer: its command is empty");
        };

        let mut command = Command::new(program);
        command.args(args).args(appended);

        info!("spawning the composer on {path:?}");

        // NOTE: inherited is the default, and stating it is the point of
        // this module: capturing any of the three is what breaks an editor.
        command
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());

        command.status().context("Cannot spawn composer")
    }
}

/// A composed vCard, still in the file the composer wrote it to.
///
/// The file outlives the composer on purpose: a write that fails after a
/// minute of editing must not take the edit with it.
pub struct CardDraft {
    /// The temporary file the composer edited.
    path: PathBuf,
    /// What it left there.
    pub contents: Vec<u8>,
}

impl CardDraft {
    /// Settles the draft on the outcome of the write it fed.
    ///
    /// A write that landed drops the file, and one that failed keeps it
    /// and names it, so nothing typed is ever lost to a later failure.
    pub fn finish<T>(self, result: Result<T>) -> Result<T> {
        match result {
            Ok(value) => {
                self.remove();
                Ok(value)
            }
            Err(err) => Err(self.keep(err)),
        }
    }

    /// Keeps the file and names it in the error.
    ///
    /// The path is the recovery: the card is still there to be passed
    /// back in once whatever failed is dealt with.
    fn keep(&self, err: Error) -> Error {
        err.context(format!("Cannot edit vCard {:?}", self.path))
    }

    /// Drops the file, a failure to do so being nothing to report.
    fn remove(&self) {
        if let Err(err) = fs::remove_file(&self.path) {
            debug!("cannot remove {:?}: {err}", self.path);
        }
    }
}

/// Writes `seed` to a new file at `path`, readable by its owner alone on
/// Unix whatever the umask: the card is personal data, and the temporary
/// directory is shared. A file or a symbolic link already at `path` is
/// refused rather than written through.
fn seed_file(path: &Path, seed: &[u8]) -> Result<()> {
    let context = || format!("Cannot write vCard {path:?}");
    let mut file = private_options()
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(context)?;
    file.write_all(seed).with_context(context)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use crate::shared::card::composer::seed_file;

    /// The file a composer is handed is its owner's alone, and one planted
    /// at its path, a symbolic link included, is not written through.
    #[cfg(unix)]
    #[test]
    fn the_seed_file_is_private_and_new() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("card.vcf");
        seed_file(&path, b"BEGIN:VCARD\r\n").unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(fs::read(&path).unwrap(), b"BEGIN:VCARD\r\n");

        let target = dir.path().join("target");
        fs::write(&target, b"kept").unwrap();
        let link = dir.path().join("link.vcf");
        symlink(&target, &link).unwrap();
        assert!(seed_file(&link, b"seed").is_err());
        assert_eq!(fs::read(&target).unwrap(), b"kept");
    }
}
