use std::cell::Cell;
use test_log_support::Test;
use tracing::{Level, event};

#[test]
fn evaluate_fields_only_for_an_interested_destination() {
    let test = Test::with_filters(&[("accepted", log::LevelFilter::Trace)]);
    let count = Cell::new(0);
    let next = || {
        let value = count.get() + 1;
        count.set(value);
        value
    };

    event!(target: "rejected", Level::TRACE, field = next());
    test.assert_not_logged();
    assert_eq!(count.get(), 0);

    event!(target: "accepted", parent: None, Level::TRACE, field = next());
    test.assert_logged("field=1");
    assert_eq!(count.get(), 1);

    let subscriber = tracing::subscriber::NoSubscriber::default();
    let _guard = tracing::subscriber::set_default(subscriber);
    event!(target: "accepted", Level::TRACE, field = next());
    if cfg!(feature = "log-always") {
        test.assert_logged("field=2");
        assert_eq!(count.get(), 2);
    } else {
        test.assert_not_logged();
        assert_eq!(count.get(), 1);
    }
}
