use std::path::Path;

#[derive(Debug)]
pub struct StoreRow {
    pub label: String,
    pub version: String,
    pub commit: String,
    pub arch: String,
    pub wall_ms: f64,
    pub peak_rss_bytes: f64,
    pub output_bytes: f64,
    pub tool_version: Option<String>,
}

pub fn read(_suite_dir: &Path) -> Result<Vec<StoreRow>, String> {
    Err("not implemented".to_string())
}
