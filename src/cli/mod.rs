pub mod commands;
pub mod ipc_call;
pub mod handlers;

use clap::Parser;

pub use commands::Commands;

#[derive(Parser)]
#[command(
    name = "runitrs",
    version = "1.0",
    about = "Like runit/systemd tapi bukan soal dia",
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

pub fn execute(command: Commands) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        Commands::Start { units } => handlers::start::execute(units),
        Commands::Stop { units } => handlers::stop::execute(units),
        Commands::Restart { units } => handlers::restart::execute(units),
        Commands::Reload { units } => handlers::reload::execute(units),
        Commands::Status { units } => handlers::status::execute(units),
        Commands::List => handlers::list::execute(),
    }
}
