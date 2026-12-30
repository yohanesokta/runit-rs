use json::object;
use crate::cli::ipc_call::socket_ipc;

#[cfg(unix)]
fn terminal_width() -> Option<usize> {
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) };
    if rc == 0 && ws.ws_col > 0 {
        Some(ws.ws_col as usize)
    } else {
        None
    }
}

#[cfg(not(unix))]
fn terminal_width() -> Option<usize> {
    None
}

/// Truncate a single line containing ANSI CSI escape sequences to at most `max_cols`
/// visible characters so table rows do not wrap onto the next line.
pub fn truncate_ansi_line(line: &str, max_cols: usize) -> String {
    if max_cols == 0 {
        return String::new();
    }

    // Count visible characters first to avoid mutating lines that already fit.
    let mut visible = 0usize;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for seq_c in chars.by_ref() {
                if ('@'..='~').contains(&seq_c) {
                    break;
                }
            }
        } else {
            visible += 1;
        }
    }

    if visible <= max_cols {
        return line.to_string();
    }

    let keep = max_cols.saturating_sub(3);
    let mut out = String::with_capacity(line.len());
    let mut shown = 0usize;
    let mut has_ansi = false;
    let mut chars = line.chars().peekable();

    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            has_ansi = true;
            out.push(c);
            out.push(chars.next().unwrap());
            for seq_c in chars.by_ref() {
                out.push(seq_c);
                if ('@'..='~').contains(&seq_c) {
                    break;
                }
            }
        } else if shown < keep {
            out.push(c);
            shown += 1;
        } else {
            break;
        }
    }

    if max_cols >= 3 {
        out.push_str("...");
    }
    if has_ansi {
        out.push_str("\x1b[0m");
    }
    out
}

pub fn execute() -> Result<(), Box<dyn std::error::Error>> {
    let data = object! {
        task: "list",
        service: ""
    };
    let data_string = data.dump();
    match socket_ipc(data_string.as_bytes()) {
        Ok(response) => {
            if let Some(width) = terminal_width() {
                for line in response.message.lines() {
                    println!("{}", truncate_ansi_line(line, width));
                }
            } else {
                println!("{}", response.message);
            }
        }
        Err(error) => {
            eprintln!("\x1b[1;31merror:\x1b[0m {}", error);
        }
    }
    Ok(())
}
