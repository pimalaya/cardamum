//! # Net module
//!
//! [`NetModule`], the net module of cardamum's network catalogue:
//! io-free-hosts' blocking net module, which decides each connection's
//! proxy and TLS from the backend's [`NetView`]. The tests swap its host
//! for a scripted network.

use std::future::Future;

use io_free::{
    app::{self, Serve},
    buffer::HostBuffers,
    env::EnvGet,
    io::Io,
    net::{Net, NetIo, NetOpenIo, NetYield, datagram::DatagramIo, tls::NetTlsAccept},
    pump::Answer,
    slot,
    vocab::{Vocab, Yields},
};
use io_free_hosts::net::{std::NetHostStd, view::NetView};

#[cfg(test)]
use crate::http_script::Script;

/// The net module of the catalogue.
pub struct NetModule<'a> {
    /// What answers the network requests.
    pub host: NetHost<'a>,
}

/// Built from the backend's view.
impl<'a> app::Module<'a> for NetModule<'a> {
    type Vocab = Net;
    type View = &'a NetView;

    fn new(view: &'a NetView) -> Self {
        let host = NetHost::Std(NetHostStd::new(view));
        Self { host }
    }
}

/// Serves io-free's network group through the host, each `NetConnect`
/// through io-free-hosts' route decision, the scripted network answering
/// it alone.
impl<'a, V> Serve<Net, V> for NetModule<'a>
where
    V: NetIo + NetOpenIo + DatagramIo + Yields<NetTlsAccept> + Yields<EnvGet>,
{
    fn serve<B: HostBuffers>(&mut self, ask: NetYield, answer: Answer<'_, V, B>) {
        match &mut self.host {
            NetHost::Std(host) => Serve::<Net, V>::serve(host, ask, answer),
            #[cfg(test)]
            NetHost::Script(script) => script.serve(ask, answer),
        }
    }

    fn front(
        &self,
        io: Io<V>,
        ask: NetYield,
    ) -> Result<impl Future<Output = <V as Vocab>::Output<'static>> + use<'a, V>, NetYield> {
        match &self.host {
            NetHost::Std(host) => Serve::<Net, V>::front(host, io, ask),
            #[cfg(test)]
            NetHost::Script(_) => Err(ask),
        }
    }
}

/// The module `app!` reads.
pub type Module<'a> = NetModule<'a>;

/// Its slot.
pub type Slot = slot::Net;

/// What answers the network requests of a [`NetModule`].
pub enum NetHost<'a> {
    /// io-free-hosts' blocking net module, over real sockets.
    Std(NetHostStd<'a>),
    /// A scripted network, for the tests.
    #[cfg(test)]
    Script(Script),
}
