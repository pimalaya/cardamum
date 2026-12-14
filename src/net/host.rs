//! # Net module
//!
//! [`NetModule`], the net module of cardamum's network catalogue:
//! io-net-std's blocking net module, which decides each connection's
//! proxy and TLS from the backend's [`NetView`].

use std::{future::Future, sync::Arc};

use io_env::EnvGet;
use io_free::{
    app::{self, Serve},
    buffer::HostBuffers,
    io::Io,
    pump::Answer,
    vocab::{Vocab, Yields},
};
use io_net::{Net, NetIo, NetOpenIo, NetSlot, NetYield, datagram::DatagramIo, tls::NetTlsAccept};
use io_net_std::{NetHostStd, view::NetView};

/// The net module of the catalogue.
pub struct NetModule {
    /// io-net-std's blocking net module, over real sockets, answering the
    /// network requests.
    pub host: NetHostStd,
}

/// Built from the backend's view.
impl app::Module<'_> for NetModule {
    type Vocab = Net;
    type View = Arc<NetView>;

    fn new(view: Arc<NetView>) -> Self {
        let host = NetHostStd::new(view);
        Self { host }
    }
}

/// Serves io-net's network group through the host, each `NetConnect`
/// through io-net-std's route decision.
impl<V> Serve<Net, V> for NetModule
where
    V: NetIo + NetOpenIo + DatagramIo + Yields<NetTlsAccept> + Yields<EnvGet>,
{
    fn serve<B: HostBuffers>(&mut self, ask: NetYield, answer: Answer<'_, V, B>) {
        Serve::<Net, V>::serve(&mut self.host, ask, answer)
    }

    fn front(
        &self,
        io: Io<V>,
        ask: NetYield,
    ) -> Result<impl Future<Output = <V as Vocab>::Output<'static>> + use<V>, NetYield> {
        Serve::<Net, V>::front(&self.host, io, ask)
    }
}

/// The module `app!` reads.
pub type Module<'a> = NetModule;

/// Its slot.
pub type Slot = NetSlot;
