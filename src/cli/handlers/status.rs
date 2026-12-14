use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader};

use json::object;
use crate::cli::ipc_call::socket_ipc;

fn read_last_lines(path: &str, count: usize) -> std::io::Result<Vec<String>> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let mut ring = VecDeque::with_capacity(count);
    for line in reader.lines() {
        let line = line?;
        if ring.len() == count {
            ring.pop_front();
        }
        ring.push_back(line);
    }
    Ok(ring.into_iter().collect())
}

pub fn execute(units: Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    for unit in units {
            let data = object! {
                task : "status",
                service : unit
            };
            let data_string = data.dump();
            let result =  socket_ipc(data_string.as_bytes());
            match result {
                Ok(response) => {
                    println!("{}", response.message);
                    if let Some(log_path) = response.log_path {
                        match read_last_lines(&log_path, 5) {
                            Ok(lines) if !lines.is_empty() => {
                                println!();
                                for line in lines {
                                    println!("\x1b[2m  {}\x1b[0m", line);
                                }
                            }
                            Ok(_) => {
                                println!("\n\x1b[2m  (log empty)\x1b[0m");
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                                println!("\n\x1b[2m  (no logs yet)\x1b[0m");
                            }
                            Err(e) => {
                                println!("\n\x1b[31m  (failed to read log {}: {})\x1b[0m", log_path, e);
                            }
                        }
                    }
                }
                Err(error) => {
                    eprintln!("\x1b[1;31merror:\x1b[0m {}", error);
                }
            }
        }
    Ok(())
}