use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Debug)]
pub struct SavedPairing {
    pub public_key: String,
    pub paired_at: DateTime<Utc>,
}

fn persistence_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".antigravity/bridge")
}

fn pairing_path() -> PathBuf {
    persistence_dir().join("pairing.json")
}

/// Load saved pairing from disk if it exists and hasn't expired.
/// The TTL for a saved pairing is 30 days.
pub fn load_pairing() -> Option<SavedPairing> {
    let path = pairing_path();
    if !path.exists() {
        return None;
    }

    let contents = match std::fs::read_to_string(&path) {
        Ok(c) => c,
        Err(_) => return None,
    };

    let pairing: SavedPairing = match serde_json::from_str(&contents) {
        Ok(p) => p,
        Err(_) => {
            tracing::warn!("Failed to parse saved pairing, ignoring.");
            return None;
        }
    };

    // Check expiration (30 days)
    let now = Utc::now();
    let duration = now.signed_duration_since(pairing.paired_at);
    if duration.num_days() > 30 {
        tracing::info!("Saved pairing has expired (older than 30 days). Clearing.");
        let _ = clear_pairing();
        return None;
    }

    Some(pairing)
}

/// Save the pairing to disk. Creates the directory if it doesn't exist.
pub fn save_pairing(pairing: &SavedPairing) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let dir = persistence_dir();
    if !dir.exists() {
        std::fs::create_dir_all(&dir)?;
    }

    let path = pairing_path();
    let contents = serde_json::to_string_pretty(pairing)?;
    std::fs::write(path, contents)?;
    Ok(())
}

/// Delete the pairing file (used with --clean-keys flag or when expired).
pub fn clear_pairing() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let path = pairing_path();
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}
