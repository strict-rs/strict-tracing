//! Core primitives for `tracing`.
//!
//! [`tracing`] is a framework for instrumenting Rust programs to collect
//! structured, event-based diagnostic information. This crate defines the core
//! primitives of `tracing`.
//!
//! This crate provides:
//!
//! * [`span::Id`] identifies a span within the execution of a program.
//!
//! * [`Event`] represents a single event within a trace.
//!
//! * [`Subscriber`], the trait implemented to collect trace data.
//!
//! * [`Metadata`] and [`Callsite`] provide information describing spans and `Event`s.
//!
//! * [`Field`], [`FieldSet`], [`Value`], and [`ValueSet`] represent the structured data attached to
//!   a span.
//!
//! * [`Dispatch`] allows spans and events to be dispatched to `Subscriber`s.
//!
//! In addition, it defines the global callsite registry and per-thread current
//! dispatcher which other components of the tracing system rely on.
//!
//! *Compiler support: [requires `rustc` 1.100+][msrv]*
//!
//! [msrv]: #supported-rust-versions
//!
//! ## Usage
//!
//! Application authors will typically not use this crate directly. Instead,
//! they will use the [`tracing`] crate, which provides a much more
//! fully-featured API. However, this crate's API will change very infrequently,
//! so it may be used when dependencies must be very stable.
//!
//! `Subscriber` implementations may depend on `tracing-core` rather than
//! `tracing`, as the additional APIs provided by `tracing` are primarily useful
//! for instrumenting libraries and applications, and are generally not
//! necessary for `Subscriber` implementations.
//!
//! The [`tokio-rs/tracing`] repository contains less stable crates designed to
//! be used with the `tracing` ecosystem. It includes a collection of
//! `Subscriber` implementations, as well as utility and adapter crates.
//!
//! ## Crate Feature Flags
//!
//! The following crate [feature flags] are available:
//!
//! * `std`: Depend on the Rust standard library (enabled by default).
//!
//!   `no_std` users may disable this feature with `default-features = false`:
//!
//!   ```toml
//!   [dependencies]
//!   tracing-core = { version = "0.1.22", default-features = false }
//!   ```
//!
//!   **Note**:`tracing-core`'s `no_std` support requires `liballoc`.
//!
//! * `test-util`: Exposes the `test_util` module of subscriber fixtures for exercising the crate in
//!   tests (implies `std`). Off by default; enable it only from `dev-dependencies`.
//!
//! ### Unstable Features
//!
//! These feature flags enable **unstable** features. The public API may break in 0.1.x
//! releases. To enable these features, the `--cfg tracing_unstable` must be passed to
//! `rustc` when compiling.
//!
//! The following unstable feature flags are currently available:
//!
//! * `valuable`: Enables support for recording [field values] using the [`valuable`] crate.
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
//! [field values]: crate::field
//! [`valuable`]: https://crates.io/crates/valuable
//!
//! ## Supported Rust Versions
//!
//! Tracing is built against the latest stable release. The minimum supported
//! version is 1.100. The current Tracing version is not guaranteed to build on
//! Rust versions earlier than the minimum supported version.
//!
//! Tracing follows the same compiler support policies as the rest of the Tokio
//! project. The current stable Rust compiler and the three most recent minor
//! versions before it will always be supported. For example, if the current
//! stable compiler version is 1.69, the minimum supported version will not be
//! increased past 1.66, three minor versions prior. Increasing the minimum
//! supported compiler version is not considered a semver breaking change as
//! long as doing so complies with this policy.
//!
//!
//! [`span::Id`]: span::Id
//! [`Event`]: event::Event
//! [`Subscriber`]: subscriber::Subscriber
//! [`Metadata`]: metadata::Metadata
//! [`Callsite`]: callsite::Callsite
//! [`Field`]: field::Field
//! [`FieldSet`]: field::FieldSet
//! [`Value`]: field::Value
//! [`ValueSet`]: field::ValueSet
//! [`Dispatch`]: dispatcher::Dispatch
//! [`tokio-rs/tracing`]: https://github.com/tokio-rs/tracing
//! [`tracing`]: https://crates.io/crates/tracing

#![no_std]
#![doc(
  html_logo_url = "https://raw.githubusercontent.com/tokio-rs/tracing/main/assets/logo-type.png",
  html_favicon_url = "https://raw.githubusercontent.com/tokio-rs/tracing/main/assets/favicon.ico",
  issue_tracker_base_url = "https://github.com/strict-rs/strict-tracing/issues/"
)]
#![cfg_attr(docsrs, feature(doc_cfg), deny(rustdoc::broken_intra_doc_links))]
extern crate alloc;

#[cfg(feature = "std")]
extern crate std;

#[doc(hidden)]
pub mod __macro_support {
  // Re-export the `core` functions that are used in macros. This allows
  // a crate to be named `core` and avoid name clashes.
  // See here: https://github.com/tokio-rs/tracing/issues/2761
  pub use core::file;
  pub use core::line;
  pub use core::module_path;
  pub use core::option::Option;
}

/// Statically constructs an [`Identifier`] for the provided [`Callsite`].
///
/// This may be used in contexts such as static initializers.
///
/// For example:
/// ```rust
/// use tracing_core::callsite;
/// use tracing_core::identify_callsite;
/// # use tracing_core::{Metadata, subscriber::Interest};
/// # fn main() {
/// pub struct MyCallsite {
///   // ...
/// }
/// impl callsite::Callsite for MyCallsite {
/// # fn set_interest(&self, _: Interest) { unimplemented!() }
/// # fn metadata(&self) -> &Metadata { unimplemented!() }
///   // ...
/// }
///
/// static CALLSITE: MyCallsite = MyCallsite {
///     // ...
/// };
///
/// static CALLSITE_ID: callsite::Identifier = identify_callsite!(&CALLSITE);
/// # }
/// ```
///
/// [`Identifier`]: callsite::Identifier
/// [`Callsite`]: callsite::Callsite
#[macro_export]
macro_rules! identify_callsite {
  ($callsite:expr) => {
    $crate::callsite::Identifier($callsite)
  };
}

/// Statically constructs new span [metadata].
///
/// For example:
/// ```rust
/// # use tracing_core::{callsite::Callsite, subscriber::Interest};
/// use tracing_core::metadata;
/// use tracing_core::metadata::Kind;
/// use tracing_core::metadata::Level;
/// use tracing_core::metadata::Metadata;
/// # fn main() {
/// # pub struct MyCallsite { }
/// # impl Callsite for MyCallsite {
/// # fn set_interest(&self, _: Interest) { unimplemented!() }
/// # fn metadata(&self) -> &Metadata { unimplemented!() }
/// # }
/// #
/// static FOO_CALLSITE: MyCallsite = MyCallsite {
///     // ...
/// };
///
/// static FOO_METADATA: Metadata = metadata! {
///     name: "foo",
///     target: module_path!(),
///     level: Level::DEBUG,
///     fields: &["bar", "baz"],
///     callsite: &FOO_CALLSITE,
///     kind: Kind::SPAN,
/// };
/// # }
/// ```
///
/// [metadata]: metadata::Metadata
/// [`Metadata::new`]: metadata::Metadata::new
#[macro_export]
macro_rules! metadata {
  (name: $name:expr,target: $target:expr,level: $level:expr,fields: $fields:expr,callsite: $callsite:expr,kind: $kind:expr) => {
    $crate::metadata! {
        name: $name,
        target: $target,
        level: $level,
        fields: $fields,
        callsite: $callsite,
        kind: $kind,
    }
  };
  (name: $name:expr,target: $target:expr,level: $level:expr,fields: $fields:expr,callsite: $callsite:expr,kind: $kind:expr,) => {
    $crate::metadata::Metadata::new(
      $name,
      $target,
      $level,
      &$crate::metadata::SourceLocation::empty()
        .with_module_path($crate::__macro_support::Option::Some($crate::__macro_support::module_path!()))
        .with_file($crate::__macro_support::Option::Some($crate::__macro_support::file!()))
        .with_line($crate::__macro_support::Option::Some($crate::__macro_support::line!())),
      &$crate::field::FieldSet::new($fields, $crate::identify_callsite!($callsite)),
      $kind,
    )
  };
}

#[cfg(not(feature = "std"))]
#[doc(hidden)]
pub type Once = spin::Once<()>;

#[cfg(feature = "std")]
pub use std::sync::Once;

pub mod callsite;
pub mod dispatcher;
pub mod event;
pub mod field;
pub mod metadata;
pub mod span;
pub mod subscriber;

#[cfg(feature = "test-util")]
#[cfg_attr(docsrs, doc(cfg(feature = "test-util")))]
pub mod test_util;

/// Parent relationship requested for a new span or event.
///
/// This value preserves the difference between a root, the current context,
/// and an explicit parent identifier. Subscribers and serialization adapters
/// can borrow it from [`Event::parent_relationship`] or
/// [`span::Attributes::parent_relationship`].
#[derive(Copy, Clone, Debug)]
pub enum Parent {
  /// The new span or event starts a root trace.
  Root,
  /// The new span or event inherits the current span, when one exists.
  Current,
  /// The new span or event has the specified parent identifier.
  Explicit(span::Id),
}

#[doc(inline)]
pub use self::callsite::Callsite;
#[doc(inline)]
pub use self::dispatcher::Dispatch;
#[doc(inline)]
pub use self::event::Event;
#[doc(inline)]
pub use self::field::Field;
pub use self::metadata::Kind;
#[doc(inline)]
pub use self::metadata::Level;
#[doc(inline)]
pub use self::metadata::LevelFilter;
#[doc(inline)]
pub use self::metadata::Metadata;
pub use self::subscriber::Interest;
#[doc(inline)]
pub use self::subscriber::Subscriber;
#[doc(inline)]
pub use self::subscriber::SubscriberError;
#[doc(inline)]
pub use self::subscriber::SubscriberResult;

/// Sealed extension points that prevent downstream trait implementations.
mod sealed {
  /// Seals traits that must not be implemented outside this crate.
  pub trait Sealed {}
}
