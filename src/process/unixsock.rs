use std::fs;
use std::path::Path;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixListener;
use tokio_stream::wrappers::UnixListenerStream;
use tokio_stream::StreamExt;

use crate::func::control::control_message;

#[tokio::main]
pub async fn unixsock() -> std::io::Result<()> {
    let socket_path = "/dev/shm/runitrs.sock";

    if Path::new(socket_path).exists() {
        fs::remove_file(socket_path)?;
    }

    let listener = UnixListener::bind(socket_path)?;
    let mut incoming = UnixListenerStream::new(listener);

    println!("runitrs listening on unix socket: {}", socket_path);

    while let Some(stream_result) = incoming.next().await {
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

    Ok(())
}