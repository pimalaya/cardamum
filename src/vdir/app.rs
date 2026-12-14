//! # Vdir catalogue
//!
//! The io-free catalogue cardamum runs io-vdir's coroutines on:
//! io-fs-std's blocking filesystem module, which flushes each sync to
//! stable storage so that a write reported done is there, and
//! io-random-std's random module, drawing the bytes each write names its
//! files after.

use io_free::app;

app! {
    fs: io_fs_std;
    random: io_random_std;
}
