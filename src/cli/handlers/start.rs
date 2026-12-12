pub fn execute(units: Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    for unit in units {
        println!("Starting service: {unit}");
    }
    Ok(())
}