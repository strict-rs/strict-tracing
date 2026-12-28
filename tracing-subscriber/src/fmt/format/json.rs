//! JSON event and field formatters.

use alloc::borrow::Cow;
use alloc::borrow::ToOwned as _;
use alloc::collections::BTreeMap;
use alloc::fmt::Debug;
use alloc::fmt::Write;
use alloc::fmt;
use alloc::format;
use alloc::string::String;
use core::iter::successors;
use core::marker::PhantomData;
use std::error::Error;
use std::thread;

use serde::Serialize;
use serde::ser::Error as _;
use serde::ser::SerializeMap;
use serde::ser::SerializeSeq as _;
use serde::ser::Serializer;
use serde_json::Serializer as JsonSerializer;
use serde_json::Value;
use tracing_core::Event;
use tracing_core::Metadata;
use tracing_core::Subscriber;
use tracing_core::field::Field;
use tracing_core::field::FieldSet;
use tracing_core::field::Visit;
use tracing_core::span::Record;
#[cfg(feature = "tracing-log")]
use tracing_log::NormalizeEvent as _;
use tracing_serde::AsSerde as _;

use super::FmtThreadId;
use super::Format;
use super::FormatDisplay;
use super::FormatEvent;
use super::FormatFields;
use super::FormatTime;
use super::Writer;
use crate::field::RecordFields;
use crate::field::VisitFmt;
use crate::field::VisitOutput;
use crate::fmt::fmt_layer::FmtContext;
use crate::fmt::fmt_layer::FormattedFields;
use crate::fmt::writer::WriteAdaptor;
use crate::layer::Context;
use crate::registry::LookupSpan;
use crate::registry::SpanRef;

/// Marker for [`Format`] that indicates that the newline-delimited JSON log
/// format should be used.
///
/// This formatter is intended for production use with systems where structured
/// logs are consumed as JSON by analysis and viewing tools. The JSON output is
/// not optimized for human readability; instead, it should be pretty-printed
/// using external JSON tools such as `jq`, or using a JSON log viewer.
///
/// # Example Output
///
/// <pre><font color="#4E9A06"><b>:;</b></font> <font color="#4E9A06">cargo</font> run --example
/// fmt-json <font color="#4E9A06"><b>    Finished</b></font> dev [unoptimized + debuginfo]
/// target(s) in 0.08s <font color="#4E9A06"><b>     Running</b></font>
/// `target/debug/examples/fmt-json` {&quot;timestamp&quot;:&quot;2022-02-15T18:47:10.821315Z&quot;,
/// &quot;level&quot;:&quot;INFO&quot;,&quot;fields&quot;:{&quot;message&quot;:&quot;preparing to
/// shave yaks&quot;,&quot;number_of_yaks&quot;:3},&quot;target&quot;:&quot;fmt_json&quot;}
/// {&quot;timestamp&quot;:&quot;2022-02-15T18:47:10.821422Z&quot;,&quot;level&quot;:&quot;INFO&
/// quot;,&quot;fields&quot;:{&quot;message&quot;:&quot;shaving
/// yaks&quot;},&quot;target&quot;:&quot;fmt_json::yak_shave&quot;,&quot;spans&quot;:[{&quot;yaks&
/// quot;:3,&quot;name&quot;:&quot;shaving_yaks&quot;}]} {&quot;timestamp&quot;:&quot;2022-02-15T18:
/// 47:10.821495Z&quot;,&quot;level&quot;:&quot;TRACE&quot;,&quot;fields&quot;:{&quot;message&quot;:
/// &quot;hello! I&apos;m gonna shave a
/// yak&quot;,&quot;excitement&quot;:&quot;yay!&quot;},&quot;target&quot;:&quot;fmt_json::yak_shave&
/// quot;,&quot;spans&quot;:[{&quot;yaks&quot;:3,&quot;name&quot;:&quot;shaving_yaks&quot;},{&quot;
/// yak&quot;:1,&quot;name&quot;:&quot;shave&quot;}]} {&quot;timestamp&quot;:&quot;2022-02-15T18:47:
/// 10.821546Z&quot;,&quot;level&quot;:&quot;TRACE&quot;,&quot;fields&quot;:{&quot;message&quot;:&
/// quot;yak shaved
/// successfully&quot;},&quot;target&quot;:&quot;fmt_json::yak_shave&quot;,&quot;spans&quot;:[{&
/// quot;yaks&quot;:3,&quot;name&quot;:&quot;shaving_yaks&quot;},{&quot;yak&quot;:1,&quot;name&quot;
/// :&quot;shave&quot;}]} {&quot;timestamp&quot;:&quot;2022-02-15T18:47:10.821598Z&quot;,&quot;
/// level&quot;:&quot;DEBUG&quot;,&quot;fields&quot;:{&quot;yak&quot;:1,&quot;shaved&quot;:true},&
/// quot;target&quot;:&quot;yak_events&quot;,&quot;spans&quot;:[{&quot;yaks&quot;:3,&quot;name&quot;
/// :&quot;shaving_yaks&quot;}]} {&quot;timestamp&quot;:&quot;2022-02-15T18:47:10.821637Z&quot;,&
/// quot;level&quot;:&quot;TRACE&quot;,&quot;fields&quot;:{&quot;yaks_shaved&quot;:1},&quot;target&
/// quot;:&quot;fmt_json::yak_shave&quot;,&quot;spans&quot;:[{&quot;yaks&quot;:3,&quot;name&quot;:&
/// quot;shaving_yaks&quot;}]} {&quot;timestamp&quot;:&quot;2022-02-15T18:47:10.821684Z&quot;,&quot;
/// level&quot;:&quot;TRACE&quot;,&quot;fields&quot;:{&quot;message&quot;:&quot;hello! I&apos;m
/// gonna shave a
/// yak&quot;,&quot;excitement&quot;:&quot;yay!&quot;},&quot;target&quot;:&quot;fmt_json::yak_shave&
/// quot;,&quot;spans&quot;:[{&quot;yaks&quot;:3,&quot;name&quot;:&quot;shaving_yaks&quot;},{&quot;
/// yak&quot;:2,&quot;name&quot;:&quot;shave&quot;}]} {&quot;timestamp&quot;:&quot;2022-02-15T18:47:
/// 10.821727Z&quot;,&quot;level&quot;:&quot;TRACE&quot;,&quot;fields&quot;:{&quot;message&quot;:&
/// quot;yak shaved
/// successfully&quot;},&quot;target&quot;:&quot;fmt_json::yak_shave&quot;,&quot;spans&quot;:[{&
/// quot;yaks&quot;:3,&quot;name&quot;:&quot;shaving_yaks&quot;},{&quot;yak&quot;:2,&quot;name&quot;
/// :&quot;shave&quot;}]} {&quot;timestamp&quot;:&quot;2022-02-15T18:47:10.821773Z&quot;,&quot;
/// level&quot;:&quot;DEBUG&quot;,&quot;fields&quot;:{&quot;yak&quot;:2,&quot;shaved&quot;:true},&
/// quot;target&quot;:&quot;yak_events&quot;,&quot;spans&quot;:[{&quot;yaks&quot;:3,&quot;name&quot;
/// :&quot;shaving_yaks&quot;}]} {&quot;timestamp&quot;:&quot;2022-02-15T18:47:10.821806Z&quot;,&
/// quot;level&quot;:&quot;TRACE&quot;,&quot;fields&quot;:{&quot;yaks_shaved&quot;:2},&quot;target&
/// quot;:&quot;fmt_json::yak_shave&quot;,&quot;spans&quot;:[{&quot;yaks&quot;:3,&quot;name&quot;:&
/// quot;shaving_yaks&quot;}]} {&quot;timestamp&quot;:&quot;2022-02-15T18:47:10.821909Z&quot;,&quot;
/// level&quot;:&quot;TRACE&quot;,&quot;fields&quot;:{&quot;message&quot;:&quot;hello! I&apos;m
/// gonna shave a
/// yak&quot;,&quot;excitement&quot;:&quot;yay!&quot;},&quot;target&quot;:&quot;fmt_json::yak_shave&
/// quot;,&quot;spans&quot;:[{&quot;yaks&quot;:3,&quot;name&quot;:&quot;shaving_yaks&quot;},{&quot;
/// yak&quot;:3,&quot;name&quot;:&quot;shave&quot;}]} {&quot;timestamp&quot;:&quot;2022-02-15T18:47:
/// 10.821956Z&quot;,&quot;level&quot;:&quot;WARN&quot;,&quot;fields&quot;:{&quot;message&quot;:&
/// quot;could not locate
/// yak&quot;},&quot;target&quot;:&quot;fmt_json::yak_shave&quot;,&quot;spans&quot;:[{&quot;yaks&
/// quot;:3,&quot;name&quot;:&quot;shaving_yaks&quot;},{&quot;yak&quot;:3,&quot;name&quot;:&quot;
/// shave&quot;}]} {&quot;timestamp&quot;:&quot;2022-02-15T18:47:10.822006Z&quot;,&quot;level&quot;:
/// &quot;DEBUG&quot;,&quot;fields&quot;:{&quot;yak&quot;:3,&quot;shaved&quot;:false},&quot;target&
/// quot;:&quot;yak_events&quot;,&quot;spans&quot;:[{&quot;yaks&quot;:3,&quot;name&quot;:&quot;
/// shaving_yaks&quot;}]} {&quot;timestamp&quot;:&quot;2022-02-15T18:47:10.822041Z&quot;,&quot;
/// level&quot;:&quot;ERROR&quot;,&quot;fields&quot;:{&quot;message&quot;:&quot;failed to shave
/// yak&quot;,&quot;yak&quot;:3,&quot;error&quot;:&quot;missing
/// yak&quot;},&quot;target&quot;:&quot;fmt_json::yak_shave&quot;,&quot;spans&quot;:[{&quot;yaks&
/// quot;:3,&quot;name&quot;:&quot;shaving_yaks&quot;}]} {&quot;timestamp&quot;:&quot;2022-02-15T18:
/// 47:10.822079Z&quot;,&quot;level&quot;:&quot;TRACE&quot;,&quot;fields&quot;:{&quot;yaks_shaved&
/// quot;:2},&quot;target&quot;:&quot;fmt_json::yak_shave&quot;,&quot;spans&quot;:[{&quot;yaks&quot;
/// :3,&quot;name&quot;:&quot;shaving_yaks&quot;}]} {&quot;timestamp&quot;:&quot;2022-02-15T18:47:
/// 10.822117Z&quot;,&quot;level&quot;:&quot;INFO&quot;,&quot;fields&quot;:{&quot;message&quot;:&
/// quot;yak shaving
/// completed&quot;,&quot;all_yaks_shaved&quot;:false},&quot;target&quot;:&quot;fmt_json&quot;}
/// </pre>
///
/// # Options
///
/// This formatter exposes additional options to configure the structure of the
/// output JSON objects:
///
/// - [`Json::flatten_event`] can be used to enable flattening event fields into the root
/// - [`Json::with_current_span`] can be used to control logging of the current span
/// - [`Json::with_span_list`] can be used to control logging of the span list object.
///
/// By default, event fields are not flattened, and both current span and span
/// list are logged.
///
/// # Valuable Support
///
/// Experimental support is available for using the [`valuable`] crate to record
/// user-defined values as structured JSON. When the ["valuable" unstable
/// feature][unstable] is enabled, types implementing [`valuable::Valuable`] will
/// be recorded as structured JSON, rather than
/// using their [`std::fmt::Debug`] implementations.
///
/// **Note**: This is an experimental feature. [Unstable features][unstable]
/// must be enabled in order to use `valuable` support.
///
/// [`Json::flatten_event`]: Json::flatten_event()
/// [`Json::with_current_span`]: Json::with_current_span()
/// [`Json::with_span_list`]: Json::with_span_list()
/// [`valuable`]: https://crates.io/crates/valuable
/// [unstable]: crate#unstable-features
/// [`valuable::Valuable`]: https://docs.rs/valuable/latest/valuable/trait.Valuable.html
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub struct Json {
  /// Bitset of enabled JSON output options.
  bits: u8,
}

impl Json {
  /// Event field flattening option.
  const FLATTEN_EVENT: u8 = 1 << 0;
  /// Current-span display option.
  const CURRENT_SPAN: u8 = 1 << 1;
  /// Span-list display option.
  const SPAN_LIST: u8 = 1 << 2;
  /// Default JSON output options.
  const DEFAULT: Self = Self {
    bits: Self::CURRENT_SPAN | Self::SPAN_LIST,
  };

  /// Returns a copy with `flag` set to `enabled`.
  const fn with_flag(mut self, flag: u8, enabled: bool) -> Self {
    if enabled {
      self.bits |= flag;
    } else {
      self.bits &= !flag;
    }
    self
  }

  /// Returns whether `flag` is enabled.
  const fn contains(self, flag: u8) -> bool {
    self.bits & flag == flag
  }

  /// If set to `true` event metadata will be flattened into the root object.
  pub const fn flatten_event(&mut self, flatten_event: bool) {
    *self = self.with_flag(Self::FLATTEN_EVENT, flatten_event);
  }

  /// If set to `false`, formatted events won't contain a field for the current span.
  pub const fn with_current_span(&mut self, display_current_span: bool) {
    *self = self.with_flag(Self::CURRENT_SPAN, display_current_span);
  }

  /// If set to `false`, formatted events won't contain a list of all currently
  /// entered spans. Spans are logged in a list from root to leaf.
  pub const fn with_span_list(&mut self, display_span_list: bool) {
    *self = self.with_flag(Self::SPAN_LIST, display_span_list);
  }

  /// Returns whether event fields are flattened into the root object.
  pub(crate) const fn flattens_event(self) -> bool {
    self.contains(Self::FLATTEN_EVENT)
  }

  /// Returns whether formatted events include the current span.
  pub(crate) const fn displays_current_span(self) -> bool {
    self.contains(Self::CURRENT_SPAN)
  }

  /// Returns whether formatted events include the entered span list.
  pub(crate) const fn displays_span_list(self) -> bool {
    self.contains(Self::SPAN_LIST)
  }
}

/// A serializable view of the current span context.
struct SerializableContext<'a, 'b, Span, N>(&'b Context<'a, Span>, PhantomData<N>)
where
  Span: Subscriber + for<'lookup> LookupSpan<'lookup>,
  N: for<'writer> FormatFields<'writer> + 'static;

impl<Span, N> Serialize for SerializableContext<'_, '_, Span, N>
where
  Span: Subscriber + for<'lookup> LookupSpan<'lookup>,
  N: for<'writer> FormatFields<'writer> + 'static,
{
  fn serialize<Ser>(&self, serializer: Ser) -> Result<Ser::Ok, Ser::Error>
  where
    Ser: Serializer,
  {
    let mut sequence = serializer.serialize_seq(None)?;

    if let Some(leaf_span) = self.0.lookup_current() {
      for span in leaf_span.scope().root_to_leaf() {
        sequence.serialize_element(&SerializableSpan(&span, self.1))?;
      }
    }

    sequence.end()
  }
}

/// A serializable view of a span and its formatted fields.
struct SerializableSpan<'a, 'b, Span, N>(&'b SpanRef<'a, Span>, PhantomData<N>)
where
  Span: for<'lookup> LookupSpan<'lookup>,
  N: for<'writer> FormatFields<'writer> + 'static;

impl<Span, N> Serialize for SerializableSpan<'_, '_, Span, N>
where
  Span: for<'lookup> LookupSpan<'lookup>,
  N: for<'writer> FormatFields<'writer> + 'static,
{
  fn serialize<Ser>(&self, serializer: Ser) -> Result<Ser::Ok, Ser::Error>
  where
    Ser: Serializer,
  {
    let mut map = serializer.serialize_map(None)?;

    let stored_fields = {
      let extensions = self.0.extensions();
      extensions
        .get::<FormattedFields<N>>()
        .map(|stored| stored.map(|fields| fields.fields().to_owned()))
    };
    let formatted_fields = match stored_fields {
      Ok(stored) => stored.ok_or_else(|| Ser::Error::custom("missing formatted span fields"))?,
      // The stored fields were left half-changed by an update that did not finish. The span
      // is still written, with the reason its fields are missing.
      Err(incomplete) => {
        map.serialize_entry("field_error", &format!("{incomplete}"))?;
        map.serialize_entry("name", self.0.metadata().name())?;
        return SerializeMap::end(map);
      }
    };

    // TODO: let's _not_ do this, but this resolves
    // https://github.com/tokio-rs/tracing/issues/391.
    // We should probably rework this to use a `Value` or something
    // similar in a JSON-specific layer, but I'd (david)
    // rather have a uglier fix now rather than shipping broken JSON.
    match serde_json::from_str::<Value>(&formatted_fields) {
      Ok(Value::Object(fields)) => {
        for field in fields {
          map.serialize_entry(&field.0, &field.1)?;
        }
      }
      // If we *aren't* in debug mode, it's probably best not to
      // crash the program, let's log the field found but also an
      // message saying it's type  is invalid
      Ok(parsed) => {
        map.serialize_entry("field", &parsed)?;
        map.serialize_entry("field_error", "field was no a valid object")?;
      }
      // If we *aren't* in debug mode, it's probably best not
      // crash the program, but let's at least make sure it's clear
      // that the fields are not supposed to be missing.
      Err(error) => map.serialize_entry("field_error", &format!("{error}"))?,
    }
    map.serialize_entry("name", self.0.metadata().name())?;
    SerializeMap::end(map)
  }
}

/// The `timestamp` entry of one JSON event.
enum JsonTimestamp {
  /// Timestamps are turned off, so the event has no `timestamp` entry.
  Off,
  /// The timer could not give a time. The entry is written as `null`, so the event is kept.
  Unavailable,
  /// The time the timer gave.
  At(String),
}

impl JsonTimestamp {
  /// Reads the time for one event.
  ///
  /// The timer is not asked when timestamps are turned off. A timer that fails controls only
  /// the timestamp, so its failure gives [`JsonTimestamp::Unavailable`] and not an error.
  #[allow(
    clippy::single_call_fn,
    reason = "JSON event formatting names the one place that decides whether the timer is asked and what its failure means"
  )]
  fn read(display: FormatDisplay, timer: &impl FormatTime) -> Self {
    if !display.timestamp() {
      return Self::Off;
    }
    let mut time = String::new();
    match timer.format_time(&mut Writer::new(&mut time)) {
      Ok(()) => Self::At(time),
      Err(fmt::Error) => Self::Unavailable,
    }
  }
}

/// Serializes one JSON event into `writer`.
#[allow(
  clippy::single_call_fn,
  reason = "JSON event formatting keeps serializer setup separate from FormatEvent error adaptation"
)]
fn serialize_json_event<S, N>(
  display: FormatDisplay,
  kind: Json,
  ctx: &FmtContext<'_, S, N>,
  writer: &mut Writer<'_>,
  event: &Event<'_>,
  meta: &Metadata<'_>,
  timestamp: &JsonTimestamp,
) -> serde_json::Result<()>
where
  S: Subscriber + for<'lookup> LookupSpan<'lookup>,
  N: for<'writer> FormatFields<'writer> + 'static,
{
  let mut json_serializer = JsonSerializer::new(WriteAdaptor::new(writer));
  let mut serializer = json_serializer.serialize_map(None)?;

  serialize_json_header(&mut serializer, display, meta, timestamp)?;

  let format_field_marker: PhantomData<N> = PhantomData;
  let current_span = current_json_span(kind, ctx, event);

  serializer = serialize_json_fields(serializer, kind, event)?;

  serialize_json_metadata(&mut serializer, display, meta)?;
  serialize_json_spans(&mut serializer, kind, current_span.as_ref(), &ctx.ctx, format_field_marker)?;
  serialize_json_thread_context(&mut serializer, display)?;

  SerializeMap::end(serializer)
}

/// Serializes timestamp and level fields before event fields.
#[allow(
  clippy::single_call_fn,
  reason = "JSON event formatting preserves the header field ordering in one named step"
)]
fn serialize_json_header<M>(serializer: &mut M, display: FormatDisplay, meta: &Metadata<'_>, timestamp: &JsonTimestamp) -> Result<(), M::Error>
where
  M: SerializeMap,
{
  match *timestamp {
    JsonTimestamp::Off => {}
    // `null` is how JSON says that a known field has no value. A placeholder string here
    // would make a consumer that parses the field as a time reject the whole line.
    JsonTimestamp::Unavailable => serializer.serialize_entry("timestamp", &None::<&str>)?,
    JsonTimestamp::At(ref time) => serializer.serialize_entry("timestamp", time)?,
  }
  if display.level() {
    serializer.serialize_entry("level", &meta.level().as_serde())?;
  }
  Ok(())
}

/// Finds the span context used by the JSON span fields.
#[allow(
  clippy::single_call_fn,
  reason = "JSON event formatting names the parent-or-current span lookup contract"
)]
fn current_json_span<'a, S, N>(kind: Json, ctx: &'a FmtContext<'_, S, N>, event: &Event<'_>) -> Option<SpanRef<'a, S>>
where
  S: Subscriber + for<'lookup> LookupSpan<'lookup>,
  N: for<'writer> FormatFields<'writer> + 'static,
{
  if !kind.displays_current_span() && !kind.displays_span_list() {
    return None;
  }
  event
    .parent()
    .copied()
    .and_then(|id| ctx.span(id))
    .or_else(|| ctx.lookup_current())
}

/// Serializes event fields, either nested or flattened into the root object.
#[allow(
  clippy::single_call_fn,
  reason = "JSON event formatting isolates flattened-field serializer ownership"
)]
fn serialize_json_fields<M>(mut serializer: M, kind: Json, event: &Event<'_>) -> Result<M, M::Error>
where
  M: SerializeMap,
{
  use tracing_serde::fields::AsMap as _;

  if kind.flattens_event() {
    let mut visitor = tracing_serde::SerdeMapVisitor::new(serializer);
    event.record(&mut visitor);
    return visitor.take_serializer();
  }

  serializer.serialize_entry("fields", &event.field_map())?;
  Ok(serializer)
}

/// Serializes optional event metadata after event fields.
#[allow(
  clippy::single_call_fn,
  reason = "JSON event formatting preserves optional metadata field ordering in one named step"
)]
fn serialize_json_metadata<M>(serializer: &mut M, display: FormatDisplay, meta: &Metadata<'_>) -> Result<(), M::Error>
where
  M: SerializeMap,
{
  if display.target() {
    serializer.serialize_entry("target", meta.target())?;
  }
  if display.filename()
    && let Some(filename) = meta.file()
  {
    serializer.serialize_entry("filename", filename)?;
  }
  if display.line_number()
    && let Some(line_number) = meta.line()
  {
    serializer.serialize_entry("line_number", &line_number)?;
  }
  Ok(())
}

/// Serializes the current span and span-list fields.
#[allow(
  clippy::single_call_fn,
  reason = "JSON event formatting keeps current-span and span-list ancestry serialization together"
)]
fn serialize_json_spans<M, S, N>(
  serializer: &mut M,
  kind: Json,
  current_span: Option<&SpanRef<'_, S>>,
  context: &Context<'_, S>,
  format_field_marker: PhantomData<N>,
) -> Result<(), M::Error>
where
  M: SerializeMap,
  S: Subscriber + for<'lookup> LookupSpan<'lookup>,
  N: for<'writer> FormatFields<'writer> + 'static,
{
  if kind.displays_current_span()
    && let Some(span) = current_span
  {
    serializer.serialize_entry("span", &SerializableSpan(span, format_field_marker))?;
  }
  if kind.displays_span_list() && current_span.is_some() {
    serializer.serialize_entry("spans", &SerializableContext(context, format_field_marker))?;
  }
  Ok(())
}

/// Serializes configured thread identity fields.
#[allow(
  clippy::single_call_fn,
  reason = "JSON event formatting names thread-name fallback and thread-id serialization"
)]
fn serialize_json_thread_context<M>(serializer: &mut M, display: FormatDisplay) -> Result<(), M::Error>
where
  M: SerializeMap,
{
  if display.thread_name()
    && let Some(thread_name) = json_thread_name(display)
  {
    serializer.serialize_entry("threadName", &thread_name)?;
  }
  if display.thread_id() {
    serializer.serialize_entry("threadId", &format!("{}", FmtThreadId::new(thread::current().id())))?;
  }
  Ok(())
}

/// Returns the configured thread name or ID fallback.
#[allow(
  clippy::single_call_fn,
  reason = "JSON event formatting keeps the thread-name fallback contract explicit"
)]
fn json_thread_name(display: FormatDisplay) -> Option<String> {
  let current_thread = thread::current();
  let thread_id_fallback = (!display.thread_id()).then(|| format!("{}", FmtThreadId::new(current_thread.id())));
  current_thread.name().map(String::from).or(thread_id_fallback)
}

impl<S, N, T> FormatEvent<S, N> for Format<Json, T>
where
  S: Subscriber + for<'lookup> LookupSpan<'lookup>,
  N: for<'writer> FormatFields<'writer> + 'static,
  T: FormatTime,
{
  fn format_event(&self, ctx: &FmtContext<'_, S, N>, mut writer: Writer<'_>, event: &Event<'_>) -> fmt::Result
  where
    S: Subscriber + for<'a> LookupSpan<'a>,
  {
    let timestamp = JsonTimestamp::read(self.display, &self.timer);

    #[cfg(feature = "tracing-log")]
    let normalized = event.normalized_metadata();
    #[cfg(feature = "tracing-log")]
    let normalized_meta = normalized.as_ref().map(|meta| meta.as_metadata());
    #[cfg(feature = "tracing-log")]
    let meta = normalized_meta.as_ref().unwrap_or_else(|| event.metadata());
    #[cfg(not(feature = "tracing-log"))]
    let meta = event.metadata();

    serialize_json_event(self.display, self.kind, ctx, &mut writer, event, meta, &timestamp).map_err(|error| {
      drop(error);
      fmt::Error
    })?;
    writeln!(writer)
  }
}

impl Default for Json {
  fn default() -> Self {
    Self::DEFAULT
  }
}

/// The JSON [`FormatFields`] implementation.
///
/// A span error contributes its display text and, when it has a cause, an
/// ordered array named `<field>.sources`. Recording a new value for the
/// field replaces both. A span that declares the array's name itself owns
/// that key, including when its value has yet to be recorded.
#[derive(Copy, Clone, Debug)]
pub struct JsonFields {
  // reserve the ability to add fields to this without causing a breaking
  // change in the future.
  /// Prevents external construction and reserves room for future fields.
  _private: (),
}

impl JsonFields {
  /// Returns a new JSON [`FormatFields`] implementation.
  #[must_use]
  pub const fn new() -> Self {
    Self {
      _private: ()
    }
  }
}

impl Default for JsonFields {
  fn default() -> Self {
    Self::new()
  }
}

impl<'a> FormatFields<'a> for JsonFields {
  /// Format the provided `fields` to the provided `writer`, returning a result.
  fn format_fields<R: RecordFields>(&self, mut writer: Writer<'_>, fields: R) -> fmt::Result {
    let declared = writer.declared;
    JsonVisitor::for_fields(&mut writer, declared).visit(&fields)
  }

  /// Merge new records into the stored object and commit only a complete encoding.
  fn add_fields(&self, current: &'a mut FormattedFields<Self>, fields: &Record<'_>) -> fmt::Result {
    let mut new = String::new();
    let mut visitor = JsonVisitor::for_fields(&mut new, current.declared);
    if !current.is_empty() {
      visitor.values = serde_json::from_str(current).map_err(|error| {
        drop(error);
        fmt::Error
      })?;
    }
    visitor.visit(fields)?;
    *current.fields_mut() = new;

    Ok(())
  }
}

/// The [visitor] produced by [`JsonFields`]'s [`MakeVisitor`] implementation.
///
/// [visitor]: crate::field::Visit
/// [`MakeVisitor`]: crate::field::MakeVisitor
pub struct JsonVisitor<'a> {
  /// Recorded field values keyed by field name.
  values: BTreeMap<Cow<'a, str>, Value>,
  /// The full span declaration also covers fields omitted from this update.
  declared: Option<&'static FieldSet>,
  /// First structured field conversion failure, reported before writing the map.
  #[cfg(all(tracing_unstable, feature = "valuable"))]
  conversion: Result<(), serde_json::Error>,
  /// The writer receiving serialized JSON.
  writer: &'a mut dyn Write,
}

impl Debug for JsonVisitor<'_> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_fmt(format_args!("JsonVisitor {{ values: {:?} }}", self.values))
  }
}

impl<'a> JsonVisitor<'a> {
  /// Returns a new default visitor that formats to the provided `writer`.
  ///
  /// # Arguments
  /// - `writer`: the writer to format to.
  pub fn new(writer: &'a mut dyn Write) -> Self {
    Self::for_fields(writer, None)
  }

  /// Preserve the span's declared keys when adding diagnostic details.
  fn for_fields(writer: &'a mut dyn Write, declared: Option<&'static FieldSet>) -> Self {
    Self {
      values: BTreeMap::new(),
      declared,
      #[cfg(all(tracing_unstable, feature = "valuable"))]
      conversion: Ok(()),
      writer,
    }
  }

  /// Any recorded value can replace an error on the same span.
  fn insert(&mut self, name: &'static str, field_value: impl Into<Value>) {
    self.record_field(name, field_value.into(), None);
  }

  /// Update a field and its generated source list together.
  fn record_field(&mut self, name: &'static str, field_value: Value, source: Option<&(dyn Error + 'static)>) {
    let previous = self.values.insert(Cow::Borrowed(name), field_value);
    if previous.is_none() && source.is_none() {
      return;
    }
    let key = format!("{name}.sources");
    if self.declared.is_some_and(|fields| fields.field(key.as_str()).is_some()) {
      return;
    }
    if let Some(first) = source {
      let sources = successors(Some(first), |&error| error.source())
        .map(|error| Value::String(format!("{error}")))
        .collect::<Value>();
      let _previous = self.values.insert(Cow::Owned(key), sources);
    } else {
      let _removed = self.values.remove(key.as_str());
    }
  }
}

impl VisitFmt for JsonVisitor<'_> {
  fn writer(&mut self) -> &mut dyn Write {
    self.writer
  }
}

impl VisitOutput<fmt::Result> for JsonVisitor<'_> {
  fn finish(self) -> fmt::Result {
    let inner = || {
      #[cfg(all(tracing_unstable, feature = "valuable"))]
      self.conversion?;
      let mut serializer = JsonSerializer::new(WriteAdaptor::new(self.writer));
      let mut ser_map = serializer.serialize_map(None)?;

      for (key, field_value) in self.values {
        ser_map.serialize_entry(&key, &field_value)?;
      }

      SerializeMap::end(ser_map)
    };

    if inner().is_err() { Err(fmt::Error) } else { Ok(()) }
  }
}

impl Visit for JsonVisitor<'_> {
  #[cfg(all(tracing_unstable, feature = "valuable"))]
  fn record_value(&mut self, field: &Field, field_value: valuable_crate::Value<'_>) {
    if self.conversion.is_ok() {
      match serde_json::to_value(valuable_serde::Serializable::new(field_value)) {
        Ok(serialized) => self.insert(field.name(), serialized),
        Err(error) => self.conversion = Err(error),
      }
    }
  }

  /// Visit a double precision floating point value.
  fn record_f64(&mut self, field: &Field, field_value: f64) {
    self.insert(field.name(), field_value);
  }

  /// Visit a signed 64-bit integer value.
  fn record_i64(&mut self, field: &Field, field_value: i64) {
    self.insert(field.name(), field_value);
  }

  /// Visit an unsigned 64-bit integer value.
  fn record_u64(&mut self, field: &Field, field_value: u64) {
    self.insert(field.name(), field_value);
  }

  /// Visit a boolean value.
  fn record_bool(&mut self, field: &Field, field_value: bool) {
    self.insert(field.name(), field_value);
  }

  /// Visit a string value.
  fn record_str(&mut self, field: &Field, field_value: &str) {
    self.insert(field.name(), field_value);
  }

  fn record_bytes(&mut self, field: &Field, field_value: &[u8]) {
    self.insert(field.name(), field_value);
  }

  fn record_error(&mut self, field: &Field, field_error: &(dyn Error + 'static)) {
    self.record_field(field.name(), Value::String(format!("{field_error}")), field_error.source());
  }

  fn record_debug(&mut self, field: &Field, field_value: &dyn Debug) {
    match field.name() {
      // Skip fields that are actually log metadata that have already been handled
      #[cfg(feature = "tracing-log")]
      name if name.starts_with("log.") => (),
      name => self.insert(name.strip_prefix("r#").unwrap_or(name), format!("{field_value:?}")),
    }
  }
}
#[cfg(test)]
mod test {
  use alloc::string::String;
  use alloc::sync::Arc;
  use core::fmt::Result as FmtResult;
  use core::sync::atomic::AtomicUsize;
  use core::sync::atomic::Ordering;
  use std::string;

  use strict_test_support::ensure;
  use strict_test_support::ensure_eq;
  use strict_test_support::ensure_ok;
  use strict_test_support::ensure_some;

  use super::*;
  use crate::fmt::SubscriberBuilder;
  use crate::fmt::format::FmtSpan;
  use crate::fmt::test::MockMakeWriter;
  use crate::fmt::time::FormatTime;
  use tracing_core::subscriber::SubscriberError;
  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// The subscriber could not be registered as a dispatcher.
    #[error(transparent)]
    Registration(#[from] SubscriberError),
    /// A boolean expectation failed.
    #[error(transparent)]
    Condition(#[from] strict_test_support::ConditionFailure),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    ResultSerdeJsonError(#[from] strict_test_support::ResultFailure<serde_json::Error>),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    ResultStrUtf8Error(#[from] strict_test_support::ResultFailure<str::Utf8Error>),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    ResultFromUtf8Error(#[from] strict_test_support::ResultFailure<string::FromUtf8Error>),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    ComparisonSerdeJsonValue(#[from] strict_test_support::ComparisonFailure<Value, Value>),
    /// The callsite must expose the field used by the structured visitor.
    #[cfg(all(tracing_unstable, feature = "valuable"))]
    #[error(transparent)]
    StructuredField(#[from] strict_test_support::OptionFailure<Field>),
    /// Compare the native formatting result and all written bytes together.
    #[cfg(all(tracing_unstable, feature = "valuable"))]
    #[error(transparent)]
    StructuredWrite(#[from] strict_test_support::ComparisonFailure<(FmtResult, String), (FmtResult, String)>),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    OptionString(#[from] strict_test_support::OptionFailure<String>),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    OptionSerdeJsonMapStringValue(#[from] strict_test_support::OptionFailure<serde_json::Map<String, Value>>),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    OptionSerdeJsonValue(#[from] strict_test_support::OptionFailure<Value>),
  }

  use alloc::vec::Vec;
  use std::collections::HashMap;
  use std::str;

  use tracing::field::Empty;
  use tracing::subscriber::with_default;
  use tracing;

  struct MockTime;
  impl FormatTime for MockTime {
    fn format_time(&self, writer: &mut Writer<'_>) -> FmtResult {
      write!(writer, "fake time")
    }
  }

  struct NonObjectFields;
  impl FormatFields<'_> for NonObjectFields {
    fn format_fields<R: RecordFields>(&self, mut writer: Writer<'_>, _fields: R) -> FmtResult {
      write!(writer, "[]")
    }
  }

  struct InvalidJsonFields;
  impl FormatFields<'_> for InvalidJsonFields {
    fn format_fields<R: RecordFields>(&self, mut writer: Writer<'_>, _fields: R) -> FmtResult {
      write!(writer, "{{invalid")
    }
  }

  fn subscriber() -> SubscriberBuilder<JsonFields, Format<Json>> {
    SubscriberBuilder::default().json()
  }

  #[cfg(all(tracing_unstable, feature = "valuable"))]
  #[test]
  fn structured_conversion_errors_leave_no_partial_map() -> Result<(), TestError> {
    use tracing_core::callsite::Callsite as _;
    use tracing_core::metadata::Kind;
    use valuable_crate::Value as Structured;

    let site = tracing::callsite!(name: "structured", kind: Kind::SPAN, fields: amount);
    let field = ensure_some(site.metadata().fields().field("amount"), "amount belongs to the span")?;
    for (first, expected) in [
      (Structured::U128(1), (Ok(()), String::from(r#"{"amount":2}"#))),
      (Structured::U128(u128::MAX), (Err(fmt::Error), String::new())),
    ] {
      let mut output = String::new();
      let mut visitor = JsonVisitor::new(&mut output);
      visitor.record_value(&field, first);
      visitor.record_value(&field, Structured::U64(2));
      ensure_eq((visitor.finish(), output), expected, "later fields cannot hide a failed conversion").map(drop)?;
    }
    Ok(())
  }

  /// A leaf error has a message and no source list.
  #[derive(Debug, thiserror::Error)]
  #[error("the connection was reset")]
  struct ConnectionReset;

  /// Distinguish each link in the original causal order.
  #[derive(Debug, thiserror::Error)]
  #[error("the request failed")]
  struct RequestFailed(#[source] ConnectionReset);

  /// A field whose display differs from both of its sources.
  #[derive(Debug, thiserror::Error)]
  #[error("the page is unreadable")]
  struct ReadPageError(#[source] RequestFailed);

  #[test]
  fn json_event_error_sources() -> Result<(), TestError> {
    for flatten in [false, true] {
      let output = MockMakeWriter::default();
      let subscriber = subscriber().without_time().with_target(false).with_level(false).flatten_event(flatten).with_writer(output.clone()).finish();
      with_default(subscriber, || {
        let error: &dyn Error = &ReadPageError(RequestFailed(ConnectionReset));
        tracing::info!(error = error, "some json test");
      })?;
      let fields = serde_json::json!({
        "message": "some json test",
        "error": "the page is unreadable",
        "error.sources": ["the request failed", "the connection was reset"],
      });
      let expected = if flatten { fields } else { serde_json::json!({"fields": fields}) };
      ensure_eq(parse_as_json(&output)?, expected, "nested and flattened errors retain the ordered source list").map(drop)?;
    }
    Ok(())
  }

  #[test]
  fn json_event_error_without_sources() -> Result<(), TestError> {
    let output = MockMakeWriter::default();
    let subscriber = subscriber().without_time().with_target(false).with_writer(output.clone()).finish();
    with_default(subscriber, || {
      let error: &dyn Error = &ConnectionReset;
      tracing::info!(error = error, "some json test");
    })?;
    ensure_eq(
      parse_as_json(&output)?,
      serde_json::json!({"level": "INFO", "fields": {"message": "some json test", "error": "the connection was reset"}}),
      "a leaf error has no synthetic source field",
    ).map(drop).map_err(TestError::from)
  }

  #[test]
  fn json_span_error_sources() -> Result<(), TestError> {
    let output = MockMakeWriter::default();
    let subscriber = subscriber()
      .without_time()
      .with_target(false)
      .with_current_span(true)
      .with_span_list(true)
      .with_writer(output.clone())
      .finish();
    with_default(subscriber, || -> Result<(), TestError> {
      let error: &dyn Error = &ReadPageError(RequestFailed(ConnectionReset));
      let span = tracing::info_span!("json_span", error = error, attempt = Empty);
      let _recorded = span.record("attempt", 2);
      let _entered = span.enter();
      check_span_fields(&output, "some json test", &serde_json::json!({
        "name": "json_span",
        "attempt": 2,
        "error": "the page is unreadable",
        "error.sources": ["the request failed", "the connection was reset"],
      }))?;

      let leaf: &dyn Error = &ConnectionReset;
      let _leaf = span.record("error", leaf);
      check_span_fields(&output, "leaf", &serde_json::json!({
        "name": "json_span", "attempt": 2, "error": "the connection was reset",
      }))?;

      let shorter: &dyn Error = &RequestFailed(ConnectionReset);
      let _shorter = span.record("error", shorter);
      check_span_fields(&output, "new cause", &serde_json::json!({
        "name": "json_span", "attempt": 2, "error": "the request failed", "error.sources": ["the connection was reset"],
      }))?;

      let _cleared = span.record("error", false);
      check_span_fields(&output, "recovered", &serde_json::json!({
        "name": "json_span", "attempt": 2, "error": false,
      }))
    })?
  }

  /// Check both projections after each record, including every unrelated field.
  fn check_span_fields(output: &MockMakeWriter, message: &'static str, span: &Value) -> Result<(), TestError> {
    tracing::info!(message);
    ensure_eq(
      parse_as_json(output)?,
      serde_json::json!({"level": "INFO", "span": span, "spans": [span], "fields": {"message": message}}),
      "the current span and span list reflect the latest value and its own causes",
    ).map(drop).map_err(TestError::from)
  }

  #[test]
  fn declared_source_fields_belong_to_the_span() -> Result<(), TestError> {
    let output = MockMakeWriter::default();
    let subscriber = subscriber().without_time().with_target(false).with_writer(output.clone()).finish();
    with_default(subscriber, || -> Result<(), TestError> {
      let chained: &dyn Error = &RequestFailed(ConnectionReset);
      let leaf: &dyn Error = &ConnectionReset;
      for span in [
        tracing::info_span!("owned", "error.sources" = "client", error = chained),
        tracing::info_span!("owned", error = chained, "error.sources" = "client"),
      ] {
        let _entered = span.enter();
        check_span_fields(&output, "original", &serde_json::json!({
          "name": "owned", "error": "the request failed", "error.sources": "client",
        }))?;
        let _assigned = span.record("error.sources", &b"ab"[..]);
        let _replaced = span.record("error", leaf);
        check_span_fields(&output, "changed", &serde_json::json!({
          "name": "owned", "error": "the connection was reset", "error.sources": [97, 98],
        }))?;
      }
      let pending = tracing::info_span!("pending", error = chained, "error.sources" = Empty);
      let _entered = pending.enter();
      check_span_fields(&output, "pending", &serde_json::json!({
        "name": "pending", "error": "the request failed",
      }))
    })?
  }

  /// Emits one span and a single event through `builder`, matching output against `expected`.
  fn ensure_json_single_span_event(expected: &str, builder: SubscriberBuilder<JsonFields, Format<Json>>) -> Result<(), TestError> {
    test_json(expected, builder, || {
      let span = tracing::span!(tracing::Level::INFO, "json_span", answer = 42, number = 3);
      let _span_guard = span.enter();
      tracing::info!("some json test");
    })
  }

  #[test]
  fn json() -> Result<(), TestError> {
    let expected = "{\"timestamp\":\"fake \
                    time\",\"level\":\"INFO\",\"span\":{\"answer\":42,\"name\":\"json_span\",\"number\":3,\"slice\":[97,98,99]},\"spans\":\
                    [{\"answer\":42,\"name\":\"json_span\",\"number\":3,\"slice\":[97,98,99]}],\"target\":\"\
                    tracing_subscriber::fmt::format::json::test\",\"fields\":{\"message\":\"some json test\"}}\n";
    let subscriber = subscriber().flatten_event(false).with_current_span(true).with_span_list(true);
    test_json(expected, subscriber, || {
      let span = tracing::span!(tracing::Level::INFO, "json_span", answer = 42, number = 3, slice = &b"abc"[..]);
      let _span_guard = span.enter();
      tracing::info!("some json test");
    })
  }

  #[test]
  fn json_filename() -> Result<(), TestError> {
    let current_path = ensure_ok(serde_json::to_string(file!()), "the event filename encodes as a JSON string")?;
    let expected = &format!(
      "{}{}{}",
      "{\"timestamp\":\"fake \
       time\",\"level\":\"INFO\",\"span\":{\"answer\":42,\"name\":\"json_span\",\"number\":3},\"spans\":[{\"answer\":42,\"name\":\"\
       json_span\",\"number\":3}],\"target\":\"tracing_subscriber::fmt::format::json::test\",\"filename\":",
      current_path,
      ",\"fields\":{\"message\":\"some json test\"}}\n"
    );
    let subscriber = subscriber()
      .flatten_event(false)
      .with_current_span(true)
      .with_file(true)
      .with_span_list(true);
    test_json(expected, subscriber, || {
      let span = tracing::span!(tracing::Level::INFO, "json_span", answer = 42, number = 3);
      let _span_guard = span.enter();
      tracing::info!("some json test");
    })
  }

  #[test]
  fn json_line_number() -> Result<(), TestError> {
    let expected = "{\"timestamp\":\"fake \
                    time\",\"level\":\"INFO\",\"span\":{\"answer\":42,\"name\":\"json_span\",\"number\":3},\"spans\":[{\"answer\":42,\"\
                    name\":\"json_span\",\"number\":3}],\"target\":\"tracing_subscriber::fmt::format::json::test\",\"line_number\":42,\"\
                    fields\":{\"message\":\"some json test\"}}\n";
    let subscriber = subscriber()
      .flatten_event(false)
      .with_current_span(true)
      .with_line_number(true)
      .with_span_list(true);
    test_json_with_line_number(expected, subscriber, || {
      let span = tracing::span!(tracing::Level::INFO, "json_span", answer = 42, number = 3);
      let _span_guard = span.enter();
      tracing::info!("some json test");
    })
  }

  #[test]
  fn json_flattened_event() -> Result<(), TestError> {
    let expected = "{\"timestamp\":\"fake \
                    time\",\"level\":\"INFO\",\"span\":{\"answer\":42,\"name\":\"json_span\",\"number\":3},\"spans\":[{\"answer\":42,\"\
                    name\":\"json_span\",\"number\":3}],\"target\":\"tracing_subscriber::fmt::format::json::test\",\"message\":\"some \
                    json test\"}\n";
    let subscriber = subscriber().flatten_event(true).with_current_span(true).with_span_list(true);
    ensure_json_single_span_event(expected, subscriber)
  }

  #[test]
  fn json_disabled_current_span_event() -> Result<(), TestError> {
    let expected = "{\"timestamp\":\"fake \
                    time\",\"level\":\"INFO\",\"spans\":[{\"answer\":42,\"name\":\"json_span\",\"number\":3}],\"target\":\"\
                    tracing_subscriber::fmt::format::json::test\",\"fields\":{\"message\":\"some json test\"}}\n";
    let subscriber = subscriber().flatten_event(false).with_current_span(false).with_span_list(true);
    ensure_json_single_span_event(expected, subscriber)
  }

  #[test]
  fn json_disabled_span_list_event() -> Result<(), TestError> {
    let expected = "{\"timestamp\":\"fake \
                    time\",\"level\":\"INFO\",\"span\":{\"answer\":42,\"name\":\"json_span\",\"number\":3},\"target\":\"\
                    tracing_subscriber::fmt::format::json::test\",\"fields\":{\"message\":\"some json test\"}}\n";
    let subscriber = subscriber().flatten_event(false).with_current_span(true).with_span_list(false);
    ensure_json_single_span_event(expected, subscriber)
  }

  #[test]
  fn json_nested_span() -> Result<(), TestError> {
    let expected = "{\"timestamp\":\"fake \
                    time\",\"level\":\"INFO\",\"span\":{\"answer\":43,\"name\":\"nested_json_span\",\"number\":4},\"spans\":[{\"answer\":\
                    42,\"name\":\"json_span\",\"number\":3},{\"answer\":43,\"name\":\"nested_json_span\",\"number\":4}],\"target\":\"\
                    tracing_subscriber::fmt::format::json::test\",\"fields\":{\"message\":\"some json test\"}}\n";
    let subscriber = subscriber().flatten_event(false).with_current_span(true).with_span_list(true);
    test_json(expected, subscriber, || {
      let parent_span = tracing::span!(tracing::Level::INFO, "json_span", answer = 42, number = 3);
      let _parent_guard = parent_span.enter();
      let nested_span = tracing::span!(tracing::Level::INFO, "nested_json_span", answer = 43, number = 4);
      let _nested_guard = nested_span.enter();
      tracing::info!("some json test");
    })
  }

  #[test]
  fn json_no_span() -> Result<(), TestError> {
    let expected = "{\"timestamp\":\"fake \
                    time\",\"level\":\"INFO\",\"target\":\"tracing_subscriber::fmt::format::json::test\",\"fields\":{\"message\":\"some \
                    json test\"}}\n";
    let subscriber = subscriber().flatten_event(false).with_current_span(true).with_span_list(true);
    test_json(expected, subscriber, || {
      tracing::info!("some json test");
    })
  }

  #[test]
  fn json_span_fields_record_primitive_debug_and_raw_values() -> Result<(), TestError> {
    let expected = "{\"timestamp\":\"fake \
                    time\",\"level\":\"INFO\",\"span\":{\"bool_field\":true,\"debug_field\":\"\\\"debug\\\"\",\"float_field\":1.5,\"name\"\
                    :\"json_span\",\"signed\":-7,\"text\":\"hello\",\"type\":\"\\\"raw\\\"\",\"unsigned\":7},\"spans\":[{\"bool_field\":\
                    true,\"debug_field\":\"\\\"debug\\\"\",\"float_field\":1.5,\"name\":\"json_span\",\"signed\":-7,\"text\":\"hello\",\"\
                    type\":\"\\\"raw\\\"\",\"unsigned\":7}],\"target\":\"tracing_subscriber::fmt::format::json::test\",\"fields\":{\"\
                    message\":\"typed json test\"}}\n";
    let subscriber = subscriber().flatten_event(false).with_current_span(true).with_span_list(true);
    test_json(expected, subscriber, || {
      let span = tracing::span!(
          tracing::Level::INFO,
          "json_span",
          bool_field = true,
          debug_field = ?"debug",
          float_field = 1.5_f64,
          signed = -7_i64,
          text = "hello",
          r#type = ?"raw",
          unsigned = 7_u64,
      );
      let _span_guard = span.enter();
      tracing::info!("typed json test");
    })
  }

  #[test]
  fn json_current_span_reports_non_object_formatted_fields() -> Result<(), TestError> {
    let make_writer = MockMakeWriter::default();
    let subscriber = subscriber()
      .fmt_fields(NonObjectFields)
      .with_writer(make_writer.clone())
      .with_timer(MockTime)
      .finish();

    with_default(subscriber, || {
      let span = tracing::span!(tracing::Level::INFO, "json_span", answer = 42);
      let _span_guard = span.enter();
      tracing::info!("non-object field format");
    })?;

    let event = parse_as_json(&make_writer)?;
    ensure_eq(
      (json_path(&event, &["span", "field"])?).clone(),
      Value::Array(Vec::new()),
      "non-object span fields are preserved under field",
    )
    .map(drop)?;
    ensure_json_path_eq(
      &event,
      &["span", "field_error"],
      "field was no a valid object",
      "non-object span fields report field error",
    )
  }

  #[test]
  fn json_current_span_reports_malformed_formatted_fields() -> Result<(), TestError> {
    let make_writer = MockMakeWriter::default();
    let subscriber = subscriber()
      .fmt_fields(InvalidJsonFields)
      .with_writer(make_writer.clone())
      .with_timer(MockTime)
      .finish();

    with_default(subscriber, || {
      let span = tracing::span!(tracing::Level::INFO, "json_span", answer = 42);
      let _span_guard = span.enter();
      tracing::info!("invalid field format");
    })?;

    let event = parse_as_json(&make_writer)?;
    let field_error = json_path(&event, &["span", "field_error"])?;
    let field_error_text =
      ensure_some(field_error.as_str(), "field_error is a string").map_err(|failure| strict_test_support::OptionFailure {
        context: failure.context,
        option:  failure.option.map(String::from),
      })?;
    ensure(
      field_error_text.contains("line 1 column"),
      "malformed span fields report JSON parse error",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn json_thread_name_without_thread_id_serializes_name_or_id_fallback() -> Result<(), TestError> {
    let make_writer = MockMakeWriter::default();
    let subscriber = subscriber()
      .with_writer(make_writer.clone())
      .with_timer(MockTime)
      .with_thread_names(true)
      .with_thread_ids(false)
      .finish();

    with_default(subscriber, || tracing::info!("thread metadata"))?;

    let event = parse_as_json(&make_writer)?;
    let object = ensure_some(event.as_object(), "json event is an object").map_err(|failure| strict_test_support::OptionFailure {
      context: failure.context,
      option:  failure.option.cloned(),
    })?;
    ensure(object.contains_key("threadName"), "threadName is serialized").map(drop)?;
    ensure(!object.contains_key("threadId"), "threadId is omitted")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn json_thread_id_without_thread_name_serializes_only_thread_id() -> Result<(), TestError> {
    let make_writer = MockMakeWriter::default();
    let subscriber = subscriber()
      .with_writer(make_writer.clone())
      .with_timer(MockTime)
      .with_thread_names(false)
      .with_thread_ids(true)
      .finish();

    with_default(subscriber, || tracing::info!("thread id metadata"))?;

    let event = parse_as_json(&make_writer)?;
    let object = ensure_some(event.as_object(), "json event is an object").map_err(|failure| strict_test_support::OptionFailure {
      context: failure.context,
      option:  failure.option.cloned(),
    })?;
    ensure(object.contains_key("threadId"), "threadId is serialized").map(drop)?;
    ensure(!object.contains_key("threadName"), "threadName is omitted")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn json_without_time_level_target_emits_only_enabled_fields() -> Result<(), TestError> {
    let make_writer = MockMakeWriter::default();
    let subscriber = subscriber()
      .without_time()
      .with_level(false)
      .with_target(false)
      .with_current_span(false)
      .with_span_list(false)
      .with_writer(make_writer.clone())
      .finish();

    with_default(subscriber, || tracing::info!("minimal json"))?;

    let event = parse_as_json(&make_writer)?;
    let object = ensure_some(event.as_object(), "json event is an object").map_err(|failure| strict_test_support::OptionFailure {
      context: failure.context,
      option:  failure.option.cloned(),
    })?;
    ensure(!object.contains_key("timestamp"), "timestamp is omitted").map(drop)?;
    ensure(!object.contains_key("level"), "level is omitted").map(drop)?;
    ensure(!object.contains_key("target"), "target is omitted").map(drop)?;
    ensure(!object.contains_key("span"), "current span is omitted").map(drop)?;
    ensure(!object.contains_key("spans"), "span list is omitted").map(drop)?;
    ensure_json_path_eq(&event, &["fields", "message"], "minimal json", "message remains serialized")
  }

  /// A timer that counts how often it is asked and never gives a time.
  #[derive(Clone, Default)]
  struct BrokenClock {
    /// How often the timer was asked for a time.
    asked: Arc<AtomicUsize>,
  }

  impl FormatTime for BrokenClock {
    fn format_time(&self, writer: &mut Writer<'_>) -> FmtResult {
      let _previous = self.asked.fetch_add(1, Ordering::Relaxed);
      // A timer may fail after it has written part of a time.
      write!(writer, "half a ti")?;
      Err(fmt::Error)
    }
  }

  #[test]
  fn json_writes_a_null_timestamp_and_keeps_the_event_when_the_timer_fails() -> Result<(), TestError> {
    let clock = BrokenClock::default();
    let make_writer = MockMakeWriter::default();
    let subscriber = subscriber()
      .with_timer(clock.clone())
      .with_writer(make_writer.clone())
      .finish();

    with_default(subscriber, || tracing::info!("event without a time"))?;

    let event = parse_as_json(&make_writer)?;
    ensure_eq(
      json_path(&event, &["timestamp"])?.clone(),
      Value::Null,
      "a timer that fails gives a null timestamp",
    )
    .map(drop)?;
    ensure_json_path_eq(&event, &["level"], "INFO", "the level is still written")?;
    ensure_json_path_eq(
      &event,
      &["fields", "message"],
      "event without a time",
      "the message is still written",
    )?;
    ensure(clock.asked.load(Ordering::Relaxed) == 1, "the timer is asked once for the event")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn json_does_not_ask_the_timer_when_timestamps_are_off() -> Result<(), TestError> {
    let clock = BrokenClock::default();
    let make_writer = MockMakeWriter::default();
    let subscriber = subscriber()
      .without_time()
      .with_timer(clock.clone())
      .with_writer(make_writer.clone())
      .finish();

    with_default(subscriber, || tracing::info!("event with timestamps off"))?;

    let event = parse_as_json(&make_writer)?;
    let object = ensure_some(event.as_object(), "json event is an object").map_err(|failure| strict_test_support::OptionFailure {
      context: failure.context,
      option:  failure.option.cloned(),
    })?;
    ensure(!object.contains_key("timestamp"), "no timestamp entry is written").map(drop)?;
    ensure_json_path_eq(
      &event,
      &["fields", "message"],
      "event with timestamps off",
      "the event is written",
    )?;
    ensure(clock.asked.load(Ordering::Relaxed) == 0, "the timer is never asked")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn record_works() -> Result<(), TestError> {
    // This test reproduces issue #707, where using `Span::record` causes
    // any events inside the span to be ignored.

    let make_writer = MockMakeWriter::default();
    let subscriber = crate::fmt().json().with_writer(make_writer.clone()).finish();

    with_default(subscriber, || -> Result<(), TestError> {
      tracing::info!("an event outside the root span");
      ensure_json_path_eq(
        &parse_as_json(&make_writer)?,
        &["fields", "message"],
        "an event outside the root span",
        "outside-root event message matches",
      )?;

      let span = tracing::info_span!("the span", na = Empty);
      let _span = span.record("na", "value");
      let _enter = span.enter();

      tracing::info!("an event inside the root span");
      ensure_json_path_eq(
        &parse_as_json(&make_writer)?,
        &["fields", "message"],
        "an event inside the root span",
        "inside-root event message matches",
      )
    })?
  }

  #[test]
  fn json_span_event_show_correct_context() -> Result<(), TestError> {
    let buffer = MockMakeWriter::default();
    let subscriber = subscriber()
      .with_writer(buffer.clone())
      .flatten_event(false)
      .with_current_span(true)
      .with_span_list(false)
      .with_span_events(FmtSpan::FULL)
      .finish();

    with_default(subscriber, || -> Result<(), TestError> {
      let parent_context = "parent";
      let parent_span = tracing::info_span!("parent_span", context = parent_context);

      ensure_span_event(&buffer, "new", "parent")?;

      let parent_enter = parent_span.enter();
      ensure_span_event(&buffer, "enter", "parent")?;

      let child_context = "child";
      let child_span = tracing::info_span!("child_span", context = child_context);
      ensure_span_event(&buffer, "new", "child")?;

      let child_enter = child_span.enter();
      ensure_span_event(&buffer, "enter", "child")?;

      drop(child_enter);
      ensure_span_event(&buffer, "exit", "child")?;

      drop(child_span);
      ensure_span_event(&buffer, "close", "child")?;

      drop(parent_enter);
      ensure_span_event(&buffer, "exit", "parent")?;

      drop(parent_span);
      ensure_span_event(&buffer, "close", "parent")
    })?
  }

  #[test]
  fn json_span_event_with_no_fields() -> Result<(), TestError> {
    // Check span events serialize correctly.
    // Discussion: https://github.com/tokio-rs/tracing/issues/829#issuecomment-661984255
    let buffer = MockMakeWriter::default();
    let subscriber = subscriber()
      .with_writer(buffer.clone())
      .flatten_event(false)
      .with_current_span(false)
      .with_span_list(false)
      .with_span_events(FmtSpan::FULL)
      .finish();

    with_default(subscriber, || -> Result<(), TestError> {
      let span = tracing::info_span!("valid_json");
      ensure_json_message(&buffer, "new")?;

      let enter = span.enter();
      ensure_json_message(&buffer, "enter")?;

      drop(enter);
      ensure_json_message(&buffer, "exit")?;

      drop(span);
      ensure_json_message(&buffer, "close")
    })?
  }

  fn parse_as_json(buffer: &MockMakeWriter) -> Result<Value, TestError> {
    let buf = ensure_ok(String::from_utf8(buffer.buf().to_vec()), "json buffer is valid utf8")?;
    let json = ensure_some(buf.lines().last(), "json buffer contains a line").map_err(|failure| strict_test_support::OptionFailure {
      context: failure.context,
      option:  failure.option.map(String::from),
    })?;
    ensure_ok(serde_json::from_str(json), "json line parses").map_err(TestError::from)
  }

  fn ensure_json_message(buffer: &MockMakeWriter, expected: &'static str) -> Result<(), TestError> {
    ensure_json_path_eq(
      &parse_as_json(buffer)?,
      &["fields", "message"],
      expected,
      "json span event message matches",
    )
  }

  fn ensure_span_event(buffer: &MockMakeWriter, expected_message: &'static str, expected_context: &'static str) -> Result<(), TestError> {
    let event = parse_as_json(buffer)?;
    ensure_json_path_eq(&event, &["fields", "message"], expected_message, "json span event message matches")?;
    ensure_json_path_eq(&event, &["span", "context"], expected_context, "json span event context matches")
  }

  fn ensure_json_path_eq(
    value: &Value,
    path: &'static [&'static str],
    expected: &'static str,
    context: &'static str,
  ) -> Result<(), TestError> {
    let actual = json_path(value, path)?;
    ensure_eq((actual).clone(), Value::from(expected), context)
      .map(drop)
      .map_err(TestError::from)
  }

  #[allow(
    clippy::single_call_fn,
    reason = "JSON tests keep nested path traversal as a named validation helper"
  )]
  fn json_path<'a>(value: &'a Value, path: &'static [&'static str]) -> Result<&'a Value, TestError> {
    let mut current = value;
    for segment in path {
      let object =
        ensure_some(current.as_object(), "json path segment is an object").map_err(|failure| strict_test_support::OptionFailure {
          context: failure.context,
          option:  failure.option.cloned(),
        })?;
      current = ensure_some(object.get(*segment), "json path segment exists").map_err(|failure| strict_test_support::OptionFailure {
        context: failure.context,
        option:  failure.option.cloned(),
      })?;
    }
    Ok(current)
  }

  fn test_json<T>(
    expected: &str,
    builder: SubscriberBuilder<JsonFields, Format<Json>>,
    producer: impl FnOnce() -> T,
  ) -> Result<(), TestError> {
    let make_writer = MockMakeWriter::default();
    let subscriber = builder.with_writer(make_writer.clone()).with_timer(MockTime).finish();

    let _producer_output = with_default(subscriber, producer)?;

    let actual = {
      let buf = make_writer.buf();
      ensure_ok(str::from_utf8(&buf[..]), "json output is valid utf8")?.to_owned()
    };
    let expected_json = ensure_ok(serde_json::from_str::<HashMap<String, Value>>(expected), "expected json parses")?;
    let actual_json = ensure_ok(serde_json::from_str::<HashMap<String, Value>>(&actual), "actual json parses")?;
    ensure(actual_json == expected_json, "actual json matches expected json")
      .map(drop)
      .map_err(TestError::from)
  }

  #[allow(
    clippy::single_call_fn,
    reason = "JSON tests isolate line-number normalization from exact-output assertions"
  )]
  fn test_json_with_line_number<T>(
    expected: &str,
    builder: SubscriberBuilder<JsonFields, Format<Json>>,
    producer: impl FnOnce() -> T,
  ) -> Result<(), TestError> {
    let make_writer = MockMakeWriter::default();
    let subscriber = builder.with_writer(make_writer.clone()).with_timer(MockTime).finish();

    let _producer_output = with_default(subscriber, producer)?;

    let actual = {
      let buf = make_writer.buf();
      ensure_ok(str::from_utf8(&buf[..]), "json output is valid utf8")?.to_owned()
    };
    let mut expected_json = ensure_ok(serde_json::from_str::<HashMap<String, Value>>(expected), "expected json parses")?;
    let expect_line_number = expected_json.remove("line_number").is_some();
    let mut actual_json = ensure_ok(serde_json::from_str::<HashMap<String, Value>>(&actual), "actual json parses")?;
    let line_number = actual_json.remove("line_number");
    if expect_line_number {
      ensure(
        line_number.is_some_and(|value| value.is_number()),
        "line number is present and numeric",
      )
      .map(drop)?;
    } else {
      ensure(line_number.is_none(), "line number is absent").map(drop)?;
    }
    ensure(
      actual_json == expected_json,
      "actual json without line number matches expected json",
    )
    .map(drop)
    .map_err(TestError::from)
  }

}
