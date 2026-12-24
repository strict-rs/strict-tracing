use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use tracing::{
    Event, Id, Level, Metadata, Subscriber, debug, error, info, instrument, span, trace, warn,
};
use tracing_core::span::{Attributes, Record};
use tracing_test::block_on_future;

struct State {
    last_level: Mutex<Option<Level>>,
}

struct TestSubscriber(Arc<State>);
const EXPECTED_DEBUG: Option<Level> = if cfg!(debug_assertions) {
    Some(Level::DEBUG)
} else {
    None
};

impl Subscriber for TestSubscriber {
    fn enabled(&self, _: &Metadata) -> bool {
        true
    }

    fn new_span(&self, span: &Attributes) -> Id {
        *self.0.last_level.lock().unwrap() = Some(span.metadata().level().clone());
        span::Id::from_u64(42)
    }

    fn record(&self, _span: &Id, _values: &Record) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event) {
        *self.0.last_level.lock().unwrap() = Some(event.metadata().level().clone());
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

#[track_caller]
fn last(state: &State, expected: Option<Level>) {
    let lvl = state.last_level.lock().unwrap().take();
    assert_eq!(lvl, expected);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[test]
fn exported_level_enabled_observes_the_static_threshold() {
    let state = Arc::new(State {
        last_level: Mutex::new(None),
    });
    tracing::subscriber::with_default(TestSubscriber(state), || {
        let mut evaluations = 0;
        assert!(tracing::level_enabled!({
            evaluations += 1;
            Level::INFO
        }));
        assert_eq!(evaluations, 1);
        assert_eq!(
            tracing::level_enabled!(Level::DEBUG),
            EXPECTED_DEBUG.is_some()
        );
        assert!(!tracing::level_enabled!(Level::TRACE));
    });
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[test]
fn test_static_max_level_events() {
    let me = Arc::new(State {
        last_level: Mutex::new(None),
    });
    let a = me.clone();
    tracing::subscriber::with_default(TestSubscriber(me), || {
        error!("");
        last(&a, Some(Level::ERROR));
        warn!("");
        last(&a, Some(Level::WARN));
        info!("");
        last(&a, Some(Level::INFO));
        debug!("");
        last(&a, EXPECTED_DEBUG);
        trace!("");
        last(&a, None);
    });
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[test]
fn test_static_max_level_spans() {
    let me = Arc::new(State {
        last_level: Mutex::new(None),
    });
    let a = me.clone();

    tracing::subscriber::with_default(TestSubscriber(me), || {
        span!(Level::ERROR, "");
        last(&a, Some(Level::ERROR));
        span!(Level::WARN, "");
        last(&a, Some(Level::WARN));
        span!(Level::INFO, "");
        last(&a, Some(Level::INFO));
        span!(Level::DEBUG, "");
        last(&a, EXPECTED_DEBUG);
        span!(Level::TRACE, "");
        last(&a, None);
    });
}

#[instrument(level = "debug")]
#[inline(never)] // this makes it a bit easier to look at the asm output
fn instrumented_fn() {}

#[instrument(level = "debug")]
async fn instrumented_async_fn() {}

#[allow(clippy::manual_async_fn)]
#[instrument(level = "debug")]
fn instrumented_manual_async() -> impl Future<Output = ()> {
    async move {}
}

#[instrument(level = "debug")]
fn instrumented_manual_box_pin() -> Pin<Box<dyn Future<Output = ()>>> {
    Box::pin(async move {})
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[test]
fn test_static_max_level_instrument() {
    let me = Arc::new(State {
        last_level: Mutex::new(None),
    });
    let a = me.clone();

    tracing::subscriber::with_default(TestSubscriber(me), || {
        block_on_future(async {
            instrumented_fn();
            last(&a, EXPECTED_DEBUG);

            instrumented_async_fn().await;
            last(&a, EXPECTED_DEBUG);

            instrumented_manual_async().await;
            last(&a, EXPECTED_DEBUG);

            instrumented_manual_box_pin().await;
            last(&a, EXPECTED_DEBUG);
        })
    });
}
