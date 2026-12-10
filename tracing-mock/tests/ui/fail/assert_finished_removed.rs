use tracing_mock::{expect, subscriber};

fn main() {
    let (_subscriber, handle) = subscriber::mock()
        .event(expect::event())
        .run_with_handle();

    handle.assert_finished();
}
