use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Curated sticky-note color presets (RGB 0xRRGGBB + harmonious top accent).
#[derive(Debug, Clone, Copy)]
pub struct ColorPreset {
    pub name: &'static str,
    pub rgb: u32,
    pub accent: u32,
}

pub const COLOR_PRESETS: &[ColorPreset] = &[
    ColorPreset { name: "奶油黄", rgb: 0xFFF6CC, accent: 0xEAB308 },
    ColorPreset { name: "杏桃橙", rgb: 0xFFE8D6, accent: 0xF97316 },
    ColorPreset { name: "樱花粉", rgb: 0xFFE0EA, accent: 0xEC4899 },
    ColorPreset { name: "丁香紫", rgb: 0xEEE4FF, accent: 0x8B5CF6 },
    ColorPreset { name: "晴空蓝", rgb: 0xDFF0FF, accent: 0x3B82F6 },
    ColorPreset { name: "薄荷绿", rgb: 0xDCF7E8, accent: 0x10B981 },
    ColorPreset { name: "海盐青", rgb: 0xDCF5F7, accent: 0x06B6D4 },
    ColorPreset { name: "象牙白", rgb: 0xFAFBFC, accent: 0x64748B },
    ColorPreset { name: "暖雾灰", rgb: 0xECEEF2, accent: 0x475569 },
    ColorPreset { name: "石墨深", rgb: 0x242830, accent: 0x60A5FA },
    ColorPreset { name: "午夜蓝", rgb: 0x1B2436, accent: 0x818CF8 },
    ColorPreset { name: "森林夜", rgb: 0x1B2B27, accent: 0x34D399 },
];

pub const CATEGORY_COLORS: &[u32] = &[
    0xE6A817, // Amber
    0x3B82F6, // Blue
    0x10B981, // Green
    0xEC4899, // Pink
    0x8B5CF6, // Purple
    0xF97316, // Orange
    0x06B6D4, // Cyan
    0x64748B, // Slate
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultData {
    pub version: u32,
    pub settings: AppSettings,
    pub categories: Vec<Category>,
    pub notes: Vec<Note>,
}

impl Default for VaultData {
    fn default() -> Self {
        let now = chrono::Local::now().timestamp();
        let default_cat_id = Uuid::new_v4().to_string();
        let work_cat_id = Uuid::new_v4().to_string();
        let life_cat_id = Uuid::new_v4().to_string();
        let todo_cat_id = Uuid::new_v4().to_string();

        let categories = vec![
            Category {
                id: default_cat_id.clone(),
                name: "默认分类".to_string(),
                color: 0xE6A817,
                created_at: now,
            },
            Category {
                id: work_cat_id,
                name: "工作".to_string(),
                color: 0x3B82F6,
                created_at: now,
            },
            Category {
                id: life_cat_id,
                name: "生活".to_string(),
                color: 0x10B981,
                created_at: now,
            },
            Category {
                id: todo_cat_id,
                name: "待办".to_string(),
                color: 0xEC4899,
                created_at: now,
            },
        ];

        let mut welcome = Note::new("欢迎使用 MiniNote", Some(default_cat_id), 0xFFF6CC, 245);
        welcome.x = 160;
        welcome.y = 120;
        welcome.width = 340;
        welcome.height = 360;
        welcome.is_open = true;
        welcome.set_plain_content(
            "轻量化加密桌面便签已就绪！\r\n\r\n\
            快捷操作：\r\n\
            • 顶部格式栏支持加粗、下划线、删除线与多级列表\r\n\
            • 列表中按 Tab / Shift+Tab 切换层级，Ctrl+滚轮缩放字号\r\n\
            • Ctrl+V 直接粘贴截图，或拖入图片文件\r\n\
            • 点击顶部「色板」调节配色/透明度/本机字体\r\n\
            • 点击顶部「闹钟」设置单次/每天/每周提醒\r\n\
            • 点击顶部「锁」为此便签设置独立访问密码"
                .to_string(),
        );

        Self {
            version: 1,
            settings: AppSettings::default(),
            categories,
            notes: vec![welcome],
        }
    }
}

fn default_font_family_str() -> String {
    "Microsoft YaHei UI".to_string()
}

fn default_font_size_val() -> u16 {
    10
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub default_color: u32,
    pub default_opacity: u8,
    #[serde(default = "default_font_size_val")]
    pub default_font_size: u16,
    #[serde(default = "default_font_family_str")]
    pub default_font_family: String,
    #[serde(default)]
    pub dark_mode: bool,
    pub manager_x: Option<i32>,
    pub manager_y: Option<i32>,
    pub manager_w: Option<i32>,
    pub manager_h: Option<i32>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            default_color: 0xFFF6CC,
            default_opacity: 245,
            default_font_size: 10,
            default_font_family: default_font_family_str(),
            dark_mode: false,
            manager_x: None,
            manager_y: None,
            manager_w: Some(860),
            manager_h: Some(600),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Category {
    pub id: String,
    pub name: String,
    pub color: u32,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageRef {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub ext: String,
    pub added_at: i64,
}

/// Plaintext payload stored inside an Argon2id-encrypted note.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProtectedPayload {
    pub content: String,
    #[serde(default)]
    pub rich_rtf: Option<String>,
    pub images: Vec<ImageRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum NoteProtection {
    None {
        content: String,
        #[serde(default)]
        rich_rtf: Option<String>,
        images: Vec<ImageRef>,
    },
    Password {
        salt: [u8; 16],
        nonce: [u8; 24],
        ciphertext: Vec<u8>,
        /// Random UUIDs of encrypted image blobs owned by this note (allows safe GC when deleted while locked).
        #[serde(default)]
        blob_ids: Vec<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "mode")]
pub enum AlarmRepeat {
    Once {
        year: i32,
        month: u32,
        day: u32,
        hour: u32,
        minute: u32,
    },
    Daily {
        hour: u32,
        minute: u32,
    },
    /// days_mask: bit 0 = Monday .. bit 6 = Sunday (at least 1 bit set).
    Weekly {
        days_mask: u8,
        hour: u32,
        minute: u32,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlarmConfig {
    pub enabled: bool,
    pub repeat: AlarmRepeat,
    pub message: String,
    pub sound: bool,
    /// Computed next scheduled trigger timestamp (Unix seconds, local clock).
    pub next_fire_ts: Option<i64>,
    /// Temporary snooze trigger timestamp (does not overwrite recurring schedule).
    #[serde(default)]
    pub snooze_ts: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Note {
    pub id: String,
    pub title: String,
    pub category_id: Option<String>,
    pub color: u32,
    /// Window opacity 77..=255 (30%..=100%).
    pub opacity: u8,
    pub font_size: u16,
    #[serde(default)]
    pub font_family: Option<String>,
    pub pinned: bool,
    #[serde(default)]
    pub docked_right: bool,
    pub is_open: bool,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub created_at: i64,
    pub updated_at: i64,
    pub alarm: Option<AlarmConfig>,
    pub protection: NoteProtection,
}

impl Note {
    pub fn new(title: impl Into<String>, category_id: Option<String>, color: u32, opacity: u8) -> Self {
        let now = chrono::Local::now().timestamp();
        Self {
            id: Uuid::new_v4().to_string(),
            title: title.into(),
            category_id,
            color,
            opacity: opacity.clamp(77, 255),
            font_size: 10,
            font_family: None,
            pinned: false,
            docked_right: false,
            is_open: true,
            x: 180,
            y: 140,
            width: 320,
            height: 320,
            created_at: now,
            updated_at: now,
            alarm: None,
            protection: NoteProtection::None {
                content: String::new(),
                rich_rtf: None,
                images: Vec::new(),
            },
        }
    }

    pub fn is_password_protected(&self) -> bool {
        matches!(self.protection, NoteProtection::Password { .. })
    }

    pub fn resolved_font_family<'a>(&'a self, default_font: &'a str) -> &'a str {
        match self.font_family.as_deref() {
            Some(f) if !f.trim().is_empty() => f,
            _ if !default_font.trim().is_empty() => default_font,
            _ => "Microsoft YaHei UI",
        }
    }

    pub fn plain_content(&self) -> Option<&str> {
        match &self.protection {
            NoteProtection::None { content, .. } => Some(content.as_str()),
            NoteProtection::Password { .. } => None,
        }
    }

    pub fn set_plain_content(&mut self, new_content: String) {
        if let NoteProtection::None {
            content, rich_rtf, ..
        } = &mut self.protection
        {
            *content = new_content;
            *rich_rtf = None;
            self.updated_at = chrono::Local::now().timestamp();
        }
    }

    pub fn all_blob_ids(&self) -> Vec<String> {
        match &self.protection {
            NoteProtection::None { images, .. } => images.iter().map(|i| i.id.clone()).collect(),
            NoteProtection::Password { blob_ids, .. } => blob_ids.clone(),
        }
    }

    pub fn image_count(&self) -> usize {
        match &self.protection {
            NoteProtection::None { images, .. } => images.len(),
            NoteProtection::Password { blob_ids, .. } => blob_ids.len(),
        }
    }

    pub fn display_title(&self) -> String {
        let trimmed = self.title.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
        if let Some(content) = self.plain_content() {
            if let Some(first_line) = content.lines().map(str::trim).find(|l| !l.is_empty()) {
                let mut s: String = first_line.chars().take(24).collect();
                if first_line.chars().count() > 24 {
                    s.push('…');
                }
                return s;
            }
        }
        if self.is_password_protected() {
            "加密便签".to_string()
        } else {
            "无标题便签".to_string()
        }
    }

    pub fn preview_text(&self) -> String {
        match &self.protection {
            NoteProtection::Password { .. } => "🔒 内容已密码保护，打开后输入密码查看".to_string(),
            NoteProtection::None { content, images, .. } => {
                let compact: String = content
                    .replace('\r', " ")
                    .replace('\n', " ")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                if compact.is_empty() {
                    if images.is_empty() {
                        "(空白便签)".to_string()
                    } else {
                        format!("[包含 {} 张图片]", images.len())
                    }
                } else {
                    let mut preview: String = compact.chars().take(72).collect();
                    if compact.chars().count() > 72 {
                        preview.push('…');
                    }
                    preview
                }
            }
        }
    }
}

/// Returns true if the RGB background color is perceptually dark (needs light foreground text).
pub fn is_dark_color(rgb: u32) -> bool {
    let r = ((rgb >> 16) & 0xFF) as f32;
    let g = ((rgb >> 8) & 0xFF) as f32;
    let b = (rgb & 0xFF) as f32;
    let luminance = 0.299 * r + 0.587 * g + 0.114 * b;
    luminance < 135.0
}

/// Slightly darkens (for light notes) or lightens (for dark notes) a background RGB for header/divider bars.
pub fn header_tint(rgb: u32) -> u32 {
    let r = ((rgb >> 16) & 0xFF) as i32;
    let g = ((rgb >> 8) & 0xFF) as i32;
    let b = (rgb & 0xFF) as i32;
    if is_dark_color(rgb) {
        let nr = (r + 14).min(255) as u32;
        let ng = (g + 14).min(255) as u32;
        let nb = (b + 14).min(255) as u32;
        (nr << 16) | (ng << 8) | nb
    } else {
        let nr = (r - 16).max(0) as u32;
        let ng = (g - 16).max(0) as u32;
        let nb = (b - 16).max(0) as u32;
        (nr << 16) | (ng << 8) | nb
    }
}

pub fn border_tint(rgb: u32) -> u32 {
    let r = ((rgb >> 16) & 0xFF) as i32;
    let g = ((rgb >> 8) & 0xFF) as i32;
    let b = (rgb & 0xFF) as i32;
    if is_dark_color(rgb) {
        let nr = (r + 32).min(255) as u32;
        let ng = (g + 32).min(255) as u32;
        let nb = (b + 32).min(255) as u32;
        (nr << 16) | (ng << 8) | nb
    } else {
        let nr = (r - 28).max(0) as u32;
        let ng = (g - 28).max(0) as u32;
        let nb = (b - 28).max(0) as u32;
        (nr << 16) | (ng << 8) | nb
    }
}

/// Harmonious vibrant top accent bar color for any sticky note background RGB.
pub fn accent_for_note(rgb: u32) -> u32 {
    if let Some(p) = COLOR_PRESETS.iter().find(|p| p.rgb == rgb) {
        return p.accent;
    }
    let r = ((rgb >> 16) & 0xFF) as i32;
    let g = ((rgb >> 8) & 0xFF) as i32;
    let b = (rgb & 0xFF) as i32;
    if is_dark_color(rgb) {
        let nr = (r + 80).min(255) as u32;
        let ng = (g + 95).min(255) as u32;
        let nb = (b + 125).min(255) as u32;
        (nr << 16) | (ng << 8) | nb
    } else {
        let nr = (r - 42).max(20) as u32;
        let ng = (g - 56).max(20) as u32;
        let nb = (b - 56).max(20) as u32;
        (nr << 16) | (ng << 8) | nb
    }
}
