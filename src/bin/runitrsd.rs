use runit_rs::process::{loader::load_service, unixsock::unixsock};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    load_service()?;
    unixsock()?;
    Ok(())
}