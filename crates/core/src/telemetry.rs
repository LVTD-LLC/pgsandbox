//! Structured logging. `RUST_LOG` controls the filter; the default keeps
//! our own crates at info and everything else quiet.

use tracing_subscriber::EnvFilter;

pub fn init(default_filter: &str) {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| default_filter.into()))
        .with_target(false)
        .compact()
        .init();
}

/// Hides the spans with one name from a span-recording layer.
///
/// A per-layer filter on the span name also removes that span's children from
/// the other layers' exports, so the wrapped layer is simply never told about
/// the span. Its children still reach it and start their own trace there.
pub struct WithoutSpan<L> {
    name: &'static str,
    inner: L,
}

impl<L> WithoutSpan<L> {
    pub fn new(name: &'static str, inner: L) -> Self {
        Self { name, inner }
    }
}

impl<S, L> tracing_subscriber::Layer<S> for WithoutSpan<L>
where
    S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
    L: tracing_subscriber::Layer<S>,
{
    fn on_new_span(
        &self,
        attrs: &tracing::span::Attributes<'_>,
        id: &tracing::span::Id,
        ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        if attrs.metadata().name() != self.name {
            self.inner.on_new_span(attrs, id, ctx);
        }
    }

    // A layer keeps its state on the spans it was told about, so the remaining
    // callbacks find nothing to do for a hidden one.
    fn on_record(
        &self,
        id: &tracing::span::Id,
        values: &tracing::span::Record<'_>,
        ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        self.inner.on_record(id, values, ctx);
    }

    fn on_enter(&self, id: &tracing::span::Id, ctx: tracing_subscriber::layer::Context<'_, S>) {
        self.inner.on_enter(id, ctx);
    }

    fn on_exit(&self, id: &tracing::span::Id, ctx: tracing_subscriber::layer::Context<'_, S>) {
        self.inner.on_exit(id, ctx);
    }

    fn on_close(&self, id: tracing::span::Id, ctx: tracing_subscriber::layer::Context<'_, S>) {
        self.inner.on_close(id, ctx);
    }
}
