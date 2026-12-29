use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

use chrono::Local;
use uuid::Uuid;
use windows::Win32::Foundation::HWND;

use crate::alarm;
use crate::clipboard::DecodedImage;
use crate::crypto::{self, SecretKey};
use crate::model::{
    AlarmConfig, Category, ImageRef, Note, NoteProtection, ProtectedPayload, VaultData,
    CATEGORY_COLORS,
};
use crate::storage::{MergeSummary, MigrationMode, StorageEngine};

pub struct UnlockedNoteSession {
    pub key: SecretKey,
    pub salt: [u8; 16],
    pub payload: ProtectedPayload,
}

#[derive(Debug, Clone)]
pub struct FiredAlarm {
    pub note_id: String,
    pub title: String,
    pub message: String,
    pub sound: bool,
}

pub struct AppState {
    pub storage: StorageEngine,
    pub vault: VaultData,
    pub unlocked: HashMap<String, UnlockedNoteSession>,
    pub sticky_windows: HashMap<String, HWND>,
    pub host_hwnd: HWND,
    pub manager_hwnd: HWND,
    pub style_popup_hwnd: Option<HWND>,
    pub dirty: bool,
    pub cascade_index: i32,
}

thread_local! {
    static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

pub fn init_app() -> Result<(), String> {
    let storage = StorageEngine::init()?;
    let mut vault = storage.load_vault()?;

    // Ensure every enabled recurring alarm has a valid next_fire_ts
    let now = Local::now();
    let mut changed = false;
    for note in &mut vault.notes {
        if let Some(alarm_cfg) = &mut note.alarm {
            if alarm_cfg.enabled && alarm_cfg.next_fire_ts.is_none() {
                alarm_cfg.next_fire_ts = alarm::compute_next_fire_ts(&alarm_cfg.repeat, now);
                changed = true;
            }
        }
    }
    if changed {
        let _ = storage.save_vault(&vault);
    }
    storage.gc_orphan_blobs(&vault);

    APP.with(|cell| {
        *cell.borrow_mut() = Some(AppState {
            storage,
            vault,
            unlocked: HashMap::new(),
            sticky_windows: HashMap::new(),
            host_hwnd: HWND::default(),
            manager_hwnd: HWND::default(),
            style_popup_hwnd: None,
            dirty: false,
            cascade_index: 0,
        });
    });
    Ok(())
}

pub fn with_app<R>(f: impl FnOnce(&AppState) -> R) -> R {
    APP.with(|cell| {
        let borrow = cell.borrow();
        let app = borrow.as_ref().expect("AppState not initialized");
        f(app)
    })
}

pub fn with_app_mut<R>(f: impl FnOnce(&mut AppState) -> R) -> R {
    APP.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let app = borrow.as_mut().expect("AppState not initialized");
        f(app)
    })
}

pub fn flush_if_dirty() {
    with_app_mut(|app| {
        if app.dirty {
            if app.storage.save_vault(&app.vault).is_ok() {
                app.dirty = false;
            }
        }
    });
}

pub fn save_now() -> Result<(), String> {
    with_app_mut(|app| {
        app.storage.save_vault(&app.vault)?;
        app.dirty = false;
        Ok(())
    })
}

impl AppState {
    pub fn find_note(&self, note_id: &str) -> Option<&Note> {
        self.vault.notes.iter().find(|n| n.id == note_id)
    }

    pub fn find_note_mut(&mut self, note_id: &str) -> Option<&mut Note> {
        self.vault.notes.iter_mut().find(|n| n.id == note_id)
    }

    pub fn is_note_unlocked(&self, note_id: &str) -> bool {
        match self.find_note(note_id) {
            Some(n) if n.is_password_protected() => self.unlocked.contains_key(note_id),
            Some(_) => true,
            None => false,
        }
    }

    /// Returns visible (plain_content, rich_rtf, images) if unprotected or currently unlocked.
    pub fn get_note_visible_body(
        &self,
        note_id: &str,
    ) -> Option<(String, Option<String>, Vec<ImageRef>)> {
        let note = self.find_note(note_id)?;
        match &note.protection {
            NoteProtection::None {
                content,
                rich_rtf,
                images,
            } => Some((content.clone(), rich_rtf.clone(), images.clone())),
            NoteProtection::Password { .. } => self.unlocked.get(note_id).map(|s| {
                (
                    s.payload.content.clone(),
                    s.payload.rich_rtf.clone(),
                    s.payload.images.clone(),
                )
            }),
        }
    }

    pub fn create_note(&mut self, category_id: Option<String>) -> String {
        let cat = category_id.or_else(|| self.vault.categories.first().map(|c| c.id.clone()));
        let mut note = Note::new(
            "",
            cat,
            self.vault.settings.default_color,
            self.vault.settings.default_opacity,
        );
        note.font_size = self.vault.settings.default_font_size;
        let offset = (self.cascade_index % 8) * 32;
        self.cascade_index = self.cascade_index.wrapping_add(1);
        note.x = 180 + offset;
        note.y = 120 + offset;
        note.is_open = true;
        let id = note.id.clone();
        self.vault.notes.insert(0, note);
        let _ = self.storage.save_vault(&self.vault);
        self.dirty = false;
        id
    }

    pub fn update_note_content(
        &mut self,
        note_id: &str,
        new_content: String,
        new_rtf: Option<String>,
    ) {
        let now = Local::now().timestamp();
        let is_pw = self
            .find_note(note_id)
            .map(|n| n.is_password_protected())
            .unwrap_or(false);

        if is_pw {
            if let Some(session) = self.unlocked.get_mut(note_id) {
                if session.payload.content == new_content && session.payload.rich_rtf == new_rtf {
                    return;
                }
                session.payload.content = new_content;
                session.payload.rich_rtf = new_rtf;
                if let Ok(json) = serde_json::to_vec(&session.payload) {
                    if let Ok((nonce, ciphertext)) =
                        crypto::encrypt_note_payload(&session.key, &json)
                    {
                        let salt = session.salt;
                        let blob_ids: Vec<String> =
                            session.payload.images.iter().map(|i| i.id.clone()).collect();
                        if let Some(note) = self.find_note_mut(note_id) {
                            note.protection = NoteProtection::Password {
                                salt,
                                nonce,
                                ciphertext,
                                blob_ids,
                            };
                            note.updated_at = now;
                            self.dirty = true;
                        }
                    }
                }
            }
        } else if let Some(note) = self.find_note_mut(note_id) {
            if let NoteProtection::None {
                content, rich_rtf, ..
            } = &mut note.protection
            {
                if *content == new_content && *rich_rtf == new_rtf {
                    return;
                }
                *content = new_content;
                *rich_rtf = new_rtf;
                note.updated_at = now;
                self.dirty = true;
            }
        }
    }

    pub fn add_image_to_note(
        &mut self,
        note_id: &str,
        img: DecodedImage,
    ) -> Result<ImageRef, String> {
        let is_pw = self
            .find_note(note_id)
            .ok_or_else(|| "便签不存在".to_string())?
            .is_password_protected();

        let blob_id = Uuid::new_v4().to_string();
        let img_ref = ImageRef {
            id: blob_id.clone(),
            width: img.width,
            height: img.height,
            ext: "png".to_string(),
            added_at: Local::now().timestamp(),
        };

        if is_pw {
            let key = self
                .unlocked
                .get(note_id)
                .ok_or_else(|| "请先输入密码解锁便签再粘贴图片".to_string())?
                .key
                .clone();
            self.storage.save_blob(&blob_id, &img.png_bytes, Some(&key))?;

            let session = self.unlocked.get_mut(note_id).unwrap();
            session.payload.images.push(img_ref.clone());
            let json = serde_json::to_vec(&session.payload).map_err(|e| e.to_string())?;
            let (nonce, ciphertext) = crypto::encrypt_note_payload(&session.key, &json)?;
            let salt = session.salt;
            let blob_ids: Vec<String> =
                session.payload.images.iter().map(|i| i.id.clone()).collect();

            if let Some(note) = self.find_note_mut(note_id) {
                note.protection = NoteProtection::Password {
                    salt,
                    nonce,
                    ciphertext,
                    blob_ids,
                };
                note.updated_at = Local::now().timestamp();
            }
        } else {
            self.storage.save_blob(&blob_id, &img.png_bytes, None)?;
            if let Some(note) = self.find_note_mut(note_id) {
                if let NoteProtection::None { images, .. } = &mut note.protection {
                    images.push(img_ref.clone());
                }
                note.updated_at = Local::now().timestamp();
            }
        }

        self.storage.save_vault(&self.vault)?;
        self.dirty = false;
        Ok(img_ref)
    }

    pub fn load_image_bytes(&self, note_id: &str, blob_id: &str) -> Result<Vec<u8>, String> {
        let note = self
            .find_note(note_id)
            .ok_or_else(|| "便签不存在".to_string())?;
        if note.is_password_protected() {
            let session = self
                .unlocked
                .get(note_id)
                .ok_or_else(|| "便签已锁定".to_string())?;
            self.storage.load_blob(blob_id, Some(&session.key))
        } else {
            self.storage.load_blob(blob_id, None)
        }
    }

    pub fn delete_image_from_note(&mut self, note_id: &str, blob_id: &str) -> Result<(), String> {
        let is_pw = self
            .find_note(note_id)
            .ok_or_else(|| "便签不存在".to_string())?
            .is_password_protected();

        if is_pw {
            let session = self
                .unlocked
                .get_mut(note_id)
                .ok_or_else(|| "便签已锁定".to_string())?;
            session.payload.images.retain(|i| i.id != blob_id);
            let json = serde_json::to_vec(&session.payload).map_err(|e| e.to_string())?;
            let (nonce, ciphertext) = crypto::encrypt_note_payload(&session.key, &json)?;
            let salt = session.salt;
            let blob_ids: Vec<String> =
                session.payload.images.iter().map(|i| i.id.clone()).collect();
            if let Some(note) = self.find_note_mut(note_id) {
                note.protection = NoteProtection::Password {
                    salt,
                    nonce,
                    ciphertext,
                    blob_ids,
                };
                note.updated_at = Local::now().timestamp();
            }
        } else if let Some(note) = self.find_note_mut(note_id) {
            if let NoteProtection::None { images, .. } = &mut note.protection {
                images.retain(|i| i.id != blob_id);
            }
            note.updated_at = Local::now().timestamp();
        }

        self.storage.delete_blob(blob_id);
        self.storage.save_vault(&self.vault)?;
        self.dirty = false;
        Ok(())
    }

    pub fn delete_note(&mut self, note_id: &str) -> Option<HWND> {
        let blob_ids = self
            .find_note(note_id)
            .map(|n| n.all_blob_ids())
            .unwrap_or_default();
        self.vault.notes.retain(|n| n.id != note_id);
        self.unlocked.remove(note_id);
        for bid in blob_ids {
            self.storage.delete_blob(&bid);
        }
        let _ = self.storage.save_vault(&self.vault);
        self.dirty = false;
        self.sticky_windows.remove(note_id)
    }

    /// Set a new password on an unprotected note. Re-encrypts text and all image blobs with Argon2id key,
    /// then locks the note immediately.
    pub fn set_note_password(&mut self, note_id: &str, password: &str) -> Result<(), String> {
        if password.is_empty() {
            return Err("密码不能为空".to_string());
        }
        let (content, rich_rtf, images) = {
            let note = self
                .find_note(note_id)
                .ok_or_else(|| "便签不存在".to_string())?;
            match &note.protection {
                NoteProtection::None {
                    content,
                    rich_rtf,
                    images,
                } => (content.clone(), rich_rtf.clone(), images.clone()),
                NoteProtection::Password { .. } => {
                    return Err("此便签已设置密码，请使用修改密码功能".to_string())
                }
            }
        };

        let salt = crypto::random_salt();
        let key = crypto::derive_password_key(password, &salt)?;

        // Re-encrypt all image blobs belonging to this note
        for img in &images {
            if self.storage.blob_path(&img.id).exists() {
                self.storage.reencrypt_blob(&img.id, None, Some(&key))?;
            }
        }

        let payload = ProtectedPayload {
            content,
            rich_rtf,
            images: images.clone(),
        };
        let json = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
        let (nonce, ciphertext) = crypto::encrypt_note_payload(&key, &json)?;
        let blob_ids = images.iter().map(|i| i.id.clone()).collect();

        if let Some(note) = self.find_note_mut(note_id) {
            note.protection = NoteProtection::Password {
                salt,
                nonce,
                ciphertext,
                blob_ids,
            };
            note.updated_at = Local::now().timestamp();
        }
        // Lock immediately so user sees protection take effect
        self.unlocked.remove(note_id);
        self.storage.save_vault(&self.vault)?;
        self.dirty = false;
        Ok(())
    }

    pub fn unlock_note(&mut self, note_id: &str, password: &str) -> Result<(), String> {
        let (salt, nonce, ciphertext) = {
            let note = self
                .find_note(note_id)
                .ok_or_else(|| "便签不存在".to_string())?;
            match &note.protection {
                NoteProtection::Password {
                    salt,
                    nonce,
                    ciphertext,
                    ..
                } => (*salt, *nonce, ciphertext.clone()),
                NoteProtection::None { .. } => return Ok(()),
            }
        };

        let key = crypto::derive_password_key(password, &salt)?;
        let plain = crypto::decrypt_note_payload(&key, &nonce, &ciphertext)?;
        let payload: ProtectedPayload =
            serde_json::from_slice(&plain).map_err(|_| "解密后的数据格式损坏".to_string())?;

        self.unlocked.insert(
            note_id.to_string(),
            UnlockedNoteSession { key, salt, payload },
        );
        Ok(())
    }

    pub fn lock_note(&mut self, note_id: &str) {
        self.unlocked.remove(note_id);
    }

    pub fn lock_all_notes(&mut self) -> Vec<String> {
        let ids: Vec<String> = self.unlocked.keys().cloned().collect();
        self.unlocked.clear();
        ids
    }

    pub fn change_note_password(
        &mut self,
        note_id: &str,
        old_password: &str,
        new_password: &str,
    ) -> Result<(), String> {
        if new_password.is_empty() {
            return Err("新密码不能为空".to_string());
        }
        let (old_salt, old_nonce, old_ct) = {
            let note = self
                .find_note(note_id)
                .ok_or_else(|| "便签不存在".to_string())?;
            match &note.protection {
                NoteProtection::Password {
                    salt,
                    nonce,
                    ciphertext,
                    ..
                } => (*salt, *nonce, ciphertext.clone()),
                NoteProtection::None { .. } => return Err("此便签未设置密码".to_string()),
            }
        };

        let old_key = crypto::derive_password_key(old_password, &old_salt)?;
        let plain = crypto::decrypt_note_payload(&old_key, &old_nonce, &old_ct)
            .map_err(|_| "原密码错误".to_string())?;
        let payload: ProtectedPayload =
            serde_json::from_slice(&plain).map_err(|_| "便签数据损坏".to_string())?;

        let new_salt = crypto::random_salt();
        let new_key = crypto::derive_password_key(new_password, &new_salt)?;

        for img in &payload.images {
            if self.storage.blob_path(&img.id).exists() {
                self.storage
                    .reencrypt_blob(&img.id, Some(&old_key), Some(&new_key))?;
            }
        }

        let (new_nonce, new_ct) = crypto::encrypt_note_payload(&new_key, &plain)?;
        let blob_ids: Vec<String> = payload.images.iter().map(|i| i.id.clone()).collect();

        if let Some(note) = self.find_note_mut(note_id) {
            note.protection = NoteProtection::Password {
                salt: new_salt,
                nonce: new_nonce,
                ciphertext: new_ct,
                blob_ids,
            };
            note.updated_at = Local::now().timestamp();
        }
        if self.unlocked.contains_key(note_id) {
            self.unlocked.insert(
                note_id.to_string(),
                UnlockedNoteSession {
                    key: new_key,
                    salt: new_salt,
                    payload,
                },
            );
        }
        self.storage.save_vault(&self.vault)?;
        self.dirty = false;
        Ok(())
    }

    pub fn remove_note_password(
        &mut self,
        note_id: &str,
        current_password: &str,
    ) -> Result<(), String> {
        let (old_salt, old_nonce, old_ct) = {
            let note = self
                .find_note(note_id)
                .ok_or_else(|| "便签不存在".to_string())?;
            match &note.protection {
                NoteProtection::Password {
                    salt,
                    nonce,
                    ciphertext,
                    ..
                } => (*salt, *nonce, ciphertext.clone()),
                NoteProtection::None { .. } => return Ok(()),
            }
        };

        let old_key = crypto::derive_password_key(current_password, &old_salt)?;
        let plain = crypto::decrypt_note_payload(&old_key, &old_nonce, &old_ct)
            .map_err(|_| "当前密码错误".to_string())?;
        let payload: ProtectedPayload =
            serde_json::from_slice(&plain).map_err(|_| "便签数据损坏".to_string())?;

        for img in &payload.images {
            if self.storage.blob_path(&img.id).exists() {
                self.storage.reencrypt_blob(&img.id, Some(&old_key), None)?;
            }
        }

        if let Some(note) = self.find_note_mut(note_id) {
            note.protection = NoteProtection::None {
                content: payload.content,
                rich_rtf: payload.rich_rtf,
                images: payload.images,
            };
            note.updated_at = Local::now().timestamp();
        }
        self.unlocked.remove(note_id);
        self.storage.save_vault(&self.vault)?;
        self.dirty = false;
        Ok(())
    }

    pub fn set_note_alarm(&mut self, note_id: &str, alarm_cfg: Option<AlarmConfig>) {
        if let Some(note) = self.find_note_mut(note_id) {
            note.alarm = alarm_cfg;
            note.updated_at = Local::now().timestamp();
            let _ = self.storage.save_vault(&self.vault);
            self.dirty = false;
        }
    }

    pub fn snooze_note_alarm(&mut self, note_id: &str, minutes: i64) {
        let now = Local::now();
        if let Some(note) = self.find_note_mut(note_id) {
            if let Some(alarm_cfg) = &mut note.alarm {
                alarm::snooze_alarm(alarm_cfg, minutes, now);
                let _ = self.storage.save_vault(&self.vault);
                self.dirty = false;
            }
        }
    }

    pub fn poll_due_alarms(&mut self) -> Vec<FiredAlarm> {
        let now = Local::now();
        let mut fired = Vec::new();
        for note in &mut self.vault.notes {
            let title = note.display_title();
            if let Some(alarm_cfg) = &mut note.alarm {
                if alarm::poll_and_advance_alarm(alarm_cfg, now) {
                    let msg = if alarm_cfg.message.trim().is_empty() {
                        title.clone()
                    } else {
                        alarm_cfg.message.clone()
                    };
                    fired.push(FiredAlarm {
                        note_id: note.id.clone(),
                        title,
                        message: msg,
                        sound: alarm_cfg.sound,
                    });
                }
            }
        }
        if !fired.is_empty() {
            let _ = self.storage.save_vault(&self.vault);
            self.dirty = false;
        }
        fired
    }

    pub fn create_category(&mut self, name: String, color: Option<u32>) -> Category {
        let col = color.unwrap_or_else(|| {
            CATEGORY_COLORS[self.vault.categories.len() % CATEGORY_COLORS.len()]
        });
        let cat = Category {
            id: Uuid::new_v4().to_string(),
            name,
            color: col,
            created_at: Local::now().timestamp(),
        };
        self.vault.categories.push(cat.clone());
        let _ = self.storage.save_vault(&self.vault);
        self.dirty = false;
        cat
    }

    pub fn rename_category(&mut self, cat_id: &str, name: String, color: Option<u32>) {
        if let Some(cat) = self.vault.categories.iter_mut().find(|c| c.id == cat_id) {
            cat.name = name;
            if let Some(c) = color {
                cat.color = c;
            }
            let _ = self.storage.save_vault(&self.vault);
            self.dirty = false;
        }
    }

    pub fn delete_category(&mut self, cat_id: &str) {
        self.vault.categories.retain(|c| c.id != cat_id);
        for note in &mut self.vault.notes {
            if note.category_id.as_deref() == Some(cat_id) {
                note.category_id = None;
            }
        }
        let _ = self.storage.save_vault(&self.vault);
        self.dirty = false;
    }

    pub fn change_data_dir(
        &mut self,
        new_dir: PathBuf,
        mode: MigrationMode,
    ) -> Result<(bool, Option<MergeSummary>), String> {
        let (new_vault, merge_summary) = self
            .storage
            .change_data_dir(new_dir, mode, &self.vault)?;
        let switched_vault = mode == MigrationMode::SwitchOnly;
        let vault_replaced = matches!(mode, MigrationMode::SwitchOnly | MigrationMode::MergeWithNew);
        if vault_replaced {
            self.vault = new_vault;
        }
        if switched_vault {
            self.unlocked.clear();
        }
        self.dirty = false;
        Ok((vault_replaced, merge_summary))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn end_to_end_password_note_images_and_categories() {
        let root = std::env::temp_dir().join(format!("mininote_state_{}", Uuid::new_v4()));
        let storage = StorageEngine::with_paths(root.join("bootstrap.json"), root.join("data")).unwrap();
        let vault = storage.load_vault().unwrap();

        let mut app = AppState {
            storage,
            vault,
            unlocked: HashMap::new(),
            sticky_windows: HashMap::new(),
            host_hwnd: HWND::default(),
            manager_hwnd: HWND::default(),
            style_popup_hwnd: None,
            dirty: false,
            cascade_index: 0,
        };

        // 1. Create custom category & note
        let cat = app.create_category("机密工作".to_string(), Some(0x3B82F6));
        let nid = app.create_note(Some(cat.id.clone()));
        app.update_note_content(
            &nid,
            "这是需要密码保护的机密内容".to_string(),
            Some("{\\rtf1\\ansi {\\b secret}}".to_string()),
        );

        // 2. Attach an image to the note before password-locking
        let img1 = DecodedImage {
            png_bytes: b"\x89PNG\r\n\x1a\nSAMPLE_IMAGE_1".to_vec(),
            width: 100,
            height: 80,
        };
        let ref1 = app.add_image_to_note(&nid, img1).unwrap();
        // Verify on-disk blob is encrypted/obfuscated
        let raw_disk = fs::read(app.storage.blob_path(&ref1.id)).unwrap();
        assert!(!raw_disk.windows(6).any(|w| w == b"SAMPLE"));

        // 3. Set password -> note & its image get re-encrypted and locked immediately
        app.set_note_password(&nid, "Pass#1234").unwrap();
        assert!(!app.is_note_unlocked(&nid));
        assert!(app.get_note_visible_body(&nid).is_none());
        assert!(app.load_image_bytes(&nid, &ref1.id).is_err());

        // 4. Wrong password fails; right password unlocks both text & image
        assert!(app.unlock_note(&nid, "WrongPass").is_err());
        app.unlock_note(&nid, "Pass#1234").unwrap();
        assert!(app.is_note_unlocked(&nid));
        let (body, rtf, imgs) = app.get_note_visible_body(&nid).unwrap();
        assert_eq!(body, "这是需要密码保护的机密内容");
        assert_eq!(rtf.as_deref(), Some("{\\rtf1\\ansi {\\b secret}}"));
        assert_eq!(imgs.len(), 1);
        assert_eq!(
            app.load_image_bytes(&nid, &ref1.id).unwrap(),
            b"\x89PNG\r\n\x1a\nSAMPLE_IMAGE_1"
        );

        // 5. Change password -> old password fails, new password works for text + images
        app.change_note_password(&nid, "Pass#1234", "NewPass#99").unwrap();
        app.lock_note(&nid);
        assert!(app.unlock_note(&nid, "Pass#1234").is_err());
        app.unlock_note(&nid, "NewPass#99").unwrap();
        assert_eq!(
            app.load_image_bytes(&nid, &ref1.id).unwrap(),
            b"\x89PNG\r\n\x1a\nSAMPLE_IMAGE_1"
        );

        // 6. Remove password -> note & image revert to storage-obfuscated mode
        app.remove_note_password(&nid, "NewPass#99").unwrap();
        assert!(!app.find_note(&nid).unwrap().is_password_protected());
        assert_eq!(
            app.load_image_bytes(&nid, &ref1.id).unwrap(),
            b"\x89PNG\r\n\x1a\nSAMPLE_IMAGE_1"
        );

        // 7. Delete category safely preserves note
        app.delete_category(&cat.id);
        assert!(app.find_note(&nid).unwrap().category_id.is_none());

        let _ = fs::remove_dir_all(&root);
    }
}

