pub fn execute(units: Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    for unit in units {
        println!("Stopping service: {unit}");
    }

    Ok(())
}