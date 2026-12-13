use std::fs;
use std::path::Path;
use tokio::net::UnixListener;
use tokio_stream::wrappers::UnixListenerStream;
use tokio_stream::StreamExt;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let socket_path = "/dev/shm/runitrs.sock";
    if Path::new(socket_path).exists() {
        fs::remove_file(socket_path)?;
    }
    let listener = UnixListener::bind(socket_path)?;
    let mut incoming = UnixListenerStream::new(listener);
    while let Some(stream_result) = incoming.next().await {
        match stream_result {
            Ok(_stream) => {
                tokio::spawn(async move {
                    // todo: tangani koneksi di sini
                });
            }
            Err(e) => eprintln!("Koneksi gagal: {}", e),
        }
    }
    Ok(())
}
