use clap::Subcommand;

#[derive(Subcommand)]
pub enum Commands {
    /// Start one service or more
    Start {
        units: Vec<String>,
    },
    /// Stop one service or more
    Stop {
        units: Vec<String>,
    }
}