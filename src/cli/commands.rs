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
    },
    /// Restart one service or more
    Restart {
        units: Vec<String>,
    },
    /// Reload one service or more
    Reload {
        units: Vec<String>,
    },
    /// Check status service or more
    Status {
        units: Vec<String>,
    },
    /// List all services
    List,
}
