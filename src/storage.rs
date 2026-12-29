use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::crypto::{self, SecretKey};
use crate::model::{AlarmConfig, ImageRef, Note, NoteProtection, VaultData};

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
    /// Merge current vault & blobs with target dir's vault & blobs, keeping both sides.
    MergeWithNew,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MergeSummary {
    pub added_notes: usize,
    pub conflict_copies: usize,
    pub deduped_notes: usize,
    pub added_categories: usize,
    pub merged_categories: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BlobCopyOp {
    TargetToTarget {
        from_id: String,
        to_id: String,
    },
    SourceToTarget {
        from_id: String,
        to_id: String,
        overwrite_if_different: bool,
    },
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

    /// Change the custom storage directory, optionally copying, moving, or merging existing encrypted data.
    pub fn change_data_dir(
        &mut self,
        new_dir: PathBuf,
        mode: MigrationMode,
        current_vault: &VaultData,
    ) -> Result<(VaultData, Option<MergeSummary>), String> {
        if new_dir == self.data_dir {
            return Ok((current_vault.clone(), None));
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

                Ok((current_vault.clone(), None))
            }
            MigrationMode::SwitchOnly => {
                self.persist_bootstrap(&new_dir)?;
                self.data_dir = new_dir;
                Ok((self.load_vault()?, None))
            }
            MigrationMode::MergeWithNew => {
                let target_vault_path = new_dir.join(VAULT_FILENAME);
                if !target_vault_path.exists() {
                    return self.change_data_dir(new_dir, MigrationMode::CopyToNew, current_vault);
                }

                // 1. Validate and decrypt target vault before touching anything.
                let target_vault = load_vault_at(&target_vault_path)?;

                // 2. Persist latest in-memory edits to old_dir so old_dir remains a complete snapshot.
                self.save_vault(current_vault)?;

                let old_blobs = old_dir.join(BLOBS_DIRNAME);
                let new_blobs = new_dir.join(BLOBS_DIRNAME);
                let source_blob_ids = list_blob_ids(&old_blobs);
                let target_blob_ids = list_blob_ids(&new_blobs);

                // 3. Merge in memory and verify encryption succeeds before modifying target files.
                let (merged_vault, copy_ops, summary) = merge_vaults(
                    current_vault,
                    &target_vault,
                    &source_blob_ids,
                    &target_blob_ids,
                );
                let json = serde_json::to_vec(&merged_vault)
                    .map_err(|e| format!("序列化合并数据失败: {e}"))?;
                let encrypted_merged = crypto::encrypt_vault(&json)?;

                // 4. Copy target->target renames first so subsequent source->target copies never clobber them.
                for op in &copy_ops {
                    if let BlobCopyOp::TargetToTarget { from_id, to_id } = op {
                        let src = new_blobs.join(format!("{from_id}.mni"));
                        let dst = new_blobs.join(format!("{to_id}.mni"));
                        fs::copy(&src, &dst)
                            .map_err(|e| format!("复制冲突图片副本失败: {e}"))?;
                    }
                }
                for op in &copy_ops {
                    if let BlobCopyOp::SourceToTarget {
                        from_id,
                        to_id,
                        overwrite_if_different,
                    } = op
                    {
                        let src = old_blobs.join(format!("{from_id}.mni"));
                        let dst = new_blobs.join(format!("{to_id}.mni"));
                        if *overwrite_if_different && dst.exists() && files_equal(&src, &dst) {
                            continue;
                        }
                        if dst.exists() && !*overwrite_if_different {
                            continue;
                        }
                        let bytes = fs::read(&src)
                            .map_err(|e| format!("读取源目录加密图片失败: {e}"))?;
                        atomic_write(&dst, &bytes)?;
                    }
                }

                // 5. Atomically write merged vault and switch bootstrap config (old_dir stays intact).
                atomic_write(&target_vault_path, &encrypted_merged)?;
                self.persist_bootstrap(&new_dir)?;
                self.data_dir = new_dir;

                Ok((merged_vault, Some(summary)))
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

fn load_vault_at(path: &Path) -> Result<VaultData, String> {
    let encrypted = fs::read(path)
        .map_err(|e| format!("读取数据文件失败 ({}): {e}", path.display()))?;
    let plain = crypto::decrypt_vault(&encrypted)?;
    serde_json::from_slice::<VaultData>(&plain)
        .map_err(|e| format!("解析数据文件失败: {e}"))
}

fn list_blob_ids(blobs_dir: &Path) -> HashSet<String> {
    let mut ids = HashSet::new();
    if let Ok(entries) = fs::read_dir(blobs_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && path.extension().and_then(|s| s.to_str()) == Some("mni") {
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    ids.insert(stem.to_string());
                }
            }
        }
    }
    ids
}

fn files_equal(a: &Path, b: &Path) -> bool {
    let Ok(ma) = fs::metadata(a) else {
        return false;
    };
    let Ok(mb) = fs::metadata(b) else {
        return false;
    };
    if ma.len() != mb.len() {
        return false;
    }
    match (fs::read(a), fs::read(b)) {
        (Ok(ba), Ok(bb)) => ba == bb,
        _ => false,
    }
}

fn allocate_unique_id(taken: &mut HashSet<String>, extra_a: &HashSet<String>, extra_b: &HashSet<String>) -> String {
    loop {
        let candidate = Uuid::new_v4().to_string();
        if !taken.contains(&candidate) && !extra_a.contains(&candidate) && !extra_b.contains(&candidate) {
            taken.insert(candidate.clone());
            return candidate;
        }
    }
}

fn alarm_equivalent(a: &Option<AlarmConfig>, b: &Option<AlarmConfig>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => {
            x.enabled == y.enabled
                && x.repeat == y.repeat
                && x.message == y.message
                && x.sound == y.sound
        }
        _ => false,
    }
}

fn images_equivalent(a: &[ImageRef], b: &[ImageRef]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .all(|(x, y)| x.id == y.id && x.width == y.width && x.height == y.height && x.ext == y.ext)
}

fn notes_equivalent(a: &Note, b: &Note) -> bool {
    if a.title != b.title
        || a.category_id != b.category_id
        || a.color != b.color
        || a.opacity != b.opacity
        || a.font_size != b.font_size
        || a.font_family != b.font_family
        || a.pinned != b.pinned
        || a.docked_right != b.docked_right
        || !alarm_equivalent(&a.alarm, &b.alarm)
    {
        return false;
    }
    match (&a.protection, &b.protection) {
        (
            NoteProtection::None {
                content: ca,
                rich_rtf: ra,
                images: ia,
            },
            NoteProtection::None {
                content: cb,
                rich_rtf: rb,
                images: ib,
            },
        ) => ca == cb && ra == rb && images_equivalent(ia, ib),
        (
            NoteProtection::Password {
                salt: sa,
                nonce: na,
                ciphertext: cta,
                blob_ids: ba,
            },
            NoteProtection::Password {
                salt: sb,
                nonce: nb,
                ciphertext: ctb,
                blob_ids: bb,
            },
        ) => sa == sb && na == nb && cta == ctb && ba == bb,
        _ => false,
    }
}

fn merge_vaults(
    current: &VaultData,
    target: &VaultData,
    source_blobs: &HashSet<String>,
    target_blobs: &HashSet<String>,
) -> (VaultData, Vec<BlobCopyOp>, MergeSummary) {
    let mut merged = current.clone();
    let mut summary = MergeSummary::default();
    let mut copy_ops: Vec<BlobCopyOp> = Vec::new();

    // 1. Merge categories: match by ID first, then by trimmed name to avoid duplicate defaults.
    let mut cat_id_map: HashMap<String, String> = HashMap::new();
    let mut cat_by_id: HashSet<String> = merged.categories.iter().map(|c| c.id.clone()).collect();
    let mut cat_by_name: HashMap<String, String> = merged
        .categories
        .iter()
        .map(|c| (c.name.trim().to_string(), c.id.clone()))
        .collect();

    for tcat in &target.categories {
        if cat_by_id.contains(&tcat.id) {
            cat_id_map.insert(tcat.id.clone(), tcat.id.clone());
            summary.merged_categories += 1;
        } else if let Some(existing_id) = cat_by_name.get(tcat.name.trim()) {
            cat_id_map.insert(tcat.id.clone(), existing_id.clone());
            summary.merged_categories += 1;
        } else {
            cat_id_map.insert(tcat.id.clone(), tcat.id.clone());
            cat_by_id.insert(tcat.id.clone());
            cat_by_name.insert(tcat.name.trim().to_string(), tcat.id.clone());
            merged.categories.push(tcat.clone());
            summary.added_categories += 1;
        }
    }

    // Track blob ownership so conflicting notes never clobber each other's encrypted images.
    let mut used_blob_ids: HashSet<String> = HashSet::new();
    let mut current_pw_blobs: HashSet<String> = HashSet::new();
    let mut current_notes_by_id: HashMap<String, usize> = HashMap::new();

    for (idx, note) in merged.notes.iter().enumerate() {
        current_notes_by_id.insert(note.id.clone(), idx);
        match &note.protection {
            NoteProtection::None { images, .. } => {
                for img in images {
                    used_blob_ids.insert(img.id.clone());
                }
            }
            NoteProtection::Password { blob_ids, .. } => {
                for bid in blob_ids {
                    used_blob_ids.insert(bid.clone());
                    current_pw_blobs.insert(bid.clone());
                }
            }
        }
    }

    // Password-protected target notes cannot rewrite encrypted ImageRef IDs inside ciphertext.
    let mut target_pw_blobs: HashSet<String> = HashSet::new();
    for tnote in &target.notes {
        if let NoteProtection::Password { blob_ids, .. } = &tnote.protection {
            for bid in blob_ids {
                target_pw_blobs.insert(bid.clone());
            }
        }
    }

    // Reserve any blob IDs referenced by target password notes if current has colliding unprotected images.
    let mut current_remapped_blobs: HashSet<String> = HashSet::new();
    for note in &mut merged.notes {
        if let NoteProtection::None { images, .. } = &mut note.protection {
            for img in images {
                if target_pw_blobs.contains(&img.id) && !current_pw_blobs.contains(&img.id) {
                    let old_id = img.id.clone();
                    let new_id = allocate_unique_id(&mut used_blob_ids, source_blobs, target_blobs);
                    if source_blobs.contains(&old_id) {
                        copy_ops.push(BlobCopyOp::SourceToTarget {
                            from_id: old_id.clone(),
                            to_id: new_id.clone(),
                            overwrite_if_different: false,
                        });
                    } else if target_blobs.contains(&old_id) {
                        copy_ops.push(BlobCopyOp::TargetToTarget {
                            from_id: old_id.clone(),
                            to_id: new_id.clone(),
                        });
                    }
                    img.id = new_id;
                    current_remapped_blobs.insert(old_id);
                }
            }
        }
    }

    // 2. Merge notes: deduplicate identical notes; keep conflict copies when same ID diverges.
    let mut used_note_ids: HashSet<String> = merged.notes.iter().map(|n| n.id.clone()).collect();
    let mut remapped_target_none_ids: HashSet<String> = HashSet::new();

    for tnote_orig in &target.notes {
        let mut tnote = tnote_orig.clone();
        tnote.category_id = tnote
            .category_id
            .as_ref()
            .and_then(|cid| cat_id_map.get(cid).cloned());

        let is_conflict = if let Some(&cur_idx) = current_notes_by_id.get(&tnote.id) {
            if notes_equivalent(&merged.notes[cur_idx], &tnote) {
                summary.deduped_notes += 1;
                continue;
            }
            true
        } else {
            false
        };

        if is_conflict {
            let new_note_id = allocate_unique_id(&mut used_note_ids, &HashSet::new(), &HashSet::new());
            let base_title = if tnote.title.trim().is_empty() {
                tnote.display_title()
            } else {
                tnote.title.trim().to_string()
            };
            tnote.id = new_note_id;
            tnote.title = format!("{base_title} (合并副本)");
            tnote.x += 28;
            tnote.y += 28;
            summary.conflict_copies += 1;
        } else {
            used_note_ids.insert(tnote.id.clone());
            summary.added_notes += 1;
        }

        match &mut tnote.protection {
            NoteProtection::None { images, .. } => {
                for img in images {
                    let old_id = img.id.clone();
                    if used_blob_ids.contains(&old_id) {
                        let new_id =
                            allocate_unique_id(&mut used_blob_ids, source_blobs, target_blobs);
                        if target_blobs.contains(&old_id) {
                            copy_ops.push(BlobCopyOp::TargetToTarget {
                                from_id: old_id.clone(),
                                to_id: new_id.clone(),
                            });
                        } else if source_blobs.contains(&old_id) {
                            copy_ops.push(BlobCopyOp::SourceToTarget {
                                from_id: old_id.clone(),
                                to_id: new_id.clone(),
                                overwrite_if_different: false,
                            });
                        }
                        remapped_target_none_ids.insert(old_id);
                        img.id = new_id;
                    } else {
                        used_blob_ids.insert(old_id.clone());
                        if !target_blobs.contains(&old_id) && source_blobs.contains(&old_id) {
                            copy_ops.push(BlobCopyOp::SourceToTarget {
                                from_id: old_id.clone(),
                                to_id: old_id,
                                overwrite_if_different: false,
                            });
                        }
                    }
                }
            }
            NoteProtection::Password { blob_ids, .. } => {
                for bid in blob_ids {
                    used_blob_ids.insert(bid.clone());
                    if !target_blobs.contains(bid) && source_blobs.contains(bid) {
                        copy_ops.push(BlobCopyOp::SourceToTarget {
                            from_id: bid.clone(),
                            to_id: bid.clone(),
                            overwrite_if_different: false,
                        });
                    }
                }
            }
        }

        merged.notes.push(tnote);
    }

    // 3. Ensure every blob referenced by retained current notes exists (and matches source version).
    let mut queued_source_ids: HashSet<String> = HashSet::new();
    for note in &merged.notes {
        if current_notes_by_id.contains_key(&note.id) {
            for bid in note.all_blob_ids() {
                if !queued_source_ids.insert(bid.clone()) || !source_blobs.contains(&bid) {
                    continue;
                }
                if !target_blobs.contains(&bid) {
                    copy_ops.push(BlobCopyOp::SourceToTarget {
                        from_id: bid.clone(),
                        to_id: bid,
                        overwrite_if_different: false,
                    });
                } else if remapped_target_none_ids.contains(&bid)
                    && !current_remapped_blobs.contains(&bid)
                    && !target_pw_blobs.contains(&bid)
                {
                    copy_ops.push(BlobCopyOp::SourceToTarget {
                        from_id: bid.clone(),
                        to_id: bid,
                        overwrite_if_different: true,
                    });
                }
            }
        }
    }

    (merged, copy_ops, summary)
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

        let (moved, summary) = engine
            .change_data_dir(dir_b.clone(), MigrationMode::MoveToNew, &vault)
            .unwrap();
        assert!(summary.is_none());
        assert_eq!(moved.notes.len(), vault.notes.len());
        assert_eq!(engine.data_dir(), dir_b.as_path());
        assert_eq!(engine.load_blob("img1", None).unwrap(), b"hello_img_bytes");
        assert!(!dir_a.join(VAULT_FILENAME).exists());

        let _ = fs::remove_dir_all(&tmp_root);
    }

    #[test]
    fn merge_data_dir_preserves_both_sides_and_handles_conflicts() {
        let tmp_root = std::env::temp_dir().join(format!("mininote_merge_{}", Uuid::new_v4()));
        let dir_a = tmp_root.join("dir_a");
        let dir_b = tmp_root.join("dir_b");
        let bootstrap = tmp_root.join("bootstrap.json");

        // Prepare source vault (dir_a)
        let mut engine_a = StorageEngine::with_paths(bootstrap.clone(), dir_a.clone()).unwrap();
        let mut vault_a = VaultData::default();
        let cat_a_work = vault_a.categories.iter().find(|c| c.name == "工作").unwrap().id.clone();
        let cat_a_only = crate::model::Category {
            id: Uuid::new_v4().to_string(),
            name: "A专属".to_string(),
            color: 0x3B82F6,
            created_at: 1,
        };
        vault_a.categories.push(cat_a_only.clone());

        let mut shared_same = Note::new("共享未改", Some(cat_a_work.clone()), 0xFFF6CC, 245);
        shared_same.set_plain_content("一模一样".to_string());

        let mut shared_diff_a = Note::new("冲突便签", Some(cat_a_work.clone()), 0xFFF6CC, 245);
        shared_diff_a.protection = NoteProtection::None {
            content: "来自 A 的版本".to_string(),
            rich_rtf: None,
            images: vec![ImageRef {
                id: "dup_img".to_string(),
                width: 10,
                height: 10,
                ext: "png".to_string(),
                added_at: 1,
            }],
        };

        let mut only_a = Note::new("仅 A 有", Some(cat_a_only.id.clone()), 0xDFF0FF, 245);
        only_a.protection = NoteProtection::None {
            content: "A 的独有内容".to_string(),
            rich_rtf: None,
            images: vec![ImageRef {
                id: "img_a".to_string(),
                width: 20,
                height: 20,
                ext: "png".to_string(),
                added_at: 1,
            }],
        };

        // Password-protected note in dir_a
        let salt_a = crypto::random_salt();
        let key_a = crypto::derive_password_key("pwA", &salt_a).unwrap();
        let payload_a = crate::model::ProtectedPayload {
            content: "A 的秘密".to_string(),
            rich_rtf: None,
            images: vec![ImageRef {
                id: "pw_img_shared".to_string(),
                width: 5,
                height: 5,
                ext: "png".to_string(),
                added_at: 1,
            }],
        };
        let (nonce_a, ct_a) = crypto::encrypt_note_payload(&key_a, &serde_json::to_vec(&payload_a).unwrap()).unwrap();
        let mut pw_note_a = Note::new("密码A", Some(cat_a_work.clone()), 0xFFF6CC, 245);
        pw_note_a.protection = NoteProtection::Password {
            salt: salt_a,
            nonce: nonce_a,
            ciphertext: ct_a,
            blob_ids: vec!["pw_img_shared".to_string()],
        };

        vault_a.notes = vec![shared_same.clone(), shared_diff_a.clone(), only_a.clone(), pw_note_a.clone()];
        engine_a.save_vault(&vault_a).unwrap();
        engine_a.save_blob("dup_img", b"img_from_A", None).unwrap();
        engine_a.save_blob("img_a", b"only_a_bytes", None).unwrap();
        engine_a.save_blob("pw_img_shared", b"secret_img_A", Some(&key_a)).unwrap();

        // Prepare target vault (dir_b) with different default category UUIDs
        let engine_b = StorageEngine::with_paths(tmp_root.join("b_boot.json"), dir_b.clone()).unwrap();
        let mut vault_b = VaultData::default();
        let cat_b_work = vault_b.categories.iter().find(|c| c.name == "工作").unwrap().id.clone();
        assert_ne!(cat_a_work, cat_b_work);
        let cat_b_only = crate::model::Category {
            id: Uuid::new_v4().to_string(),
            name: "B专属".to_string(),
            color: 0x10B981,
            created_at: 1,
        };
        vault_b.categories.push(cat_b_only.clone());

        let mut shared_same_b = shared_same.clone();
        shared_same_b.category_id = Some(cat_b_work.clone());

        let mut shared_diff_b = shared_diff_a.clone();
        shared_diff_b.category_id = Some(cat_b_work.clone());
        shared_diff_b.protection = NoteProtection::None {
            content: "来自 B 的版本".to_string(),
            rich_rtf: None,
            images: vec![ImageRef {
                id: "dup_img".to_string(),
                width: 10,
                height: 10,
                ext: "png".to_string(),
                added_at: 2,
            }],
        };

        let mut only_b = Note::new("仅 B 有", Some(cat_b_only.id.clone()), 0xDCF7E8, 245);
        only_b.protection = NoteProtection::None {
            content: "B 的独有内容".to_string(),
            rich_rtf: None,
            images: vec![ImageRef {
                id: "img_b".to_string(),
                width: 30,
                height: 30,
                ext: "png".to_string(),
                added_at: 2,
            }],
        };

        // Unprotected note in B colliding on pw_img_shared? No, test password note in B referencing target-only pw_img_b
        // AND an unprotected note in A colliding with target password note's blob ID.
        let mut pw_note_b_collision = Note::new("B加密碰撞", Some(cat_b_work.clone()), 0xFFF6CC, 245);
        let salt_b = crypto::random_salt();
        let key_b = crypto::derive_password_key("pwB", &salt_b).unwrap();
        let payload_b = crate::model::ProtectedPayload {
            content: "B 的秘密".to_string(),
            rich_rtf: None,
            images: vec![ImageRef {
                id: "collide_pw_b".to_string(),
                width: 8,
                height: 8,
                ext: "png".to_string(),
                added_at: 2,
            }],
        };
        let (nonce_b, ct_b) = crypto::encrypt_note_payload(&key_b, &serde_json::to_vec(&payload_b).unwrap()).unwrap();
        pw_note_b_collision.protection = NoteProtection::Password {
            salt: salt_b,
            nonce: nonce_b,
            ciphertext: ct_b,
            blob_ids: vec!["collide_pw_b".to_string()],
        };
        let mut plain_collide_a = Note::new("A明文碰撞", Some(cat_a_work.clone()), 0xFFF6CC, 245);
        plain_collide_a.protection = NoteProtection::None {
            content: "A明文图".to_string(),
            rich_rtf: None,
            images: vec![ImageRef {
                id: "collide_pw_b".to_string(),
                width: 8,
                height: 8,
                ext: "png".to_string(),
                added_at: 1,
            }],
        };
        vault_a.notes.push(plain_collide_a.clone());
        engine_a.save_vault(&vault_a).unwrap();
        engine_a.save_blob("collide_pw_b", b"plain_from_A", None).unwrap();

        vault_b.notes = vec![shared_same_b, shared_diff_b, only_b.clone(), pw_note_b_collision];
        engine_b.save_vault(&vault_b).unwrap();
        engine_b.save_blob("dup_img", b"img_from_B", None).unwrap();
        engine_b.save_blob("img_b", b"only_b_bytes", None).unwrap();
        engine_b.save_blob("collide_pw_b", b"secret_from_B", Some(&key_b)).unwrap();

        // Execute merge from dir_a into dir_b
        let (merged, summary_opt) = engine_a
            .change_data_dir(dir_b.clone(), MigrationMode::MergeWithNew, &vault_a)
            .unwrap();
        let summary = summary_opt.unwrap();

        assert_eq!(engine_a.data_dir(), dir_b.as_path());
        assert_eq!(summary.deduped_notes, 1);
        assert_eq!(summary.conflict_copies, 1);
        assert_eq!(summary.added_notes, 2); // only_b + pw_note_b_collision
        assert_eq!(summary.added_categories, 1); // B专属
        assert_eq!(summary.merged_categories, 4); // 默认分类/工作/生活/待办

        // No duplicate "工作" category
        assert_eq!(merged.categories.iter().filter(|c| c.name == "工作").count(), 1);
        assert!(merged.categories.iter().any(|c| c.name == "A专属"));
        assert!(merged.categories.iter().any(|c| c.name == "B专属"));

        // Verify both versions of conflicting note and their distinct image bytes are intact
        let note_a_ver = merged.notes.iter().find(|n| n.id == shared_diff_a.id).unwrap();
        let note_b_copy = merged.notes.iter().find(|n| n.title == "冲突便签 (合并副本)").unwrap();
        assert_eq!(note_a_ver.plain_content(), Some("来自 A 的版本"));
        assert_eq!(note_b_copy.plain_content(), Some("来自 B 的版本"));
        let blob_id_a = &note_a_ver.all_blob_ids()[0];
        let blob_id_b = &note_b_copy.all_blob_ids()[0];
        assert_ne!(blob_id_a, blob_id_b);
        assert_eq!(engine_a.load_blob(blob_id_a, None).unwrap(), b"img_from_A");
        assert_eq!(engine_a.load_blob(blob_id_b, None).unwrap(), b"img_from_B");

        // Verify unique notes & images from both sides
        assert_eq!(engine_a.load_blob("img_a", None).unwrap(), b"only_a_bytes");
        assert_eq!(engine_a.load_blob("img_b", None).unwrap(), b"only_b_bytes");

        // Verify password-protected notes & collision avoidance
        assert_eq!(engine_a.load_blob("pw_img_shared", Some(&key_a)).unwrap(), b"secret_img_A");
        assert_eq!(engine_a.load_blob("collide_pw_b", Some(&key_b)).unwrap(), b"secret_from_B");
        let a_plain_after = merged.notes.iter().find(|n| n.id == plain_collide_a.id).unwrap();
        let a_plain_blob_id = &a_plain_after.all_blob_ids()[0];
        assert_ne!(a_plain_blob_id, "collide_pw_b");
        assert_eq!(engine_a.load_blob(a_plain_blob_id, None).unwrap(), b"plain_from_A");

        // Verify old directory (dir_a) was left intact
        assert!(dir_a.join(VAULT_FILENAME).exists());
        assert!(dir_a.join(BLOBS_DIRNAME).join("img_a.mni").exists());

        // Verify reloading merged vault from disk succeeds
        let reloaded = engine_a.load_vault().unwrap();
        assert_eq!(reloaded.notes.len(), merged.notes.len());

        // Verify corrupt target fails cleanly without modifying active directory
        let dir_corrupt = tmp_root.join("dir_corrupt");
        fs::create_dir_all(dir_corrupt.join(BLOBS_DIRNAME)).unwrap();
        fs::write(dir_corrupt.join(VAULT_FILENAME), b"not a valid vault").unwrap();
        assert!(engine_a
            .change_data_dir(dir_corrupt, MigrationMode::MergeWithNew, &merged)
            .is_err());
        assert_eq!(engine_a.data_dir(), dir_b.as_path());

        let _ = fs::remove_dir_all(&tmp_root);
    }
}
