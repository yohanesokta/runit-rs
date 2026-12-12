use clap::Parser;
use runit_rs::cli::{Cli, execute};

fn main() {
    let cli = Cli::parse();

    if let Err(error) = execute(cli.command) {
        eprintln!("Error: {error}");
        std::process::exit(1);
    }
}