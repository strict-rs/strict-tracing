//! Exercise subscriber callbacks while a worker destroys its thread-local state.

use std::any::Any;
use std::cell::Cell;
use std::io;
use std::thread;

/// A worker failed before completing thread teardown.
#[derive(Debug, thiserror::Error)]
pub enum ThreadFailure {
  /// The operating system could not start the worker.
  #[error(transparent)]
  Spawn(#[from] io::Error),
  /// The worker could not initialize its thread-local destructor.
  #[error(transparent)]
  Access(#[from] thread::AccessError),
  /// The worker unwound with its original panic payload.
  #[error("worker panicked: {0:?}")]
  Panic(Box<dyn Any + Send>),
}

/// A callback registered before the subscriber initializes its worker state.
struct OnDrop(fn());

impl Drop for OnDrop {
  fn drop(&mut self) {
    (self.0)();
  }
}

/// Run `start` on a new thread and `exit` during thread-local destruction.
///
/// Destructors run in reverse order of initialization. Registering `exit` first
/// leaves it available after the subscriber's own buffers have been destroyed.
///
/// # Errors
///
/// Returns the native thread creation, local access, or join failure.
pub fn run(start: fn(), exit: fn()) -> Result<(), ThreadFailure> {
  thread_local! {
    static CALLBACK: Cell<Option<OnDrop>> = const { Cell::new(None) };
  }
  let worker = thread::Builder::new().spawn(move || {
    CALLBACK.try_with(|slot| slot.set(Some(OnDrop(exit))))?;
    start();
    Ok(())
  })?;
  worker.join().map_err(ThreadFailure::Panic)?
}
