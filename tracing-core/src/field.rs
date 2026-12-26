//! `Span` and `Event` key-value data.
//!
//! Spans and events may be annotated with key-value data, known as _fields_.
//! These fields consist of a mapping from a key (corresponding to a `&str` but
//! represented internally as an array index) to a [`Value`].
//!
//! # `Value`s and `Subscriber`s
//!
//! `Subscriber`s consume `Value`s as fields attached to [span]s or [`Event`]s.
//! The set of field keys on a given span or event is defined on its [`Metadata`].
//! When a span is created, it provides [`Attributes`] to the `Subscriber`'s
//! [`new_span`] method, containing any fields whose values were provided when
//! the span was created; and may call the `Subscriber`'s [`record`] method
//! with additional [`Record`]s if values are added for more of its fields.
//! Similarly, the [`Event`] type passed to the subscriber's [`event`] method
//! will contain any fields attached to each event.
//!
//! `tracing` represents values as either one of a set of Rust primitives
//! (`i64`, `u64`, `f64`, `i128`, `u128`, `bool`, and `&str`) or using a
//! `fmt::Display` or `fmt::Debug` implementation. `Subscriber`s are provided
//! these primitive value types as `dyn Value` trait objects.
//!
//! These trait objects can be formatted using `fmt::Debug`, but may also be
//! recorded as typed data by calling the [`Value::record`] method on these
//! trait objects with a _visitor_ implementing the [`Visit`] trait. This trait
//! represents the behavior used to record values of various types. For example,
//! an implementation of `Visit` might record integers by incrementing counters
//! for their field names rather than printing them.
//!
//!
//! # Using `valuable`
//!
//! `tracing`'s [`Value`] trait is intentionally minimalist: it supports only a small
//! number of Rust primitives as typed values, and only permits recording
//! user-defined types with their [`fmt::Debug`] or [`fmt::Display`]
//! implementations. However, there are some cases where it may be useful to record
//! nested values (such as arrays, `Vec`s, or `HashMap`s containing values), or
//! user-defined `struct` and `enum` types without having to format them as
//! unstructured text.
//!
//! To address `Value`'s limitations, `tracing` offers experimental support for
//! the [`valuable`] crate, which provides object-safe inspection of structured
//! values. User-defined types can implement the `valuable::Valuable` trait,
//! and be recorded as a `tracing` field by calling their `as_value` method.
//! If the `Subscriber` also supports the `valuable` crate, it can
//! then visit those types fields as structured values using `valuable`. The
//! `valuable` integration is available only with the unstable `valuable`
//! feature.
//!
//! <pre class="ignore" style="white-space:normal;font:inherit;">
//!     <strong>Note</strong>: <code>valuable</code> support is an
//!     <a href = "../index.html#unstable-features">unstable feature</a>. See
//!     the documentation on unstable features for details on how to enable it.
//! </pre>
//!
//! For example:
//! ```ignore
//! // Derive `Valuable` for our types:
//! use valuable::Valuable;
//!
//! #[derive(Clone, Debug, Valuable)]
//! struct User {
//!     name: String,
//!     age: u32,
//!     address: Address,
//! }
//!
//! #[derive(Clone, Debug, Valuable)]
//! struct Address {
//!     country: String,
//!     city: String,
//!     street: String,
//! }
//!
//! let user = User {
//!     name: "Arwen Undomiel".to_string(),
//!     age: 3000,
//!     address: Address {
//!         country: "Middle Earth".to_string(),
//!         city: "Rivendell".to_string(),
//!         street: "leafy lane".to_string(),
//!     },
//! };
//!
//! // Recording `user` as a `valuable::Value` will allow the `tracing` subscriber
//! // to traverse its fields as a nested, typed structure:
//! tracing::info!(current_user = user.as_value());
//! ```
//!
//! Alternatively, the `valuable()` function may be used to convert a type
//! implementing `Valuable` into a `tracing` field value.
//!
//! When the `valuable` feature is enabled, the [`Visit`] trait will include an
//! optional `record_value` method. `Visit` implementations that wish to
//! record `valuable` values can implement this method with custom behavior.
//! If a visitor does not implement `record_value`, the `valuable::Value` will
//! be forwarded to the visitor's [`record_debug`] method.
//!
//! [`valuable`]: https://crates.io/crates/valuable
//! [`record_debug`]: Visit::record_debug
//!
//! [span]: super::span
//! [`Event`]: super::event::Event
//! [`Metadata`]: super::metadata::Metadata
//! [`Attributes`]:  super::span::Attributes
//! [`Record`]: super::span::Record
//! [`new_span`]: super::subscriber::Subscriber::new_span
//! [`record`]: super::subscriber::Subscriber::record
//! [`event`]:  super::subscriber::Subscriber::event
//! [`Value::record`]: Value::record

use alloc::boxed::Box;
use alloc::string::String;
use core::borrow::Borrow;
use core::convert::identity;
use core::fmt;
use core::fmt::Write as _;
use core::hash::Hash;
use core::hash::Hasher;
use core::num::Wrapping;
use core::ops::Range;
use core::ptr;
#[cfg(feature = "std")]
use std::error::Error;

use self::private::ValidLen;
use crate::callsite;
use crate::metadata::Kind;
use crate::metadata::Level;
use crate::metadata::Metadata;
use crate::metadata::SourceLocation;
use crate::sealed::Sealed;
use crate::subscriber::Interest;

/// An opaque key allowing _O_(1) access to a field in a `Span`'s key-value
/// data.
///
/// As keys are defined by the _metadata_ of a span, rather than by an
/// individual instance of a span, a key may be used to access the same field
/// across all instances of a given span with the same metadata. Thus, when a
/// subscriber observes a new span, it need only access a field by name _once_,
/// and use the key for that name for all other accesses.
#[derive(Copy, Clone, Debug)]
pub struct Field {
  /// Index of this field within its field set.
  i:      usize,
  /// Field set that owns this field.
  fields: FieldSet,
}

/// An empty field.
///
/// This can be used to indicate that the value of a field is not currently
/// present but will be recorded later.
///
/// When a field's value is `Empty`. it will not be recorded.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct Empty;

/// Describes the fields present on a span.
///
/// ## Equality
///
/// In well-behaved applications, two `FieldSet`s [initialized] with equal
/// [callsite identifiers] will have identical fields. Consequently, in release
/// builds, [`FieldSet::eq`] *only* checks that its arguments have equal
/// callsites. However, the equality of field names is checked in debug builds.
///
/// [initialized]: Self::new
/// [callsite identifiers]: callsite::Identifier
#[derive(Copy, Clone)]
pub struct FieldSet {
  /// The names of each field on the described span.
  names:    &'static [&'static str],
  /// The callsite where the described span originates.
  callsite: callsite::Identifier,
}

/// A set of fields and values for a span.
pub struct ValueSet<'a> {
  /// Stored values supplied for this field set.
  values: Values<'a>,
  /// Field definitions used to validate stored values.
  fields: &'a FieldSet,
}

/// Pairs a [`Field`] with its optionally-recorded [`Value`].
type FieldValuePair<'a> = (&'a Field, Option<&'a (dyn Value + 'a)>);

/// Storage strategy for values associated with a field set.
enum Values<'a> {
  /// A set of field-value pairs. Fields may be for the wrong field set, some
  /// fields may be missing, and fields may be in any order.
  Explicit(&'a [FieldValuePair<'a>]),
  /// A list of values corresponding exactly to the fields in a `FieldSet`.
  All(&'a [Option<&'a (dyn Value + 'a)>]),
}

/// An iterator over a set of fields.
#[derive(Debug)]
pub struct Iter {
  /// Remaining field indexes to yield.
  idxs:   Range<usize>,
  /// Field set used to construct yielded fields.
  fields: FieldSet,
}

/// Visits typed values.
///
/// An instance of `Visit` ("a visitor") represents the logic necessary to
/// record field values of various types. When an implementor of [`Value`] is
/// [recorded], it calls the appropriate method on the provided visitor to
/// indicate the type that value should be recorded as.
///
/// When a [`Subscriber`] implementation [records an `Event`] or a
/// [set of `Value`s added to a `Span`], it can pass an `&mut Visit` to the
/// `record` method on the provided [`ValueSet`] or [`Event`]. This visitor
/// will then be used to record all the field-value pairs present on that
/// `Event` or `ValueSet`.
///
/// # Examples
///
/// A simple visitor that writes to a string might be implemented like so:
/// ```
/// # extern crate tracing_core as tracing;
/// use std::fmt;
/// use std::fmt::Write;
///
/// use tracing::field::Field;
/// use tracing::field::Value;
/// use tracing::field::Visit;
/// pub struct StringVisitor<'a> {
///   string: &'a mut String,
/// }
///
/// impl<'a> Visit for StringVisitor<'a> {
///   fn record_debug(&mut self, field: &Field, field_value: &dyn fmt::Debug) {
///     let _ignored = write!(self.string, "{} = {:?}; ", field.name(), field_value);
///   }
/// }
/// ```
/// This visitor will format each recorded value using `fmt::Debug`, and
/// append the field name and formatted value to the provided string,
/// regardless of the type of the recorded value. When all the values have
/// been recorded, the `StringVisitor` may be dropped, allowing the string
/// to be printed or stored in some other data structure.
///
/// The `Visit` trait provides default implementations for `record_i64`,
/// `record_u64`, `record_bool`, `record_str`, and `record_error`, which simply
/// forward the recorded value to `record_debug`. Thus, `record_debug` is the
/// only method which a `Visit` implementation *must* implement. However,
/// visitors may override the default implementations of these functions in
/// order to implement type-specific behavior.
///
/// Additionally, when a visitor receives a value of a type it does not care
/// about, it is free to ignore those values completely. For example, a
/// visitor which only records numeric data might look like this:
///
/// ```
/// # extern crate tracing_core as tracing;
/// # use std::fmt::{self, Write};
/// # use tracing::field::{Value, Visit, Field};
/// pub struct SumVisitor {
///   sum: i64,
/// }
///
/// impl Visit for SumVisitor {
///   fn record_i64(&mut self, _field: &Field, field_value: i64) {
///     self.sum += field_value;
///   }
///
///   fn record_u64(&mut self, _field: &Field, field_value: u64) {
///     self.sum += field_value as i64;
///   }
///
///   fn record_debug(&mut self, _field: &Field, _field_value: &dyn fmt::Debug) {
///     // Do nothing
///   }
/// }
/// ```
///
/// This visitor (which is probably not particularly useful) keeps a running
/// sum of all the numeric values it records, and ignores all other values. A
/// more practical example of recording typed values is presented in
/// `examples/counters.rs`, which demonstrates a very simple metrics system
/// implemented using `tracing`.
///
/// <div class="example-wrap" style="display:inline-block">
/// <pre class="ignore" style="white-space:normal;font:inherit;">
/// <strong>Note</strong>: The <code>record_error</code> trait method is only
/// available when the Rust standard library is present, as it requires the
/// <code>std::error::Error</code> trait.
/// </pre></div>
///
/// [recorded]: Value::record
/// [`Subscriber`]: super::subscriber::Subscriber
/// [records an `Event`]: super::subscriber::Subscriber::event
/// [set of `Value`s added to a `Span`]: super::subscriber::Subscriber::record
/// [`Event`]: super::event::Event
pub trait Visit {
  /// Visits an arbitrary type implementing the [`valuable`] crate's `Valuable` trait.
  ///
  /// [`valuable`]: https://docs.rs/valuable
  #[cfg(all(tracing_unstable, feature = "valuable"))]
  #[cfg_attr(docsrs, doc(cfg(all(tracing_unstable, feature = "valuable"))))]
  fn record_value(&mut self, field: &Field, field_value: valuable::Value<'_>) {
    self.record_debug(field, &field_value)
  }

  /// Visit a double-precision floating point value.
  fn record_f64(&mut self, field: &Field, field_value: f64) {
    self.record_debug(field, &field_value);
  }

  /// Visit a signed 64-bit integer value.
  fn record_i64(&mut self, field: &Field, field_value: i64) {
    self.record_debug(field, &field_value);
  }

  /// Visit an unsigned 64-bit integer value.
  fn record_u64(&mut self, field: &Field, field_value: u64) {
    self.record_debug(field, &field_value);
  }

  /// Visit a signed 128-bit integer value.
  fn record_i128(&mut self, field: &Field, field_value: i128) {
    self.record_debug(field, &field_value);
  }

  /// Visit an unsigned 128-bit integer value.
  fn record_u128(&mut self, field: &Field, field_value: u128) {
    self.record_debug(field, &field_value);
  }

  /// Visit a boolean value.
  fn record_bool(&mut self, field: &Field, field_value: bool) {
    self.record_debug(field, &field_value);
  }

  /// Visit a string value.
  fn record_str(&mut self, field: &Field, field_value: &str) {
    self.record_debug(field, &field_value);
  }

  /// Visit a byte slice.
  fn record_bytes(&mut self, field: &Field, field_value: &[u8]) {
    self.record_debug(field, &HexBytes(field_value));
  }

  /// Records a type implementing `Error`.
  ///
  /// <div class="example-wrap" style="display:inline-block">
  /// <pre class="ignore" style="white-space:normal;font:inherit;">
  /// <strong>Note</strong>: This is only enabled when the Rust standard library is
  /// present.
  /// </pre>
  /// </div>
  #[cfg(feature = "std")]
  #[cfg_attr(docsrs, doc(cfg(feature = "std")))]
  fn record_error(&mut self, field: &Field, field_value: &(dyn Error + 'static)) {
    self.record_debug(field, &DisplayValue(field_value));
  }

  /// Visit a value implementing `fmt::Debug`.
  fn record_debug(&mut self, field: &Field, field_value: &dyn fmt::Debug);
}

/// A field value of an erased type.
///
/// Implementors of `Value` may call the appropriate typed recording methods on
/// the [visitor] passed to their `record` method in order to indicate how
/// their data should be recorded.
///
/// [visitor]: Visit
pub trait Value: Sealed {
  /// Visits this value with the given `Visitor`.
  fn record(&self, key: &Field, visitor: &mut dyn Visit);
}

/// A `Value` which serializes using `fmt::Display`.
///
/// Uses `record_debug` in the `Value` implementation to
/// avoid an unnecessary evaluation.
#[derive(Clone)]
pub struct DisplayValue<T: fmt::Display>(T);

/// A `Value` which serializes as a string using `fmt::Debug`.
#[derive(Clone)]
pub struct DebugValue<T: fmt::Debug>(T);

/// Wraps a type implementing `fmt::Display` as a `Value` that can be
/// recorded using its `Display` implementation.
#[allow(
  clippy::single_call_fn,
  reason = "public field wrapper is used directly by tracing macros and downstream instrumentation"
)]
pub const fn display<T>(inner: T) -> DisplayValue<T>
where
  T: fmt::Display,
{
  DisplayValue(inner)
}

/// Wraps a type implementing `fmt::Debug` as a `Value` that can be
/// recorded using its `Debug` implementation.
pub const fn debug<T>(inner: T) -> DebugValue<T>
where
  T: fmt::Debug,
{
  DebugValue(inner)
}

/// Wraps a type implementing [`Valuable`] as a `Value` that
/// can be recorded using its `Valuable` implementation.
///
/// [`Valuable`]: https://docs.rs/valuable/latest/valuable/trait.Valuable.html
#[cfg(all(tracing_unstable, feature = "valuable"))]
#[cfg_attr(docsrs, doc(cfg(all(tracing_unstable, feature = "valuable"))))]
pub fn valuable<T>(t: &T) -> valuable::Value<'_>
where
  T: valuable::Valuable,
{
  t.as_value()
}

/// Formats bytes as a space-separated lowercase hexadecimal list.
struct HexBytes<'a>(&'a [u8]);

impl fmt::Debug for HexBytes<'_> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_char('[')?;

    let mut bytes = self.0.iter();

    if let Some(byte) = bytes.next() {
      f.write_fmt(format_args!("{byte:02x}"))?;
    }

    for byte in bytes {
      f.write_fmt(format_args!(" {byte:02x}"))?;
    }

    f.write_char(']')
  }
}

// ===== impl Visit =====

impl Visit for fmt::DebugStruct<'_, '_> {
  fn record_debug(&mut self, field: &Field, field_value: &dyn fmt::Debug) {
    let _builder = self.field(field.name(), field_value);
  }
}

impl Visit for fmt::DebugMap<'_, '_> {
  fn record_debug(&mut self, field: &Field, field_value: &dyn fmt::Debug) {
    let _builder = self.entry(&format_args!("{field}"), field_value);
  }
}

impl<F> Visit for F
where
  F: FnMut(&Field, &dyn fmt::Debug),
{
  fn record_debug(&mut self, field: &Field, field_value: &dyn fmt::Debug) {
    (self)(field, field_value);
  }
}

// ===== impl Value =====

/// Implements `Value` for a list of primitive value-recording methods.
macro_rules! impl_values {
    ( $( $record:ident( $( $whatever:tt)+ ) ),+ ) => {
        $(
            impl_value!{ $record( $( $whatever )+ ) }
        )+
    }
}

/// Maps primitive integer token names to their `NonZero*` companion types.
macro_rules! ty_to_nonzero {
  (u8) => {
    core::num::NonZeroU8
  };
  (u16) => {
    core::num::NonZeroU16
  };
  (u32) => {
    core::num::NonZeroU32
  };
  (u64) => {
    core::num::NonZeroU64
  };
  (u128) => {
    core::num::NonZeroU128
  };
  (usize) => {
    core::num::NonZeroUsize
  };
  (i8) => {
    core::num::NonZeroI8
  };
  (i16) => {
    core::num::NonZeroI16
  };
  (i32) => {
    core::num::NonZeroI32
  };
  (i64) => {
    core::num::NonZeroI64
  };
  (i128) => {
    core::num::NonZeroI128
  };
  (isize) => {
    core::num::NonZeroIsize
  };
}

/// Implements `Value` for one primitive type and its `NonZero*` variant.
macro_rules! impl_one_value {
  (f32, $op:expr, $record:ident) => {
    impl_one_value!(normal, f32, $op, $record);
  };
  (f64, $op:expr, $record:ident) => {
    impl_one_value!(normal, f64, $op, $record);
  };
  (bool, $op:expr, $record:ident) => {
    impl_one_value!(normal, bool, $op, $record);
  };
  ($value_ty:tt, $op:expr, $record:ident) => {
    impl_one_value!(normal, $value_ty, $op, $record);
    impl_one_value!(nonzero, $value_ty, $op, $record);
  };
  (normal, $value_ty:tt, $op:expr, $record:ident) => {
    impl Sealed for $value_ty {}
    impl Value for $value_ty {
      fn record(&self, key: &Field, visitor: &mut dyn Visit) {
        // `op` is always a function; the closure is used because
        // sometimes there isn't a real function corresponding to that
        // operation. the clippy warning is not that useful here.
        visitor.$record(key, $op(*self))
      }
    }
  };
  (nonzero, $value_ty:tt, $op:expr, $record:ident) => {
    impl Sealed for ty_to_nonzero!($value_ty) {}
    impl Value for ty_to_nonzero!($value_ty) {
      fn record(&self, key: &Field, visitor: &mut dyn Visit) {
        // `op` is always a function; the closure is used because
        // sometimes there isn't a real function corresponding to that
        // operation. the clippy warning is not that useful here.
        visitor.$record(key, $op(self.get()))
      }
    }
  };
}

/// Implements `Value` for one primitive method group.
macro_rules! impl_value {
    ( $record:ident( $( $value_ty:tt ),+ ) ) => {
        $(
            impl_one_value!($value_ty, identity::<$value_ty>, $record);
        )+
    };
    ( $record:ident( $( $value_ty:tt ),+ => $op:expr) ) => {
        $(
            impl_one_value!($value_ty, $op, $record);
        )+
    };
}

// ===== impl Value =====

#[inline]
/// Converts `usize` values into the `u64` visitor representation.
fn usize_to_u64(raw: usize) -> u64 {
  u64::try_from(raw).unwrap_or(u64::MAX)
}

#[inline]
/// Converts `isize` values into the `i64` visitor representation.
fn isize_to_i64(raw: isize) -> i64 {
  i64::try_from(raw).unwrap_or_else(|_error| if raw.is_negative() { i64::MIN } else { i64::MAX })
}

impl_values! {
    record_u64(u64),
    record_u64(usize => usize_to_u64),
    record_u64(u32, u16, u8 => u64::from),
    record_i64(i64),
    record_i64(isize => isize_to_i64),
    record_i64(i32, i16, i8 => i64::from),
    record_u128(u128),
    record_i128(i128),
    record_bool(bool),
    record_f64(f64),
    record_f64(f32 => f64::from)
}

impl<T: Sealed> Sealed for Wrapping<T> {}
impl<T: Value> Value for Wrapping<T> {
  fn record(&self, key: &Field, visitor: &mut dyn Visit) {
    self.0.record(key, visitor);
  }
}

impl Sealed for str {}

impl Value for str {
  fn record(&self, key: &Field, visitor: &mut dyn Visit) {
    visitor.record_str(key, self);
  }
}

impl Sealed for [u8] {}

impl Value for [u8] {
  fn record(&self, key: &Field, visitor: &mut dyn Visit) {
    visitor.record_bytes(key, self);
  }
}

#[cfg(feature = "std")]
impl Sealed for dyn Error + 'static {}

#[cfg(feature = "std")]
#[cfg_attr(docsrs, doc(cfg(feature = "std")))]
impl Value for dyn Error + 'static {
  fn record(&self, key: &Field, visitor: &mut dyn Visit) {
    visitor.record_error(key, self);
  }
}

#[cfg(feature = "std")]
impl Sealed for dyn Error + Send + 'static {}

#[cfg(feature = "std")]
#[cfg_attr(docsrs, doc(cfg(feature = "std")))]
impl Value for dyn Error + Send + 'static {
  fn record(&self, key: &Field, visitor: &mut dyn Visit) {
    let error: &(dyn Error + 'static) = self;
    error.record(key, visitor);
  }
}

#[cfg(feature = "std")]
impl Sealed for dyn Error + Sync + 'static {}

#[cfg(feature = "std")]
#[cfg_attr(docsrs, doc(cfg(feature = "std")))]
impl Value for dyn Error + Sync + 'static {
  fn record(&self, key: &Field, visitor: &mut dyn Visit) {
    let error: &(dyn Error + 'static) = self;
    error.record(key, visitor);
  }
}

#[cfg(feature = "std")]
impl Sealed for dyn Error + Send + Sync + 'static {}

#[cfg(feature = "std")]
#[cfg_attr(docsrs, doc(cfg(feature = "std")))]
impl Value for dyn Error + Send + Sync + 'static {
  fn record(&self, key: &Field, visitor: &mut dyn Visit) {
    let error: &(dyn Error + 'static) = self;
    error.record(key, visitor);
  }
}

impl<'a, T> Sealed for &'a T where T: ?Sized + Value + 'a {}

impl<'a, T> Value for &'a T
where
  T: ?Sized + Value + 'a,
{
  fn record(&self, key: &Field, visitor: &mut dyn Visit) {
    (*self).record(key, visitor);
  }
}

impl<'a, T> Sealed for &'a mut T where T: ?Sized + Value + 'a {}

impl<'a, T> Value for &'a mut T
where
  T: ?Sized + Value + 'a,
{
  fn record(&self, key: &Field, visitor: &mut dyn Visit) {
    // Don't use `(*self).record(key, visitor)`, otherwise would
    // cause stack overflow due to `unconditional_recursion`.
    T::record(self, key, visitor);
  }
}

impl Sealed for fmt::Arguments<'_> {}

impl Value for fmt::Arguments<'_> {
  fn record(&self, key: &Field, visitor: &mut dyn Visit) {
    visitor.record_debug(key, self);
  }
}

impl<T> Sealed for Box<T> where T: ?Sized + Value {}

impl<T> Value for Box<T>
where
  T: ?Sized + Value,
{
  #[inline]
  fn record(&self, key: &Field, visitor: &mut dyn Visit) {
    self.as_ref().record(key, visitor);
  }
}

impl Sealed for String {}
impl Value for String {
  fn record(&self, key: &Field, visitor: &mut dyn Visit) {
    visitor.record_str(key, self.as_str());
  }
}

impl fmt::Debug for dyn Value {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    // We are only going to be recording the field value, so we don't
    // actually care about the field name here.
    struct NullCallsite;
    static NULL_CALLSITE: NullCallsite = NullCallsite;
    static NULL_METADATA: Metadata<'static> = Metadata::new(
      "field::Value",
      "tracing_core::field",
      Level::TRACE,
      &SourceLocation::empty(),
      &FieldSet::new(&[], crate::identify_callsite!(&NULL_CALLSITE)),
      Kind::EVENT,
    );
    impl callsite::Callsite for NullCallsite {
      fn set_interest(&self, _: Interest) {}

      fn metadata(&self) -> &Metadata<'_> {
        &NULL_METADATA
      }
    }

    static FIELD: Field = Field {
      i:      0,
      fields: FieldSet::new(&[], crate::identify_callsite!(&NULL_CALLSITE)),
    };

    let mut res = Ok(());
    self.record(&FIELD, &mut |_: &Field, field_value: &dyn fmt::Debug| {
      res = write!(f, "{field_value:?}");
    });
    res
  }
}

impl fmt::Display for dyn Value {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    fmt::Debug::fmt(self, f)
  }
}

// ===== impl DisplayValue =====

impl<T: fmt::Display> Sealed for DisplayValue<T> {}

impl<T> Value for DisplayValue<T>
where
  T: fmt::Display,
{
  fn record(&self, key: &Field, visitor: &mut dyn Visit) {
    visitor.record_debug(key, self);
  }
}

impl<T: fmt::Display> fmt::Debug for DisplayValue<T> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    fmt::Display::fmt(self, f)
  }
}

impl<T: fmt::Display> fmt::Display for DisplayValue<T> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    self.0.fmt(f)
  }
}

// ===== impl DebugValue =====

impl<T: fmt::Debug> Sealed for DebugValue<T> {}

impl<T> Value for DebugValue<T>
where
  T: fmt::Debug,
{
  fn record(&self, key: &Field, visitor: &mut dyn Visit) {
    visitor.record_debug(key, &self.0);
  }
}

impl<T: fmt::Debug> fmt::Debug for DebugValue<T> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    self.0.fmt(f)
  }
}

// ===== impl ValuableValue =====

#[cfg(all(tracing_unstable, feature = "valuable"))]
impl Sealed for valuable::Value<'_> {}

#[cfg(all(tracing_unstable, feature = "valuable"))]
#[cfg_attr(docsrs, doc(cfg(all(tracing_unstable, feature = "valuable"))))]
impl Value for valuable::Value<'_> {
  fn record(&self, key: &Field, visitor: &mut dyn Visit) {
    visitor.record_value(key, *self)
  }
}

#[cfg(all(tracing_unstable, feature = "valuable"))]
impl Sealed for &'_ dyn valuable::Valuable {}

#[cfg(all(tracing_unstable, feature = "valuable"))]
#[cfg_attr(docsrs, doc(cfg(all(tracing_unstable, feature = "valuable"))))]
impl Value for &'_ dyn valuable::Valuable {
  fn record(&self, key: &Field, visitor: &mut dyn Visit) {
    visitor.record_value(key, self.as_value())
  }
}

impl Sealed for Empty {}
impl Value for Empty {
  #[inline]
  fn record(&self, _: &Field, _: &mut dyn Visit) {}
}

impl<T: Value> Sealed for Option<T> {}

impl<T: Value> Value for Option<T> {
  fn record(&self, key: &Field, visitor: &mut dyn Visit) {
    if let Some(inner) = self.as_ref() {
      inner.record(key, visitor);
    }
  }
}

// ===== impl Field =====

impl Field {
  /// Returns an [`Identifier`] that uniquely identifies the [`Callsite`]
  /// which defines this field.
  ///
  /// [`Identifier`]: super::callsite::Identifier
  /// [`Callsite`]: super::callsite::Callsite
  #[inline]
  #[must_use]
  pub const fn callsite(&self) -> callsite::Identifier {
    self.fields.callsite()
  }

  /// Returns a string representing the name of the field.
  #[must_use]
  pub fn name(&self) -> &'static str {
    self.fields.names.get(self.i).copied().unwrap_or("<unknown>")
  }

  /// Returns the index of this field in its [`FieldSet`].
  #[must_use]
  pub const fn index(&self) -> usize {
    self.i
  }
}

impl fmt::Display for Field {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.pad(self.name())
  }
}

impl AsRef<str> for Field {
  fn as_ref(&self) -> &str {
    self.name()
  }
}

impl PartialEq for Field {
  fn eq(&self, other: &Self) -> bool {
    self.callsite() == other.callsite() && self.i == other.i
  }
}

impl Eq for Field {}

impl Hash for Field {
  fn hash<H>(&self, state: &mut H)
  where
    H: Hasher,
  {
    self.callsite().hash(state);
    self.i.hash(state);
  }
}

// ===== impl FieldSet =====

impl FieldSet {
  /// Constructs a new `FieldSet` with the given array of field names and callsite.
  #[must_use]
  pub const fn new(names: &'static [&'static str], callsite: callsite::Identifier) -> Self {
    Self {
      names,
      callsite,
    }
  }

  /// Returns an [`Identifier`] that uniquely identifies the [`Callsite`]
  /// which defines this set of fields..
  ///
  /// [`Identifier`]: super::callsite::Identifier
  /// [`Callsite`]: super::callsite::Callsite
  #[inline]
  pub(crate) const fn callsite(&self) -> callsite::Identifier {
    callsite::Identifier(self.callsite.0)
  }

  /// Returns the [`Field`] named `name`, or `None` if no such field exists.
  ///
  /// [`Field`]: super::Field
  pub fn field<Q: Borrow<str> + ?Sized>(&self, name: &Q) -> Option<Field> {
    let requested_name = name.borrow();
    self
      .names
      .iter()
      .position(|field_name| *field_name == requested_name)
      .map(|i| Field {
        i,
        fields: Self {
          names:    self.names,
          callsite: self.callsite(),
        },
      })
  }

  /// Returns `true` if `self` contains the given `field`.
  ///
  /// <div class="example-wrap" style="display:inline-block">
  /// <pre class="ignore" style="white-space:normal;font:inherit;">
  /// <strong>Note</strong>: If <code>field</code> shares a name with a field
  /// in this <code>FieldSet</code>, but was created by a <code>FieldSet</code>
  /// with a different callsite, this <code>FieldSet</code> does <em>not</em>
  /// contain it. This is so that if two separate span callsites define a field
  /// named "foo", the <code>Field</code> corresponding to "foo" for each
  /// of those callsites are not equivalent.
  /// </pre></div>
  #[must_use]
  pub fn contains(&self, field: &Field) -> bool {
    field.callsite() == self.callsite() && field.i < self.len()
  }

  /// Returns an iterator over the `Field`s in this `FieldSet`.
  #[inline]
  #[must_use]
  pub const fn iter(&self) -> Iter {
    let idxs = 0..self.len();
    Iter {
      idxs,
      fields: Self {
        names:    self.names,
        callsite: self.callsite(),
      },
    }
  }

  /// Returns a new `ValueSet` with entries for this `FieldSet`'s values.
  #[doc(hidden)]
  pub fn value_set<'v, V>(&'v self, values: &'v V) -> ValueSet<'v>
  where
    V: ValidLen<'v>,
  {
    ValueSet {
      fields: self,
      values: Values::Explicit(values.borrow()),
    }
  }

  /// Returns a new `ValueSet` for `values`. These values must exactly
  /// correspond to the fields in this `FieldSet`.
  ///
  /// If `values` does not meet this requirement, missing values are treated
  /// as absent and extra values are ignored.
  #[doc(hidden)]
  #[must_use]
  pub fn value_set_all<'v>(&'v self, values: &'v [Option<&'v (dyn Value + 'v)>]) -> ValueSet<'v> {
    ValueSet {
      fields: self,
      values: Values::All(values),
    }
  }

  /// Returns a sentinel field used when a callsite needs a field-shaped token.
  pub(crate) const fn fake_field(&self) -> Field {
    Field {
      i:      usize::MAX,
      fields: Self {
        names:    self.names,
        callsite: self.callsite(),
      },
    }
  }

  /// Returns the number of fields in this `FieldSet`.
  #[inline]
  #[must_use]
  pub const fn len(&self) -> usize {
    self.names.len()
  }

  /// Returns whether or not this `FieldSet` has fields.
  #[inline]
  #[must_use]
  pub const fn is_empty(&self) -> bool {
    self.names.is_empty()
  }
}

impl IntoIterator for &FieldSet {
  type IntoIter = Iter;
  type Item = Field;
  #[inline]
  fn into_iter(self) -> Self::IntoIter {
    self.iter()
  }
}

impl fmt::Debug for FieldSet {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("FieldSet")
      .field("names", &self.names)
      .field("callsite", &self.callsite)
      .finish()
  }
}

impl fmt::Display for FieldSet {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_set().entries(self.names.iter().map(display)).finish()
  }
}

impl Eq for FieldSet {}

impl PartialEq for FieldSet {
  fn eq(&self, other: &Self) -> bool {
    if ptr::eq(self, other) {
      true
    } else if cfg!(not(debug_assertions)) {
      // In a well-behaving application, two `FieldSet`s can be assumed to
      // be totally equal so long as they share the same callsite.
      self.callsite == other.callsite
    } else {
      // However, when debug-assertions are enabled, do NOT assume that
      // the application is well-behaving; check every the field names of
      // each `FieldSet` for equality.

      // `FieldSet` is destructured here to ensure a compile-error if the
      // fields of `FieldSet` change.
      let Self {
        names: lhs_names,
        callsite: lhs_callsite,
      } = *self;

      let Self {
        names: rhs_names,
        callsite: rhs_callsite,
      } = *other;

      // Check callsite equality first, as it is probably cheaper to do
      // than str equality.
      lhs_callsite == rhs_callsite && lhs_names == rhs_names
    }
  }
}

// ===== impl Iter =====

impl Iterator for Iter {
  type Item = Field;
  #[inline]
  fn next(&mut self) -> Option<Field> {
    let i = self.idxs.next()?;
    Some(Field {
      i,
      fields: FieldSet {
        names:    self.fields.names,
        callsite: self.fields.callsite(),
      },
    })
  }
}

// ===== impl ValueSet =====

/// Records the explicit field-value pairs in `values` that belong to `my_callsite` into
/// `visitor`, skipping pairs from other callsites and pairs without a recorded value.
#[allow(
  clippy::single_call_fn,
  reason = "splits ValueSet::record's per-storage-strategy loop below the nesting ceiling"
)]
fn record_explicit_fields(values: &[FieldValuePair<'_>], my_callsite: callsite::Identifier, visitor: &mut dyn Visit) {
  for &(field, field_value) in values {
    if field.callsite() == my_callsite
      && let Some(recorded_value) = field_value
    {
      recorded_value.record(field, visitor);
    }
  }
}

/// Records the positional `values` paired with the definitions in `fields` into `visitor`,
/// skipping entries without a recorded value.
#[allow(
  clippy::single_call_fn,
  reason = "splits ValueSet::record's per-storage-strategy loop below the nesting ceiling"
)]
fn record_all_fields(fields: &FieldSet, values: &[Option<&(dyn Value + '_)>], visitor: &mut dyn Visit) {
  for (field, field_value) in fields.iter().zip(values.iter()) {
    if let Some(recorded_value) = *field_value {
      recorded_value.record(&field, visitor);
    }
  }
}

impl ValueSet<'_> {
  /// Returns an [`Identifier`] that uniquely identifies the [`Callsite`]
  /// defining the fields this `ValueSet` refers to.
  ///
  /// [`Identifier`]: super::callsite::Identifier
  /// [`Callsite`]: super::callsite::Callsite
  #[inline]
  #[must_use]
  pub const fn callsite(&self) -> callsite::Identifier {
    self.fields.callsite()
  }

  /// Visits all the fields in this `ValueSet` with the provided [visitor].
  ///
  /// [visitor]: Visit
  pub fn record(&self, visitor: &mut dyn Visit) {
    match self.values {
      Values::Explicit(values) => record_explicit_fields(values, self.callsite(), visitor),
      Values::All(values) => record_all_fields(self.fields, values, visitor),
    }
  }

  /// Returns the number of fields in this `ValueSet` that would be visited
  /// by a given [visitor] to the [`ValueSet::record()`] method.
  ///
  /// [visitor]: Visit
  /// [`ValueSet::record()`]: ValueSet::record()
  #[must_use]
  pub fn len(&self) -> usize {
    match self.values {
      Values::Explicit(values) => {
        let my_callsite = self.callsite();
        values.iter().filter(|entry| entry.0.callsite() == my_callsite).count()
      }
      Values::All(values) => self.fields.iter().zip(values.iter()).filter(|entry| entry.1.is_some()).count(),
    }
  }

  /// Returns `true` if this `ValueSet` contains a value for the given `Field`.
  pub(crate) fn contains(&self, field: &Field) -> bool {
    if field.callsite() != self.callsite() {
      return false;
    }
    match self.values {
      Values::Explicit(values) => values.iter().any(|entry| entry.0 == field && entry.1.is_some()),
      Values::All(values) => values.get(field.i).is_some_and(Option::is_some),
    }
  }

  /// Returns true if this `ValueSet` contains _no_ values.
  #[must_use]
  pub fn is_empty(&self) -> bool {
    match self.values {
      Values::All(values) => values.iter().all(Option::is_none),
      Values::Explicit(values) => {
        let my_callsite = self.callsite();
        values
          .iter()
          .all(|entry| entry.1.is_none() || entry.0.callsite() != my_callsite)
      }
    }
  }

  /// Returns the field definitions backing this `ValueSet`.
  pub(crate) const fn field_set(&self) -> &FieldSet {
    self.fields
  }
}

impl fmt::Debug for ValueSet<'_> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let mut builder = f.debug_struct("ValueSet");
    self.record(&mut builder);
    builder.field("callsite", &self.callsite()).finish()
  }
}

impl fmt::Display for ValueSet<'_> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let mut builder = f.debug_map();
    self.record(&mut builder);
    builder.finish()
  }
}

// ===== impl ValidLen =====

/// Private compatibility traits for historical `ValueSet` construction bounds.
mod private {
  use super::Borrow;
  use super::FieldValuePair;

  /// Restrictions on `ValueSet` lengths were removed in #2508 but this type remains for backwards
  /// compatibility.
  pub trait ValidLen<'a>: Borrow<[FieldValuePair<'a>]> {}

  impl<'a, const N: usize> ValidLen<'a> for [FieldValuePair<'a>; N] {}
}

#[cfg(test)]
mod test {
  use alloc::format;
  use alloc::string::String;
  use core::num::NonZeroI16;
  use core::num::NonZeroU16;

  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// A boolean expectation failed.
    #[error(transparent)]
    Condition(#[from] strict_test_support::ConditionFailure),
    /// Retains the native field failure.
    #[error(transparent)]
    Field(#[from] strict_test_support::OptionFailure<Field>),
    /// Retains the native countcomparison failure.
    #[error(transparent)]
    CountComparison(#[from] strict_test_support::ComparisonFailure<usize, usize>),
    /// Retains the native signedcomparison failure.
    #[error(transparent)]
    SignedComparison(#[from] strict_test_support::ComparisonFailure<i64, i64>),
    /// Retains the native unsignedcomparison failure.
    #[error(transparent)]
    UnsignedComparison(#[from] strict_test_support::ComparisonFailure<u64, u64>),
    /// Retains the native unsigned128comparison failure.
    #[error(transparent)]
    Unsigned128Comparison(#[from] strict_test_support::ComparisonFailure<u128, u128>),
    /// Retains the native signed128comparison failure.
    #[error(transparent)]
    Signed128Comparison(#[from] strict_test_support::ComparisonFailure<i128, i128>),
    /// Retains the native floatcomparison failure.
    #[error(transparent)]
    FloatComparison(#[from] strict_test_support::ComparisonFailure<f64, f64>),
    /// Retains the native stringcomparison failure.
    #[error(transparent)]
    StringComparison(#[from] strict_test_support::ComparisonFailure<String, String>),
  }

  use strict_test_support::ensure;
  use strict_test_support::ensure_eq;
  use strict_test_support::ensure_some;

  use super::*;
  use crate::metadata::Kind;
  use crate::metadata::Level;
  use crate::metadata::Metadata;
  use crate::subscriber::Interest;

  // Make sure TEST_CALLSITE_* have non-zero size, so they can't be located at the same address.
  struct TestCallsite1 {
    _unused: u8,
  }
  static TEST_CALLSITE_1: TestCallsite1 = TestCallsite1 {
    _unused: 0
  };
  static TEST_META_1: Metadata<'static> = metadata! {
      name: "field_test1",
      target: module_path!(),
      level: Level::INFO,
      fields: &["foo", "bar", "baz"],
      callsite: &TEST_CALLSITE_1,
      kind: Kind::SPAN,
  };

  impl callsite::Callsite for TestCallsite1 {
    fn set_interest(&self, _: Interest) {}

    fn metadata(&self) -> &Metadata<'_> {
      &TEST_META_1
    }
  }

  struct TestCallsite2 {
    _unused: u8,
  }
  static TEST_CALLSITE_2: TestCallsite2 = TestCallsite2 {
    _unused: 0
  };
  static TEST_META_2: Metadata<'static> = metadata! {
      name: "field_test2",
      target: module_path!(),
      level: Level::INFO,
      fields: &["foo", "bar", "baz"],
      callsite: &TEST_CALLSITE_2,
      kind: Kind::SPAN,
  };

  impl callsite::Callsite for TestCallsite2 {
    fn set_interest(&self, _: Interest) {}

    fn metadata(&self) -> &Metadata<'_> {
      &TEST_META_2
    }
  }

  fn test_fields(fields: &FieldSet) -> Result<(Field, Field, Field), TestError> {
    let foo = ensure_some(fields.field("foo"), "foo field exists")?;
    let bar = ensure_some(fields.field("bar"), "bar field exists")?;
    let baz = ensure_some(fields.field("baz"), "baz field exists")?;

    Ok((foo, bar, baz))
  }

  #[test]
  fn value_set_with_no_values_is_empty() -> Result<(), TestError> {
    let fields = TEST_META_1.fields();
    let (foo, bar, baz) = test_fields(fields)?;
    let values = &[(&foo, None), (&bar, None), (&baz, None)];
    let valueset = fields.value_set(values);
    ensure(valueset.is_empty(), "value set with no values is empty")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn index_of_field_in_fieldset_is_correct() -> Result<(), TestError> {
    let fields = TEST_META_1.fields();
    let (foo, bar, baz) = test_fields(fields)?;
    ensure_eq(foo.index(), 0_usize, "foo field index").map(drop)?;
    ensure_eq(bar.index(), 1_usize, "bar field index").map(drop)?;
    ensure_eq(baz.index(), 2_usize, "baz field index")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn field_set_rejects_the_first_field_beyond_its_own_length() -> Result<(), TestError> {
    let fields = TEST_META_1.fields();
    let (foo, bar, baz) = test_fields(fields)?;
    let subset = FieldSet::new(&["foo", "bar"], fields.callsite());
    ensure(subset.contains(&foo), "the first field belongs to the subset").map(drop)?;
    ensure(subset.contains(&bar), "the last field belongs to the subset").map(drop)?;
    ensure(
      !subset.contains(&baz),
      "a shared callsite cannot admit the field at the subset length",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn empty_value_set_is_empty() -> Result<(), TestError> {
    let fields = TEST_META_1.fields();
    let valueset = fields.value_set(&[]);
    ensure(valueset.is_empty(), "empty value set is empty")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn value_sets_with_fields_from_other_callsites_are_empty() -> Result<(), TestError> {
    let fields = TEST_META_1.fields();
    let (foo, bar, baz) = test_fields(fields)?;
    let one: &dyn Value = &1;
    let two: &dyn Value = &2;
    let three: &dyn Value = &3;
    let values = &[(&foo, Some(one)), (&bar, Some(two)), (&baz, Some(three))];
    let valueset = TEST_META_2.fields().value_set(values);
    ensure(valueset.is_empty(), "values from another callsite are ignored")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn sparse_value_sets_are_not_empty() -> Result<(), TestError> {
    let fields = TEST_META_1.fields();
    let (foo, bar, baz) = test_fields(fields)?;
    let value: &dyn Value = &57;
    let values = &[(&foo, None), (&bar, Some(value)), (&baz, None)];
    let valueset = fields.value_set(values);
    ensure(!valueset.is_empty(), "sparse value set is not empty")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn fields_from_other_callsets_are_skipped() -> Result<(), TestError> {
    struct MyVisitor {
      saw_foreign_callsite: bool,
    }
    impl Visit for MyVisitor {
      fn record_debug(&mut self, field: &Field, _: &dyn fmt::Debug) {
        self.saw_foreign_callsite = self.saw_foreign_callsite || field.callsite() != TEST_META_1.callsite();
      }
    }

    let fields = TEST_META_1.fields();
    let (foo, _bar, baz) = test_fields(fields)?;
    let foreign_bar = ensure_some(TEST_META_2.fields().field("bar"), "foreign bar field exists")?;
    let value: &dyn Value = &57;
    let values = &[(&foo, None), (&foreign_bar, Some(value)), (&baz, None)];
    let mut visitor = MyVisitor {
      saw_foreign_callsite: false,
    };
    let valueset = fields.value_set(values);
    valueset.record(&mut visitor);
    ensure(!visitor.saw_foreign_callsite, "fields from other callsites are skipped")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn empty_fields_are_skipped() -> Result<(), TestError> {
    struct MyVisitor {
      saw_bar:   bool,
      saw_other: bool,
    }
    impl Visit for MyVisitor {
      fn record_debug(&mut self, field: &Field, _: &dyn fmt::Debug) {
        let is_bar = field.name() == "bar";
        self.saw_bar = self.saw_bar || is_bar;
        self.saw_other = self.saw_other || !is_bar;
      }
    }

    let fields = TEST_META_1.fields();
    let (foo, bar, baz) = test_fields(fields)?;
    let empty: &dyn Value = &Empty;
    let value: &dyn Value = &57;
    let values = &[(&foo, Some(empty)), (&bar, Some(value)), (&baz, Some(empty))];
    let mut visitor = MyVisitor {
      saw_bar:   false,
      saw_other: false,
    };
    let valueset = fields.value_set(values);
    valueset.record(&mut visitor);
    ensure(visitor.saw_bar, "non-empty bar field is recorded").map(drop)?;
    ensure(!visitor.saw_other, "empty fields are skipped")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn record_debug_fn() -> Result<(), TestError> {
    struct NumericVisitor {
      total:   i64,
      records: usize,
    }

    impl Visit for NumericVisitor {
      fn record_i64(&mut self, _field: &Field, value: i64) {
        self.total = self.total.saturating_add(value);
        self.records = self.records.saturating_add(1);
      }

      fn record_debug(&mut self, _field: &Field, _value: &dyn fmt::Debug) {}
    }

    let fields = TEST_META_1.fields();
    let (foo, bar, baz) = test_fields(fields)?;
    let one: &dyn Value = &1;
    let two: &dyn Value = &2;
    let three: &dyn Value = &3;
    let values = &[(&foo, Some(one)), (&bar, Some(two)), (&baz, Some(three))];
    let valueset = fields.value_set(values);
    let mut visitor = NumericVisitor {
      total: 0, records: 0
    };
    valueset.record(&mut visitor);
    ensure_eq(visitor.total, 6_i64, "numeric values are recorded").map(drop)?;
    ensure_eq(visitor.records, 3_usize, "all numeric values are visited")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  #[cfg(feature = "std")]
  fn record_error() -> Result<(), TestError> {
    use alloc::boxed::Box;
    use alloc::format;
    use alloc::string::String;
    use alloc::string::ToString as _;

    #[derive(Debug)]
    struct FieldError;
    impl fmt::Display for FieldError {
      fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("test error")
      }
    }
    impl Error for FieldError {}

    struct ErrorVisitor {
      rendered:  String,
      saw_foo:   bool,
      saw_other: bool,
    }

    impl Visit for ErrorVisitor {
      fn record_error(&mut self, field: &Field, value: &(dyn Error + 'static)) {
        self.saw_foo = field.name() == "foo";
        self.rendered = value.to_string();
      }

      fn record_debug(&mut self, field: &Field, _value: &dyn fmt::Debug) {
        self.saw_other = self.saw_other || field.name() != "foo";
      }
    }

    let fields = TEST_META_1.fields();
    let (foo, bar, baz) = test_fields(fields)?;
    let err: Box<dyn Error + Send + Sync + 'static> = Box::new(FieldError);
    let err_value: &dyn Value = &err;
    let empty: &dyn Value = &Empty;
    let values = &[(&foo, Some(err_value)), (&bar, Some(empty)), (&baz, Some(empty))];
    let valueset = fields.value_set(values);
    let mut visitor = ErrorVisitor {
      rendered:  String::new(),
      saw_foo:   false,
      saw_other: false,
    };
    valueset.record(&mut visitor);
    ensure(visitor.saw_foo, "error field is visited").map(drop)?;
    ensure(!visitor.saw_other, "empty fields are skipped").map(drop)?;
    ensure_eq(visitor.rendered, format!("{err}"), "error records through Display")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn record_bytes() -> Result<(), TestError> {
    struct BytesVisitor {
      first_matches:  Option<bool>,
      second_matches: Option<bool>,
      saw_other:      bool,
    }

    impl Visit for BytesVisitor {
      fn record_bytes(&mut self, field: &Field, value: &[u8]) {
        match field.name() {
          "foo" => self.first_matches = Some(value == b"abc"),
          "baz" => self.second_matches = Some(value == [192, 255, 238]),
          _other => self.saw_other = true,
        }
      }

      fn record_debug(&mut self, _field: &Field, _value: &dyn fmt::Debug) {
        self.saw_other = true;
      }
    }

    let fields = TEST_META_1.fields();
    let (foo, _bar, baz) = test_fields(fields)?;
    let first = &b"abc"[..];
    let second: &[u8] = &[192, 255, 238];
    let first_value: &dyn Value = &first;
    let second_value: &dyn Value = &second;
    let values = &[(&foo, Some(first_value)), (&baz, Some(second_value))];
    let valueset = fields.value_set(values);
    let mut visitor = BytesVisitor {
      first_matches:  None,
      second_matches: None,
      saw_other:      false,
    };
    valueset.record(&mut visitor);
    ensure(visitor.first_matches == Some(true), "first byte field records bytes").map(drop)?;
    ensure(visitor.second_matches == Some(true), "second byte field records bytes").map(drop)?;
    ensure(!visitor.saw_other, "only byte fields are recorded")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn field_set_lookup_iteration_display_and_debug_are_stable() -> Result<(), TestError> {
    let fields = TEST_META_1.fields();
    let (first_field, second_field, third_field) = test_fields(fields)?;
    let mut iter = fields.iter();

    let first_iterated = ensure_some(iter.next(), "first iterated field exists")?;
    let second_iterated = ensure_some(iter.next(), "second iterated field exists")?;
    let third_iterated = ensure_some(iter.next(), "third iterated field exists")?;

    ensure_eq(fields.len(), 3_usize, "field set reports the number of fields").map(drop)?;
    ensure(!fields.is_empty(), "field set with fields is not empty").map(drop)?;
    ensure(fields.field("missing").is_none(), "missing field lookup returns none").map(drop)?;
    ensure(fields.contains(&first_field), "field set contains its first field").map(drop)?;
    ensure(fields.contains(&second_field), "field set contains its second field").map(drop)?;
    ensure(fields.contains(&third_field), "field set contains its third field").map(drop)?;
    ensure(first_iterated == first_field, "iterator yields first field in declaration order").map(drop)?;
    ensure(second_iterated == second_field, "iterator yields second field in declaration order").map(drop)?;
    ensure(third_iterated == third_field, "iterator yields third field in declaration order").map(drop)?;
    ensure(iter.next().is_none(), "iterator terminates after declared fields").map(drop)?;

    let display = format!("{fields}");
    let debug = format!("{fields:?}");
    ensure(display.contains("foo"), "field set display includes the first field").map(drop)?;
    ensure(display.contains("bar"), "field set display includes the second field").map(drop)?;
    ensure(debug.contains("FieldSet"), "field set debug names the type").map(drop)?;
    ensure(debug.contains("baz"), "field set debug includes field names")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn field_set_identity_distinguishes_callsite_and_names() -> Result<(), TestError> {
    let fields = TEST_META_1.fields();
    let same_fields = FieldSet::new(&["foo", "bar", "baz"], fields.callsite());
    let different_callsite = TEST_META_2.fields();

    ensure(fields == &same_fields, "field sets with the same callsite and names compare equal").map(drop)?;
    ensure(fields != different_callsite, "field sets from different callsites compare unequal")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn fake_field_is_never_contained_by_its_field_set() -> Result<(), TestError> {
    let fields = TEST_META_1.fields();
    let fake_field = fields.fake_field();

    ensure_eq(fake_field.index(), usize::MAX, "fake field uses sentinel index").map(drop)?;
    ensure(!fields.contains(&fake_field), "fake field is not a declared field").map(drop)?;

    let values: &[Option<&dyn Value>] = &[];
    let valueset = fields.value_set_all(values);
    ensure(!valueset.contains(&fake_field), "value sets reject fake fields")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn value_set_all_records_only_present_positional_values() -> Result<(), TestError> {
    struct PositionalVisitor {
      visited: u8,
    }

    impl Visit for PositionalVisitor {
      fn record_debug(&mut self, field: &Field, _value: &dyn fmt::Debug) {
        let bit = match field.name() {
          "foo" => 0b001,
          "bar" => 0b010,
          "baz" => 0b100,
          _other => 0,
        };
        self.visited |= bit;
      }
    }

    let fields = TEST_META_1.fields();
    let (first_field, second_field, third_field) = test_fields(fields)?;
    let first_value: &dyn Value = &1_i64;
    let third_value: &dyn Value = &3_i64;
    let ignored_value: &dyn Value = &99_i64;
    let values = [Some(first_value), None, Some(third_value), Some(ignored_value)];
    let valueset = fields.value_set_all(&values);
    let mut visitor = PositionalVisitor {
      visited: 0
    };

    valueset.record(&mut visitor);

    ensure_eq(valueset.len(), 2_usize, "only present positional values count toward length").map(drop)?;
    ensure(!valueset.is_empty(), "present positional values make the value set non-empty").map(drop)?;
    ensure(valueset.contains(&first_field), "first positional field is present").map(drop)?;
    ensure(!valueset.contains(&second_field), "missing positional field is absent").map(drop)?;
    ensure(valueset.contains(&third_field), "third positional field is present").map(drop)?;
    ensure(visitor.visited & 0b001 != 0, "first positional value is recorded").map(drop)?;
    ensure(visitor.visited & 0b010 == 0, "missing positional value is skipped").map(drop)?;
    ensure(visitor.visited & 0b100 != 0, "third positional value is recorded")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn value_set_display_and_debug_render_recorded_fields() -> Result<(), TestError> {
    let fields = TEST_META_1.fields();
    let (first_field, second_field, third_field) = test_fields(fields)?;
    let first_value: &dyn Value = &1_i64;
    let second_value: &dyn Value = &"two";
    let third_value: &dyn Value = &true;
    let values = [
      (&first_field, Some(first_value)),
      (&second_field, Some(second_value)),
      (&third_field, Some(third_value)),
    ];
    let valueset = fields.value_set(&values);

    let display = format!("{valueset}");
    let debug = format!("{valueset:?}");

    ensure(display.contains("foo"), "value set display includes field names").map(drop)?;
    ensure(display.contains('1'), "value set display includes numeric values").map(drop)?;
    ensure(display.contains("two"), "value set display includes string values").map(drop)?;
    ensure(debug.contains("ValueSet"), "value set debug names the type").map(drop)?;
    ensure(debug.contains("baz"), "value set debug includes recorded fields")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn display_debug_arguments_and_dyn_value_formatting_are_stable() -> Result<(), TestError> {
    struct RenderVisitor {
      first:  String,
      second: String,
      third:  String,
      other:  String,
    }

    impl Visit for RenderVisitor {
      fn record_debug(&mut self, field: &Field, field_value: &dyn fmt::Debug) {
        let rendered = format!("{field_value:?}");
        let slot = match field.name() {
          "foo" => &mut self.first,
          "bar" => &mut self.second,
          "baz" => &mut self.third,
          _other => &mut self.other,
        };
        *slot = rendered;
      }
    }

    let fields = TEST_META_1.fields();
    let (first_field, second_field, third_field) = test_fields(fields)?;
    let display_value = display(42_i64);
    let debug_value = debug("tag");
    let debug_rendered = format!("{:?}", debug("tag"));
    let argument_value = format_args!("arg {}", 7_i64);
    let mut visitor = RenderVisitor {
      first:  String::new(),
      second: String::new(),
      third:  String::new(),
      other:  String::new(),
    };

    display_value.record(&first_field, &mut visitor);
    debug_value.record(&second_field, &mut visitor);
    argument_value.record(&third_field, &mut visitor);

    let dyn_numeric: &dyn Value = &42_i64;
    let byte_slice: &[u8] = &[0, 15, 255];
    let dyn_bytes: &dyn Value = &byte_slice;

    ensure(visitor.first == "42", "display value records display output").map(drop)?;
    ensure(visitor.second == "\"tag\"", "debug value records debug output").map(drop)?;
    ensure(visitor.third == "arg 7", "format arguments record formatted output").map(drop)?;
    ensure(visitor.other.is_empty(), "only declared fields were recorded").map(drop)?;
    ensure(
      debug_rendered == "\"tag\"",
      "debug wrapper debug output forwards to the inner value",
    )
    .map(drop)?;
    ensure(format!("{dyn_numeric:?}") == "42", "dyn value debug formats primitive values").map(drop)?;
    ensure(format!("{dyn_numeric}") == "42", "dyn value display delegates to debug formatting").map(drop)?;
    ensure(format!("{dyn_bytes:?}") == "[00 0f ff]", "dyn value debug renders bytes as hex")
      .map(drop)
      .map_err(TestError::from)
  }

  #[derive(Debug, Default)]
  struct TypedVisitor {
    i64_records:   usize,
    last_i64:      i64,
    u64_records:   usize,
    last_u64:      u64,
    i128_records:  usize,
    last_i128:     i128,
    u128_records:  usize,
    last_u128:     u128,
    bool_value:    Option<bool>,
    f64_records:   usize,
    last_f64:      f64,
    debug_records: usize,
  }

  impl Visit for TypedVisitor {
    fn record_i64(&mut self, _field: &Field, field_value: i64) {
      self.i64_records = self.i64_records.saturating_add(1);
      self.last_i64 = field_value;
    }

    fn record_u64(&mut self, _field: &Field, field_value: u64) {
      self.u64_records = self.u64_records.saturating_add(1);
      self.last_u64 = field_value;
    }

    fn record_i128(&mut self, _field: &Field, field_value: i128) {
      self.i128_records = self.i128_records.saturating_add(1);
      self.last_i128 = field_value;
    }

    fn record_u128(&mut self, _field: &Field, field_value: u128) {
      self.u128_records = self.u128_records.saturating_add(1);
      self.last_u128 = field_value;
    }

    fn record_bool(&mut self, _field: &Field, field_value: bool) {
      self.bool_value = Some(field_value);
    }

    fn record_f64(&mut self, _field: &Field, field_value: f64) {
      self.f64_records = self.f64_records.saturating_add(1);
      self.last_f64 = field_value;
    }

    fn record_debug(&mut self, _field: &Field, _field_value: &dyn fmt::Debug) {
      self.debug_records = self.debug_records.saturating_add(1);
    }
  }

  #[test]
  fn option_wrapping_and_primitive_values_forward_to_typed_visitors() -> Result<(), TestError> {
    let fields = TEST_META_1.fields();
    let (first_field, second_field, third_field) = test_fields(fields)?;
    let mut visitor = TypedVisitor::default();
    let some_value = Some(-5_i64);
    let none_value = None::<i64>;
    let wrapped_value = Wrapping(13_i64);

    some_value.record(&first_field, &mut visitor);
    none_value.record(&first_field, &mut visitor);
    wrapped_value.record(&first_field, &mut visitor);
    9_u8.record(&second_field, &mut visitor);
    NonZeroU16::MIN.record(&second_field, &mut visitor);
    17_usize.record(&second_field, &mut visitor);
    (-3_i8).record(&first_field, &mut visitor);
    NonZeroI16::MIN.record(&first_field, &mut visitor);
    19_u128.record(&second_field, &mut visitor);
    (-23_i128).record(&first_field, &mut visitor);
    true.record(&third_field, &mut visitor);
    1.5_f32.record(&third_field, &mut visitor);
    2.5_f64.record(&third_field, &mut visitor);

    ensure_eq(
      visitor.i64_records,
      4_usize,
      "some, wrapping, signed, and nonzero signed values record as i64",
    )
    .map(drop)?;
    ensure_eq(
      visitor.last_i64,
      i64::from(NonZeroI16::MIN.get()),
      "nonzero signed integers use their stored value",
    )
    .map(drop)?;
    ensure_eq(visitor.u64_records, 3_usize, "unsigned primitive values record as u64").map(drop)?;
    ensure_eq(visitor.last_u64, 17_u64, "usize converts into a u64 record").map(drop)?;
    ensure_eq(visitor.u128_records, 1_usize, "u128 records through the u128 visitor").map(drop)?;
    ensure_eq(visitor.last_u128, 19_u128, "u128 value is preserved").map(drop)?;
    ensure_eq(visitor.i128_records, 1_usize, "i128 records through the i128 visitor").map(drop)?;
    ensure_eq(visitor.last_i128, -23_i128, "i128 value is preserved").map(drop)?;
    ensure(visitor.bool_value == Some(true), "bool records through the bool visitor").map(drop)?;
    ensure_eq(visitor.f64_records, 2_usize, "f32 and f64 both record through the f64 visitor").map(drop)?;
    ensure_eq(visitor.last_f64, 2.5_f64, "f64 value is preserved").map(drop)?;
    ensure_eq(visitor.debug_records, 0_usize, "typed primitive paths avoid the debug fallback")
      .map(drop)
      .map_err(TestError::from)
  }
}
