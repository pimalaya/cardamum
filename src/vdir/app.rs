//! # Vdir catalogue
//!
//! The io-free catalogue cardamum runs io-vdir's coroutines on:
//! io-free-hosts' blocking filesystem module, which flushes each sync to
//! stable storage so that a write reported done is there, and its random
//! module, drawing the bytes each write names its files after.

io_free::app! {
    fs: io_free_hosts::fs::std;
    random: io_free_hosts::random;
}
