//! D-Bus calls for code without an async runtime.

use std::pin::Pin;
use std::time::Duration;

use serde::Serialize;
use zbus::export::futures_core::Stream;
use zbus::names::OwnedUniqueName;
use zbus::proxy::{self, CacheProperties, Proxy, SignalStream};
use zbus::{DynamicType, Message, Result, block_on, connection};

#[derive(Clone)]
pub struct Connection(zbus::Connection);

impl Connection {
    /// The bus at this address, or the session bus.
    pub fn open(address: Option<&str>, timeout: Duration) -> Result<Connection> {
        let to = address.map_or_else(connection::Builder::session, connection::Builder::address);
        block_on(to.method_timeout(timeout).build()).map(Connection)
    }

    pub fn unique_name(&self) -> Option<&OwnedUniqueName> {
        self.0.unique_name()
    }

    pub fn call_method<B>(
        &self,
        to: Option<&str>,
        path: &str,
        iface: Option<&str>,
        method: &str,
        body: &B,
    ) -> Result<Message>
    where
        B: Serialize + DynamicType,
    {
        block_on(self.0.call_method(to, path, iface, method, body))
    }

    /// Every signal of this name from now on; waits for each.
    pub fn signals(&self, from: &str, path: &str, iface: &str, name: &'static str) -> Result<Signals> {
        block_on(async {
            let proxy: Proxy = proxy::Builder::new(&self.0)
                .destination(from.to_owned())
                .path(path.to_owned())
                .interface(iface.to_owned())
                .cache_properties(CacheProperties::No)
                .build()
                .await?;
            proxy.receive_signal(name).await.map(Signals)
        })
    }
}

pub struct Signals(SignalStream<'static>);

impl Iterator for Signals {
    type Item = Message;

    fn next(&mut self) -> Option<Message> {
        block_on(std::future::poll_fn(|cx| Pin::new(&mut self.0).poll_next(cx)))
    }
}
