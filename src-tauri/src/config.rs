use crate::app_db::AppCatalogDb;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectFallbackConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_protocol")]
    pub protocol: String, // "openai" | "anthropic" | "gemini"
    #[serde(default = "default_base_url")]
    pub base_url: String,
    #[serde(default = "default_model")]
    pub model: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_temperature")]
    pub temperature: f32,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    #[serde(default)]
    pub user_customized: bool,
}

impl Default for DirectFallbackConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            protocol: default_protocol(),
            base_url: default_base_url(),
            model: default_model(),
            api_key: String::new(),
            temperature: default_temperature(),
            timeout_secs: default_timeout_secs(),
            user_customized: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppOffset {
    #[serde(default = "default_right_offset")]
    pub right_offset: f64,
    #[serde(default = "default_bottom_offset")]
    pub bottom_offset: f64,
    #[serde(default)]
    pub custom_dragged: bool,
}

impl Default for AppOffset {
    fn default() -> Self {
        Self {
            right_offset: 58.0,
            bottom_offset: 24.0,
            custom_dragged: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SparkInConfig {
    #[serde(default = "default_app_name")]
    pub app_name: String,
    #[serde(default = "default_hotkey")]
    pub hotkey: String,
    #[serde(default = "default_backup_hotkey")]
    pub backup_hotkey: String,
    /// Primary channel defaults to "direct" (100% standalone Rust HTTP, zero dependency on PromptOptimizer!)
    #[serde(default = "default_channel_mode")]
    pub channel_mode: String, // "direct" | "mcp"
    #[serde(default)]
    pub channel_mode_v2: bool,
    #[serde(default)]
    pub targets_v3: bool,
    #[serde(default = "default_template_id")]
    pub template_id: String,
    #[serde(default = "default_true")]
    pub auto_style_by_app: bool,
    #[serde(default = "default_true")]
    pub im_auto_scene: bool,
    #[serde(default = "default_im_tone_id")]
    pub im_tone_id: String,
    #[serde(default)]
    pub app_templates: HashMap<String, String>,
    #[serde(default)]
    pub custom_instruction: String,
    #[serde(default)]
    pub model_key: String,
    #[serde(default = "default_true")]
    pub auto_snap_uia: bool,
    #[serde(default = "default_true")]
    pub icon_only_visible: bool,
    #[serde(default)]
    pub show_only_when_has_draft: bool,
    #[serde(default = "default_color_theme")]
    pub icon_color_theme: String, // "violet" | "cyan" | "slate"
    #[serde(default)]
    pub direct_fallback: DirectFallbackConfig,
    #[serde(default = "default_targets")]
    pub target_processes: Vec<String>,
    #[serde(default)]
    pub app_offsets: HashMap<String, AppOffset>,
}

fn default_true() -> bool { true }
fn default_app_name() -> String { "SparkIn".to_string() }
fn default_hotkey() -> String { "Alt+E".to_string() }
fn default_backup_hotkey() -> String { "Ctrl+Alt+E".to_string() }
fn default_channel_mode() -> String { "direct".to_string() }
fn default_protocol() -> String { "openai".to_string() }
fn default_template_id() -> String { "wb-agent-concise".to_string() }
fn default_im_tone_id() -> String { "im-smart".to_string() }
fn default_color_theme() -> String { "violet".to_string() }
fn default_base_url() -> String { "https://api.openai.com/v1".to_string() }
fn default_model() -> String { "gpt-4o-mini".to_string() }
fn default_temperature() -> f32 { 0.4 }
fn default_timeout_secs() -> u64 { 60 }
fn default_right_offset() -> f64 { 58.0 }
fn default_bottom_offset() -> f64 { 24.0 }

fn default_targets() -> Vec<String> {
    vec![
        // AI Coding IDEs & Desktop Engineering Agents
        "Antigravity".into(),
        "Antigravity-x64".into(),
        "Cursor".into(),
        "Windsurf".into(),
        "Trae".into(),
        "Qoder".into(),
        "OpenCode".into(),
        "Code".into(),
        "Visual Studio Code".into(),
        "Orca".into(),
        "WorkBuddy".into(),
        "WorkBuddy AI".into(),
        "Zed".into(),
        // Mainstream Native AI Desktop Clients
        "ChatGPT".into(),
        "codex".into(),
        "Claude".into(),
        "Grok Bot".into(),
        "Grok".into(),
        "Muse".into(),
        "Gemini".into(),
        "Doubao".into(),
        "Yuanbao".into(),
        "Kimi".into(),
        "Tongyi".into(),
        "Qianwen".into(),
        "Quark".into(),
        "Cherry Studio".into(),
        "CherryStudio".into(),
        "Chatbox".into(),
        "LM Studio".into(),
        "AnythingLLM".into(),
        "ChatWise".into(),
        "NextChat".into(),
        "LobeChat".into(),
        "DeepSeek".into(),
    ]
}

impl Default for SparkInConfig {
    fn default() -> Self {
        Self {
            app_name: default_app_name(),
            hotkey: default_hotkey(),
            backup_hotkey: default_backup_hotkey(),
            channel_mode: default_channel_mode(),
            channel_mode_v2: true,
            targets_v3: true,
            template_id: default_template_id(),
            auto_style_by_app: true,
            im_auto_scene: true,
            im_tone_id: default_im_tone_id(),
            app_templates: HashMap::new(),
            custom_instruction: String::new(),
            model_key: String::new(),
            auto_snap_uia: true,
            icon_only_visible: true,
            show_only_when_has_draft: false,
            icon_color_theme: default_color_theme(),
            direct_fallback: DirectFallbackConfig::default(),
            target_processes: default_targets(),
            app_offsets: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateMeta {
    pub id: String,
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunLogEntry {
    pub time: String,
    pub channel: String,
    pub template_id: String,
    pub in_chars: usize,
    pub out_chars: usize,
    pub ms: u64,
    pub ok: bool,
    pub error: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrayBadgeState {
    Ready,
    Running,
    Warning,
    Paused,
    Offline,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct InlineMenuContext {
    pub is_inline: bool,
    pub open_below: bool,
    pub target_hwnd: isize,
    pub app_id: String,
    pub app_display_name: String,
    pub category: String,
    pub hotkey_hint: String,
    pub pinned_template_id: String,
    pub auto_template_id: String,
    pub effective_template_id: String,
    pub is_im_family: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSnapshot {
    pub config: SparkInConfig,
    pub engine_online: bool,
    pub mcp_connected: bool,
    pub mcp_contract_verified: bool,
    pub desktop_version: String,
    pub mcp_version: String,
    pub version_drift: bool,
    pub degraded: bool,
    pub is_busy: bool,
    pub has_restore_snapshot: bool,
    pub last_recent_external_app: String,
    pub total_runs: u64,
    pub avg_ms: u64,
    pub templates: Vec<TemplateMeta>,
    pub im_tones: Vec<TemplateMeta>,
    pub recent_logs: Vec<RunLogEntry>,
    pub startup_enabled: bool,
    pub platform: String,
    pub menu_context: InlineMenuContext,
}

pub struct RuntimeStore {
    pub root_dir: PathBuf,
    pub config_path: PathBuf,
    pub app_db: AppCatalogDb,
    pub config: RwLock<SparkInConfig>,
    pub engine_online: RwLock<bool>,
    pub mcp_connected: RwLock<bool>,
    pub mcp_contract_verified: RwLock<bool>,
    pub desktop_version: RwLock<String>,
    pub mcp_version: RwLock<String>,
    pub version_drift: RwLock<bool>,
    pub degraded: RwLock<bool>,
    pub is_busy: RwLock<bool>,
    pub last_recent_app: RwLock<String>,
    pub last_active_target_hwnd: RwLock<isize>,
    pub snapshot_original_draft: RwLock<String>,
    pub snapshot_enhanced_text: RwLock<String>,
    pub snapshot_target_hwnd: RwLock<isize>,
    pub total_runs: RwLock<u64>,
    pub total_ms: RwLock<u64>,
    pub templates: RwLock<Vec<TemplateMeta>>,
    pub recent_logs: RwLock<Vec<RunLogEntry>>,
}

impl RuntimeStore {
    pub fn new() -> Self {
        let root_dir = resolve_root_dir();
        let config_path = root_dir.join("config.json");
        let mut cfg = load_config_from(&config_path);

        let mut dirty = false;
        if !cfg.channel_mode_v2 {
            cfg.channel_mode = "direct".to_string();
            cfg.channel_mode_v2 = true;
            dirty = true;
        }
        if !cfg.targets_v3 {
            for extra in default_targets() {
                if !cfg.target_processes.iter().any(|p| p.eq_ignore_ascii_case(&extra)) {
                    cfg.target_processes.push(extra);
                }
            }
            cfg.targets_v3 = true;
            dirty = true;
        }
        if dirty {
            if let Ok(txt) = serde_json::to_string_pretty(&cfg) {
                let _ = fs::write(&config_path, txt);
            }
        }

        let db_path = root_dir.join("apps.db");
        let app_db = AppCatalogDb::open_and_init(&db_path);
        let synced_targets = app_db.enabled_process_names();
        if !synced_targets.is_empty() {
            cfg.target_processes = synced_targets;
        }
        let default_tpls = crate::templates::builtin_template_metas();

        Self {
            root_dir,
            config_path,
            app_db,
            config: RwLock::new(cfg),
            engine_online: RwLock::new(true),
            mcp_connected: RwLock::new(false),
            mcp_contract_verified: RwLock::new(false),
            desktop_version: RwLock::new(String::new()),
            mcp_version: RwLock::new(String::new()),
            version_drift: RwLock::new(false),
            degraded: RwLock::new(false),
            is_busy: RwLock::new(false),
            last_recent_app: RwLock::new(String::new()),
            last_active_target_hwnd: RwLock::new(0),
            snapshot_original_draft: RwLock::new(String::new()),
            snapshot_enhanced_text: RwLock::new(String::new()),
            snapshot_target_hwnd: RwLock::new(0),
            total_runs: RwLock::new(0),
            total_ms: RwLock::new(0),
            templates: RwLock::new(default_tpls),
            recent_logs: RwLock::new(Vec::new()),
        }
    }

    pub fn save_config(&self) {
        if let Ok(cfg) = self.config.read() {
            if let Ok(txt) = serde_json::to_string_pretty(&*cfg) {
                let _ = fs::write(&self.config_path, txt);
            }
        }
    }

    pub fn is_target_process(&self, proc_name: &str) -> bool {
        if proc_name.is_empty() {
            return false;
        }
        let lower = proc_name.to_lowercase();
        if let Ok(cfg) = self.config.read() {
            for t in &cfg.target_processes {
                let tl = t.trim().to_lowercase();
                if !tl.is_empty() && (lower == tl || (tl.len() >= 5 && lower.contains(&tl))) {
                    return true;
                }
            }
        }
        false
    }

    pub fn push_log(&self, mut entry: RunLogEntry) {
        if entry.time.is_empty() {
            entry.time = now_hms_string();
        }
        if entry.ok {
            if let (Ok(mut r), Ok(mut m)) = (self.total_runs.write(), self.total_ms.write()) {
                *r += 1;
                *m += entry.ms;
            }
        }
        if let Ok(mut logs) = self.recent_logs.write() {
            logs.insert(0, entry);
            if logs.len() > 25 {
                logs.truncate(25);
            }
        }
    }

    pub fn compute_tray_state(&self) -> TrayBadgeState {
        let busy = *self.is_busy.read().unwrap();
        if busy {
            return TrayBadgeState::Running;
        }
        let cfg = self.config.read().unwrap();
        if !cfg.icon_only_visible {
            return TrayBadgeState::Paused;
        }
        let online = *self.engine_online.read().unwrap();
        if !online {
            return TrayBadgeState::Offline;
        }
        let degraded = *self.degraded.read().unwrap();
        if degraded {
            return TrayBadgeState::Warning;
        }
        TrayBadgeState::Ready
    }

    pub fn recent_unwhitelisted_app(&self) -> String {
        let recent = self.last_recent_app.read().unwrap().clone();
        if !recent.is_empty() && !self.is_target_process(&recent) {
            recent
        } else {
            String::new()
        }
    }

    pub fn resolve_style_for_proc(&self, proc_name: &str) -> InlineMenuContext {
        let cfg = self.config.read().unwrap();
        let (app_id, display_name, category) = crate::app_db::resolve_app_meta_by_proc(proc_name);
        let auto_tpl = if cfg.auto_style_by_app {
            crate::app_db::recommended_template_for_category(
                &category,
                proc_name,
                &cfg.template_id,
                &cfg.im_tone_id,
                cfg.im_auto_scene,
            )
        } else if cfg.im_auto_scene
            && (category == "办公协作" || crate::platform::is_im_process_name(proc_name))
        {
            cfg.im_tone_id.clone()
        } else {
            cfg.template_id.clone()
        };

        let pinned = cfg
            .app_templates
            .get(&app_id)
            .or_else(|| cfg.app_templates.get(&proc_name.to_lowercase()))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && s != "auto")
            .unwrap_or_default();

        let effective = if !pinned.is_empty() {
            pinned.clone()
        } else {
            auto_tpl.clone()
        };

        let is_im_family = crate::templates::is_im_template_id(&effective);
        let pl = proc_name.to_lowercase();
        let hotkey_hint = if pl == "weixin" || pl == "wechat" {
            "Ctrl+Alt+E".to_string()
        } else {
            "Alt+E".to_string()
        };

        InlineMenuContext {
            is_inline: false,
            open_below: false,
            target_hwnd: 0,
            app_id,
            app_display_name: display_name,
            category,
            hotkey_hint,
            pinned_template_id: pinned,
            auto_template_id: auto_tpl,
            effective_template_id: effective,
            is_im_family,
        }
    }

    pub fn snapshot(&self, startup_enabled: bool) -> AppSnapshot {
        let cfg = self.config.read().unwrap().clone();
        let external_unlisted = self.recent_unwhitelisted_app();
        let runs = *self.total_runs.read().unwrap();
        let ms = *self.total_ms.read().unwrap();
        let has_snap = !self.snapshot_original_draft.read().unwrap().is_empty();

        AppSnapshot {
            config: cfg,
            engine_online: *self.engine_online.read().unwrap(),
            mcp_connected: *self.mcp_connected.read().unwrap(),
            mcp_contract_verified: *self.mcp_contract_verified.read().unwrap(),
            desktop_version: self.desktop_version.read().unwrap().clone(),
            mcp_version: self.mcp_version.read().unwrap().clone(),
            version_drift: *self.version_drift.read().unwrap(),
            degraded: *self.degraded.read().unwrap(),
            is_busy: *self.is_busy.read().unwrap(),
            has_restore_snapshot: has_snap,
            last_recent_external_app: external_unlisted,
            total_runs: runs,
            avg_ms: if runs > 0 { ms / runs } else { 0 },
            templates: self.templates.read().unwrap().clone(),
            im_tones: crate::templates::builtin_im_tone_metas(),
            recent_logs: self.recent_logs.read().unwrap().clone(),
            startup_enabled,
            platform: std::env::consts::OS.to_string(),
            menu_context: InlineMenuContext::default(),
        }
    }
}

fn resolve_root_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        #[cfg(target_os = "macos")]
        {
            let exe_str = exe.to_string_lossy();
            if exe_str.contains(".app/Contents/MacOS/") {
                if let Ok(home) = std::env::var("HOME") {
                    let app_support = PathBuf::from(home)
                        .join("Library")
                        .join("Application Support")
                        .join("SparkIn");
                    let _ = fs::create_dir_all(&app_support);
                    return app_support;
                }
            }
        }
        if let Some(dir) = exe.parent() {
            if dir.join("config.json").exists() {
                return dir.to_path_buf();
            }
            if let Some(p1) = dir.parent() {
                if let Some(p2) = p1.parent() {
                    if let Some(p3) = p2.parent() {
                        if p3.join("config.json").exists() || p3.join("src-tauri").exists() {
                            return p3.to_path_buf();
                        }
                    }
                }
            }
            return dir.to_path_buf();
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn load_config_from(path: &Path) -> SparkInConfig {
    if path.exists() {
        if let Ok(raw) = fs::read_to_string(path) {
            let trimmed = raw.trim_start_matches('\u{feff}');
            if let Ok(parsed) = serde_json::from_str::<SparkInConfig>(trimmed) {
                return parsed;
            }
        }
    }
    let def = SparkInConfig::default();
    if let Ok(txt) = serde_json::to_string_pretty(&def) {
        let _ = fs::write(path, txt);
    }
    def
}

fn now_hms_string() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let local_secs = secs + 8 * 3600;
    let h = (local_secs / 3600) % 24;
    let m = (local_secs / 60) % 60;
    let s = local_secs % 60;
    format!("{:02}:{:02}:{:02}", h, m, s)
}
