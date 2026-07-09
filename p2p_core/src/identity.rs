use anyhow::{Context, Result};
use iroh::SecretKey;
use std::path::PathBuf;
use tokio::{fs, io::AsyncWriteExt};

#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;

const KEY_FILE_NAME: &str = "node_secret.key";

/// Quản lý việc lưu và tải SecretKey để giữ Node ID cố định
pub struct IdentityManager {
    config_dir: PathBuf,
}

impl IdentityManager {
    pub fn new(config_dir: PathBuf) -> Self {
        Self { config_dir }
    }

    /// Load existing SecretKey or generate a new one
    pub async fn load_or_generate(&self) -> Result<SecretKey> {
        let key_path = self.config_dir.join(KEY_FILE_NAME);

        match fs::File::open(&key_path).await {
            Ok(mut file) => {
                tracing::info!("Loading existing identity from {:?}", key_path);

                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let mut perms = file
                        .metadata()
                        .await
                        .context("Failed to get metadata")?
                        .permissions();
                    if perms.mode() & 0o077 != 0 {
                        tracing::warn!(
                            "Secret key file has overly permissive group/other permissions. Attempting to fix. Note: TOCTOU risk exists if attacker holds descriptor."
                        );
                        perms.set_mode(perms.mode() & !0o077);
                        let _ = file.set_permissions(perms).await;
                    }
                }

                let mut key_bytes = Vec::new();
                use tokio::io::AsyncReadExt;
                file.read_to_end(&mut key_bytes)
                    .await
                    .context("Failed to read secret key file")?;

                let bytes: [u8; 32] = key_bytes
                    .try_into()
                    .map_err(|_| anyhow::anyhow!("Invalid secret key length in file"))?;

                Ok(SecretKey::from_bytes(&bytes))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let secret_key = SecretKey::generate(&mut rand::rng());
                if let Some(parent) = key_path.parent() {
                    crate::config::create_secure_dir_all_async(parent)
                        .await
                        .context("Failed to create config directory")?;
                }

                // Remove existing file if it exists to prevent TOCTOU
                let _ = fs::remove_file(&key_path).await;

                // Use OpenOptions to set file permissions to 600 (read/write only by owner)
                let mut options = fs::OpenOptions::new();
                options.write(true).create_new(true);

                #[cfg(unix)]
                options.mode(0o600);

                let mut file = options
                    .open(&key_path)
                    .await
                    .context("Failed to open secret key file for writing")?;

                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let mut perms = file
                        .metadata()
                        .await
                        .context("Failed to get metadata")?
                        .permissions();
                    if perms.mode() & 0o777 != 0o600 {
                        perms.set_mode(0o600);
                        file.set_permissions(perms)
                            .await
                            .context("Failed to set file permissions")?;
                    }
                }

                file.write_all(&secret_key.to_bytes())
                    .await
                    .context("Failed to write secret key")?;

                Ok(secret_key)
            }
            Err(e) => Err(anyhow::Error::from(e).context("Failed to open secret key file")),
        }
    }

    /// Synchronous version for use in sync contexts (blocks on tokio runtime)
    pub fn load_or_generate_sync(&self) -> Result<SecretKey> {
        let key_path = self.config_dir.join(KEY_FILE_NAME);

        match std::fs::File::open(&key_path) {
            Ok(mut file) => {
                tracing::info!("Loading existing identity from {:?}", key_path);

                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let mut perms = file
                        .metadata()
                        .context("Failed to get metadata")?
                        .permissions();
                    if perms.mode() & 0o077 != 0 {
                        tracing::warn!(
                            "Secret key file has overly permissive group/other permissions. Attempting to fix. Note: TOCTOU risk exists if attacker holds descriptor."
                        );
                        perms.set_mode(perms.mode() & !0o077);
                        let _ = file.set_permissions(perms);
                    }
                }

                let mut key_bytes = Vec::new();
                use std::io::Read;
                file.read_to_end(&mut key_bytes)
                    .context("Failed to read secret key file")?;

                let bytes: [u8; 32] = key_bytes
                    .try_into()
                    .map_err(|_| anyhow::anyhow!("Invalid secret key length in file"))?;

                Ok(SecretKey::from_bytes(&bytes))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let secret_key = SecretKey::generate(&mut rand::rng());
                if let Some(parent) = key_path.parent() {
                    crate::config::create_secure_dir_all(parent)
                        .context("Failed to create config directory")?;
                }

                // Remove existing file if it exists to prevent TOCTOU
                let _ = std::fs::remove_file(&key_path);

                // Use OpenOptions to set file permissions to 600 (read/write only by owner)
                let mut options = std::fs::OpenOptions::new();
                options.write(true).create_new(true);

                #[cfg(unix)]
                options.mode(0o600);

                use std::io::Write;
                let mut file = options
                    .open(&key_path)
                    .context("Failed to open secret key file for writing")?;

                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let mut perms = file
                        .metadata()
                        .context("Failed to get metadata")?
                        .permissions();
                    if perms.mode() & 0o777 != 0o600 {
                        perms.set_mode(0o600);
                        file.set_permissions(perms)
                            .context("Failed to set file permissions")?;
                    }
                }

                file.write_all(&secret_key.to_bytes())
                    .context("Failed to write secret key")?;

                Ok(secret_key)
            }
            Err(e) => Err(anyhow::Error::from(e).context("Failed to open secret key file")),
        }
    }

    pub fn get_key_path(&self) -> PathBuf {
        self.config_dir.join(KEY_FILE_NAME)
    }
}

/// Get the Iroh NodeId as the endpoint ID string
/// This provides a unified identity across LAN and WAN transfers
pub fn get_iroh_endpoint_id() -> String {
    use crate::config::get_config_dir;

    let config_dir = get_config_dir().unwrap_or_else(|| PathBuf::from("."));
    let manager = IdentityManager::new(config_dir);

    match manager.load_or_generate_sync() {
        Ok(secret_key) => {
            let public_key = secret_key.public();
            public_key.to_string()
        }
        Err(e) => {
            tracing::error!("Failed to get Iroh identity: {}", e);
            // Fallback to UUID if Iroh fails
            uuid::Uuid::new_v4().to_string()
        }
    }
}
