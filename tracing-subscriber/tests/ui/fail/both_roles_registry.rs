use tracing_subscriber::Registry;
use tracing_subscriber::layer::{Layer, Observer, SubscriberExt as _};

struct RegistryHook;

impl Layer<Registry> for RegistryHook {}

impl Observer<Registry> for RegistryHook {}

fn main() {
    let _subscriber = Registry::default().with(RegistryHook);
}
