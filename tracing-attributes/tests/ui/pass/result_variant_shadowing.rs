//! This program verifies that `err` and `ret` compile in a module where `Ok` and `Err` are not `Result`'s variants.
//! The `anyhow` and `eyre` crates each export a function named `Ok`.

#[derive(Debug)]
struct Ok(u8);

#[derive(Debug)]
struct Err(u8);

#[tracing::instrument(err(Debug))]
fn err(input: u8) -> Result<Ok, Err> {
    if input == 0 { Result::Err(Err(input)) } else { Result::Ok(Ok(input)) }
}

#[tracing::instrument(err(Debug), ret)]
fn err_and_ret(input: u8) -> Result<Ok, Err> {
    if input == 0 { Result::Err(Err(input)) } else { Result::Ok(Ok(input)) }
}

#[tracing::instrument(err(Debug))]
async fn async_err(input: u8) -> Result<Ok, Err> {
    if input == 0 { Result::Err(Err(input)) } else { Result::Ok(Ok(input)) }
}

#[tracing::instrument(err(Debug), ret)]
async fn async_err_and_ret(input: u8) -> Result<Ok, Err> {
    if input == 0 { Result::Err(Err(input)) } else { Result::Ok(Ok(input)) }
}

fn main() {}
