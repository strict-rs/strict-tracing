//! Tests of what a failing or half-changed layer stops.
//!
//! These cross the `layer`, `filter`, `registry` and `reload` modules, so they live at the
//! crate root. Each test builds a whole subscriber and drives it with the `tracing` macros.
#![cfg(all(feature = "registry", feature = "std"))]

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::AtomicBool;
use core::sync::atomic::Ordering;

use parking_lot::Mutex;
use strict_test_support::ensure;
use strict_test_support::ensure_eq;
use strict_test_support::ensure_ok;
use strict_test_support::ensure_some;
use tracing::dispatcher;
use tracing::subscriber::with_default;
use tracing_core::Dispatch;
use tracing_core::Event;
use tracing_core::Metadata;
use tracing_core::Subscriber;
use tracing_core::dispatcher::Operation;
use tracing_core::dispatcher::unreturned_count;
use tracing_core::span;
use tracing_core::subscriber::PerLayerFilterError;
use tracing_core::subscriber::SubscriberError;
use tracing_core::subscriber::SubscriberResult;

use crate::Registry;
use crate::filter::LevelFilter;
use crate::layer::Context;
use crate::layer::Filter;
use crate::layer::Identity;
use crate::layer::Layer;
use crate::layer::Observer;
use crate::layer::ObserverLayer;
use crate::layer::SubscriberExt as _;
use crate::registry::LookupSpan as _;
use crate::reload;

/// What each of several observers was shown, in the order a test lists the observers.
type ShownByEach = Vec<Shown>;

/// Native failures from these behavioral checks.
#[derive(Debug, thiserror::Error)]
enum TestError {
  /// The subscriber could not be registered as a dispatcher.
  #[error(transparent)]
  Registration(#[from] SubscriberError),
  /// A boolean expectation failed.
  #[error(transparent)]
  Condition(#[from] strict_test_support::ConditionFailure),
  /// Retains what the observers were shown and what the test expected of each.
  #[error(transparent)]
  Shown(#[from] strict_test_support::ComparisonFailure<ShownByEach, ShownByEach>),
  /// Retains both compared counts.
  #[error(transparent)]
  Count(#[from] strict_test_support::ComparisonFailure<usize, usize>),
  /// Retains both compared subscriber results.
  #[error(transparent)]
  Outcome(#[from] strict_test_support::ComparisonFailure<SubscriberResult, SubscriberResult>),
  /// Retains the failed reload operation.
  #[error(transparent)]
  Reload(#[from] strict_test_support::ResultFailure<reload::Error>),
  /// Retains the missing span ID.
  #[error(transparent)]
  SpanId(#[from] strict_test_support::OptionFailure<span::Id>),
}

/// What one observer was shown.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Shown {
  /// New spans.
  new_spans: usize,
  /// Events.
  events:    usize,
  /// Span entries.
  enters:    usize,
  /// Span exits.
  exits:     usize,
  /// Span closes.
  closes:    usize,
}

impl Shown {
  /// Returns what an observer was shown after `events` events and nothing else.
  fn events(events: usize) -> Self {
    Self {
      events,
      ..Self::default()
    }
  }

  /// Returns what an observer was shown after `spans` spans were created, entered once,
  /// exited and closed, and nothing else.
  const fn spans(spans: usize) -> Self {
    Self {
      new_spans: spans,
      events:    0,
      enters:    spans,
      exits:     spans,
      closes:    spans,
    }
  }
}

/// An observer that counts what it is shown and fails the notifications it was told to fail.
#[derive(Clone, Debug, Default)]
struct Tally {
  /// What this observer was shown, shared with the test.
  shown:   Arc<Mutex<Shown>>,
  /// Notifications that return an error after they were counted.
  failing: Vec<Operation>,
}

impl Tally {
  /// Returns an observer that fails each of the `failing` notifications.
  fn failing(failing: impl IntoIterator<Item = Operation>) -> Self {
    Self {
      shown:   Arc::default(),
      failing: failing.into_iter().collect(),
    }
  }

  /// Counts one notification and returns the outcome this observer gives it.
  fn note(&self, operation: Operation, count: impl FnOnce(&mut Shown)) -> SubscriberResult {
    count(&mut self.shown.lock());
    if self.failing.contains(&operation) {
      return Err(SubscriberError::new(format_args!("the tally failed `{operation}` on purpose")));
    }
    Ok(())
  }
}

impl<S: Subscriber> Observer<S> for Tally {
  fn on_new_span(&self, _attrs: &span::Attributes<'_>, _id: span::Id, _ctx: Context<'_, S>) -> SubscriberResult {
    self.note(Operation::NewSpan, |shown| shown.new_spans = shown.new_spans.saturating_add(1))
  }

  fn on_event(&self, _event: &Event<'_>, _ctx: Context<'_, S>) -> SubscriberResult {
    self.note(Operation::Event, |shown| shown.events = shown.events.saturating_add(1))
  }

  fn on_enter(&self, _id: span::Id, _ctx: Context<'_, S>) -> SubscriberResult {
    self.note(Operation::Enter, |shown| shown.enters = shown.enters.saturating_add(1))
  }

  fn on_exit(&self, _id: span::Id, _ctx: Context<'_, S>) -> SubscriberResult {
    self.note(Operation::Exit, |shown| shown.exits = shown.exits.saturating_add(1))
  }

  fn on_close(&self, _id: span::Id, _ctx: Context<'_, S>) -> SubscriberResult {
    self.note(Operation::Close, |shown| shown.closes = shown.closes.saturating_add(1))
  }
}

/// A per-layer filter that enables everything until it is told to fail, and then cannot decide.
#[derive(Clone, Debug, Default)]
struct UndecidedFilter {
  /// Whether every decision returns an error.
  undecided: Arc<AtomicBool>,
}

impl<S> Filter<S> for UndecidedFilter {
  fn enabled(&self, _meta: &Metadata<'_>, _cx: &Context<'_, S>) -> SubscriberResult<bool> {
    if self.undecided.load(Ordering::Relaxed) {
      return Err(SubscriberError::new(format_args!("the filter could not decide on purpose")));
    }
    Ok(true)
  }
}

/// The parts of two filtered outputs held by one reloadable value.
#[derive(Debug)]
struct Outputs {
  /// The first output.
  console:       Tally,
  /// The most verbose level the first output is shown.
  console_level: LevelFilter,
  /// The second output, when there is one.
  file:          Option<Tally>,
  /// The most verbose level the second output is shown.
  file_level:    LevelFilter,
}

/// Compares what each of `observers` was shown with what the test expects of it, in order.
fn ensure_shown<const N: usize>(observers: [&Tally; N], expected: [Shown; N], context: &'static str) -> Result<(), TestError> {
  ensure_eq(
    Vec::from(observers.map(|observer| *observer.shown.lock())),
    Vec::from(expected),
    context,
  )
  .map(drop)
  .map_err(TestError::from)
}

/// Emits one event at the `INFO` level.
fn info_event() {
  tracing::info!("failure scope event");
}

/// Emits one event at the `DEBUG` level.
fn debug_event() {
  tracing::debug!("verbose failure scope event");
}

/// Creates a span, enters and exits it once, and closes it. Returns its ID when it was enabled.
fn span_lifecycle() -> Option<span::Id> {
  let span = tracing::info_span!("failure scope span");
  let id = span.id();
  span.in_scope(|| {});
  drop(span);
  id
}

#[test]
fn an_incomplete_global_filter_stops_new_spans_and_events_for_the_whole_subscriber() -> Result<(), TestError> {
  let (filter, handle) = reload::Layer::new(LevelFilter::INFO);
  let first = Tally::default();
  let second = Tally::default();
  let subscriber = crate::registry().with(filter).with(first.clone()).with(second.clone());

  with_default(subscriber, || {
    info_event();
    ensure_shown(
      [&first, &second],
      [Shown::events(1), Shown::events(1)],
      "both layers are shown an event while the filter is ready",
    )?;

    let undecided_before = unreturned_count(Operation::Enabled);
    ensure_ok(handle.leave_incomplete(), "the filter is left incomplete")?;
    info_event();
    ensure(
      span_lifecycle().is_none(),
      "no span is created while the global filter is incomplete",
    )
    .map(drop)?;
    ensure_shown(
      [&first, &second],
      [Shown::events(1), Shown::events(1)],
      "neither layer is shown anything while the global filter is incomplete",
    )?;
    ensure(
      unreturned_count(Operation::Enabled) > undecided_before,
      "the filter's failure to decide is reported",
    )
    .map(drop)?;

    ensure_ok(handle.repair(|level| *level = LevelFilter::INFO), "the filter is repaired")?;
    info_event();
    ensure_shown(
      [&first, &second],
      [Shown::events(2), Shown::events(2)],
      "the same callsite reaches both layers again after the repair",
    )
  })?
}

#[test]
fn an_incomplete_per_layer_filter_stops_only_the_layer_it_filters() -> Result<(), TestError> {
  let (level, handle) = reload::Layer::new(LevelFilter::INFO);
  let filtered = Tally::default();
  let unfiltered = Tally::default();
  let subscriber = crate::registry()
    .with(filtered.clone().with_filter(level))
    .with(unfiltered.clone());

  with_default(subscriber, || {
    info_event();
    ensure_shown(
      [&filtered, &unfiltered],
      [Shown::events(1), Shown::events(1)],
      "both layers are shown an event while the filter is ready",
    )?;

    let undecided_before = unreturned_count(Operation::PerLayerFilter);
    ensure_ok(handle.leave_incomplete(), "the filter is left incomplete")?;
    info_event();
    ensure_shown(
      [&filtered, &unfiltered],
      [Shown::events(1), Shown::events(2)],
      "only the layer behind the incomplete filter stops",
    )?;
    ensure(
      unreturned_count(Operation::PerLayerFilter) > undecided_before,
      "the filter's failure to decide is reported",
    )
    .map(drop)?;

    ensure_ok(handle.repair(|filter| *filter = LevelFilter::INFO), "the filter is repaired")?;
    info_event();
    ensure_shown(
      [&filtered, &unfiltered],
      [Shown::events(2), Shown::events(3)],
      "the filtered layer is shown events again after the repair",
    )
  })?
}

#[test]
fn an_incomplete_observer_stops_only_its_own_output() -> Result<(), TestError> {
  let reloadable = Tally::default();
  let other = Tally::default();
  let (observer, handle) = reload::Layer::new(reloadable.clone());
  let subscriber = crate::registry().with(observer).with(other.clone());

  with_default(subscriber, || {
    info_event();
    ensure_shown(
      [&reloadable, &other],
      [Shown::events(1), Shown::events(1)],
      "both layers are shown an event while the observer is ready",
    )?;

    let unreturned_before = unreturned_count(Operation::Event);
    ensure_ok(handle.leave_incomplete(), "the observer is left incomplete")?;
    info_event();
    ensure(
      span_lifecycle().is_some(),
      "spans are still created while an observer is incomplete",
    )
    .map(drop)?;
    let other_expected = Shown {
      events: 2,
      ..Shown::spans(1)
    };
    ensure_shown(
      [&reloadable, &other],
      [Shown::events(1), other_expected],
      "only the incomplete observer stops",
    )?;
    ensure(
      unreturned_count(Operation::Event) > unreturned_before,
      "the observer's error is reported",
    )
    .map(drop)?;

    ensure_ok(handle.repair(|_tally| {}), "the observer is repaired")?;
    info_event();
    ensure_shown(
      [&reloadable],
      [Shown::events(2)],
      "the observer is shown events again after the repair",
    )
  })?
}

#[test]
fn one_handle_changes_every_part_of_a_reloadable_value() -> Result<(), TestError> {
  let console = Tally::default();
  let file = Tally::default();
  let outside = Tally::default();
  let (outputs, handle) = reload::Layer::new(Outputs {
    console:       console.clone(),
    console_level: LevelFilter::INFO,
    file:          Some(file.clone()),
    file_level:    LevelFilter::WARN,
  });
  let console_layer = outputs
    .part(|parts| &parts.console)
    .with_filter(outputs.part(|parts| &parts.console_level));
  let file_layer = outputs
    .optional_part(|parts| parts.file.as_ref())
    .with_filter(outputs.part(|parts| &parts.file_level));
  let subscriber = crate::registry()
    .with(console_layer.and_then(file_layer).boxed())
    .with(outside.clone());

  with_default(subscriber, || {
    info_event();
    ensure_shown(
      [&console, &file, &outside],
      [Shown::events(1), Shown::events(0), Shown::events(1)],
      "each filtered output follows its own level part",
    )?;

    ensure_ok(
      handle.modify(|parts| {
        parts.console_level = LevelFilter::WARN;
        parts.file_level = LevelFilter::INFO;
      }),
      "one change sets both filters",
    )?;
    info_event();
    ensure_shown(
      [&console, &file, &outside],
      [Shown::events(1), Shown::events(1), Shown::events(2)],
      "both filtered outputs follow the one change",
    )?;

    ensure_ok(handle.modify(|parts| parts.file = None), "the optional part is removed")?;
    info_event();
    ensure_shown(
      [&console, &file, &outside],
      [Shown::events(1), Shown::events(1), Shown::events(3)],
      "an absent optional part is shown nothing",
    )?;

    let new_console = Tally::default();
    let new_file = Tally::default();
    ensure_ok(
      handle.reload(Outputs {
        console:       new_console.clone(),
        console_level: LevelFilter::INFO,
        file:          Some(new_file.clone()),
        file_level:    LevelFilter::INFO,
      }),
      "reload replaces every part",
    )?;
    info_event();
    ensure_shown(
      [&new_console, &new_file, &console],
      [Shown::events(1), Shown::events(1), Shown::events(1)],
      "the replaced parts are the ones shown events",
    )?;

    ensure_ok(handle.leave_incomplete(), "the value is left half-changed")?;
    info_event();
    ensure_shown(
      [&new_console, &new_file, &outside],
      [Shown::events(1), Shown::events(1), Shown::events(5)],
      "a half-changed value stops both filtered outputs and nothing outside it",
    )?;

    ensure_ok(handle.repair(|_parts| {}), "the value is repaired")?;
    info_event();
    ensure_shown(
      [&new_console, &new_file, &outside],
      [Shown::events(2), Shown::events(2), Shown::events(6)],
      "both filtered outputs are shown events again after the repair",
    )
  })?
}

#[test]
fn a_failing_layer_does_not_hide_notifications_from_the_other_layers() -> Result<(), TestError> {
  let every_notification = [
    Operation::NewSpan,
    Operation::Event,
    Operation::Enter,
    Operation::Exit,
    Operation::Close,
  ];
  let failing = Tally::failing(every_notification);
  let below = Tally::default();
  let above = Tally::default();
  let subscriber = crate::registry().with(below.clone()).with(failing.clone()).with(above.clone());
  let dispatch = Dispatch::new(subscriber)?;

  let new_spans_before = unreturned_count(Operation::NewSpan);
  let closes_before = unreturned_count(Operation::Close);
  let span_id = dispatcher::with_default(&dispatch, || {
    info_event();
    span_lifecycle()
  });

  let expected = Shown {
    events: 1,
    ..Shown::spans(1)
  };
  ensure_shown(
    [&below, &failing, &above],
    [expected, expected, expected],
    "the layers below and above a failing layer are shown every notification",
  )?;

  let id = ensure_some(span_id, "the span is created and its ID returned although a layer failed")?;
  ensure(
    unreturned_count(Operation::NewSpan) > new_spans_before,
    "the layer's new-span error is reported",
  )
  .map(drop)?;
  ensure(
    unreturned_count(Operation::Close) > closes_before,
    "the layer's close error is reported",
  )
  .map(drop)?;
  let Some(registry) = dispatch.downcast_ref::<Registry>() else {
    return ensure(false, "the subscriber is built on a registry")
      .map(drop)
      .map_err(TestError::from);
  };
  ensure(
    registry.span(id).is_none(),
    "the registry clears the span after the close although a layer failed",
  )
  .map(drop)
  .map_err(TestError::from)
}

#[test]
fn a_list_of_layers_shows_every_member_a_notification_one_member_fails() -> Result<(), TestError> {
  let first = Tally::default();
  let failing = Tally::failing([Operation::Event]);
  let last = Tally::default();
  let layers = Vec::from([
    ObserverLayer::new(first.clone()),
    ObserverLayer::new(failing.clone()),
    ObserverLayer::new(last.clone()),
  ]);
  let subscriber = crate::registry().with(layers);

  with_default(subscriber, info_event)?;
  ensure_shown(
    [&first, &failing, &last],
    [Shown::events(1), Shown::events(1), Shown::events(1)],
    "every member of the list is shown the event",
  )
}

#[test]
fn a_per_layer_filter_that_cannot_decide_stops_only_its_own_layer() -> Result<(), TestError> {
  let filter = UndecidedFilter::default();
  let behind_undecided = Tally::default();
  let behind_level = Tally::default();
  let subscriber = crate::registry()
    .with(behind_undecided.clone().with_filter(filter.clone()))
    .with(behind_level.clone().with_filter(LevelFilter::INFO));

  with_default(subscriber, || {
    info_event();
    debug_event();
    ensure_shown(
      [&behind_undecided, &behind_level],
      [Shown::events(2), Shown::events(1)],
      "each layer follows its own filter while both can decide",
    )?;

    let undecided_before = unreturned_count(Operation::PerLayerFilter);
    filter.undecided.store(true, Ordering::Relaxed);
    info_event();
    debug_event();
    ensure_shown(
      [&behind_undecided, &behind_level],
      [Shown::events(2), Shown::events(2)],
      "a filter that cannot decide disables the event for its own layer and no other",
    )?;
    ensure(
      unreturned_count(Operation::PerLayerFilter) > undecided_before,
      "the filter's error is reported",
    )
    .map(drop)
    .map_err(TestError::from)
  })?
}

#[test]
fn a_filtered_layer_put_in_place_by_reload_has_no_filter_id_and_stops_only_itself() -> Result<(), TestError> {
  let replacement = Tally::default();
  let other = Tally::default();
  let (slot, handle) = reload::Layer::new(Identity::new().boxed());
  let subscriber = crate::registry().with(slot).with(other.clone().with_filter(LevelFilter::INFO));

  with_default(subscriber, || {
    let filtered: Box<dyn Layer<Registry> + Send + Sync> = replacement.clone().with_filter(LevelFilter::TRACE).boxed();
    ensure_ok(
      handle.reload(filtered),
      "a boxed value can be replaced by one that holds a filtered layer",
    )?;

    let unreturned_before = unreturned_count(Operation::Event);
    info_event();
    debug_event();
    ensure_shown(
      [&replacement, &other],
      [Shown::events(0), Shown::events(1)],
      "the unregistered filtered layer is shown nothing and the other layer's filter decides as before",
    )?;
    ensure(
      unreturned_count(Operation::Event) > unreturned_before,
      "the unregistered filtered layer's error is reported",
    )
    .map(drop)
    .map_err(TestError::from)
  })?
}

/// Attaches `layer` to a registry inside a reloadable layer.
///
/// Returns the result of registering the subscriber, and the refusal that names the type of
/// `layer`.
fn attach_reloadable<L>(layer: L) -> (SubscriberResult, SubscriberResult)
where
  L: Layer<Registry> + Send + Sync,
{
  let (reloadable, _handle) = reload::Layer::new(layer);
  let registration = Dispatch::new(crate::registry().with(reloadable)).map(drop);
  let refusal = Err(SubscriberError::from(PerLayerFilterError::inside_reloadable::<L>()));
  (registration, refusal)
}

#[test]
fn a_whole_filtered_layer_inside_a_reloadable_value_is_refused_when_attached() -> Result<(), TestError> {
  let (direct, direct_refusal) = attach_reloadable(Tally::default().with_filter(LevelFilter::INFO));
  ensure_eq(direct, direct_refusal, "a reloadable filtered layer is refused").map(drop)?;

  let (boxed, boxed_refusal) = attach_reloadable(Tally::default().with_filter(LevelFilter::INFO).boxed());
  ensure_eq(boxed, boxed_refusal, "a reloadable box that holds a filtered layer is refused").map(drop)?;

  let (tree, tree_refusal) = attach_reloadable(Identity::new().and_then(Tally::default().with_filter(LevelFilter::INFO)));
  ensure_eq(tree, tree_refusal, "a reloadable tree that holds a filtered layer is refused").map(drop)?;

  let (unfiltered_tree, _unfiltered_refusal) = attach_reloadable(Identity::new().and_then(Tally::default()));
  ensure_eq(unfiltered_tree, Ok(()), "a reloadable tree with no filtered layer is accepted").map(drop)?;

  let (observer, _handle) = reload::Layer::new(Tally::default());
  ensure_eq(
    Dispatch::new(crate::registry().with(observer)).map(drop),
    Ok(()),
    "a reloadable observer is accepted",
  )
  .map(drop)
  .map_err(TestError::from)
}
