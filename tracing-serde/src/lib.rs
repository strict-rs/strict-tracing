//! # tracing-serde
//!
//! An adapter for serializing [`tracing`] types using [`serde`].
//!
//! [![Documentation][docs-badge]][docs-url]
//! [![Documentation (v0.2.x)][docs-v0.2.x-badge]][docs-v0.2.x-url]
//!
//! [docs-badge]: https://docs.rs/tracing-serde/badge.svg
//! [docs-url]: https://docs.rs/tracing-serde
//! [docs-v0.2.x-badge]: https://img.shields.io/badge/docs-v0.2.x-blue
//! [docs-v0.2.x-url]: https://tracing.rs/tracing_serde
//!
//! ## Overview
//!
//! [`tracing`] is a framework for instrumenting Rust programs to collect
//! scoped, structured, and async-aware diagnostics.`tracing-serde` enables
//! serializing `tracing` types using [`serde`].
//!
//! Traditional logging is based on human-readable text messages.
//! `tracing` gives us machine-readable structured diagnostic
//! information. This lets us interact with diagnostic data
//! programmatically. With `tracing-serde`, you can implement a
//! `Subscriber` to serialize your `tracing` types and make use of the
//! existing ecosystem of `serde` serializers to talk with distributed
//! tracing systems.
//!
//! Serializing diagnostic information allows us to do more with our logged
//! values. For instance, when working with logging data in JSON gives us
//! pretty-print when we're debugging in development and you can emit JSON
//! and tracing data to monitor your services in production.
//!
//! The `tracing` crate provides the APIs necessary for instrumenting
//! libraries and applications to emit trace data.
//!
//! *Compiler support: [requires `rustc` 1.100+][msrv]*
//!
//! [msrv]: #supported-rust-versions
//!
//! ## Usage
//!
//! First, add this to your `Cargo.toml`:
//!
//! ```toml
//! [dependencies]
//! tracing = { version = "0.5.0", registry = "cargo-strict" }
//! tracing-serde = { version = "0.5.0", registry = "cargo-strict" }
//! ```
//!
//! Next, add this to your crate:
//!
//! ```rust
//! use tracing_serde::AsSerde;
//! ```
//!
//! Please read the [`tracing` documentation](https://docs.rs/tracing/latest/tracing/index.html)
//! for more information on how to create trace data.
//!
//! This crate provides the `as_serde` function, via the `AsSerde` trait,
//! which enables serializing the `Attributes`, `Event`, `Id`, `Metadata`,
//! and `Record` `tracing` values.
//!
//! For the full example, please see the [examples](../examples) folder.
//!
//! Implement a `Subscriber` to format the serialization of `tracing`
//! types how you'd like.
//!
//! ```rust
//! # use tracing_core::{Subscriber, Metadata, Event};
//! # use tracing_core::subscriber::SubscriberResult;
//! # use tracing_core::span::{Attributes, Id, Record};
//! # use std::sync::atomic::{AtomicUsize, Ordering};
//! use tracing_serde::AsSerde;
//! use serde_json::json;
//!
//! pub struct JsonSubscriber {
//!     next_id: AtomicUsize, // you need to assign span IDs, so you need a counter
//! }
//!
//! impl JsonSubscriber {
//!     fn new() -> Self {
//!         Self { next_id: 1.into() }
//!     }
//! }
//!
//! impl Subscriber for JsonSubscriber {
//!
//!     fn new_span(&self, attrs: &Attributes<'_>) -> SubscriberResult<Id> {
//!         let id = loop {
//!             let id = self.next_id.fetch_add(1, Ordering::Relaxed) as u64;
//!             if let Some(id) = Id::try_from_u64(id) {
//!                 break id;
//!             }
//!         };
//!         let json = json!({
//!         "new_span": {
//!             "attributes": attrs.as_serde(),
//!             "id": id.as_serde(),
//!         }});
//!         println!("{}", json);
//!         Ok(id)
//!     }
//!
//!     fn event(&self, event: &Event<'_>) -> SubscriberResult {
//!         let json = json!({
//!            "event": event.as_serde(),
//!         });
//!         println!("{}", json);
//!         Ok(())
//!     }
//!
//!     // ...
//!     # fn enabled(&self, _: &Metadata<'_>) -> SubscriberResult<bool> { Ok(true) }
//!     # fn enter(&self, _: Id) -> SubscriberResult { Ok(()) }
//!     # fn exit(&self, _: Id) -> SubscriberResult { Ok(()) }
//!     # fn record(&self, _: Id, _: &Record<'_>) -> SubscriberResult { Ok(()) }
//!     # fn record_follows_from(&self, _: Id, _: Id) -> SubscriberResult { Ok(()) }
//! }
//! ```
//!
//! After you implement your `Subscriber`, you can use your `tracing`
//! subscriber (`JsonSubscriber` in the above example) to record serialized
//! trace data.
//!
//! ### Unstable Features
//!
//! These feature flags enable **unstable** features. The public API may break in 0.5.x
//! releases. To enable these features, the `--cfg tracing_unstable` must be passed to
//! `rustc` when compiling.
//!
//! The following unstable feature flags are currently available:
//!
//! * `valuable`: Enables `Visit::record_value` implementations, for serializing values recorded
//!   using the [`valuable`] crate. The `Visit::record_value` method is available only with the
//!   unstable `valuable` feature.
//!
//! #### Enabling Unstable Features
//!
//! The easiest way to set the `tracing_unstable` cfg is to use the `RUSTFLAGS`
//! env variable when running `cargo` commands:
//!
//! ```shell
//! RUSTFLAGS="--cfg tracing_unstable" cargo build
//! ```
//! Alternatively, the following can be added to the `.cargo/config` file in a
//! project to automatically enable the cfg flag for that project:
//!
//! ```toml
//! [build]
//! rustflags = ["--cfg", "tracing_unstable"]
//! ```
//!
//! [feature flags]: https://doc.rust-lang.org/cargo/reference/manifest.html#the-features-section
//! [`valuable`]: https://crates.io/crates/valuable
//!
//! ## Supported Rust Versions
//!
//! The strict release line uses Rust 2024 and requires Rust `1.100` or newer.
//!
//! [`tracing`]: https://crates.io/crates/tracing
//! [`serde`]: https://crates.io/crates/serde
#![doc(
  html_logo_url = "https://raw.githubusercontent.com/tokio-rs/tracing/main/assets/logo-type.png",
  html_favicon_url = "https://raw.githubusercontent.com/tokio-rs/tracing/main/assets/favicon.ico",
  issue_tracker_base_url = "https://github.com/strict-rs/strict-tracing/issues/"
)]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![cfg_attr(docsrs, deny(rustdoc::broken_intra_doc_links))]
use std::error::Error;
use std::fmt;

use serde::Serialize;
use serde::ser::SerializeMap;
use serde::ser::SerializeSeq as _;
use serde::ser::SerializeStruct;
use serde::ser::SerializeTupleStruct as _;
use serde::ser::Serializer;
use tracing_core::Parent;
use tracing_core::event::Event;
use tracing_core::field::Field;
use tracing_core::field::FieldSet;
use tracing_core::field::Visit;
use tracing_core::metadata::Level;
use tracing_core::metadata::Metadata;
use tracing_core::span::Attributes;
use tracing_core::span::Id;
use tracing_core::span::Record;

use crate::fields::AsMap as _;

pub mod fields;

/// A `serde::Serialize` adapter for a tracing [`Field`].
#[derive(Debug)]
pub struct SerializeField<'a>(&'a Field);

impl Serialize for SerializeField<'_> {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    serializer.serialize_str(self.0.name())
  }
}

/// A `serde::Serialize` adapter for a tracing [`FieldSet`].
#[derive(Debug)]
pub struct SerializeFieldSet<'a>(&'a FieldSet);

impl Serialize for SerializeFieldSet<'_> {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut seq = serializer.serialize_seq(Some(self.0.len()))?;
    for element in self.0 {
      seq.serialize_element(&SerializeField(&element))?;
    }
    seq.end()
  }
}

/// A `serde::Serialize` adapter for a tracing [`Level`].
#[derive(Debug)]
pub struct SerializeLevel<'a>(&'a Level);

impl Serialize for SerializeLevel<'_> {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    serializer.serialize_str(self.0.as_str())
  }
}

/// A `serde::Serialize` adapter for a tracing span [`Id`].
#[derive(Debug)]
pub struct SerializeId<'a>(&'a Id);

impl Serialize for SerializeId<'_> {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut state = serializer.serialize_tuple_struct("Id", 1)?;
    state.serialize_field(&self.0.into_u64())?;
    state.end()
  }
}

/// A `serde::Serialize` adapter for the complete requested [`Parent`] relationship.
#[derive(Debug)]
pub struct SerializeParent<'a>(&'a Parent);

impl Serialize for SerializeParent<'_> {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    match *self.0 {
      Parent::Root => serializer.serialize_unit_variant("Parent", 0, "Root"),
      Parent::Current => serializer.serialize_unit_variant("Parent", 1, "Current"),
      Parent::Explicit(ref id) => serializer.serialize_newtype_variant("Parent", 2, "Explicit", &SerializeId(id)),
    }
  }
}

/// Borrows a native byte field for the serializer's byte-specific operation.
#[derive(Debug)]
struct SerializeBytes<'a>(&'a [u8]);

impl Serialize for SerializeBytes<'_> {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    serializer.serialize_bytes(self.0)
  }
}

/// A `serde::Serialize` adapter for tracing [`Metadata`].
#[derive(Debug)]
pub struct SerializeMetadata<'a>(&'a Metadata<'a>);

impl Serialize for SerializeMetadata<'_> {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut state = serializer.serialize_struct("Metadata", 9)?;
    state.serialize_field("name", self.0.name())?;
    state.serialize_field("target", self.0.target())?;
    state.serialize_field("level", &SerializeLevel(self.0.level()))?;
    state.serialize_field("module_path", &self.0.module_path())?;
    state.serialize_field("file", &self.0.file())?;
    state.serialize_field("line", &self.0.line())?;
    state.serialize_field("fields", &SerializeFieldSet(self.0.fields()))?;
    state.serialize_field("is_span", &self.0.is_span())?;
    state.serialize_field("is_event", &self.0.is_event())?;
    state.end()
  }
}

/// Serializes an [`Event`]'s metadata, typed parent, and recorded fields separately.
///
/// Recorded fields are nested under `fields`, so a user field cannot replace
/// the event's `metadata` or `parent` in serializers that collect map entries.
#[derive(Debug)]
pub struct SerializeEvent<'a>(&'a Event<'a>);

impl Serialize for SerializeEvent<'_> {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut event = serializer.serialize_struct("Event", 3)?;
    event.serialize_field("metadata", &SerializeMetadata(self.0.metadata()))?;
    event.serialize_field("parent", &SerializeParent(self.0.parent_relationship()))?;
    event.serialize_field("fields", &self.0.field_map())?;
    event.end()
  }
}

/// Serializes span [`Attributes`] with metadata, a typed parent, and a separate field map.
#[derive(Debug)]
pub struct SerializeAttributes<'a>(&'a Attributes<'a>);

impl Serialize for SerializeAttributes<'_> {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let mut attributes = serializer.serialize_struct("Attributes", 3)?;
    attributes.serialize_field("metadata", &SerializeMetadata(self.0.metadata()))?;
    attributes.serialize_field("parent", &SerializeParent(self.0.parent_relationship()))?;
    attributes.serialize_field("fields", &self.0.field_map())?;
    attributes.end()
  }
}

/// Implements `serde::Serialize` to write `Record` data to a serializer.
#[derive(Debug)]
pub struct SerializeRecord<'a>(&'a Record<'a>);

impl Serialize for SerializeRecord<'_> {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    let map = serializer.serialize_map(None)?;
    let mut visitor = SerdeMapVisitor::new(map);
    self.0.record(&mut visitor);
    visitor.finish()
  }
}

/// Implements `tracing_core::field::Visit` for some `serde::ser::SerializeMap`.
#[derive(Debug)]
pub struct SerdeMapVisitor<S: SerializeMap> {
  /// Serializer receiving field entries recorded by the visitor.
  serializer: S,
  /// First field serialization error, or `Ok(())` while recording can continue.
  state:      Result<(), S::Error>,
}

impl<S> SerdeMapVisitor<S>
where
  S: SerializeMap,
{
  /// Create a new map visitor.
  pub const fn new(serializer: S) -> Self {
    Self {
      serializer,
      state: Ok(()),
    }
  }

  /// Completes serializing the visited object, returning `Ok(())` if all
  /// fields were serialized correctly, or `Error(S::Error)` if a field could
  /// not be serialized.
  ///
  /// # Errors
  ///
  /// Returns the first field serialization error, or the serializer's final
  /// map completion error.
  pub fn finish(self) -> Result<S::Ok, S::Error> {
    self.state?;
    self.serializer.end()
  }

  /// Completes serializing the visited object, returning ownership of the underlying serializer
  /// if all fields were serialized correctly, or `Err(S::Error)` if a field could not be
  /// serialized.
  ///
  /// # Errors
  ///
  /// Returns the first field serialization error.
  pub fn take_serializer(self) -> Result<S, S::Error> {
    self.state?;
    Ok(self.serializer)
  }
}

impl<S> Visit for SerdeMapVisitor<S>
where
  S: SerializeMap,
{
  #[cfg(all(tracing_unstable, feature = "valuable"))]
  #[cfg_attr(docsrs, doc(cfg(all(tracing_unstable, feature = "valuable"))))]
  fn record_value(&mut self, field: &Field, field_value: valuable_crate::Value<'_>) {
    if self.state.is_ok() {
      self.state = self
        .serializer
        .serialize_entry(field.name(), &valuable_serde::Serializable::new(field_value));
    }
  }

  fn record_bool(&mut self, field: &Field, field_value: bool) {
    // If previous fields serialized successfully, continue serializing,
    // otherwise, short-circuit and do nothing.
    if self.state.is_ok() {
      self.state = self.serializer.serialize_entry(field.name(), &field_value);
    }
  }

  fn record_debug(&mut self, field: &Field, field_value: &dyn fmt::Debug) {
    if self.state.is_ok() {
      self.state = self.serializer.serialize_entry(field.name(), &format_args!("{field_value:?}"));
    }
  }

  fn record_error(&mut self, field: &Field, error: &(dyn Error + 'static)) {
    if self.state.is_err() {
      return;
    }
    self.state = self.serializer.serialize_entry(field.name(), &format_args!("{error}"));
    if self.state.is_ok()
      && let Some(source) = error.source()
    {
      self.state = self
        .serializer
        .serialize_entry(&format_args!("{}.sources", field.name()), &ErrorSources(source));
    }
  }

  fn record_u64(&mut self, field: &Field, field_value: u64) {
    if self.state.is_ok() {
      self.state = self.serializer.serialize_entry(field.name(), &field_value);
    }
  }

  fn record_i64(&mut self, field: &Field, field_value: i64) {
    if self.state.is_ok() {
      self.state = self.serializer.serialize_entry(field.name(), &field_value);
    }
  }

  fn record_u128(&mut self, field: &Field, field_value: u128) {
    if self.state.is_ok() {
      self.state = self.serializer.serialize_entry(field.name(), &field_value);
    }
  }

  fn record_i128(&mut self, field: &Field, field_value: i128) {
    if self.state.is_ok() {
      self.state = self.serializer.serialize_entry(field.name(), &field_value);
    }
  }

  fn record_f64(&mut self, field: &Field, field_value: f64) {
    if self.state.is_ok() {
      self.state = self.serializer.serialize_entry(field.name(), &field_value);
    }
  }

  fn record_str(&mut self, field: &Field, field_value: &str) {
    if self.state.is_ok() {
      self.state = self.serializer.serialize_entry(field.name(), &field_value);
    }
  }

  fn record_bytes(&mut self, field: &Field, field_value: &[u8]) {
    if self.state.is_ok() {
      self.state = self.serializer.serialize_entry(field.name(), &SerializeBytes(field_value));
    }
  }
}

/// Stream error messages from the direct cause through the deepest source.
struct ErrorSources<'a>(&'a (dyn Error + 'static));

impl Serialize for ErrorSources<'_> {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    let mut sources = serializer.serialize_seq(None)?;
    let mut current = Some(self.0);
    while let Some(error) = current {
      sources.serialize_element(&format_args!("{error}"))?;
      current = error.source();
    }
    sources.end()
  }
}

/// Implements `tracing_core::field::Visit` for some `serde::ser::SerializeStruct`.
#[derive(Debug)]
pub struct SerdeStructVisitor<S: SerializeStruct> {
  /// Serializer receiving struct fields recorded by the visitor.
  serializer: S,
  /// First field serialization error, or `Ok(())` while recording can continue.
  state:      Result<(), S::Error>,
}

impl<S> Visit for SerdeStructVisitor<S>
where
  S: SerializeStruct,
{
  #[cfg(all(tracing_unstable, feature = "valuable"))]
  #[cfg_attr(docsrs, doc(cfg(all(tracing_unstable, feature = "valuable"))))]
  fn record_value(&mut self, field: &Field, field_value: valuable_crate::Value<'_>) {
    if self.state.is_ok() {
      self.state = self
        .serializer
        .serialize_field(field.name(), &valuable_serde::Serializable::new(field_value));
    }
  }

  fn record_bool(&mut self, field: &Field, field_value: bool) {
    // If previous fields serialized successfully, continue serializing,
    // otherwise, short-circuit and do nothing.
    if self.state.is_ok() {
      self.state = self.serializer.serialize_field(field.name(), &field_value);
    }
  }

  fn record_debug(&mut self, field: &Field, field_value: &dyn fmt::Debug) {
    if self.state.is_ok() {
      self.state = self.serializer.serialize_field(field.name(), &format_args!("{field_value:?}"));
    }
  }

  fn record_u64(&mut self, field: &Field, field_value: u64) {
    if self.state.is_ok() {
      self.state = self.serializer.serialize_field(field.name(), &field_value);
    }
  }

  fn record_i64(&mut self, field: &Field, field_value: i64) {
    if self.state.is_ok() {
      self.state = self.serializer.serialize_field(field.name(), &field_value);
    }
  }

  fn record_u128(&mut self, field: &Field, field_value: u128) {
    if self.state.is_ok() {
      self.state = self.serializer.serialize_field(field.name(), &field_value);
    }
  }

  fn record_i128(&mut self, field: &Field, field_value: i128) {
    if self.state.is_ok() {
      self.state = self.serializer.serialize_field(field.name(), &field_value);
    }
  }

  fn record_f64(&mut self, field: &Field, field_value: f64) {
    if self.state.is_ok() {
      self.state = self.serializer.serialize_field(field.name(), &field_value);
    }
  }

  fn record_str(&mut self, field: &Field, field_value: &str) {
    if self.state.is_ok() {
      self.state = self.serializer.serialize_field(field.name(), &field_value);
    }
  }

  fn record_bytes(&mut self, field: &Field, field_value: &[u8]) {
    if self.state.is_ok() {
      self.state = self.serializer.serialize_field(field.name(), &SerializeBytes(field_value));
    }
  }
}

impl<S: SerializeStruct> SerdeStructVisitor<S> {
  /// Completes serializing the visited object, returning `Ok(())` if all
  /// fields were serialized correctly, or `Error(S::Error)` if a field could
  /// not be serialized.
  ///
  /// # Errors
  ///
  /// Returns the first field serialization error, or the serializer's final
  /// struct completion error.
  pub fn finish(self) -> Result<S::Ok, S::Error> {
    self.state?;
    self.serializer.end()
  }
}

/// Converts tracing values into serializable wrapper types.
pub trait AsSerde<'a>: sealed::Sealed {
  /// The `serde::Serialize` adapter returned for this value.
  type Serializable: Serialize + 'a;

  /// `as_serde` borrows a `tracing` value and returns the serialized value.
  fn as_serde(&'a self) -> Self::Serializable;
}

impl<'a> AsSerde<'a> for Metadata<'a> {
  type Serializable = SerializeMetadata<'a>;

  fn as_serde(&'a self) -> Self::Serializable {
    SerializeMetadata(self)
  }
}

impl<'a> AsSerde<'a> for Event<'a> {
  type Serializable = SerializeEvent<'a>;

  fn as_serde(&'a self) -> Self::Serializable {
    SerializeEvent(self)
  }
}

impl<'a> AsSerde<'a> for Attributes<'a> {
  type Serializable = SerializeAttributes<'a>;

  fn as_serde(&'a self) -> Self::Serializable {
    SerializeAttributes(self)
  }
}

impl<'a> AsSerde<'a> for Id {
  type Serializable = SerializeId<'a>;

  fn as_serde(&'a self) -> Self::Serializable {
    SerializeId(self)
  }
}

impl<'a> AsSerde<'a> for Parent {
  type Serializable = SerializeParent<'a>;

  fn as_serde(&'a self) -> Self::Serializable {
    SerializeParent(self)
  }
}

impl<'a> AsSerde<'a> for Record<'a> {
  type Serializable = SerializeRecord<'a>;

  fn as_serde(&'a self) -> Self::Serializable {
    SerializeRecord(self)
  }
}

impl<'a> AsSerde<'a> for Level {
  type Serializable = SerializeLevel<'a>;

  fn as_serde(&'a self) -> Self::Serializable {
    SerializeLevel(self)
  }
}

impl<'a> AsSerde<'a> for Field {
  type Serializable = SerializeField<'a>;

  fn as_serde(&'a self) -> Self::Serializable {
    SerializeField(self)
  }
}

impl<'a> AsSerde<'a> for FieldSet {
  type Serializable = SerializeFieldSet<'a>;

  fn as_serde(&'a self) -> Self::Serializable {
    SerializeFieldSet(self)
  }
}

impl sealed::Sealed for Event<'_> {}

impl sealed::Sealed for Attributes<'_> {}

impl sealed::Sealed for Id {}

impl sealed::Sealed for Parent {}

impl sealed::Sealed for Level {}

impl sealed::Sealed for Record<'_> {}

impl sealed::Sealed for Metadata<'_> {}

impl sealed::Sealed for Field {}

impl sealed::Sealed for FieldSet {}

/// Private sealing module for local extension traits.
mod sealed {
  /// Marker trait preventing downstream implementations.
  pub trait Sealed {}
}
