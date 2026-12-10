use tracing_core::Subscriber;
use tracing_subscriber::layer::{Layer, Observer, SubscriberExt as _};

struct BothRoles;

impl<S: Subscriber> Layer<S> for BothRoles {}

impl<S: Subscriber> Observer<S> for BothRoles {}

fn main() {
    let _subscriber = tracing_subscriber::registry().with(BothRoles);
}
