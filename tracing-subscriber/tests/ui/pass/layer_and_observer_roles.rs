use tracing_core::Subscriber;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::{Layer, Observer, SubscriberExt as _};

struct Records;

impl<S: Subscriber> Observer<S> for Records {}

struct Decides;

impl<S: Subscriber> Layer<S> for Decides {}

fn main() {
    let _subscriber = tracing_subscriber::registry()
        .with(Decides)
        .with(Records)
        .with(Some(Records))
        .with(vec![Records, Records])
        .with(Box::new(Records))
        .with(Some(vec![Records]))
        .with(Some(LevelFilter::INFO))
        .with(Records.and_then(Decides))
        .with(Decides.and_then(Records))
        .with(Records.with_filter(LevelFilter::INFO))
        .with(Records.boxed());
}
