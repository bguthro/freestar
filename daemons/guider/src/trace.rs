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

/// Asked several times a second during a slew: logged only when refused, or they use up the journal's budget for this daemon
/// and the lines that matter are dropped (D80).
const POLLS: &[&str] = &["scope_get_equ_coord", "scope_get_ra_dec", "scope_is_moving", "test_connection"];

impl Traced {
    fn log(&self, req: &Request, out: &Result<Success, Failure>) {
        let code = match out {
            Ok(_) => 0,
            Err((c, _)) => *c,
        };
        if code != 0 || !POLLS.contains(&req.method.as_str()) {
            (self.sink)(format!("{} -> {}", req.method, code));
        }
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
        self.log(req, &out);
        out
    }
}

/// The methods the guider answers, as span attributes: spans take only fixed names, so a method a client made up is "other".
const METHODS: &[&str] = &[
    "can_goto", "get_app_state", "get_connected", "get_flip_calibration",
    "get_mount_list", "get_pixel_scale", "get_setting", "scan_am5",
    "scope_abort_slew", "scope_axis_rate", "scope_pulse_guide", "scope_get_pulse_guiding", "scope_fine_move", "scope_get_axis_rates",
    "scope_get_axle_coord", "scope_get_beep_volume", "scope_get_cap", "scope_get_equ_coord",
    "scope_get_guide_rate", "scope_get_horiz_coord", "scope_get_location", "scope_get_mode",
    "scope_get_pierside", "scope_get_ra_dec", "scope_get_slew_rate", "scope_get_state",
    "scope_get_status", "scope_get_time", "scope_get_track_mode", "scope_get_track_state",
    "scope_goto", "scope_is_moving", "scope_move", "scope_move_left_by_angle",
    "scope_move_to_horizon", "scope_park", "scope_set_beep_volume", "scope_set_eq_mode",
    "scope_set_guide_rate", "scope_set_location", "scope_set_slew_rate", "scope_set_time",
    "scope_set_track_mode", "scope_set_track_state", "scope_speed_move", "scope_sync", "clear_az_state",
    "set_setting", "speed_move_ratio", "test_connection",
];

/// Wraps a handler so that each request is counted (`freestar_guider_requests_total`) by method, from the fixed list, and reply code.
pub struct Counted {
    inner: Arc<dyn Handler>,
    registry: Arc<freestar_telemetry::Registry>,
}

impl Counted {
    pub fn new(inner: Arc<dyn Handler>, registry: Arc<freestar_telemetry::Registry>) -> Counted {
        Counted { inner, registry }
    }

    fn count(&self, req: &Request, out: &Result<Success, Failure>) {
        let code = out.as_ref().err().map_or(0, |(c, _)| *c).to_string();
        let method = freestar_telemetry::known(&req.method, METHODS);
        self.registry.counter("freestar_guider_requests_total", "Requests the guider answered, by method and reply code.", &[("method", method), ("code", &code)]).inc();
    }
}

impl Handler for Counted {
    fn call_conn(&self, req: &Request, hub: &Hub, conn: &ConnInfo) -> Result<Success, Failure> {
        let out = self.inner.call_conn(req, hub, conn);
        self.count(req, &out);
        out
    }

    fn closed(&self, conn: &ConnInfo) {
        self.inner.closed(conn);
    }

    fn call(&self, req: &Request, hub: &Hub) -> Result<Success, Failure> {
        let out = self.inner.call(req, hub);
        self.count(req, &out);
        out
    }
}

/// Wraps a handler so that each request is a span (`request`: the method, the reply code, failed or not), exported to the collector.
/// Never the parameters or the reply.
pub struct Spanned {
    inner: Arc<dyn Handler>,
    tracer: Arc<freestar_telemetry::Tracer>,
}

impl Spanned {
    pub fn new(inner: Arc<dyn Handler>, tracer: Arc<freestar_telemetry::Tracer>) -> Spanned {
        Spanned { inner, tracer }
    }

    fn record(&self, req: &Request, out: &Result<Success, Failure>, mut span: freestar_telemetry::Span) {
        span.attr_str("method", freestar_telemetry::known(&req.method, METHODS));
        match out {
            Ok(_) => span.attr_int("code", 0),
            Err((code, _)) => {
                span.attr_int("code", *code);
                span.error("refused");
            }
        }
    }
}

impl Handler for Spanned {
    fn call_conn(&self, req: &Request, hub: &Hub, conn: &ConnInfo) -> Result<Success, Failure> {
        let span = self.tracer.root("request");
        let out = self.inner.call_conn(req, hub, conn);
        self.record(req, &out, span);
        out
    }

    fn closed(&self, conn: &ConnInfo) {
        self.inner.closed(conn);
    }

    fn call(&self, req: &Request, hub: &Hub) -> Result<Success, Failure> {
        let span = self.tracer.root("request");
        let out = self.inner.call(req, hub);
        self.record(req, &out, span);
        out
    }
}

#[cfg(test)]
mod method_list_tests {
    #[test]
    fn every_method_the_guider_dispatches_is_in_the_span_list() {
        let source = include_str!("methods.rs");
        let mut seen = 0;
        for line in source.lines() {
            // a dispatch arm: twelve spaces, then one or more quoted names, then `=>`
            let Some(rest) = line.strip_prefix("            \"") else { continue };
            let Some((names, _)) = rest.split_once("\" =>") else { continue };
            for name in names.split("\" | \"") {
                if name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
                    seen += 1;
                    assert!(super::METHODS.contains(&name), "{name} is dispatched but not in METHODS (it would show as other)");
                }
            }
        }
        assert!(seen > 40, "the scan found only {seen} arms");
    }
}

#[cfg(test)]
#[path = "trace_tests.rs"]
mod tests;

#[cfg(test)]
mod counted_tests {
    use super::*;

    struct Answers;
    impl Handler for Answers {
        fn call(&self, req: &Request, _: &Hub) -> Result<Success, Failure> {
            if req.method == "scope_goto" { Err((207, "fail to operate".into())) } else { Ok(Success::new("0")) }
        }
    }

    #[test]
    fn each_request_is_counted_by_method_and_reply_code_and_a_made_up_method_is_other() {
        let registry = freestar_telemetry::Registry::new();
        let counted = Counted::new(Arc::new(Answers), registry.clone());
        let ask = |m: &str| drop(counted.call(&Request { method: m.to_string(), id: serde_json::Value::Null, params: serde_json::Value::Null }, &Hub::new()));
        for method in ["scope_park", "scope_park", "scope_goto", "secret place 41.5"] {
            ask(method);
        }
        let text = registry.render();
        for want in [r#"freestar_guider_requests_total{method="scope_park",code="0"} 2"#, r#"{method="scope_goto",code="207"} 1"#, r#"{method="other",code="0"} 1"#] {
            assert!(text.contains(want), "{want} in:\n{text}");
        }
        assert!(!text.contains("secret"), "{text}");
    }
}
