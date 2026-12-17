// SPDX-License-Identifier: GPL-3.0-or-later
//! An opt-in request log: one line per request, the method name and the reply code and nothing else, so a session
//! with the stock imager can be followed without writing coordinates or other parameters anywhere.
use crate::protocol::Request;
use crate::server::{ConnInfo, Failure, Handler, Hub, Success};
use std::sync::Arc;

pub struct Traced {
    inner: Arc<dyn Handler>,
    sink: Box<dyn Fn(String) + Send + Sync>,
}

impl Traced {
    pub fn new(inner: Arc<dyn Handler>, sink: impl Fn(String) + Send + Sync + 'static) -> Traced {
        Traced { inner, sink: Box::new(sink) }
    }
}

impl Traced {
    fn log(&self, req: &Request, out: &Result<Success, Failure>) {
        let code = match out {
            Ok(_) => 0,
            Err((c, _)) => *c,
        };
        (self.sink)(format!("{} -> {}", req.method, code));
    }
}

impl Handler for Traced {
    /// Forwarded with the connection, so handlers that keep per-connection state (the axis drive) still see it.
    fn call_conn(&self, req: &Request, hub: &Hub, conn: &ConnInfo) -> Result<Success, Failure> {
        let out = self.inner.call_conn(req, hub, conn);
        self.log(req, &out);
        out
    }

    fn closed(&self, conn: &ConnInfo) {
        self.inner.closed(conn);
    }

    fn call(&self, req: &Request, hub: &Hub) -> Result<Success, Failure> {
        let out = self.inner.call(req, hub);
        let code = match &out {
            Ok(_) => 0,
            Err((c, _)) => *c,
        };
        (self.sink)(format!("{} -> {}", req.method, code));
        out
    }
}

#[cfg(test)]
#[path = "trace_tests.rs"]
mod tests;
