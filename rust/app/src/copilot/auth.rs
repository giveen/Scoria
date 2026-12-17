//! Original desktop/copilot.js acquire/createRuntime fingerprint.
use sha2::{Digest, Sha256};
use std::path::Path;

pub(super) fn signature(path: &Path, key: &str) -> String {
    let digest = if key.is_empty() {
        String::new()
    } else {
        Sha256::digest(key.as_bytes())[..8]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    };
    format!("{}\n{digest}", path.to_string_lossy())
}
