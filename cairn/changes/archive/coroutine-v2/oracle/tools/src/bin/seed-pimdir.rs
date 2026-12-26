//! Creates a pimdir store at the given root holding the given address
//! books, each declared synced by the source `carddav`, as cardamum's
//! tests seed theirs.
//!
//! Usage: `seed-pimdir ROOT BOOK...`

use std::{env, fs};

use io_pimdir::{
    change::PimdirWriteOp,
    client::PimdirStore,
    collection::{PimdirCheckpoint, PimdirCollectionId},
};

fn main() {
    let mut args = env::args().skip(1);
    let root = args.next().expect("usage: seed-pimdir ROOT BOOK...");
    fs::create_dir_all(&root).unwrap();

    let mut store = PimdirStore::open(&root)
        .unwrap()
        .for_source("carddav")
        .unwrap();

    for book in args {
        store.ensure_collection(&book, "text/vcard").unwrap();
        store
            .write(vec![PimdirWriteOp::SetCheckpoint {
                collection: PimdirCollectionId::from(book.as_str()),
                checkpoint: PimdirCheckpoint(Vec::new()),
            }])
            .unwrap();
    }
}
