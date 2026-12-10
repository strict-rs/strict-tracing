use tracing_subscriber::layer::SubscriberExt as _;

struct NeitherRole;

fn main() {
    let _subscriber = tracing_subscriber::registry().with(NeitherRole);
}
