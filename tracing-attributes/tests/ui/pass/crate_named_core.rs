//! This program verifies that `#[instrument]` compiles in a crate where `core` names another crate.
extern crate self as core;

#[tracing::instrument]
fn sync_fn() -> u8 {
    1
}

#[tracing::instrument(err(Debug), ret)]
fn sync_fn_with_events(input: u8) -> Result<u8, u8> {
    input.checked_mul(2).ok_or(input)
}

#[tracing::instrument]
async fn async_fn() -> u8 {
    1
}

#[tracing::instrument(err(Debug), ret)]
async fn async_fn_with_events(input: u8) -> Result<u8, u8> {
    input.checked_mul(2).ok_or(input)
}

fn main() {}
