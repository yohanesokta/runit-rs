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
    println!("runitrs listing in unix socket: {}",socket_path);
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

                                println!("Received: {}", message);
                                // todo:
                                // control message harus check status dan fail dan response dengan benar!
                                control_message(message.to_string()).expect("failed to call control the message");
                                let response = r#"{"status":"success","message":"Command received"}"#;
                                if let Err(e) = stream.write_all(response.as_bytes()).await {
                                    eprintln!("Write error: {}", e);
                                    break;
                                }
                            }
                            Err(e) => {
                                eprintln!("Read error: {}", e);
                                break;
                            }
                        }
                    }

                });
            }
            Err(e) => eprintln!("Koneksi gagal: {}", e),
        }
    }
    Ok(())
}
