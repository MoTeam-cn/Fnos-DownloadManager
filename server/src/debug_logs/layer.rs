//! `tracing` layer that captures events into a debug log ring.

use std::fmt::Write as _;
use std::sync::Arc;

use tracing::field::{Field, Visit};
use tracing::Subscriber;
use tracing_subscriber::layer::{Context, Layer};

use super::global_ring::global;
use super::ring::DebugLogRing;

fn level_name(level: tracing::Level) -> &'static str {
    match level {
        tracing::Level::ERROR => "error",
        tracing::Level::WARN => "warn",
        tracing::Level::INFO => "info",
        tracing::Level::DEBUG => "debug",
        tracing::Level::TRACE => "trace",
    }
}

/// `tracing` layer capturing events into the global (or a provided) [`DebugLogRing`].
/// It never writes anything itself, so the existing stdout/subscriber formatting is untouched.
#[derive(Clone)]
pub struct DebugLogLayer {
    ring: Arc<DebugLogRing>,
}

impl DebugLogLayer {
    pub fn new() -> Self {
        Self { ring: global() }
    }

    pub fn with_ring(ring: Arc<DebugLogRing>) -> Self {
        Self { ring }
    }
}

impl Default for DebugLogLayer {
    fn default() -> Self {
        Self::new()
    }
}

/// Build the layer attached in `main` next to the stdout `fmt` layer.
pub fn capture_layer() -> impl Layer<tracing_subscriber::Registry> + Send + Sync {
    DebugLogLayer::new()
}

impl<S: Subscriber> Layer<S> for DebugLogLayer {
    fn on_event(&self, event: &tracing::Event<'_>, _ctx: Context<'_, S>) {
        let metadata = event.metadata();
        let target = metadata.target();
        // Never let diagnostics bookkeeping feed itself.
        if target.starts_with("modl_server::debug_logs") {
            return;
        }
        let mut visitor = MessageVisitor::default();
        event.record(&mut visitor);
        let message = visitor.finish();
        let entry = self
            .ring
            .push(level_name(*metadata.level()), target, &message);
        let _ = entry;
    }
}

#[derive(Default)]
struct MessageVisitor {
    message: Option<String>,
    fields: Vec<(String, String)>,
}

impl MessageVisitor {
    fn record(&mut self, field: &Field, value: String) {
        if field.name() == "message" {
            self.message = Some(value);
        } else {
            self.fields.push((field.name().to_string(), value));
        }
    }

    fn finish(self) -> String {
        let mut out = self.message.unwrap_or_default();
        for (key, value) in self.fields {
            if value.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push(' ');
            }
            let _ = write!(out, "{key}={value}");
        }
        out
    }
}

impl Visit for MessageVisitor {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.record(field, value.to_string());
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.record(field, value.to_string());
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.record(field, value.to_string());
    }
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.record(field, value.to_string());
    }
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.record(field, value.to_string());
    }
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.record(field, format!("{value:?}"));
    }
}
