use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::crypto::{self, SecretKey};
use crate::model::VaultData;

const VAULT_FILENAME: &str = "vault.mnd";
const BLOBS_DIRNAME: &str = "blobs";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BootstrapConfig {
    data_dir: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationMode {
    /// Copy existing vault & blobs to new dir and switch.
    CopyToNew,
    /// Move existing vault & blobs to new dir and switch.
    MoveToNew,
    /// Just point to new dir (loads existing vault there or creates fresh one).
    SwitchOnly,
}

pub struct StorageEngine {
    bootstrap_path: PathBuf,
    data_dir: PathBuf,
}

impl StorageEngine {
    pub fn init() -> Result<Self, String> {
        let base_dir = default_config_dir();
        fs::create_dir_all(&base_dir)
            .map_err(|e| format!("无法创建配置目录 {}: {e}", base_dir.display()))?;

        let bootstrap_path = base_dir.join("bootstrap.json");
        let data_dir = if bootstrap_path.exists() {
            match fs::read_to_string(&bootstrap_path)
                .ok()
                .and_then(|s| serde_json::from_str::<BootstrapConfig>(&s).ok())
            {
                Some(cfg) if !cfg.data_dir.trim().is_empty() => PathBuf::from(cfg.data_dir),
                _ => base_dir.join("data"),
            }
        } else {
            let default_data = base_dir.join("data");
            let cfg = BootstrapConfig {
                data_dir: default_data.to_string_lossy().to_string(),
            };
            if let Ok(json) = serde_json::to_string_pretty(&cfg) {
                let _ = atomic_write(&bootstrap_path, json.as_bytes());
            }
            default_data
        };

        fs::create_dir_all(data_dir.join(BLOBS_DIRNAME))
            .map_err(|e| format!("无法创建数据目录 {}: {e}", data_dir.display()))?;

        Ok(Self {
            bootstrap_path,
            data_dir,
        })
    }

    #[cfg(test)]
    pub fn with_paths(bootstrap_path: PathBuf, data_dir: PathBuf) -> Result<Self, String> {
        fs::create_dir_all(data_dir.join(BLOBS_DIRNAME)).map_err(|e| e.to_string())?;
        Ok(Self {
            bootstrap_path,
            data_dir,
        })
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn vault_path(&self) -> PathBuf {
        self.data_dir.join(VAULT_FILENAME)
    }

    pub fn blob_path(&self, blob_id: &str) -> PathBuf {
        self.data_dir
            .join(BLOBS_DIRNAME)
            .join(format!("{blob_id}.mni"))
    }

    pub fn has_vault_at(dir: &Path) -> bool {
        dir.join(VAULT_FILENAME).exists()
    }

    pub fn load_vault(&self) -> Result<VaultData, String> {
        let path = self.vault_path();
        if !path.exists() {
            let fresh = VaultData::default();
            self.save_vault(&fresh)?;
            return Ok(fresh);
        }
        let encrypted = fs::read(&path)
            .map_err(|e| format!("读取数据文件失败 ({}): {e}", path.display()))?;
        let plain = crypto::decrypt_vault(&encrypted)?;
        serde_json::from_slice::<VaultData>(&plain)
            .map_err(|e| format!("解析数据文件失败: {e}"))
    }

    pub fn save_vault(&self, vault: &VaultData) -> Result<(), String> {
        fs::create_dir_all(self.data_dir.join(BLOBS_DIRNAME))
            .map_err(|e| format!("创建数据目录失败: {e}"))?;
        let json = serde_json::to_vec(vault).map_err(|e| format!("序列化失败: {e}"))?;
        let encrypted = crypto::encrypt_vault(&json)?;
        atomic_write(&self.vault_path(), &encrypted)
    }

    pub fn save_blob(
        &self,
        blob_id: &str,
        raw_bytes: &[u8],
        password_key: Option<&SecretKey>,
    ) -> Result<(), String> {
        fs::create_dir_all(self.data_dir.join(BLOBS_DIRNAME))
            .map_err(|e| format!("创建图片目录失败: {e}"))?;
        let encrypted = crypto::encrypt_blob(raw_bytes, password_key)?;
        atomic_write(&self.blob_path(blob_id), &encrypted)
    }

    pub fn load_blob(
        &self,
        blob_id: &str,
        password_key: Option<&SecretKey>,
    ) -> Result<Vec<u8>, String> {
        let path = self.blob_path(blob_id);
        let encrypted =
            fs::read(&path).map_err(|e| format!("读取图片失败 ({}): {e}", path.display()))?;
        crypto::decrypt_blob(&encrypted, password_key)
    }

    pub fn reencrypt_blob(
        &self,
        blob_id: &str,
        old_key: Option<&SecretKey>,
        new_key: Option<&SecretKey>,
    ) -> Result<(), String> {
        let raw = self.load_blob(blob_id, old_key)?;
        self.save_blob(blob_id, &raw, new_key)
    }

    pub fn delete_blob(&self, blob_id: &str) {
        let _ = fs::remove_file(self.blob_path(blob_id));
    }

    /// Remove any .mni blob files not referenced by any note in the vault.
    pub fn gc_orphan_blobs(&self, vault: &VaultData) {
        let mut live: HashSet<String> = HashSet::new();
        for note in &vault.notes {
            for id in note.all_blob_ids() {
                live.insert(format!("{id}.mni"));
            }
        }
        let blobs_dir = self.data_dir.join(BLOBS_DIRNAME);
        if let Ok(entries) = fs::read_dir(&blobs_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) == Some("mni") {
                    if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                        if !live.contains(name) {
                            let _ = fs::remove_file(&path);
                        }
                    }
                }
            }
        }
    }

    /// Change the custom storage directory, optionally copying or moving existing encrypted data.
    pub fn change_data_dir(
        &mut self,
        new_dir: PathBuf,
        mode: MigrationMode,
        current_vault: &VaultData,
    ) -> Result<VaultData, String> {
        if new_dir == self.data_dir {
            return Ok(current_vault.clone());
        }
        fs::create_dir_all(new_dir.join(BLOBS_DIRNAME))
            .map_err(|e| format!("无法访问目标目录 {}: {e}", new_dir.display()))?;

        // Test writability before modifying bootstrap config
        let probe = new_dir.join(".mininote_write_test");
        fs::write(&probe, b"ok").map_err(|e| format!("目标目录不可写: {e}"))?;
        let _ = fs::remove_file(&probe);

        let old_dir = self.data_dir.clone();

        match mode {
            MigrationMode::CopyToNew | MigrationMode::MoveToNew => {
                // Save latest vault first to ensure consistency
                self.save_vault(current_vault)?;

                // Copy vault.mnd
                let old_vault = old_dir.join(VAULT_FILENAME);
                let new_vault = new_dir.join(VAULT_FILENAME);
                if old_vault.exists() {
                    fs::copy(&old_vault, &new_vault)
                        .map_err(|e| format!("复制数据文件失败: {e}"))?;
                }

                // Copy all encrypted blobs
                let old_blobs = old_dir.join(BLOBS_DIRNAME);
                let new_blobs = new_dir.join(BLOBS_DIRNAME);
                if let Ok(entries) = fs::read_dir(&old_blobs) {
                    for entry in entries.flatten() {
                        let src = entry.path();
                        if src.is_file() {
                            if let Some(fname) = src.file_name() {
                                fs::copy(&src, new_blobs.join(fname))
                                    .map_err(|e| format!("复制加密图片失败: {e}"))?;
                            }
                        }
                    }
                }

                // Update bootstrap config
                self.persist_bootstrap(&new_dir)?;
                self.data_dir = new_dir;

                if mode == MigrationMode::MoveToNew {
                    let _ = fs::remove_file(&old_vault);
                    if let Ok(entries) = fs::read_dir(&old_blobs) {
                        for entry in entries.flatten() {
                            let _ = fs::remove_file(entry.path());
                        }
                    }
                }

                Ok(current_vault.clone())
            }
            MigrationMode::SwitchOnly => {
                self.persist_bootstrap(&new_dir)?;
                self.data_dir = new_dir;
                self.load_vault()
            }
        }
    }

    fn persist_bootstrap(&self, new_dir: &Path) -> Result<(), String> {
        if let Some(parent) = self.bootstrap_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建配置目录失败: {e}"))?;
        }
        let cfg = BootstrapConfig {
            data_dir: new_dir.to_string_lossy().to_string(),
        };
        let json = serde_json::to_string_pretty(&cfg).map_err(|e| e.to_string())?;
        atomic_write(&self.bootstrap_path, json.as_bytes())
    }
}

fn default_config_dir() -> PathBuf {
    // Support optional portable mode if `mininote.portable` sits next to MiniNote.exe
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            if exe_dir.join("mininote.portable").exists() {
                return exe_dir.join("MiniNoteConfig");
            }
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        return PathBuf::from(appdata).join("MiniNote");
    }
    PathBuf::from(".").join("MiniNoteData")
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes).map_err(|e| format!("写入临时文件失败 ({}): {e}", tmp.display()))?;
    // On Windows, fs::rename may fail if destination exists on older filesystems; remove backup safely.
    if fs::rename(&tmp, path).is_err() {
        let bak = path.with_extension("bak");
        let _ = fs::remove_file(&bak);
        if path.exists() {
            let _ = fs::rename(path, &bak);
        }
        if let Err(e) = fs::rename(&tmp, path) {
            if bak.exists() {
                let _ = fs::rename(&bak, path);
            }
            return Err(format!("替换数据文件失败 ({}): {e}", path.display()));
        }
        let _ = fs::remove_file(&bak);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn storage_roundtrip_and_migration() {
        let tmp_root = std::env::temp_dir().join(format!("mininote_test_{}", Uuid::new_v4()));
        let dir_a = tmp_root.join("dir_a");
        let dir_b = tmp_root.join("dir_b");
        let bootstrap = tmp_root.join("bootstrap.json");

        let mut engine = StorageEngine::with_paths(bootstrap, dir_a.clone()).unwrap();
        let vault = engine.load_vault().unwrap();
        assert!(!vault.notes.is_empty());

        engine.save_blob("img1", b"hello_img_bytes", None).unwrap();
        assert_eq!(engine.load_blob("img1", None).unwrap(), b"hello_img_bytes");

        let moved = engine
            .change_data_dir(dir_b.clone(), MigrationMode::MoveToNew, &vault)
            .unwrap();
        assert_eq!(moved.notes.len(), vault.notes.len());
        assert_eq!(engine.data_dir(), dir_b.as_path());
        assert_eq!(engine.load_blob("img1", None).unwrap(), b"hello_img_bytes");
        assert!(!dir_a.join(VAULT_FILENAME).exists());

        let _ = fs::remove_dir_all(&tmp_root);
    }
}
