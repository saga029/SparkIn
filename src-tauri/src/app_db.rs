// Pure Rust Embedded SQLite Supported-Applications Catalog
// - Stores SparkIn's curated list of mainstream supported applications (no unrelated system/utility clutter!)
// - Combines with real local installation & running state detection:
//   * Installed on this machine -> checked (enabled) by default!
//   * Not installed on this machine -> unchecked by default!
//   * User manual check/uncheck -> persisted via user_modified = 1!

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScannedApp {
    pub process_name: String,
    pub display_name: String,
    pub exe_path: String,
    pub source: String,
    pub is_running: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SupportedAppRecord {
    pub app_id: String,
    pub display_name: String,
    pub category: String,
    pub primary_proc: String,
    pub exe_path: String,
    pub is_installed: bool,
    pub is_running: bool,
    pub active_hits: i64,
    pub is_enabled: bool,
    pub is_custom: bool,
}

struct CatalogDef {
    app_id: &'static str,
    display_name: &'static str,
    category: &'static str,
    aliases: &'static [&'static str],
    sort_rank: i64,
}

const SUPPORTED_CATALOG: &[CatalogDef] = &[
    // 1. AI Coding IDEs & Engineering Agents
    CatalogDef { app_id: "antigravity", display_name: "Antigravity", category: "AI 编程", aliases: &["Antigravity", "Antigravity-x64", "Antigravity 中文", "AntigravityZh"], sort_rank: 10 },
    CatalogDef { app_id: "workbuddy", display_name: "WorkBuddy", category: "AI 编程", aliases: &["WorkBuddyAI-app", "WorkBuddy", "WorkBuddy AI"], sort_rank: 11 },
    CatalogDef { app_id: "codex", display_name: "ChatGPT / Codex", category: "AI 编程", aliases: &["ChatGPT", "codex", "Codex", "chatgpt-desktop"], sort_rank: 12 },
    CatalogDef { app_id: "opencode", display_name: "OpenCode", category: "AI 编程", aliases: &["OpenCode", "opencode"], sort_rank: 13 },
    CatalogDef { app_id: "cursor", display_name: "Cursor", category: "AI 编程", aliases: &["Cursor"], sort_rank: 14 },
    CatalogDef { app_id: "trae", display_name: "Trae", category: "AI 编程", aliases: &["Trae", "Trae CN"], sort_rank: 15 },
    CatalogDef { app_id: "qoder", display_name: "Qoder", category: "AI 编程", aliases: &["Qoder"], sort_rank: 16 },
    CatalogDef { app_id: "kiro", display_name: "Kiro", category: "AI 编程", aliases: &["Kiro"], sort_rank: 18 },
    CatalogDef { app_id: "devin", display_name: "Devin", category: "AI 编程", aliases: &["Devin"], sort_rank: 19 },
    CatalogDef { app_id: "windsurf", display_name: "Windsurf", category: "AI 编程", aliases: &["Windsurf"], sort_rank: 21 },
    CatalogDef { app_id: "orca", display_name: "Orca", category: "AI 编程", aliases: &["Orca"], sort_rank: 22 },
    CatalogDef { app_id: "vscode", display_name: "VS Code", category: "AI 编程", aliases: &["Code", "Code - Insiders", "Visual Studio Code"], sort_rank: 23 },
    CatalogDef { app_id: "zed", display_name: "Zed", category: "AI 编程", aliases: &["Zed"], sort_rank: 24 },
    CatalogDef { app_id: "idea", display_name: "IntelliJ IDEA", category: "AI 编程", aliases: &["idea64", "idea"], sort_rank: 26 },
    CatalogDef { app_id: "pycharm", display_name: "PyCharm", category: "AI 编程", aliases: &["pycharm64", "pycharm"], sort_rank: 27 },
    CatalogDef { app_id: "webstorm", display_name: "WebStorm", category: "AI 编程", aliases: &["webstorm64", "webstorm"], sort_rank: 28 },

    // 2. Mainstream Native AI Desktop Clients & Agent Workspaces
    CatalogDef { app_id: "grokbot", display_name: "Grok Bot", category: "AI 客户端", aliases: &["Grok Bot", "Grok"], sort_rank: 29 },
    CatalogDef { app_id: "muse", display_name: "Muse", category: "AI 客户端", aliases: &["Muse"], sort_rank: 30 },
    CatalogDef { app_id: "claude", display_name: "Claude Desktop", category: "AI 客户端", aliases: &["Claude"], sort_rank: 31 },
    CatalogDef { app_id: "gemini", display_name: "Google Gemini", category: "AI 客户端", aliases: &["Gemini"], sort_rank: 32 },
    CatalogDef { app_id: "imacopilot", display_name: "ima.copilot", category: "AI 客户端", aliases: &["ima.copilot", "ima"], sort_rank: 33 },
    CatalogDef { app_id: "doubao", display_name: "豆包", category: "AI 客户端", aliases: &["Doubao"], sort_rank: 36 },
    CatalogDef { app_id: "yuanbao", display_name: "腾讯元宝", category: "AI 客户端", aliases: &["Yuanbao"], sort_rank: 37 },
    CatalogDef { app_id: "kimi", display_name: "Kimi", category: "AI 客户端", aliases: &["Kimi"], sort_rank: 38 },
    CatalogDef { app_id: "tongyi", display_name: "通义千问", category: "AI 客户端", aliases: &["Tongyi", "Qianwen"], sort_rank: 39 },
    CatalogDef { app_id: "quark", display_name: "夸克", category: "AI 客户端", aliases: &["Quark"], sort_rank: 40 },
    CatalogDef { app_id: "deepseek", display_name: "DeepSeek", category: "AI 客户端", aliases: &["DeepSeek"], sort_rank: 41 },
    CatalogDef { app_id: "cherrystudio", display_name: "Cherry Studio", category: "AI 客户端", aliases: &["Cherry Studio", "CherryStudio"], sort_rank: 42 },
    CatalogDef { app_id: "chatbox", display_name: "Chatbox", category: "AI 客户端", aliases: &["Chatbox"], sort_rank: 43 },
    CatalogDef { app_id: "lmstudio", display_name: "LM Studio", category: "AI 客户端", aliases: &["LM Studio", "LMStudio"], sort_rank: 44 },
    CatalogDef { app_id: "anythingllm", display_name: "AnythingLLM", category: "AI 客户端", aliases: &["AnythingLLM"], sort_rank: 45 },
    CatalogDef { app_id: "chatwise", display_name: "ChatWise", category: "AI 客户端", aliases: &["ChatWise"], sort_rank: 46 },

    // 3. Collaboration, Knowledge Bases & Web AI Browsers
    CatalogDef { app_id: "feishu", display_name: "飞书 / Lark", category: "办公协作", aliases: &["Feishu", "Lark"], sort_rank: 50 },
    CatalogDef { app_id: "weixin", display_name: "微信", category: "办公协作", aliases: &["Weixin", "WeChat"], sort_rank: 51 },
    CatalogDef { app_id: "wxwork", display_name: "企业微信", category: "办公协作", aliases: &["WXWork", "企业微信"], sort_rank: 52 },
    CatalogDef { app_id: "dingtalk", display_name: "钉钉", category: "办公协作", aliases: &["DingTalk"], sort_rank: 53 },
    CatalogDef { app_id: "slack", display_name: "Slack", category: "办公协作", aliases: &["slack", "Slack"], sort_rank: 54 },
    CatalogDef { app_id: "qq", display_name: "QQ / TIM", category: "办公协作", aliases: &["QQ", "TIM"], sort_rank: 55 },
    CatalogDef { app_id: "telegram", display_name: "Telegram", category: "办公协作", aliases: &["Telegram"], sort_rank: 56 },
    CatalogDef { app_id: "obsidian", display_name: "Obsidian", category: "知识笔记", aliases: &["Obsidian"], sort_rank: 60 },
    CatalogDef { app_id: "notion", display_name: "Notion", category: "知识笔记", aliases: &["Notion"], sort_rank: 61 },
    CatalogDef { app_id: "chrome", display_name: "Google Chrome", category: "网页 AI", aliases: &["chrome", "Google Chrome"], sort_rank: 70 },
    CatalogDef { app_id: "safari", display_name: "Safari", category: "网页 AI", aliases: &["Safari"], sort_rank: 71 },
    CatalogDef { app_id: "msedge", display_name: "Microsoft Edge", category: "网页 AI", aliases: &["msedge", "Microsoft Edge"], sort_rank: 72 },
];

pub struct AppCatalogDb {
    conn: Mutex<Connection>,
}

fn find_catalog_by_proc(proc_name: &str) -> Option<&'static CatalogDef> {
    let lower = proc_name.trim().trim_end_matches(".exe").trim_end_matches(".EXE").to_lowercase();
    SUPPORTED_CATALOG.iter().find(|def| {
        def.app_id == lower || def.aliases.iter().any(|a| a.to_lowercase() == lower)
    })
}

pub fn resolve_app_meta_by_proc(proc_name: &str) -> (String, String, String) {
    let clean = proc_name
        .trim()
        .trim_end_matches(".exe")
        .trim_end_matches(".EXE");
    if let Some(def) = find_catalog_by_proc(clean) {
        return (
            def.app_id.to_string(),
            def.display_name.to_string(),
            def.category.to_string(),
        );
    }
    let lower = clean.to_lowercase();
    let cat = if crate::platform::is_im_process_name(clean) {
        "办公协作"
    } else {
        "自定义"
    };
    let disp = if clean.is_empty() { "当前应用" } else { clean };
    (lower, disp.to_string(), cat.to_string())
}

pub fn recommended_template_for_category(
    category: &str,
    proc_name: &str,
    global_ai_tpl: &str,
    global_im_tpl: &str,
    im_auto_scene: bool,
) -> String {
    if im_auto_scene && (category == "办公协作" || crate::platform::is_im_process_name(proc_name)) {
        return if global_im_tpl.is_empty() {
            "im-smart".to_string()
        } else {
            global_im_tpl.to_string()
        };
    }
    match category {
        "AI 编程" => "wb-coding-deep".to_string(),
        "知识笔记" => "wb-step-plan".to_string(),
        _ => {
            if global_ai_tpl.is_empty() {
                "wb-agent-concise".to_string()
            } else {
                global_ai_tpl.to_string()
            }
        }
    }
}

impl AppCatalogDb {
    pub fn open_and_init(db_path: &Path) -> Self {
        let conn = Connection::open(db_path)
            .or_else(|_| Connection::open_in_memory())
            .expect("failed to initialize SQLite database");

        let _ = conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS supported_apps (
                 app_id        TEXT PRIMARY KEY,
                 display_name  TEXT NOT NULL,
                 category      TEXT NOT NULL DEFAULT 'AI 工具',
                 primary_proc  TEXT NOT NULL,
                 aliases_csv   TEXT NOT NULL,
                 exe_path      TEXT NOT NULL DEFAULT '',
                 sort_rank     INTEGER NOT NULL DEFAULT 100,
                 is_custom     INTEGER NOT NULL DEFAULT 0,
                 is_installed  INTEGER NOT NULL DEFAULT 0,
                 is_running    INTEGER NOT NULL DEFAULT 0,
                 active_hits   INTEGER NOT NULL DEFAULT 0,
                 user_modified INTEGER NOT NULL DEFAULT 0,
                 is_enabled    INTEGER NOT NULL DEFAULT 0
             );",
        );

        let db = Self {
            conn: Mutex::new(conn),
        };
        db.seed_supported_catalog();
        db
    }

    fn seed_supported_catalog(&self) {
        let Ok(mut conn) = self.conn.lock() else {
            return;
        };
        let Ok(tx) = conn.transaction() else {
            return;
        };
        let valid_ids: Vec<&str> = SUPPORTED_CATALOG.iter().map(|d| d.app_id).collect();
        let placeholders = valid_ids
            .iter()
            .map(|id| format!("'{}'", id))
            .collect::<Vec<_>>()
            .join(",");
        let cleanup_sql = format!(
            "DELETE FROM supported_apps WHERE is_custom = 0 AND app_id NOT IN ({})",
            placeholders
        );
        let _ = tx.execute(&cleanup_sql, []);

        for def in SUPPORTED_CATALOG {
            let primary = def.aliases[0];
            let csv = def.aliases.join(",");
            let _ = tx.execute(
                "INSERT INTO supported_apps (app_id, display_name, category, primary_proc, aliases_csv, sort_rank, is_custom)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0)
                 ON CONFLICT(app_id) DO UPDATE SET
                   display_name = excluded.display_name,
                   category = excluded.category,
                   primary_proc = excluded.primary_proc,
                   aliases_csv = excluded.aliases_csv,
                   sort_rank = excluded.sort_rank",
                params![def.app_id, def.display_name, def.category, primary, csv, def.sort_rank],
            );
        }
        let _ = tx.commit();
    }

    /// Match scanned local environment against our Supported Applications Catalog.
    /// - Never pollutes the list with random non-supported processes (PixPin, CC Switch, etc.)!
    /// - For any supported app with user_modified == 0:
    ///   automatically sets is_enabled = 1 if installed/running locally, or 0 if not installed!
    pub fn sync_scanned_apps(&self, scanned: &[ScannedApp]) -> Vec<String> {
        let mut by_lower: HashMap<String, &ScannedApp> = HashMap::new();
        for s in scanned {
            let key = s
                .process_name
                .trim()
                .trim_end_matches(".exe")
                .trim_end_matches(".EXE")
                .to_lowercase();
            if key.is_empty() {
                continue;
            }
            if let Some(prev) = by_lower.get(&key) {
                if !prev.is_running && s.is_running {
                    by_lower.insert(key, s);
                }
            } else {
                by_lower.insert(key, s);
            }
        }

        if let Ok(mut conn) = self.conn.lock() {
            if let Ok(tx) = conn.transaction() {
                let mut rows_meta: Vec<(String, String)> = Vec::new();
                if let Ok(mut stmt) = tx.prepare("SELECT app_id, aliases_csv FROM supported_apps") {
                    if let Ok(mapped) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
                        for pair in mapped.flatten() {
                            rows_meta.push(pair);
                        }
                    }
                }

                for (app_id, aliases_csv) in rows_meta {
                    let mut found_installed = false;
                    let mut found_running = false;
                    let mut found_path = String::new();
                    let mut active_proc = String::new();

                    for alias in aliases_csv.split(',') {
                        let al = alias.trim().to_lowercase();
                        if let Some(hit) = by_lower.get(&al) {
                            found_installed = true;
                            if hit.is_running {
                                found_running = true;
                                active_proc = hit.process_name.clone();
                            }
                            if found_path.is_empty() && !hit.exe_path.is_empty() {
                                found_path = hit.exe_path.clone();
                            }
                        }
                    }

                    let inst_i = if found_installed || found_running { 1 } else { 0 };
                    let run_i = if found_running { 1 } else { 0 };

                    let _ = tx.execute(
                        "UPDATE supported_apps SET
                           is_installed = ?2,
                           is_running = ?3,
                           exe_path = CASE WHEN length(?4) > 0 THEN ?4 ELSE exe_path END,
                           primary_proc = CASE WHEN length(?5) > 0 THEN ?5 ELSE primary_proc END,
                           is_enabled = CASE WHEN user_modified = 0 THEN ?2 ELSE is_enabled END
                         WHERE app_id = ?1",
                        params![app_id, inst_i, run_i, found_path, active_proc],
                    );
                }
                let _ = tx.commit();
            }
        }

        self.enabled_process_names()
    }

    /// Update activity counter ONLY for apps already in our supported catalog (never inserts random junk apps!)
    pub fn bump_activity(&self, proc_name: &str) {
        let lower = proc_name.trim().to_lowercase();
        if lower.is_empty() {
            return;
        }
        let app_id = if let Some(def) = find_catalog_by_proc(&lower) {
            def.app_id.to_string()
        } else {
            lower
        };
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "UPDATE supported_apps SET
                   is_installed = 1,
                   is_running = 1,
                   active_hits = active_hits + 1
                 WHERE app_id = ?1",
                params![app_id],
            );
        }
    }

    /// Toggle an app by app_id or process_name (marks user_modified = 1 so user choice is always preserved)
    pub fn set_enabled(&self, id_or_proc: &str, enabled: bool) -> Vec<String> {
        let clean = id_or_proc
            .trim()
            .trim_end_matches(".exe")
            .trim_end_matches(".EXE")
            .trim();
        if !clean.is_empty() {
            let en_i = if enabled { 1 } else { 0 };
            if let Ok(conn) = self.conn.lock() {
                if let Some(def) = find_catalog_by_proc(clean) {
                    let _ = conn.execute(
                        "UPDATE supported_apps SET is_enabled = ?2, user_modified = 1 WHERE app_id = ?1",
                        params![def.app_id, en_i],
                    );
                } else {
                    let app_id = clean.to_lowercase();
                    let updated = conn
                        .execute(
                            "UPDATE supported_apps SET is_enabled = ?2, user_modified = 1 WHERE app_id = ?1",
                            params![app_id, en_i],
                        )
                        .unwrap_or(0);
                    if updated == 0 && enabled {
                        let _ = conn.execute(
                            "INSERT INTO supported_apps (app_id, display_name, category, primary_proc, aliases_csv, sort_rank, is_custom, is_installed, user_modified, is_enabled)
                             VALUES (?1, ?2, '自定义', ?2, ?2, 95, 1, 1, 1, 1)",
                            params![app_id, clean],
                        );
                    }
                }
            }
        }
        self.enabled_process_names()
    }

    pub fn enabled_process_names(&self) -> Vec<String> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let mut out: Vec<String> = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT aliases_csv FROM supported_apps WHERE is_enabled = 1 ORDER BY sort_rank ASC",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                for csv in rows.flatten() {
                    for alias in csv.split(',') {
                        let a = alias.trim();
                        if !a.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(a)) {
                            out.push(a.to_string());
                        }
                    }
                }
            }
        }
        out
    }

    pub fn query_apps(&self, keyword: &str, filter: &str) -> Vec<SupportedAppRecord> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let kw = keyword.trim().to_lowercase();
        let like_pat = format!("%{}%", kw);

        let where_clause = match filter {
            "installed" => "is_installed = 1 AND (?1 = '' OR lower(display_name) LIKE ?2 OR lower(aliases_csv) LIKE ?2 OR lower(category) LIKE ?2)",
            "enabled"   => "is_enabled = 1 AND (?1 = '' OR lower(display_name) LIKE ?2 OR lower(aliases_csv) LIKE ?2 OR lower(category) LIKE ?2)",
            _           => "(?1 = '' OR lower(display_name) LIKE ?2 OR lower(aliases_csv) LIKE ?2 OR lower(category) LIKE ?2)",
        };

        let sql = format!(
            "SELECT app_id, display_name, category, primary_proc, exe_path, is_installed, is_running, active_hits, is_enabled, is_custom
             FROM supported_apps
             WHERE {}
             ORDER BY is_installed DESC, is_running DESC, is_enabled DESC, sort_rank ASC, display_name COLLATE NOCASE ASC",
            where_clause
        );

        let mut list = Vec::new();
        if let Ok(mut stmt) = conn.prepare(&sql) {
            if let Ok(rows) = stmt.query_map(params![kw, like_pat], |r| {
                Ok(SupportedAppRecord {
                    app_id: r.get(0)?,
                    display_name: r.get(1)?,
                    category: r.get(2)?,
                    primary_proc: r.get(3)?,
                    exe_path: r.get(4)?,
                    is_installed: r.get::<_, i64>(5)? != 0,
                    is_running: r.get::<_, i64>(6)? != 0,
                    active_hits: r.get(7)?,
                    is_enabled: r.get::<_, i64>(8)? != 0,
                    is_custom: r.get::<_, i64>(9)? != 0,
                })
            }) {
                for rec in rows.flatten() {
                    list.push(rec);
                }
            }
        }
        list
    }
}
