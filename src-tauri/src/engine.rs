// Pure Rust Standalone Multi-Protocol Enhance Engine (Zero Node.js / Zero Source App Dependency!)
// 1. Primary Built-in Rust HTTP Client (OpenAI-Compatible / Anthropic / Gemini + Dynamic /models discovery)
// 2. Optional Opt-in External MCP stdio JSON-RPC Adapter (auto-degrades cleanly if source app is uninstalled)

use crate::config::{DirectFallbackConfig, RunLogEntry, RuntimeStore, TemplateMeta};
use crate::platform::TargetSceneInfo;
use crate::templates::{
    build_direct_prompt_pair, build_im_prompt_pair, build_mcp_template_payload,
    builtin_template_metas, clean_and_validate_output, is_im_template_id, SPARKIN_TEMPLATES,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnhanceResult {
    pub output: String,
    pub elapsed_ms: u64,
    pub channel: String,
    pub template_id: String,
}

#[derive(Debug, Clone)]
pub struct UpstreamVersionInfo {
    pub mcp_entry: Option<PathBuf>,
    pub mcp_version: String,
    pub desktop_version: String,
    pub version_drift: bool,
}

pub fn inspect_upstream_versions() -> UpstreamVersionInfo {
    let mut mcp_version = String::new();
    let mut mcp_entry = None;
    let mut desktop_version = String::new();

    let mut mcp_dirs: Vec<PathBuf> = Vec::new();
    if let Ok(env_dir) = std::env::var("PO_MCP_DIR") {
        mcp_dirs.push(PathBuf::from(env_dir));
    }
    if cfg!(target_os = "windows") {
        if let Ok(appdata) = std::env::var("APPDATA") {
            mcp_dirs.push(PathBuf::from(appdata).join("npm/node_modules/@prompt-optimizer/mcp-server"));
        }
    } else {
        mcp_dirs.push(PathBuf::from("/usr/local/lib/node_modules/@prompt-optimizer/mcp-server"));
        mcp_dirs.push(PathBuf::from("/opt/homebrew/lib/node_modules/@prompt-optimizer/mcp-server"));
        if let Ok(home) = std::env::var("HOME") {
            mcp_dirs.push(PathBuf::from(home).join(".npm-global/lib/node_modules/@prompt-optimizer/mcp-server"));
        }
    }

    for dir in mcp_dirs {
        let pkg_path = dir.join("package.json");
        if pkg_path.exists() {
            if let Ok(raw) = fs::read_to_string(&pkg_path) {
                if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                    mcp_version = v.get("version").and_then(|s| s.as_str()).unwrap_or("").to_string();
                }
            }
            let entry = dir.join("bin/prompt-optimizer-product-mcp.cjs");
            if entry.exists() {
                mcp_entry = Some(entry);
                break;
            }
        }
    }

    let mut asar_paths: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "windows") {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            asar_paths.push(PathBuf::from(local).join("Programs/PromptOptimizer/resources/app.asar"));
        }
    } else if cfg!(target_os = "macos") {
        asar_paths.push(PathBuf::from("/Applications/PromptOptimizer.app/Contents/Resources/app.asar"));
    } else {
        asar_paths.push(PathBuf::from("/opt/PromptOptimizer/resources/app.asar"));
    }

    for asar in asar_paths {
        if let Some(ver) = read_asar_package_version(&asar) {
            desktop_version = ver;
            break;
        }
    }

    let version_drift = !desktop_version.is_empty()
        && !mcp_version.is_empty()
        && desktop_version != mcp_version;

    UpstreamVersionInfo {
        mcp_entry,
        mcp_version,
        desktop_version,
        version_drift,
    }
}

fn read_asar_package_version(asar_path: &PathBuf) -> Option<String> {
    let mut f = File::open(asar_path).ok()?;
    let mut hdr = [0u8; 16];
    f.read_exact(&mut hdr).ok()?;
    let header_size = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as u64;
    let json_len = u32::from_le_bytes([hdr[12], hdr[13], hdr[14], hdr[15]]) as usize;
    if json_len == 0 || json_len > 16 * 1024 * 1024 {
        return None;
    }
    let mut jbuf = vec![0u8; json_len];
    f.read_exact(&mut jbuf).ok()?;
    let tree: Value = serde_json::from_slice(&jbuf).ok()?;
    let pkg = tree.get("files")?.get("package.json")?;
    let size = pkg.get("size")?.as_u64()? as usize;
    let offset_str = pkg.get("offset")?.as_str()?;
    let offset: u64 = offset_str.parse().ok()?;
    if size == 0 || size > 65536 {
        return None;
    }
    f.seek(SeekFrom::Start(8 + header_size + offset)).ok()?;
    let mut pbuf = vec![0u8; size];
    f.read_exact(&mut pbuf).ok()?;
    let pkg_json: Value = serde_json::from_slice(&pbuf).ok()?;
    pkg_json.get("version")?.as_str().map(|s| s.to_string())
}

fn build_http_client(base_url: &str, timeout_secs: u64) -> Result<reqwest::Client, String> {
    let secs = timeout_secs.clamp(5, 600);
    let mut builder = reqwest::Client::builder().timeout(Duration::from_secs(secs));
    // Bypass system proxy for localhost/127.0.0.1/LAN private gateways; respect OS proxy for public cloud APIs
    if base_url.contains("127.0.0.1") || base_url.contains("localhost") || base_url.contains("172.") || base_url.contains("192.168.") {
        builder = builder.no_proxy();
    }
    builder
        .build()
        .map_err(|e| format!("HTTP 客户端初始化失败: {}", e))
}

// ---------------- Dynamic Model List Discovery (GET /models) ----------------
pub async fn fetch_direct_models(cfg: &DirectFallbackConfig) -> Result<Vec<String>, String> {
    let base = cfg.base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("请先填写接口地址".into());
    }
    let client = build_http_client(base, 15)?;
    let proto = cfg.protocol.to_lowercase();
    let key = cfg.api_key.trim();

    let req = if proto == "gemini" {
        let url = if key.is_empty() {
            format!("{}/models", base)
        } else {
            format!("{}/models?key={}", base, key)
        };
        client.get(&url)
    } else if proto == "anthropic" {
        let url = format!("{}/models", base);
        let mut r = client.get(&url).header("anthropic-version", "2023-06-01");
        if !key.is_empty() {
            r = r.header("x-api-key", key);
        }
        r
    } else {
        let url = format!("{}/models", base);
        let mut r = client.get(&url);
        if !key.is_empty() {
            r = r.bearer_auth(key);
        }
        r
    };

    let resp = req
        .send()
        .await
        .map_err(|e| format!("拉取模型列表失败: {}", e))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        let preview: String = text.chars().take(120).collect();
        return Err(format!("HTTP {}: {}", status.as_u16(), preview));
    }

    let parsed: Value = serde_json::from_str(&text).map_err(|_| "返回数据不是有效 JSON".to_string())?;
    let mut models: Vec<String> = Vec::new();

    if let Some(arr) = parsed.get("data").and_then(|d| d.as_array()) {
        for item in arr {
            if let Some(id) = item.get("id").and_then(|s| s.as_str()) {
                if !id.is_empty() {
                    models.push(id.to_string());
                }
            }
        }
    } else if let Some(arr) = parsed.get("models").and_then(|d| d.as_array()) {
        for item in arr {
            if let Some(name) = item.get("name").or_else(|| item.get("id")).and_then(|s| s.as_str()) {
                let clean = name.strip_prefix("models/").unwrap_or(name);
                if !clean.is_empty() {
                    models.push(clean.to_string());
                }
            }
        }
    }

    if models.is_empty() {
        return Err("接口未返回可用模型列表，可直接手动输入模型名称".into());
    }
    Ok(models)
}

// ---------------- Primary Standalone Rust Multi-Protocol Direct Client ----------------
pub async fn run_direct_gateway(
    draft: &str,
    template_id: &str,
    custom_instruction: &str,
    scene: Option<&TargetSceneInfo>,
    cfg: &DirectFallbackConfig,
) -> Result<EnhanceResult, String> {
    let base = cfg.base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("直连接口地址为空".into());
    }
    let model = if cfg.model.trim().is_empty() {
        "gpt-4o-mini"
    } else {
        cfg.model.trim()
    };

    let client = build_http_client(base, cfg.timeout_secs)?;
    let (sys_prompt, usr_prompt) = if is_im_template_id(template_id) {
        let (app_nm, rcpt) = scene
            .map(|s| (s.app_name.as_str(), s.recipient_hint.as_str()))
            .unwrap_or(("微信/IM", ""));
        build_im_prompt_pair(template_id, draft, app_nm, rcpt, custom_instruction)
    } else {
        build_direct_prompt_pair(template_id, draft, custom_instruction)
    };
    let proto = cfg.protocol.to_lowercase();
    let key = cfg.api_key.trim();
    let temp = cfg.temperature.clamp(0.0, 2.0);

    let t0 = Instant::now();

    let raw_content = if proto == "anthropic" {
        let url = if base.ends_with("/messages") {
            base.to_string()
        } else {
            format!("{}/messages", base)
        };
        let payload = json!({
            "model": model,
            "max_tokens": 2048,
            "temperature": temp,
            "system": sys_prompt,
            "messages": [
                { "role": "user", "content": usr_prompt }
            ]
        });
        let mut req = client
            .post(&url)
            .header("anthropic-version", "2023-06-01")
            .json(&payload);
        if !key.is_empty() {
            req = req.header("x-api-key", key);
        }
        let resp = req.send().await.map_err(|e| format!("Anthropic 请求失败: {}", e))?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| e.to_string())?;
        if !status.is_success() {
            let preview: String = text.chars().take(160).collect();
            return Err(format!("HTTP {}: {}", status.as_u16(), preview));
        }
        let parsed: Value = serde_json::from_str(&text).map_err(|_| "非 JSON 响应".to_string())?;
        parsed
            .get("content")
            .and_then(|c| c.as_array())
            .and_then(|arr| {
                arr.iter()
                    .find(|blk| blk.get("type").and_then(|t| t.as_str()) == Some("text"))
                    .or_else(|| arr.first())
            })
            .and_then(|blk| blk.get("text"))
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_string()
    } else if proto == "gemini" {
        let url = if key.is_empty() {
            format!("{}/models/{}:generateContent", base, model)
        } else {
            format!("{}/models/{}:generateContent?key={}", base, model, key)
        };
        let payload = json!({
            "systemInstruction": {
                "parts": [{ "text": sys_prompt }]
            },
            "contents": [{
                "role": "user",
                "parts": [{ "text": usr_prompt }]
            }],
            "generationConfig": {
                "temperature": temp
            }
        });
        let resp = client
            .post(&url)
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("Gemini 请求失败: {}", e))?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| e.to_string())?;
        if !status.is_success() {
            let preview: String = text.chars().take(160).collect();
            return Err(format!("HTTP {}: {}", status.as_u16(), preview));
        }
        let parsed: Value = serde_json::from_str(&text).map_err(|_| "非 JSON 响应".to_string())?;
        let parts_opt = parsed
            .get("candidates")
            .and_then(|c| c.get(0))
            .and_then(|c| c.get("content"))
            .and_then(|c| c.get("parts"))
            .and_then(|p| p.as_array());
        if let Some(parts) = parts_opt {
            // Skip internal reasoning blocks (`"thought": true`) emitted by Gemini thinking models
            let mut answer_chunks: Vec<&str> = Vec::new();
            let mut fallback_chunks: Vec<&str> = Vec::new();
            for part in parts {
                let is_thought = part.get("thought").and_then(|b| b.as_bool()).unwrap_or(false);
                if let Some(t) = part.get("text").and_then(|s| s.as_str()) {
                    if !t.trim().is_empty() {
                        if is_thought {
                            fallback_chunks.push(t);
                        } else {
                            answer_chunks.push(t);
                        }
                    }
                }
            }
            if !answer_chunks.is_empty() {
                answer_chunks.join("\n")
            } else {
                fallback_chunks.join("\n")
            }
        } else {
            String::new()
        }
    } else {
        // Default: OpenAI-Compatible Chat Completions
        let url = if base.ends_with("/chat/completions") {
            base.to_string()
        } else {
            format!("{}/chat/completions", base)
        };
        let payload = json!({
            "model": model,
            "messages": [
                { "role": "system", "content": sys_prompt },
                { "role": "user", "content": usr_prompt }
            ],
            "temperature": temp,
            "stream": false
        });
        let mut req = client.post(&url).json(&payload);
        if !key.is_empty() {
            req = req.bearer_auth(key);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("直连请求失败 ({}): {}", base, e))?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| format!("读取响应失败: {}", e))?;
        if !status.is_success() {
            let preview: String = text.chars().take(160).collect();
            return Err(format!("HTTP {}: {}", status.as_u16(), preview));
        }
        let parsed: Value = serde_json::from_str(&text).map_err(|_| "非 JSON 响应".to_string())?;
        parsed
            .get("choices")
            .and_then(|c| c.get(0))
            .and_then(|c| c.get("message"))
            .and_then(|m| m.get("content"))
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_string()
    };

    let clean = clean_and_validate_output(&raw_content)?;
    Ok(EnhanceResult {
        output: clean,
        elapsed_ms: t0.elapsed().as_millis() as u64,
        channel: "direct".into(),
        template_id: template_id.to_string(),
    })
}

// ---------------- Optional Opt-In External MCP Stdio Adapter ----------------
fn resolve_node_binary() -> String {
    if cfg!(target_os = "windows") {
        let p = PathBuf::from("C:\\Program Files\\nodejs\\node.exe");
        if p.exists() {
            return p.to_string_lossy().to_string();
        }
        "node.exe".into()
    } else {
        for cand in &["/opt/homebrew/bin/node", "/usr/local/bin/node", "/usr/bin/node"] {
            if PathBuf::from(cand).exists() {
                return cand.to_string();
            }
        }
        "node".into()
    }
}

struct McpStdioSession {
    child: tokio::process::Child,
    stdin: tokio::process::ChildStdin,
    lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    next_id: u64,
}

impl McpStdioSession {
    async fn spawn(entry: &PathBuf) -> Result<Self, String> {
        let mut cmd = Command::new(resolve_node_binary());
        cmd.arg(entry)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());

        #[cfg(target_os = "windows")]
        {
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("无法启动外部 MCP 服务: {}", e))?;
        let stdin = child.stdin.take().ok_or("MCP stdin missing")?;
        let stdout = child.stdout.take().ok_or("MCP stdout missing")?;
        let lines = BufReader::new(stdout).lines();

        let mut sess = Self {
            child,
            stdin,
            lines,
            next_id: 1,
        };

        sess.rpc(
            "initialize",
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "sparkin-rust-mcp", "version": "1.0.0" }
            }),
            true,
        )
        .await?;

        let _ = sess.rpc("notifications/initialized", json!({}), false).await;
        Ok(sess)
    }

    async fn rpc(&mut self, method: &str, params: Value, expect_reply: bool) -> Result<Value, String> {
        if !expect_reply {
            let line = format!(
                "{}\n",
                json!({ "jsonrpc": "2.0", "method": method, "params": params })
            );
            self.stdin
                .write_all(line.as_bytes())
                .await
                .map_err(|e| e.to_string())?;
            let _ = self.stdin.flush().await;
            return Ok(Value::Null);
        }

        let id = self.next_id;
        self.next_id += 1;
        let req_line = format!(
            "{}\n",
            json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
        );
        self.stdin
            .write_all(req_line.as_bytes())
            .await
            .map_err(|e| format!("写入 MCP 失败: {}", e))?;
        let _ = self.stdin.flush().await;

        let fut = async {
            while let Ok(Some(line)) = self.lines.next_line().await {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Ok(msg) = serde_json::from_str::<Value>(trimmed) {
                    if msg.get("id").and_then(|v| v.as_u64()) == Some(id) {
                        return Ok(msg);
                    }
                }
            }
            Err("MCP 服务提前断开".to_string())
        };

        tokio::time::timeout(Duration::from_secs(60), fut)
            .await
            .map_err(|_| format!("MCP 响应超时 ({})", method))?
    }

    async fn call_tool(&mut self, name: &str, args: Value) -> Result<Value, String> {
        let msg = self
            .rpc("tools/call", json!({ "name": name, "arguments": args }), true)
            .await?;
        if let Some(err) = msg.get("error") {
            return Err(err.to_string());
        }
        let res = msg.get("result").cloned().unwrap_or(Value::Null);
        let is_err = res.get("isError").and_then(|b| b.as_bool()).unwrap_or(false);
        let sc = res.get("structuredContent").cloned().unwrap_or_else(|| {
            res.get("content")
                .and_then(|c| c.get(0))
                .and_then(|c| c.get("text"))
                .and_then(|t| t.as_str())
                .and_then(|t| serde_json::from_str::<Value>(t).ok())
                .unwrap_or(Value::Null)
        });
        if is_err {
            let em = sc
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(|s| s.as_str())
                .unwrap_or("MCP 工具返回错误");
            return Err(em.to_string());
        }
        Ok(sc)
    }

    async fn shutdown(mut self, conn_id: Option<&str>) {
        if let Some(cid) = conn_id {
            let _ = self
                .call_tool("po_sources_close", json!({ "connectionId": cid }))
                .await;
        }
        let _ = self.child.kill().await;
    }
}

pub async fn probe_and_sync_health(store: &Arc<RuntimeStore>) {
    let ver = inspect_upstream_versions();
    *store.desktop_version.write().unwrap() = ver.desktop_version.clone();
    *store.mcp_version.write().unwrap() = ver.mcp_version.clone();
    *store.version_drift.write().unwrap() = ver.version_drift;

    let mode = store.config.read().unwrap().channel_mode.clone();
    // Standalone Direct Mode (default): 0 subprocess spawns, always ready with built-in clean-room templates!
    if mode != "mcp" {
        *store.templates.write().unwrap() = builtin_template_metas();
        *store.mcp_connected.write().unwrap() = false;
        *store.engine_online.write().unwrap() = true;
        *store.degraded.write().unwrap() = false;
        return;
    }

    if let Some(entry) = ver.mcp_entry {
        if let Ok(mut sess) = McpStdioSession::spawn(&entry).await {
            let cat_ok = sess
                .call_tool("po_catalog", json!({}))
                .await
                .map(|c| c.get("runContracts").and_then(|r| r.get("optimize")).is_some())
                .unwrap_or(false);
            *store.mcp_contract_verified.write().unwrap() = cat_ok;

            if let Ok(opened) = sess
                .call_tool("po_sources_open", json!({ "access": "write" }))
                .await
            {
                if let Some(conn) = opened.get("connectionId").and_then(|s| s.as_str()) {
                    let conn_id = conn.to_string();

                    if let Ok(mres) = sess
                        .call_tool(
                            "po_query",
                            json!({
                                "connectionId": conn_id,
                                "domain": "models",
                                "operation": "getEnabledModels",
                                "arguments": []
                            }),
                        )
                        .await
                    {
                        let mut rev = mres
                            .get("revision")
                            .and_then(|s| s.as_str())
                            .unwrap_or("")
                            .to_string();

                        for def in SPARKIN_TEMPLATES {
                            if !def.id.starts_with("wb-") {
                                continue;
                            }
                            if let Ok(mut_res) = sess
                                .call_tool(
                                    "po_mutate",
                                    json!({
                                        "connectionId": conn_id,
                                        "expectedRevision": rev,
                                        "requestKey": format!("si-tpl-{}-{}", def.id, rev),
                                        "domain": "templates",
                                        "operation": "saveTemplate",
                                        "arguments": [build_mcp_template_payload(def)]
                                    }),
                                )
                                .await
                            {
                                if let Some(nr) = mut_res.get("revision").and_then(|s| s.as_str()) {
                                    rev = nr.to_string();
                                }
                            }
                        }

                        if let Ok(tres) = sess
                            .call_tool(
                                "po_query",
                                json!({
                                    "connectionId": conn_id,
                                    "domain": "templates",
                                    "operation": "listTemplates",
                                    "arguments": []
                                }),
                            )
                            .await
                        {
                            let mut merged = builtin_template_metas();
                            if let Some(tarr) = tres.get("result").and_then(|a| a.as_array()) {
                                for item in tarr {
                                    let ttype = item
                                        .get("metadata")
                                        .and_then(|m| m.get("templateType"))
                                        .and_then(|s| s.as_str())
                                        .unwrap_or("");
                                    let tid = item.get("id").and_then(|s| s.as_str()).unwrap_or("");
                                    let is_builtin = item.get("isBuiltin").and_then(|b| b.as_bool()).unwrap_or(false);
                                    if ttype == "userOptimize"
                                        && !is_builtin
                                        && !tid.is_empty()
                                        && !merged.iter().any(|x| x.id == tid)
                                    {
                                        merged.push(TemplateMeta {
                                            id: tid.to_string(),
                                            name: item
                                                .get("name")
                                                .and_then(|s| s.as_str())
                                                .unwrap_or(tid)
                                                .to_string(),
                                            description: item
                                                .get("metadata")
                                                .and_then(|m| m.get("description"))
                                                .and_then(|s| s.as_str())
                                                .unwrap_or("")
                                                .to_string(),
                                        });
                                    }
                                }
                            }
                            *store.templates.write().unwrap() = merged;
                        }
                    }
                    *store.mcp_connected.write().unwrap() = true;
                    *store.engine_online.write().unwrap() = true;
                    sess.shutdown(Some(&conn_id)).await;
                    return;
                }
            }
            sess.shutdown(None).await;
        }
    }

    // Source app uninstalled or MCP offline -> keep built-in direct engine online seamlessly!
    *store.templates.write().unwrap() = builtin_template_metas();
    *store.mcp_connected.write().unwrap() = false;
    let fallback_on = store.config.read().unwrap().direct_fallback.enabled;
    *store.engine_online.write().unwrap() = fallback_on;
}

async fn run_via_external_mcp(draft: &str, template_id: &str, model_pref: &str) -> Result<EnhanceResult, String> {
    let ver = inspect_upstream_versions();
    let entry = ver.mcp_entry.ok_or("未检测到外部 MCP 组件")?;
    let mut sess = McpStdioSession::spawn(&entry).await?;

    let opened = sess
        .call_tool("po_sources_open", json!({ "access": "write" }))
        .await?;
    let conn_id = opened
        .get("connectionId")
        .and_then(|s| s.as_str())
        .ok_or("MCP 未返回数据源连接（源应用数据可能已卸载清理）")?
        .to_string();

    let res = async {
        let mres = sess
            .call_tool(
                "po_query",
                json!({
                    "connectionId": conn_id,
                    "domain": "models",
                    "operation": "getEnabledModels",
                    "arguments": []
                }),
            )
            .await?;
        let rev = mres
            .get("revision")
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_string();
        let arr = mres
            .get("result")
            .and_then(|a| a.as_array())
            .ok_or("MCP 无已启用模型")?;

        let mut chosen_model = String::new();
        for m in arr {
            let id = m.get("id").and_then(|s| s.as_str()).unwrap_or("");
            if !model_pref.is_empty() && id == model_pref {
                chosen_model = id.to_string();
                break;
            }
            if chosen_model.is_empty() {
                chosen_model = id.to_string();
            }
        }
        if chosen_model.is_empty() {
            return Err("MCP 中没有可用模型".into());
        }

        let t0 = Instant::now();
        let started = sess
            .call_tool(
                "po_runs_start",
                json!({
                    "connectionId": conn_id,
                    "expectedRevision": rev,
                    "requestKey": format!("si-run-{}", t0.elapsed().as_nanos()),
                    "input": {
                        "kind": "optimize",
                        "request": {
                            "targetPrompt": draft,
                            "optimizationMode": "user",
                            "modelKey": chosen_model,
                            "templateId": template_id
                        }
                    }
                }),
            )
            .await?;

        let run_id = started
            .get("runId")
            .or_else(|| started.get("id"))
            .and_then(|s| s.as_str())
            .ok_or("MCP 未返回 runId")?
            .to_string();

        let mut cur = started;
        for _ in 0..500 {
            let st = cur.get("status").and_then(|s| s.as_str()).unwrap_or("");
            if st == "succeeded" {
                break;
            }
            if st == "failed" || st == "cancelled" || st == "interrupted" {
                let em = cur
                    .get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(|s| s.as_str())
                    .unwrap_or("MCP 优化失败");
                return Err(em.to_string());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
            cur = sess
                .call_tool(
                    "po_runs_get",
                    json!({ "connectionId": conn_id, "runId": run_id }),
                )
                .await?;
        }

        let raw_out = cur
            .get("output")
            .and_then(|o| {
                o.as_str().map(|s| s.to_string()).or_else(|| {
                    o.get("optimizedPrompt")
                        .or_else(|| o.get("prompt"))
                        .or_else(|| o.get("text"))
                        .and_then(|s| s.as_str())
                        .map(|s| s.to_string())
                })
            })
            .unwrap_or_default();

        let clean = clean_and_validate_output(&raw_out)?;
        Ok(EnhanceResult {
            output: clean,
            elapsed_ms: t0.elapsed().as_millis() as u64,
            channel: "mcp".into(),
            template_id: template_id.to_string(),
        })
    }
    .await;

    sess.shutdown(Some(&conn_id)).await;
    res
}

pub async fn execute_enhance(
    store: &Arc<RuntimeStore>,
    prompt: &str,
    template_override: Option<String>,
    scene: Option<TargetSceneInfo>,
    variation: bool,
) -> Result<EnhanceResult, String> {
    let raw_draft = prompt.trim_start_matches('\u{feff}').trim();
    if raw_draft.is_empty() {
        return Err("输入框内容为空".into());
    }

    let (mode, tpl_id, custom_inst, model_key, direct_cfg, use_im_scene) = {
        let chosen_tpl = match template_override {
            Some(ov) if !ov.trim().is_empty() => ov,
            _ => {
                if let Some(ref sc) = scene {
                    if !sc.app_name.is_empty() {
                        store
                            .resolve_style_for_proc(&sc.app_name)
                            .effective_template_id
                    } else {
                        store.config.read().unwrap().template_id.clone()
                    }
                } else {
                    store.config.read().unwrap().template_id.clone()
                }
            }
        };
        let cfg = store.config.read().unwrap();
        let is_im_mode = is_im_template_id(&chosen_tpl);
        (
            cfg.channel_mode.clone(),
            chosen_tpl,
            cfg.custom_instruction.clone(),
            cfg.model_key.clone(),
            cfg.direct_fallback.clone(),
            is_im_mode,
        )
    };

    let effective_draft = if variation {
        if use_im_scene {
            format!(
                "{}\n（改写提示：请换一种更自然简洁、分寸感更好的聊天措辞表达上述意思，不要在输出中保留本括号提示）",
                raw_draft
            )
        } else {
            format!(
                "{}\n（改写提示：请换一种更干脆利落、切中要害的指令组织方式表述上述意图，不要在输出中保留本括号提示）",
                raw_draft
            )
        }
    } else {
        raw_draft.to_string()
    };

    // Primary Standalone Path ("direct" is default, and IM message polishing always uses standalone Direct HTTP):
    if mode != "mcp" || use_im_scene {
        let ch_tag = if use_im_scene { "im-direct" } else { "direct" };
        match run_direct_gateway(
            &effective_draft,
            &tpl_id,
            &custom_inst,
            scene.as_ref(),
            &direct_cfg,
        )
        .await
        {
            Ok(mut res) => {
                res.channel = ch_tag.into();
                *store.degraded.write().unwrap() = false;
                *store.engine_online.write().unwrap() = true;
                store.push_log(RunLogEntry {
                    time: String::new(),
                    channel: ch_tag.into(),
                    template_id: tpl_id,
                    in_chars: raw_draft.chars().count(),
                    out_chars: res.output.chars().count(),
                    ms: res.elapsed_ms,
                    ok: true,
                    error: String::new(),
                });
                return Ok(res);
            }
            Err(e) => {
                store.push_log(RunLogEntry {
                    time: String::new(),
                    channel: ch_tag.into(),
                    template_id: tpl_id,
                    in_chars: raw_draft.chars().count(),
                    out_chars: 0,
                    ms: 0,
                    ok: false,
                    error: e.clone(),
                });
                return Err(e);
            }
        }
    }

    // Opt-in "mcp" compatibility mode (still auto-falls back to Direct if source app was uninstalled!)
    let mcp_input = if custom_inst.trim().is_empty() {
        effective_draft.clone()
    } else {
        format!("{}\n（全局附加要求：{}）", effective_draft, custom_inst.trim())
    };

    match run_via_external_mcp(&mcp_input, &tpl_id, &model_key).await {
        Ok(res) => {
            *store.mcp_connected.write().unwrap() = true;
            *store.degraded.write().unwrap() = false;
            *store.engine_online.write().unwrap() = true;
            store.push_log(RunLogEntry {
                time: String::new(),
                channel: "mcp".into(),
                template_id: tpl_id,
                in_chars: raw_draft.chars().count(),
                out_chars: res.output.chars().count(),
                ms: res.elapsed_ms,
                ok: true,
                error: String::new(),
            });
            Ok(res)
        }
        Err(mcp_err) => {
            *store.mcp_connected.write().unwrap() = false;
            if !direct_cfg.enabled {
                store.push_log(RunLogEntry {
                    time: String::new(),
                    channel: "mcp".into(),
                    template_id: tpl_id,
                    in_chars: raw_draft.chars().count(),
                    out_chars: 0,
                    ms: 0,
                    ok: false,
                    error: mcp_err.clone(),
                });
                return Err(mcp_err);
            }

            match run_direct_gateway(
                &effective_draft,
                &tpl_id,
                &custom_inst,
                scene.as_ref(),
                &direct_cfg,
            )
            .await
            {
                Ok(mut fb_res) => {
                    fb_res.channel = "direct-fallback".into();
                    *store.degraded.write().unwrap() = true;
                    *store.engine_online.write().unwrap() = true;
                    store.push_log(RunLogEntry {
                        time: String::new(),
                        channel: "fallback".into(),
                        template_id: tpl_id,
                        in_chars: raw_draft.chars().count(),
                        out_chars: fb_res.output.chars().count(),
                        ms: fb_res.elapsed_ms,
                        ok: true,
                        error: String::new(),
                    });
                    Ok(fb_res)
                }
                Err(fb_err) => {
                    *store.engine_online.write().unwrap() = false;
                    let combined = format!("{} | 直连兜底: {}", mcp_err, fb_err);
                    store.push_log(RunLogEntry {
                        time: String::new(),
                        channel: "both-failed".into(),
                        template_id: tpl_id,
                        in_chars: raw_draft.chars().count(),
                        out_chars: 0,
                        ms: 0,
                        ok: false,
                        error: combined.clone(),
                    });
                    Err(combined)
                }
            }
        }
    }
}

pub async fn sync_upstream_mcp_package(store: &Arc<RuntimeStore>) -> Result<String, String> {
    let ver = inspect_upstream_versions();
    let pkg = if !ver.desktop_version.is_empty() {
        format!("@prompt-optimizer/mcp-server@{}", ver.desktop_version)
    } else {
        "@prompt-optimizer/mcp-server@latest".to_string()
    };

    let npm_bin = if cfg!(target_os = "windows") { "npm.cmd" } else { "npm" };
    let mut cmd = Command::new(npm_bin);
    cmd.args(["install", "-g", &pkg]);

    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let out = cmd
        .output()
        .await
        .map_err(|e| format!("无法执行 npm: {}", e))?;

    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() { "npm 升级失败".into() } else { err });
    }

    probe_and_sync_health(store).await;
    Ok(pkg)
}
