//! Collectors collect and record trace data.
use alloc::boxed::Box;
use alloc::string::String;
use alloc::string::ToString as _;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::any::Any;
use core::any::TypeId;
use core::any::type_name;
use core::error::Error;
use core::fmt;
use core::num::NonZeroU64;

use crate::Dispatch;
use crate::Event;
use crate::LevelFilter;
use crate::Metadata;
use crate::span;

/// Error returned by fallible [`Subscriber`] callbacks.
///
/// This error is owned by `tracing-core` so shared tracing behavior can report
/// subscriber failures without depending on higher-level crates.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SubscriberError {
  /// A failure described only by its message.
  Message(String),
  /// A value the subscriber depends on was left half-changed by an update that did not finish.
  IncompleteUpdate(IncompleteUpdate),
  /// A per-layer filter cannot decide for the layer it filters.
  PerLayerFilter(PerLayerFilterError),
  /// More than one part of the subscriber failed during the same call.
  Several(Vec<Self>),
}

/// Result returned by fallible [`Subscriber`] callbacks.
pub type SubscriberResult<T = ()> = Result<T, SubscriberError>;

/// An update to a value that started and did not finish.
///
/// The value was marked before the update began, and the update never reached the step that
/// clears the mark. Its contents may be half-changed, so every read of it returns this error
/// until the value is replaced or repaired.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IncompleteUpdate {
  /// Type name of the value whose update did not finish.
  value_type: &'static str,
}

/// A per-layer filter that cannot decide for the layer it filters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PerLayerFilterError {
  /// The subscriber never gave the filtered layer a filter id, so its filter decisions cannot
  /// be recorded.
  NotRegistered {
    /// Type name of the filtered layer.
    layer: &'static str,
  },
  /// A reloadable value registered a per-layer filter when it was attached, which would put
  /// the filter id inside the value that reloading replaces.
  InsideReloadable {
    /// Type name of the reloadable value.
    reloadable: &'static str,
  },
}

impl SubscriberError {
  /// Constructs a subscriber error from formatted arguments.
  #[must_use]
  pub fn new(message: fmt::Arguments<'_>) -> Self {
    Self::Message(message.to_string())
  }

  /// Constructs a subscriber error from formatted arguments.
  #[must_use]
  pub fn from_args(message: fmt::Arguments<'_>) -> Self {
    Self::new(message)
  }

  /// Returns the text of a [`SubscriberError::Message`].
  ///
  /// The other variants carry typed details and have no stored message. Their text is
  /// available through [`fmt::Display`].
  #[must_use]
  pub const fn message(&self) -> Option<&str> {
    match *self {
      Self::Message(ref message) => Some(message.as_str()),
      Self::IncompleteUpdate(_) | Self::PerLayerFilter(_) | Self::Several(_) => None,
    }
  }

  /// Combines this error with a later error from the same call, keeping both.
  ///
  /// The result is a [`SubscriberError::Several`] that lists every single error once, in
  /// order. Errors that are already combined are flattened.
  #[must_use]
  pub fn and(self, later: Self) -> Self {
    let mut errors = self.into_errors();
    errors.extend(later.into_errors());
    Self::Several(errors)
  }

  /// Returns the outcome of two deliveries of the same notification.
  ///
  /// Both deliveries have already run. The outcome is `Ok` when both succeeded, the single
  /// error when one failed, and both errors combined when both failed.
  ///
  /// # Errors
  ///
  /// Returns every error the two deliveries produced.
  #[allow(
    clippy::single_call_fn,
    reason = "`tracing-subscriber` joins a layer's outcome and its inner subscriber's outcome with this"
  )]
  pub fn both(first: SubscriberResult, second: SubscriberResult) -> SubscriberResult {
    match (first, second) {
      (Ok(()), Ok(())) => Ok(()),
      (Err(error), Ok(())) | (Ok(()), Err(error)) => Err(error),
      (Err(first_error), Err(second_error)) => Err(first_error.and(second_error)),
    }
  }

  /// Returns the outcome of any number of deliveries of the same notification.
  ///
  /// Every delivery runs before the outcome is decided, so one failure never hides a
  /// notification from a later receiver.
  ///
  /// # Errors
  ///
  /// Returns every error the deliveries produced.
  pub fn all(deliveries: impl IntoIterator<Item = SubscriberResult>) -> SubscriberResult {
    deliveries.into_iter().fold(Ok(()), Self::both)
  }

  /// Returns the single errors this error stands for.
  fn into_errors(self) -> Vec<Self> {
    match self {
      Self::Several(errors) => errors,
      error @ (Self::Message(_) | Self::IncompleteUpdate(_) | Self::PerLayerFilter(_)) => vec![error],
    }
  }
}

impl fmt::Display for SubscriberError {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match *self {
      Self::Message(ref message) => f.write_str(message.as_str()),
      Self::IncompleteUpdate(ref incomplete) => fmt::Display::fmt(incomplete, f),
      Self::PerLayerFilter(ref error) => fmt::Display::fmt(error, f),
      Self::Several(ref errors) => {
        write!(f, "{} subscriber failures", errors.len())?;
        errors.iter().try_for_each(|error| write!(f, "; {error}"))
      }
    }
  }
}

impl From<fmt::Arguments<'_>> for SubscriberError {
  fn from(message: fmt::Arguments<'_>) -> Self {
    Self::new(message)
  }
}

impl From<IncompleteUpdate> for SubscriberError {
  fn from(incomplete: IncompleteUpdate) -> Self {
    Self::IncompleteUpdate(incomplete)
  }
}

impl From<PerLayerFilterError> for SubscriberError {
  fn from(error: PerLayerFilterError) -> Self {
    Self::PerLayerFilter(error)
  }
}

impl Error for SubscriberError {}

impl IncompleteUpdate {
  /// Returns the error for an unfinished update to a value of type `T`.
  #[must_use]
  pub fn of<T: ?Sized>() -> Self {
    Self {
      value_type: type_name::<T>(),
    }
  }

  /// Returns the type name of the value whose update did not finish.
  #[must_use]
  pub const fn value_type(self) -> &'static str {
    self.value_type
  }
}

impl fmt::Display for IncompleteUpdate {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "an update to `{}` did not finish, so the value cannot be used until it is replaced or repaired",
      self.value_type
    )
  }
}

impl Error for IncompleteUpdate {}

impl PerLayerFilterError {
  /// Returns the error for a filtered layer of type `L` that has no filter id.
  #[must_use]
  pub fn not_registered<L: ?Sized>() -> Self {
    Self::NotRegistered {
      layer: type_name::<L>()
    }
  }

  /// Returns the error for a reloadable value of type `T` that registered a per-layer filter.
  #[must_use]
  pub fn inside_reloadable<T: ?Sized>() -> Self {
    Self::InsideReloadable {
      reloadable: type_name::<T>(),
    }
  }
}

impl fmt::Display for PerLayerFilterError {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match *self {
      Self::NotRegistered {
        layer,
      } => write!(
        f,
        "the filtered layer `{layer}` has no filter id, so it receives nothing; its subscriber does not support per-layer filters, has no \
         filter id left, or never attached it"
      ),
      Self::InsideReloadable {
        reloadable,
      } => write!(
        f,
        "the reloadable value `{reloadable}` holds a filtered layer; build the filtered layer from parts of the reloadable value instead"
      ),
    }
  }
}

impl Error for PerLayerFilterError {}

/// Provides `Any` access for type-erased `Subscriber` downcasting.
#[doc(hidden)]
pub trait AsAny: Any {
  /// Returns this value as `dyn Any`.
  fn as_any(&self) -> &dyn Any;
}

impl<T: Any> AsAny for T {
  fn as_any(&self) -> &dyn Any {
    self
  }
}

/// Trait representing the functions required to collect trace data.
///
/// Crates that provide implementations of methods for collecting or recording
/// trace data should implement the `Subscriber` interface. This trait is
/// intended to represent fundamental primitives for collecting trace events and
/// spans — other libraries may offer utility functions and types to make
/// subscriber implementations more modular or improve the ergonomics of writing
/// subscribers.
///
/// A subscriber is responsible for the following:
/// - Registering new spans as they are created, and providing them with span IDs. Implicitly, this
///   means the subscriber may determine the strategy for determining span equality.
/// - Recording the attachment of field values and follows-from annotations to spans.
/// - Filtering spans and events, and determining when those filters must be invalidated.
/// - Observing spans as they are entered, exited, and closed, and events as they occur.
///
/// When a span is entered or exited, the subscriber is provided only with the
/// [ID] with which it tagged that span when it was created. This means
/// that it is up to the subscriber to determine whether and how span _data_ —
/// the fields and metadata describing the span — should be stored. The
/// [`new_span`] function is called when a new span is created, and at that
/// point, the subscriber _may_ choose to store the associated data if it will
/// be referenced again. However, if the data has already been recorded and will
/// not be needed by the implementations of `enter` and `exit`, the subscriber
/// may freely discard that data without allocating space to store it.
///
/// ## Overriding default impls
///
/// Some trait methods on `Subscriber` have default implementations, either in
/// order to reduce the surface area of implementing `Subscriber`, or for
/// backward-compatibility reasons. However, many subscribers will likely want
/// to override these default implementations.
///
/// The following methods are likely of interest:
///
/// - [`register_callsite`] is called once for each callsite from which a span event may originate,
///   and returns an [`Interest`] value describing whether or not the subscriber wishes to see
///   events or spans from that callsite. By default, it calls [`enabled`], and returns
///   `Interest::always()` if `enabled` returns true, or `Interest::never()` if enabled returns
///   false. However, if the subscriber's interest can change dynamically at runtime, it may want to
///   override this function to return `Interest::sometimes()`. Additionally, subscribers which wish
///   to perform a behaviour once for each callsite, such as allocating storage for data related to
///   that callsite, can perform it in `register_callsite`.
///
///   See also the [documentation on the callsite registry][cs-reg] for details
///   on [`register_callsite`].
///
/// - [`event_enabled`] is called once before every call to the [`event`] method. This can be used
///   to implement filtering on events once their field values are known, but before any processing
///   is done in the `event` method.
/// - [`clone_span`] is called every time a span ID is cloned, and [`try_close`] is called when a
///   span ID is dropped. By default, these functions do nothing. However, they can be used to
///   implement reference counting for spans, allowing subscribers to free storage for span data and
///   to determine when a span has _closed_ permanently (rather than being exited). Subscribers
///   which store per-span data or which need to track span closures should override these functions
///   together.
///
/// [ID]: super::span::Id
/// [`new_span`]: Subscriber::new_span
/// [`register_callsite`]: Subscriber::register_callsite
/// [`enabled`]: Subscriber::enabled
/// [`clone_span`]: Subscriber::clone_span
/// [`try_close`]: Subscriber::try_close
/// [cs-reg]: crate::callsite#registering-callsites
/// [`event`]: Subscriber::event
/// [`event_enabled`]: Subscriber::event_enabled
pub trait Subscriber: AsAny {
  /// Invoked when this subscriber becomes a [`Dispatch`].
  ///
  /// ## Avoiding Memory Leaks
  ///
  /// `Subscriber`s should not store their own [`Dispatch`]. Because the
  /// `Dispatch` owns the `Subscriber`, storing the `Dispatch` within the
  /// `Subscriber` will create a reference count cycle, preventing the `Dispatch`
  /// from ever being dropped.
  ///
  /// Instead, when it is necessary to store a cyclical reference to the
  /// `Dispatch` within a `Subscriber`, use [`Dispatch::downgrade`] to convert a
  /// `Dispatch` into a [`WeakDispatch`]. This type is analogous to
  /// [`std::sync::Weak`], and does not create a reference count cycle. A
  /// [`WeakDispatch`] can be stored within a `Subscriber` without causing a
  /// memory leak, and can be [upgraded] into a `Dispatch` temporarily when
  /// the `Dispatch` must be accessed by the `Subscriber`.
  ///
  /// # Errors
  ///
  /// Returns an error if the subscriber cannot record that it has been
  /// attached to a dispatch.
  ///
  /// [`WeakDispatch`]: crate::dispatcher::WeakDispatch
  /// [upgraded]: crate::dispatcher::WeakDispatch::upgrade
  fn on_register_dispatch(&self, _subscriber: &Dispatch) -> SubscriberResult {
    Ok(())
  }

  /// Registers a new [callsite] with this subscriber, returning whether or not
  /// the subscriber is interested in being notified about the callsite.
  ///
  /// By default, this function assumes that the subscriber's [filter]
  /// represents an unchanging view of its interest in the callsite. However,
  /// if this is not the case, subscribers may override this function to
  /// indicate different interests, or to implement behaviour that should run
  /// once for every callsite.
  ///
  /// This function is guaranteed to be called at least once per callsite on
  /// every active subscriber. The subscriber may store the keys to fields it
  /// cares about in order to reduce the cost of accessing fields by name,
  /// preallocate storage for that callsite, or perform any other actions it
  /// wishes to perform once for each callsite.
  ///
  /// The subscriber should then return an [`Interest`], indicating
  /// whether it is interested in being notified about that callsite in the
  /// future. This may be `Always` indicating that the subscriber always
  /// wishes to be notified about the callsite, and its filter need not be
  /// re-evaluated; `Sometimes`, indicating that the subscriber may sometimes
  /// care about the callsite but not always (such as when sampling), or
  /// `Never`, indicating that the subscriber never wishes to be notified about
  /// that callsite. If all active subscribers return `Never`, a callsite will
  /// never be enabled unless a new subscriber expresses interest in it.
  ///
  /// `Subscriber`s which require their filters to be run every time an event
  /// occurs or a span is entered/exited should return `Interest::sometimes`.
  /// If a subscriber returns `Interest::sometimes`, then its [`enabled`] method
  /// will be called every time an event or span is created from that callsite.
  ///
  /// For example, suppose a sampling subscriber is implemented by
  /// incrementing a counter every time `enabled` is called and only returning
  /// `true` when the counter is divisible by a specified sampling rate. If
  /// that subscriber returns `Interest::always` from `register_callsite`, then
  /// the filter will not be re-evaluated once it has been applied to a given
  /// set of metadata. Thus, the counter will not be incremented, and the span
  /// or event that corresponds to the metadata will never be `enabled`.
  ///
  /// `Subscriber`s that need to change their filters occasionally should call
  /// [`rebuild_interest_cache`] to re-evaluate `register_callsite` for all
  /// callsites.
  ///
  /// Similarly, if a `Subscriber` has a filtering strategy that can be
  /// changed dynamically at runtime, it would need to re-evaluate that filter
  /// if the cached results have changed.
  ///
  /// A subscriber which manages fanout to multiple other subscribers
  /// should proxy this decision to all of its child subscribers,
  /// returning `Interest::never` only if _all_ such children return
  /// `Interest::never`. If the set of subscribers to which spans are
  /// broadcast may change dynamically, the subscriber should also never
  /// return `Interest::Never`, as a new subscriber may be added that _is_
  /// interested.
  ///
  /// See the [documentation on the callsite registry][cs-reg] for more
  /// details on how and when the `register_callsite` method is called.
  ///
  /// # Notes
  /// This function may be called again when a new subscriber is created or
  /// when the registry is invalidated.
  ///
  /// If a subscriber returns `Interest::never` for a particular callsite, it
  /// _may_ still see spans and events originating from that callsite, if
  /// another subscriber expressed interest in it.
  ///
  /// # Errors
  ///
  /// Returns an error if the subscriber cannot evaluate or record its
  /// interest in the callsite.
  ///
  /// [callsite]: crate::callsite
  /// [filter]: Self::enabled
  /// [metadata]: super::metadata::Metadata
  /// [`enabled`]: Subscriber::enabled()
  /// [`rebuild_interest_cache`]: super::callsite::rebuild_interest_cache
  /// [cs-reg]: crate::callsite#registering-callsites
  fn register_callsite(&self, metadata: &'static Metadata<'static>) -> SubscriberResult<Interest> {
    Ok(if self.enabled(metadata)? {
      Interest::always()
    } else {
      Interest::never()
    })
  }

  /// Returns true if a span or event with the specified [metadata] would be
  /// recorded.
  ///
  /// By default, it is assumed that this filter needs only be evaluated once
  /// for each callsite, so it is called by [`register_callsite`] when each
  /// callsite is registered. The result is used to determine if the subscriber
  /// is always [interested] or never interested in that callsite. This is intended
  /// primarily as an optimization, so that expensive filters (such as those
  /// involving string search, et cetera) need not be re-evaluated.
  ///
  /// However, if the subscriber's interest in a particular span or event may
  /// change, or depends on contexts only determined dynamically at runtime,
  /// then the `register_callsite` method should be overridden to return
  /// [`Interest::sometimes`]. In that case, this function will be called every
  /// time that span or event occurs.
  ///
  /// [metadata]: super::metadata::Metadata
  /// [interested]: Interest
  /// [`Interest::sometimes`]: Interest::sometimes
  /// [`register_callsite`]: Subscriber::register_callsite()
  ///
  /// # Errors
  ///
  /// Returns an error if the subscriber cannot evaluate its filter for the
  /// provided metadata.
  fn enabled(&self, metadata: &Metadata<'_>) -> SubscriberResult<bool>;

  /// Returns the highest [verbosity level][level] that this `Subscriber` will
  /// enable, or `None`, if the subscriber does not implement level-based
  /// filtering or chooses not to implement this method.
  ///
  /// If this method returns a [`Level`][level], it will be used as a hint to
  /// determine the most verbose level that will be enabled. This will allow
  /// spans and events which are more verbose than that level to be skipped
  /// more efficiently. Subscribers which perform filtering are strongly
  /// encouraged to provide an implementation of this method.
  ///
  /// If the maximum level the subscriber will enable can change over the
  /// course of its lifetime, it is free to return a different value from
  /// multiple invocations of this method. However, note that changes in the
  /// maximum level will **only** be reflected after the callsite [`Interest`]
  /// cache is rebuilt, by calling the [`callsite::rebuild_interest_cache`][rebuild]
  /// function. Therefore, if the subscriber will change the value returned by
  /// this method, it is responsible for ensuring that
  /// [`rebuild_interest_cache`][rebuild] is called after the value of the max
  /// level changes.
  ///
  /// [level]: super::Level
  /// [rebuild]: super::callsite::rebuild_interest_cache
  fn max_level_hint(&self) -> Option<LevelFilter> {
    None
  }

  /// Visit the construction of a new span, returning a new [span ID] for the
  /// span being constructed.
  ///
  /// The provided [`Attributes`] contains any field values that were provided
  /// when the span was created. The subscriber may pass a [visitor] to the
  /// `Attributes`' [`record` method] to record these values.
  ///
  /// IDs are used to uniquely identify spans and events within the context of a
  /// subscriber, so span equality will be based on the returned ID. Thus, if
  /// the subscriber wishes for all spans with the same metadata to be
  /// considered equal, it should return the same ID every time it is given a
  /// particular set of metadata. Similarly, if it wishes for two separate
  /// instances of a span with the same metadata to *not* be equal, it should
  /// return a distinct ID every time this function is called, regardless of
  /// the metadata.
  ///
  /// Note that the subscriber is free to assign span IDs based on whatever
  /// scheme it sees fit. Any guarantees about uniqueness, ordering, or ID
  /// reuse are left up to the subscriber implementation to determine.
  ///
  /// [span ID]: super::span::Id
  /// [`Attributes`]: super::span::Attributes
  /// [visitor]: super::field::Visit
  /// [`record` method]: super::span::Attributes::record
  ///
  /// # Errors
  ///
  /// Returns an error if the subscriber cannot allocate, store, or otherwise
  /// process the new span.
  fn new_span(&self, span: &span::Attributes<'_>) -> SubscriberResult<span::Id>;

  // === Notification methods ===============================================

  /// Record a set of values on a span.
  ///
  /// This method will be invoked when value is recorded on a span.
  /// Recording multiple values for the same field is possible,
  /// but the actual behaviour is defined by the subscriber implementation.
  ///
  /// Keep in mind that a span might not provide a value
  /// for each field it declares.
  ///
  /// The subscriber is expected to provide a [visitor] to the `Record`'s
  /// [`record` method] in order to record the added values.
  ///
  /// # Example
  ///  "foo = 3" will be recorded when [`record`] is called on the
  /// `Attributes` passed to `new_span`.
  /// Since values are not provided for the `bar` and `baz` fields,
  /// the span's `Metadata` will indicate that it _has_ those fields,
  /// but values for them won't be recorded at this time.
  ///
  /// ```rust,ignore
  /// # use tracing::span;
  ///
  /// let mut span = span!("my_span", foo = 3, bar, baz);
  ///
  /// // `Subscriber::record` will be called with a `Record`
  /// // containing "bar = false"
  /// span.record("bar", &false);
  ///
  /// // `Subscriber::record` will be called with a `Record`
  /// // containing "baz = "a string""
  /// span.record("baz", &"a string");
  /// ```
  ///
  /// [visitor]: super::field::Visit
  /// [`record`]: super::span::Attributes::record
  /// [`record` method]: super::span::Record::record
  ///
  /// # Errors
  ///
  /// Returns an error if the subscriber cannot record the provided field
  /// values for the span.
  fn record(&self, span: span::Id, values: &span::Record<'_>) -> SubscriberResult;

  /// Adds an indication that `span` follows from the span with the id
  /// `follows`.
  ///
  /// This relationship differs somewhat from the parent-child relationship: a
  /// span may have any number of prior spans, rather than a single one; and
  /// spans are not considered to be executing _inside_ of the spans they
  /// follow from. This means that a span may close even if subsequent spans
  /// that follow from it are still open, and time spent inside of a
  /// subsequent span should not be included in the time its precedents were
  /// executing. This is used to model causal relationships such as when a
  /// single future spawns several related background tasks, et cetera.
  ///
  /// If the subscriber has spans corresponding to the given IDs, it should
  /// record this relationship in whatever way it deems necessary. Otherwise,
  /// if one or both of the given span IDs do not correspond to spans that the
  /// subscriber knows about, or if a cyclical relationship would be created
  /// (i.e., some span _a_ which proceeds some other span _b_ may not also
  /// follow from _b_), it may silently do nothing.
  ///
  /// # Errors
  ///
  /// Returns an error if the subscriber cannot record the causal relationship
  /// between the spans.
  fn record_follows_from(&self, span: span::Id, follows: span::Id) -> SubscriberResult;

  /// Determine if an [`Event`] should be recorded.
  ///
  /// By default, this returns `true` and `Subscriber`s can filter events in
  /// [`event`][Self::event] without any penalty. However, when `event` is
  /// more complicated, this can be used to determine if `event` should be
  /// called at all, separating out the decision from the processing.
  ///
  /// # Errors
  ///
  /// Returns an error if the subscriber cannot evaluate whether the event
  /// should be processed.
  fn event_enabled(&self, _event: &Event<'_>) -> SubscriberResult<bool> {
    Ok(true)
  }

  /// Records that an [`Event`] has occurred.
  ///
  /// This method will be invoked when an Event is constructed by
  /// the `Event`'s [`dispatch` method]. For example, this happens internally
  /// when an event macro from `tracing` is called.
  ///
  /// The key difference between this method and `record` is that `record` is
  /// called when a value is recorded for a field defined by a span,
  /// while `event` is called when a new event occurs.
  ///
  /// The provided `Event` struct contains any field values attached to the
  /// event. The subscriber may pass a [visitor] to the `Event`'s
  /// [`record` method] to record these values.
  ///
  /// [`Event`]: super::event::Event
  /// [visitor]: super::field::Visit
  /// [`record` method]: super::event::Event::record
  /// [`dispatch` method]: super::event::Event::dispatch
  ///
  /// # Errors
  ///
  /// Returns an error if the subscriber cannot process or record the event.
  fn event(&self, event: &Event<'_>) -> SubscriberResult;

  /// Records that a span has been entered.
  ///
  /// When entering a span, this method is called to notify the subscriber
  /// that the span has been entered. The subscriber is provided with the
  /// [span ID] of the entered span, and should update any internal state
  /// tracking the current span accordingly.
  ///
  /// [span ID]: super::span::Id
  ///
  /// # Errors
  ///
  /// Returns an error if the subscriber cannot process the span-enter
  /// notification.
  fn enter(&self, span: span::Id) -> SubscriberResult;

  /// Records that a span has been exited.
  ///
  /// When exiting a span, this method is called to notify the subscriber
  /// that the span has been exited. The subscriber is provided with the
  /// [span ID] of the exited span, and should update any internal state
  /// tracking the current span accordingly.
  ///
  /// Exiting a span does not imply that the span will not be re-entered.
  ///
  /// [span ID]: super::span::Id
  ///
  /// # Errors
  ///
  /// Returns an error if the subscriber cannot process the span-exit
  /// notification.
  fn exit(&self, span: span::Id) -> SubscriberResult;

  /// Notifies the subscriber that a [span ID] has been cloned.
  ///
  /// This function is guaranteed to only be called with span IDs that were
  /// returned by this subscriber's `new_span` function.
  ///
  /// Note that the default implementation of this function this is just the
  /// identity function, passing through the identifier. However, it can be
  /// used in conjunction with [`try_close`] to track the number of handles
  /// capable of `enter`ing a span. When all the handles have been dropped
  /// (i.e., `try_close` has been called one more time than `clone_span` for a
  /// given ID), the subscriber may assume that the span will not be entered
  /// again. It is then free to deallocate storage for data associated with
  /// that span, write data from that span to IO, and so on.
  ///
  /// For more unsafe situations, however, if `id` is itself a pointer of some
  /// kind this can be used as a hook to "clone" the pointer, depending on
  /// what that means for the specified pointer.
  ///
  /// [span ID]: super::span::Id
  /// [`try_close`]: Subscriber::try_close
  ///
  /// # Errors
  ///
  /// Returns an error if the subscriber cannot clone its span handle state.
  fn clone_span(&self, id: span::Id) -> SubscriberResult<span::Id> {
    Ok(id)
  }

  /// Notifies the subscriber that a [span ID] has been dropped, and returns
  /// `true` if there are now 0 IDs that refer to that span.
  ///
  /// Higher-level libraries providing functionality for composing multiple
  /// subscriber implementations may use this return value to notify any
  /// "layered" subscribers that this subscriber considers the span closed.
  ///
  /// The default implementation of this method does nothing and returns
  /// `false`. This means that, unless the subscriber overrides the default
  /// implementation, close notifications will never be sent to any layered
  /// subscribers. Subscribers which track reference counts should implement
  /// this method.
  ///
  /// This function is guaranteed to only be called with span IDs that were
  /// returned by this subscriber's `new_span` function.
  ///
  /// It's guaranteed that if this function has been called once more than the
  /// number of times `clone_span` was called with the same `id`, then no more
  /// handles that can enter the span with that `id` exist. This means that it
  /// can be used in conjunction with [`clone_span`] to track the number of
  /// handles capable of `enter`ing a span. When all the handles have been
  /// dropped (i.e., `try_close` has been called one more time than
  /// `clone_span` for a given ID), the subscriber may assume that the span
  /// will not be entered again, and should return `true`. It is then free to
  /// deallocate storage for data associated with that span, write data from
  /// that span to IO, and so on.
  ///
  /// **Note**: since this function is called when spans are dropped,
  /// implementations should ensure that they are unwind-safe. Panicking from
  /// inside of a `try_close` function may cause a double panic, if the span
  /// was dropped due to a thread unwinding.
  ///
  /// [span ID]: super::span::Id
  /// [`clone_span`]: Subscriber::clone_span
  ///
  /// # Errors
  ///
  /// Returns an error if the subscriber cannot update its span-close state.
  fn try_close(&self, _id: span::Id) -> SubscriberResult<bool> {
    Ok(false)
  }

  /// Returns a type representing this subscriber's view of the current span.
  ///
  /// If subscribers track a current span, they should override this function
  /// to return [`Current::new`] if the thread from which this method is
  /// called is inside a span, or [`Current::none`] if the thread is not
  /// inside a span.
  ///
  /// By default, this returns a value indicating that the subscriber
  /// does **not** track what span is current. If the subscriber does not
  /// implement a current span, it should not override this method.
  ///
  /// [`Current::new`]: super::span::Current#tymethod.new
  /// [`Current::none`]: super::span::Current#tymethod.none
  ///
  /// # Errors
  ///
  /// Returns an error if the subscriber tracks current-span state but cannot
  /// query it.
  fn current_span(&self) -> SubscriberResult<span::Current> {
    Ok(span::Current::unknown())
  }

  // === Downcasting methods ================================================

  /// If `self` is the same type as the provided `TypeId`, or contains a
  /// component with that `TypeId`, returns that value as `dyn Any`.
  ///
  /// This method is the object-safe implementation hook used by
  /// [`downcast_ref`]. Subscriber implementations that compose multiple
  /// subscribers may override this to expose safe references to contained
  /// components.
  ///
  /// [`downcast_ref`]: #method.downcast_ref
  #[doc(hidden)]
  fn downcast_ref_by_id(&self, id: TypeId) -> Option<&dyn Any> {
    let this = self.as_any();
    (this.type_id() == id).then_some(this)
  }
}

/// Implements the `is` / `downcast_ref` inherent downcasting methods for a
/// [`Subscriber`] trait-object type.
///
/// Every auto-trait combination of `dyn Subscriber` exposes the same pair of
/// methods; generating them from one macro keeps the four implementations
/// identical.
macro_rules! impl_downcast_inherent {
  ($subscriber:ty) => {
    impl $subscriber {
      /// Returns `true` if this [`Subscriber`] is the same type as `T`.
      #[allow(
        clippy::single_call_fn,
        reason = "public downcasting predicate mirrors the Subscriber trait-object API"
      )]
      #[must_use]
      pub fn is<T: Any>(&self) -> bool {
        self.downcast_ref::<T>().is_some()
      }

      /// Returns some reference to this [`Subscriber`] value if it is of type
      /// `T`, or `None` if it isn't.
      #[allow(
        clippy::single_call_fn,
        reason = "public downcasting accessor mirrors the Subscriber trait-object API"
      )]
      #[must_use]
      pub fn downcast_ref<T: Any>(&self) -> Option<&T> {
        self.downcast_ref_by_id(TypeId::of::<T>())?.downcast_ref::<T>()
      }
    }
  };
}

impl_downcast_inherent!(dyn Subscriber);
impl_downcast_inherent!(dyn Subscriber + Send);
impl_downcast_inherent!(dyn Subscriber + Sync);
impl_downcast_inherent!(dyn Subscriber + Send + Sync);

/// Indicates a [`Subscriber`]'s interest in a particular callsite.
///
/// `Subscriber`s return an `Interest` from their [`register_callsite`] methods
/// in order to determine whether that span should be enabled or disabled.
///
/// [`Subscriber`]: super::Subscriber
/// [`register_callsite`]: super::Subscriber::register_callsite
#[derive(Copy, Clone, Debug)]
pub struct Interest(InterestKind);

/// Encodes the three possible callsite-interest states.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum InterestKind {
  /// The subscriber is never interested in this callsite.
  Never     = 0,
  /// The subscriber must be asked dynamically for this callsite.
  Sometimes = 1,
  /// The subscriber is always interested in this callsite.
  Always    = 2,
}

impl Interest {
  /// Returns an `Interest` indicating that the subscriber is never interested
  /// in being notified about a callsite.
  ///
  /// If all active subscribers are `never()` interested in a callsite, it will
  /// be completely disabled unless a new subscriber becomes active.
  #[inline]
  #[must_use]
  pub const fn never() -> Self {
    Self(InterestKind::Never)
  }

  /// Returns an `Interest` indicating the subscriber is sometimes interested
  /// in being notified about a callsite.
  ///
  /// If all active subscribers are `sometimes` or `never` interested in a
  /// callsite, the currently active subscriber will be asked to filter that
  /// callsite every time it creates a span. This will be the case until a new
  /// subscriber expresses that it is `always` interested in the callsite.
  #[inline]
  #[must_use]
  pub const fn sometimes() -> Self {
    Self(InterestKind::Sometimes)
  }

  /// Returns an `Interest` indicating the subscriber is always interested in
  /// being notified about a callsite.
  ///
  /// If any subscriber expresses that it is `always()` interested in a given
  /// callsite, then the callsite will always be enabled.
  #[inline]
  #[must_use]
  pub const fn always() -> Self {
    Self(InterestKind::Always)
  }

  /// Returns `true` if the subscriber is never interested in being notified
  /// about this callsite.
  #[inline]
  #[must_use]
  pub const fn is_never(self) -> bool {
    matches!(self.0, InterestKind::Never)
  }

  /// Returns `true` if the subscriber is sometimes interested in being notified
  /// about this callsite.
  #[inline]
  #[must_use]
  pub const fn is_sometimes(self) -> bool {
    matches!(self.0, InterestKind::Sometimes)
  }

  /// Returns `true` if the subscriber is always interested in being notified
  /// about this callsite.
  #[inline]
  #[must_use]
  pub const fn is_always(self) -> bool {
    matches!(self.0, InterestKind::Always)
  }

  /// Returns the common interest between these two Interests.
  ///
  /// If both interests are the same, this propagates that interest.
  /// Otherwise, if they differ, the result must always be
  /// `Interest::sometimes` --- if the two subscribers differ in opinion, we
  /// will have to ask the current subscriber what it thinks, no matter what.
  pub(crate) fn and(self, rhs: Self) -> Self {
    if self.0 == rhs.0 { self } else { Self::sometimes() }
  }
}

/// A no-op [`Subscriber`].
///
/// [`NoSubscriber`] implements the [`Subscriber`] trait by never being enabled,
/// never being interested in any callsite, and dropping all spans and events.
#[derive(Copy, Clone, Debug, Default)]
pub struct NoSubscriber(());

impl Subscriber for NoSubscriber {
  #[inline]
  fn register_callsite(&self, _: &'static Metadata<'static>) -> SubscriberResult<Interest> {
    Ok(Interest::never())
  }

  fn new_span(&self, _: &span::Attributes<'_>) -> SubscriberResult<span::Id> {
    Ok(span::Id::from_non_zero_u64(NonZeroU64::MIN))
  }

  fn event(&self, _event: &Event<'_>) -> SubscriberResult {
    Ok(())
  }

  fn record(&self, _span: span::Id, _values: &span::Record<'_>) -> SubscriberResult {
    Ok(())
  }

  fn record_follows_from(&self, _span: span::Id, _follows: span::Id) -> SubscriberResult {
    Ok(())
  }

  #[inline]
  fn enabled(&self, _metadata: &Metadata<'_>) -> SubscriberResult<bool> {
    Ok(false)
  }

  fn enter(&self, _span: span::Id) -> SubscriberResult {
    Ok(())
  }

  fn exit(&self, _span: span::Id) -> SubscriberResult {
    Ok(())
  }
}

impl NoSubscriber {
  /// Returns a new `NoSubscriber`.
  #[allow(
    clippy::single_call_fn,
    reason = "public no-op subscriber constructor remains part of the subscriber API"
  )]
  #[must_use]
  pub const fn new() -> Self {
    Self(())
  }
}

/// Implements [`Subscriber`] for a smart-pointer type by forwarding every
/// trait method to the pointed-to subscriber.
///
/// `Box<S>` and `Arc<S>` forward identically; generating both impls from one
/// macro keeps the two implementations in lockstep.
macro_rules! impl_subscriber_forwarding {
  ($pointer:ident) => {
    impl<S> Subscriber for $pointer<S>
    where
      S: Subscriber + ?Sized,
    {
      #[inline]
      fn on_register_dispatch(&self, subscriber: &Dispatch) -> SubscriberResult {
        self.as_ref().on_register_dispatch(subscriber)
      }

      #[inline]
      fn register_callsite(&self, metadata: &'static Metadata<'static>) -> SubscriberResult<Interest> {
        self.as_ref().register_callsite(metadata)
      }

      #[inline]
      fn enabled(&self, metadata: &Metadata<'_>) -> SubscriberResult<bool> {
        self.as_ref().enabled(metadata)
      }

      #[inline]
      fn max_level_hint(&self) -> Option<LevelFilter> {
        self.as_ref().max_level_hint()
      }

      #[inline]
      fn new_span(&self, span: &span::Attributes<'_>) -> SubscriberResult<span::Id> {
        self.as_ref().new_span(span)
      }

      #[inline]
      fn record(&self, span: span::Id, values: &span::Record<'_>) -> SubscriberResult {
        self.as_ref().record(span, values)
      }

      #[inline]
      fn record_follows_from(&self, span: span::Id, follows: span::Id) -> SubscriberResult {
        self.as_ref().record_follows_from(span, follows)
      }

      #[inline]
      fn event_enabled(&self, event: &Event<'_>) -> SubscriberResult<bool> {
        self.as_ref().event_enabled(event)
      }

      #[inline]
      fn event(&self, event: &Event<'_>) -> SubscriberResult {
        self.as_ref().event(event)
      }

      #[inline]
      fn enter(&self, span: span::Id) -> SubscriberResult {
        self.as_ref().enter(span)
      }

      #[inline]
      fn exit(&self, span: span::Id) -> SubscriberResult {
        self.as_ref().exit(span)
      }

      #[inline]
      fn clone_span(&self, id: span::Id) -> SubscriberResult<span::Id> {
        self.as_ref().clone_span(id)
      }

      #[inline]
      fn try_close(&self, id: span::Id) -> SubscriberResult<bool> {
        self.as_ref().try_close(id)
      }

      #[inline]
      fn current_span(&self) -> SubscriberResult<span::Current> {
        self.as_ref().current_span()
      }

      #[inline]
      fn downcast_ref_by_id(&self, id: TypeId) -> Option<&dyn Any> {
        let this = self.as_any();
        if this.type_id() == id {
          return Some(this);
        }

        self.as_ref().downcast_ref_by_id(id)
      }
    }
  };
}

impl_subscriber_forwarding!(Box);
impl_subscriber_forwarding!(Arc);

#[cfg(test)]
mod tests {
  use core::num::NonZeroU64;
  use core::sync::atomic::AtomicUsize;
  use core::sync::atomic::Ordering;

  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// A boolean expectation failed.
    #[error(transparent)]
    Condition(#[from] strict_test_support::ConditionFailure),
    /// Retains the native subscriber failure.
    #[error(transparent)]
    Subscriber(#[from] strict_test_support::ResultFailure<SubscriberError>),
    /// Retains the native idcomparison failure.
    #[error(transparent)]
    IdComparison(#[from] strict_test_support::ComparisonFailure<u64, u64>),
    /// Retains the native countcomparison failure.
    #[error(transparent)]
    CountComparison(#[from] strict_test_support::ComparisonFailure<usize, usize>),
  }

  use strict_test_support::ensure;
  use strict_test_support::ensure_eq;
  use strict_test_support::ensure_ok;

  use super::*;
  use crate::callsite::Callsite;
  use crate::field::FieldSet;
  use crate::metadata::Kind;
  use crate::metadata::Level;
  use crate::metadata::SourceLocation;

  struct TestCallsite;

  static TEST_CALLSITE: TestCallsite = TestCallsite;
  static TEST_META: Metadata<'static> = Metadata::new(
    "subscriber_test",
    "subscriber_target",
    Level::INFO,
    &SourceLocation::empty(),
    &FieldSet::new(&[], crate::identify_callsite!(&TEST_CALLSITE)),
    Kind::EVENT,
  );

  impl Callsite for TestCallsite {
    fn set_interest(&self, _: Interest) {}

    fn metadata(&self) -> &Metadata<'_> {
      &TEST_META
    }
  }

  #[derive(Debug, Default)]
  struct CountingSubscriber {
    register_callsite: AtomicUsize,
    enabled:           AtomicUsize,
    new_span:          AtomicUsize,
    record:            AtomicUsize,
    follows:           AtomicUsize,
    event:             AtomicUsize,
    enter:             AtomicUsize,
    exit:              AtomicUsize,
  }

  impl CountingSubscriber {
    fn increment(counter: &AtomicUsize) {
      let _previous = counter.fetch_add(1, Ordering::Relaxed);
    }
  }

  impl Subscriber for CountingSubscriber {
    fn register_callsite(&self, _: &'static Metadata<'static>) -> SubscriberResult<Interest> {
      Self::increment(&self.register_callsite);
      Ok(Interest::always())
    }

    fn enabled(&self, _: &Metadata<'_>) -> SubscriberResult<bool> {
      Self::increment(&self.enabled);
      Ok(true)
    }

    fn new_span(&self, _: &span::Attributes<'_>) -> SubscriberResult<span::Id> {
      Self::increment(&self.new_span);
      Ok(span::Id::from_non_zero_u64(NonZeroU64::MIN))
    }

    fn record(&self, _: span::Id, _: &span::Record<'_>) -> SubscriberResult {
      Self::increment(&self.record);
      Ok(())
    }

    fn record_follows_from(&self, _: span::Id, _: span::Id) -> SubscriberResult {
      Self::increment(&self.follows);
      Ok(())
    }

    fn event(&self, _: &Event<'_>) -> SubscriberResult {
      Self::increment(&self.event);
      Ok(())
    }

    fn enter(&self, _: span::Id) -> SubscriberResult {
      Self::increment(&self.enter);
      Ok(())
    }

    fn exit(&self, _: span::Id) -> SubscriberResult {
      Self::increment(&self.exit);
      Ok(())
    }
  }

  fn exercise_forwarded_hooks(subscriber: &impl Subscriber) -> Result<(), TestError> {
    let valueset = TEST_META.fields().value_set(&[]);
    let attrs = span::Attributes::new(&TEST_META, &valueset);
    let event = Event::new(&TEST_META, &valueset);
    let record = span::Record::new(&valueset);
    let id = span::Id::from_non_zero_u64(NonZeroU64::MIN);

    ensure(
      ensure_ok(subscriber.register_callsite(&TEST_META), "register_callsite should succeed")?.is_always(),
      "register_callsite forwards returned interest",
    )
    .map(drop)?;
    let enabled = ensure_ok(subscriber.enabled(&TEST_META), "enabled should succeed")?;
    ensure(enabled, "enabled forwards the subscriber's result").map(drop)?;
    let new_span = ensure_ok(subscriber.new_span(&attrs), "new_span should succeed")?;
    ensure_eq(new_span.into_u64(), 1_u64, "new_span forwards the subscriber's span id").map(drop)?;
    ensure_ok(subscriber.record(id, &record), "record should succeed")?;
    ensure_ok(subscriber.record_follows_from(id, id), "record_follows_from should succeed")?;
    ensure_ok(subscriber.event(&event), "event should succeed")?;
    ensure_ok(subscriber.enter(id), "enter should succeed")?;
    ensure_ok(subscriber.exit(id), "exit should succeed").map_err(TestError::from)
  }

  fn ensure_forwarded_once(subscriber: &CountingSubscriber) -> Result<(), TestError> {
    ensure_eq(
      subscriber.register_callsite.load(Ordering::Relaxed),
      1_usize,
      "register_callsite count",
    )
    .map(drop)?;
    ensure_eq(subscriber.enabled.load(Ordering::Relaxed), 1_usize, "enabled count").map(drop)?;
    ensure_eq(subscriber.new_span.load(Ordering::Relaxed), 1_usize, "new_span count").map(drop)?;
    ensure_eq(subscriber.record.load(Ordering::Relaxed), 1_usize, "record count").map(drop)?;
    ensure_eq(subscriber.follows.load(Ordering::Relaxed), 1_usize, "record_follows_from count").map(drop)?;
    ensure_eq(subscriber.event.load(Ordering::Relaxed), 1_usize, "event count").map(drop)?;
    ensure_eq(subscriber.enter.load(Ordering::Relaxed), 1_usize, "enter count").map(drop)?;
    ensure_eq(subscriber.exit.load(Ordering::Relaxed), 1_usize, "exit count")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn boxed_subscriber_forwarding_calls_each_hook() -> Result<(), TestError> {
    let subscriber = Box::new(CountingSubscriber::default());

    exercise_forwarded_hooks(&subscriber)?;

    ensure_forwarded_once(&subscriber)
  }

  #[test]
  fn arc_subscriber_forwarding_calls_each_hook() -> Result<(), TestError> {
    let subscriber = Arc::new(CountingSubscriber::default());

    exercise_forwarded_hooks(&subscriber)?;

    ensure_forwarded_once(&subscriber)
  }

  #[test]
  fn dyn_subscriber_downcast_ref_matches_registered_type() -> Result<(), TestError> {
    let subscriber = CountingSubscriber::default();
    let erased: &dyn Subscriber = &subscriber;

    ensure(
      erased.downcast_ref::<CountingSubscriber>().is_some(),
      "trait object downcasts to its concrete subscriber type",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn dyn_subscriber_downcast_ref_rejects_unrelated_type() -> Result<(), TestError> {
    let subscriber = CountingSubscriber::default();
    let erased: &dyn Subscriber = &subscriber;

    ensure(
      erased.downcast_ref::<NoSubscriber>().is_none(),
      "trait object rejects unrelated subscriber type",
    )
    .map(drop)
    .map_err(TestError::from)
  }
}
