pub const NAMES: [&str; 4] = ["dash-phase", "text-runs", "pattern-hatch", "damaged"];

pub fn generate(_name: &str) -> Option<Vec<u8>> {
    None
}

pub fn manifest_json(_name: &str, _bytes: &[u8]) -> String {
    String::new()
}

pub fn refusals(_bytes: &[u8]) -> Vec<(u32, String)> {
    Vec::new()
}
