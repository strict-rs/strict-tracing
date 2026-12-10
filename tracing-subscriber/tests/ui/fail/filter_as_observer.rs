use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::ObserverLayer;
use tracing_subscriber::Registry;

fn main() {
    let _layer = ObserverLayer::<LevelFilter, Registry>::new(LevelFilter::INFO);
}
