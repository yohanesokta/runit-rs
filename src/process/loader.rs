use std::fs;
use walkdir::WalkDir;
use crate::{global::PROCESS_DATA, r#struct::config::Config};

pub fn load_service() -> Result<(), Box<dyn std::error::Error>> {
    let mut _data = PROCESS_DATA.lock().unwrap();
    for entry in WalkDir::new("./services/")
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
    {
        let path = entry.path();

        if !matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("yaml" | "yml"),
        ) || path.file_stem().and_then(|e| e.to_str()) == Some("example") {
            continue;
        }

        let content = fs::read_to_string(path)?;
        let config: Config = serde_yaml::from_str(&content)?;

        println!("{:#?}", config);
    }
    Ok(())
}