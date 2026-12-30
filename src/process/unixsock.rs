use std::fs;
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixListener;
use tokio::signal::unix::{signal, SignalKind};
use tokio_stream::wrappers::UnixListenerStream;
use tokio_stream::StreamExt;

use crate::func::control::control_message;
use crate::global::{PROCESS_DATA, socket_path};

const SUPERVISOR_TICK_INTERVAL: Duration = Duration::from_millis(250);

/// Run `tick()` on all managed services, then reap any remaining orphaned
/// child processes without stealing exit statuses from `ProcessManager`.
pub fn supervise_and_reap() {
    let Ok(mut data) = PROCESS_DATA.try_lock() else {
        return;
    };

    for (name, process) in data.iter_mut() {
        if let Err(e) = process.tick() {
            eprintln!("Supervisor tick error for {}: {}", name, e);
        }
    }

    #[cfg(unix)]
    loop {
        let mut status: libc::c_int = 0;
        let pid = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
        if pid > 0 {
            let pid_u32 = pid as u32;
            for process in data.values_mut() {
                if process.id() == Some(pid_u32) {
                    process.handle_reaped_status(status);
                    break;
                }
            }
        } else if pid == -1 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            break;
        } else {
            break;
        }
    }
}

async fn shutdown_all_services() {
    let processes = {
        let mut data = PROCESS_DATA.lock().unwrap();
        std::mem::take(&mut *data)
    };

    let mut handles = Vec::with_capacity(processes.len());
    for (name, mut process) in processes {
        handles.push(tokio::task::spawn_blocking(move || {
            if let Err(e) = process.stop() {
                eprintln!("[\x1b[1;31mFAIL\x1b[0m] Failed to stop {}: {}", name, e);
            } else {
                println!("[\x1b[1;32mOK\x1b[0m]   Stopped {}", name);
            }
        }));
    }

    for handle in handles {
        if let Err(e) = handle.await {
            eprintln!("Shutdown task join error: {}", e);
        }
    }
}

#[tokio::main]
pub async fn unixsock() -> std::io::Result<()> {
    let sock_path = socket_path();
    if Path::new(&sock_path).exists() {
        fs::remove_file(&sock_path)?;
    }

    let listener = UnixListener::bind(&sock_path)?;
    let mut incoming = UnixListenerStream::new(listener);

    let mut sigterm = signal(SignalKind::terminate())?;
    let mut sigint = signal(SignalKind::interrupt())?;
    let mut sigchld = signal(SignalKind::child())?;
    #[cfg(target_os = "linux")]
    let mut sigrtmin3 = signal(SignalKind::from_raw(libc::SIGRTMIN() + 3))?;
    let mut supervisor_interval = tokio::time::interval(SUPERVISOR_TICK_INTERVAL);
    supervisor_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    println!("[\x1b[1;32mOK\x1b[0m]   runitrsd listening on {}", sock_path);

    loop {
        #[cfg(target_os = "linux")]
        let sigrt_fut = sigrtmin3.recv();
        #[cfg(not(target_os = "linux"))]
        let sigrt_fut = std::future::pending::<Option<()>>();

        tokio::select! {
            maybe_stream = incoming.next() => {
                let Some(stream_result) = maybe_stream else {
                    break;
                };
                match stream_result {
                    Ok(mut stream) => {
                        tokio::spawn(async move {
                            let mut buffer = [0u8; 4096];

                            loop {
                                match stream.read(&mut buffer).await {
                                    Ok(0) => break,

                                    Ok(n) => {
                                        let message = String::from_utf8_lossy(&buffer[..n]);

                                        let response = match control_message(message.to_string()) {
                                            Ok(res) => {
                                                json::object! {
                                                    status: res.status,
                                                    message: res.message,
                                                    log_path: res.log_path
                                                }.dump()
                                            }

                                            Err(e) => {
                                                eprintln!("Control error: {}", e);

                                                json::object! {
                                                    status: false,
                                                    message: e.to_string(),
                                                    log_path: json::Null
                                                }.dump()
                                            }
                                        };

                                        if let Err(e) = stream.write_all(response.as_bytes()).await {
                                            eprintln!("Write error: {}", e);
                                            break;
                                        }

                                        break;
                                    }

                                    Err(e) => {
                                        eprintln!("Read error: {}", e);
                                        break;
                                    }
                                }
                            }
                        });
                    }

                    Err(e) => eprintln!("Connection failed: {}", e),
                }
            }
            _ = supervisor_interval.tick() => {
                supervise_and_reap();
            }
            _ = sigchld.recv() => {
                supervise_and_reap();
            }
            _ = sigterm.recv() => {
                println!("Received SIGTERM, shutting down...");
                break;
            }
            _ = sigint.recv() => {
                println!("Received SIGINT, shutting down...");
                break;
            }
            _ = sigrt_fut => {
                println!("Received SIGRTMIN+3, shutting down...");
                break;
            }
        }
    }

    shutdown_all_services().await;

    if Path::new(&sock_path).exists() {
        if let Err(e) = fs::remove_file(&sock_path) {
            eprintln!("Failed to remove socket {}: {}", sock_path, e);
        }
    }

    Ok(())
}