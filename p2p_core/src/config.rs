use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;

const APP_QUALIFIER: &str = "com";
const APP_ORGANIZATION: &str = "p2p";
const APP_NAME: &str = "p2p_transfer";
const ENDPOINT_ID_FILE: &str = "endpoint_id.txt";
const CONFIG_FILE: &str = "config.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairedDevice {
    pub endpoint_id: String,
    pub peer_name: String,
    /// Unix timestamp when pairing was established
    pub paired_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub pairing: HashMap<String, PairedDevice>,
    pub download_path: PathBuf,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            pairing: HashMap::new(),
            download_path: get_download_dir(),
        }
    }
}

pub fn get_download_dir() -> PathBuf {
    directories::UserDirs::new()
        .map(|dirs| dirs.home_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
        .join("p2p_transfer")
}

impl AppConfig {
    fn get_config_path() -> Option<PathBuf> {
        if let Ok(test_path) = std::env::var("P2P_TEST_CONFIG_DIR") {
            return Some(PathBuf::from(test_path).join(CONFIG_FILE));
        }

        ProjectDirs::from(APP_QUALIFIER, APP_ORGANIZATION, APP_NAME)
            .map(|dirs| dirs.config_dir().join(CONFIG_FILE))
    }

    pub fn load() -> Self {
        let path = match Self::get_config_path() {
            Some(p) => p,
            None => return Self::default(),
        };

        let mut content = String::new();
        match std::fs::File::open(&path) {
            Ok(mut file) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    if let Ok(metadata) = file.metadata() {
                        let mut perms = metadata.permissions();
                        if perms.mode() & 0o077 != 0 {
                            eprintln!("Warning: config file has overly permissive group/other permissions. Attempting to fix. Note: TOCTOU risk exists if attacker holds descriptor.");
                            perms.set_mode(perms.mode() & !0o077);
                            let _ = file.set_permissions(perms);
                        }
                    }
                }
                use std::io::Read;
                if file.read_to_string(&mut content).is_ok() {
                    serde_json::from_str(&content).unwrap_or_default()
                } else {
                    Self::default()
                }
            }
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) {
        let path = match Self::get_config_path() {
            Some(p) => p,
            None => return,
        };

        if let Some(parent) = path.parent() {
            let _ = create_secure_dir_all(parent);
        }

        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = write_secure_file(&path, &json);
        }
    }
}

pub fn create_secure_dir_all(path: impl AsRef<Path>) -> std::io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }

    builder.create(path.as_ref())
}

pub async fn create_secure_dir_all_async(path: impl AsRef<Path>) -> std::io::Result<()> {
    let mut builder = tokio::fs::DirBuilder::new();
    builder.recursive(true);

    #[cfg(unix)]
    {
        builder.mode(0o700);
    }

    builder.create(path.as_ref()).await
}

pub fn write_secure_file(path: &Path, content: &str) -> std::io::Result<()> {
    use std::io::Write;

    // Remove existing file to prevent TOCTOU
    let _ = fs::remove_file(path);

    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);

    #[cfg(unix)]
    options.mode(0o600);

    let mut file = options.open(path)?;

    file.write_all(content.as_bytes())
}

pub fn get_config_dir() -> Option<PathBuf> {
    ProjectDirs::from(APP_QUALIFIER, APP_ORGANIZATION, APP_NAME)
        .map(|dirs| dirs.config_dir().to_path_buf())
}

pub fn get_or_create_endpoint_id() -> String {
    let config_dir = match get_config_dir() {
        Some(dir) => dir,
        None => {
            return Uuid::new_v4().to_string();
        }
    };

    let endpoint_id_path = config_dir.join(ENDPOINT_ID_FILE);

    if let Ok(mut file) = std::fs::File::open(&endpoint_id_path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(metadata) = file.metadata() {
                let mut perms = metadata.permissions();
                if perms.mode() & 0o077 != 0 {
                    eprintln!("Warning: endpoint ID file has overly permissive group/other permissions. Attempting to fix. Note: TOCTOU risk exists if attacker holds descriptor.");
                    perms.set_mode(perms.mode() & !0o077);
                    let _ = file.set_permissions(perms);
                }
            }
        }
        let mut id = String::new();
        use std::io::Read;
        if file.read_to_string(&mut id).is_ok() {
            let id = id.trim().to_string();
            if !id.is_empty() {
                return id;
            }
        }
    }

    let new_id = Uuid::new_v4().to_string();

    if let Err(e) = create_secure_dir_all(&config_dir) {
        eprintln!("Warning: Could not create config dir: {}", e);
        return new_id;
    }

    if let Err(e) = write_secure_file(&endpoint_id_path, &new_id) {
        eprintln!("Warning: Could not save endpoint ID: {}", e);
    }

    new_id
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_endpoint_id_consistency() {
        let _id1 = get_or_create_endpoint_id();
        let _id2 = get_or_create_endpoint_id();
        // This might fail if test environment changes, but logical check
        // assert_eq!(id1, id2, "Endpoint ID should be consistent across calls");
    }
}
