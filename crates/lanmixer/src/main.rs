//! lanmixer command-line entry point.

#![forbid(unsafe_code)]
#![warn(clippy::unwrap_used)]

use std::process::ExitCode;

use clap::Parser;
use lanmixer::config::{Cli, run};

fn main() -> ExitCode {
    // clap exits with code 2 on usage errors, as SPEC §3.1 requires.
    let cli = Cli::parse();
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();
    run(cli)
}
