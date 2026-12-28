use tracing_subscriber::layer::{Layer, Observer, SubscriberExt};

struct BothRoles;

impl<S: SubscriberExt> Layer<S> for BothRoles {}

impl<S: SubscriberExt> Observer<S> for BothRoles {}

fn main() {
    let _subscriber = tracing_subscriber::registry().with(BothRoles);
}
