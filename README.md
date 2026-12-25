# ✨ SparkIn（星嵌） — Rust + Tauri v2 跨平台桌面输入框提示词增强伴侣

**SparkIn（星嵌）** 是一款基于 **Rust + Tauri v2** 构建、遵循 **MIT 开源协议** 的**跨平台（Windows / macOS / Linux）桌面 AI 工具与 IM 输入框原位增强伴侣**。单二进制原生运行，零 Node.js 运行时依赖，不侵入、不篡改宿主软件。

## 核心特性

- **原位工具栏吸附交互**：自动识别主流 AI IDE 与客户端（Antigravity、Cursor、Windsurf、Trae、VS Code、ChatGPT/Codex、OpenCode、Claude、Grok Bot、Muse 等）及办公 IM（微信、企业微信、飞书、钉钉、Slack 等）输入框，在发送/工具栏行无焦点抢占地嵌入 `36×36` 透明矢量星芒图标。
- **左键一键润色 · 右键一键还原**：支持鼠标点击星芒图标或快捷键（目标应用内 `Alt+E` / macOS `Option+E`，全局 `Ctrl+Alt+E` / macOS `Ctrl+Option+E`）原位替换写回；对效果不满意可右键星芒或托盘菜单一键恢复原始草稿。
- **纯 Rust 多协议独立直连 + 可选 MCP 兼容**：内置 `reqwest + rustls` 原生客户端，支持 **OpenAI 兼容（`/chat/completions`）、Anthropic（`/messages`）、Google Gemini（`:generateContent`）** 及本地 Ollama / 私有网关，支持动态拉取 `/models` 列表；同时可选桥接外部 MCP 服务。
- **AI 指令与 IM 聊天双场景自适应**：内置 5 套 Clean-Room 工程/日常 AI 提示词优化模板与 4 套职场/日常 IM 情景沟通语气，支持按应用自动匹配或单独固定风格。

## 跨平台架构总览

```mermaid
flowchart TB
    subgraph Hosts["跨平台桌面 AI 工具与 IM 客户端 (零篡改无侵入)"]
        H1["Antigravity / Cursor / VS Code"]
        H2["Codex / ChatGPT / Claude"]
        H3["WeChat / Feishu / Slack / 浏览器"]
    end

    subgraph RustCore["SparkIn 单二进制原生核心 (Rust + Tauri v2 · MIT)"]
        PLAT["跨平台原生无障碍层 (src/platform/)<br/>Windows: Win32 UpdateLayeredWindow + IUIAutomation + SendInput<br/>macOS: AXUIElement + CGWindowList + Carbon HotKey + Private CGEvent<br/>Linux: X11 / Wayland xdotool + wl-clipboard / xclip"]
        ENGINE["纯 Rust 多协议增强引擎 (src/engine.rs)<br/>1) OpenAI / Anthropic / Gemini 原生 HTTP 直连 (0 外部依赖)<br/>2) 可选外部 MCP stdio 桥接与自动降级兜底"]
        STORE["状态与本地应用目录中心 RuntimeStore + SQLite (src/config.rs, src/app_db.rs)"]
        TRAY["5 态超采样矢量系统托盘与无边框快捷菜单 (src/tray.rs)"]
        VIEWS["Tauri v2 视图层 (ui/)<br/>inline.html · tray-menu.html · console.html"]
    end

    Hosts <--> PLAT
    PLAT <--> STORE
    TRAY <--> STORE
    VIEWS <--> STORE
    STORE <--> ENGINE
```

## 本地编译与打包

环境要求：**Rust >= 1.77**，以及 Tauri v2 对应平台的系统构建工具（Windows 需 WebView2，macOS 需 Xcode Command Line Tools，Linux 需 `libwebkit2gtk-4.1-dev`）。

### macOS
使用仓库内置脚本自动创建本机持久化代码签名证书并完成 `.app` / `.dmg` 构建与 `/Applications/SparkIn.app` 热更新（避免每次重新编译后需要重复开关 macOS 辅助功能权限）：

```bash
# 完整构建 (.app + .dmg) 并安装
./build-macos.sh

# 日常开发快速更新 (仅构建 .app 并保留辅助功能授权热更新)
./build-macos.sh --app-only
```

> 首次在 macOS 运行时，请在 **系统设置 → 隐私与安全性 → 辅助功能** 中允许 **SparkIn**，以便定位输入框并完成原位读写。

### Windows
```powershell
.\build.ps1
```

### Linux / 通用 Tauri CLI
```bash
npx @tauri-apps/cli build
```

## 目录结构

- `src-tauri/`：Rust + Tauri v2 核心工程（`src/main.rs`、`src/engine.rs`、`src/templates.rs`、`src/app_db.rs`、`src/tray.rs`、`src/platform/{windows_impl,macos_impl,linux_impl}.rs`）
- `ui/`：前端视图层（`inline.html`、`tray-menu.html`、`console.html`）
- `assets/`：SVG / ICO 矢量品牌图标资产
- `build-macos.sh` / `build.ps1` / `start.vbs` / `stop.ps1` / `install-startup.ps1`：各平台构建与自启辅助脚本
- `.github/workflows/release.yml`：GitHub Actions 三端自动构建发布流水线
- `LICENSE`：MIT 开源许可证

## 开源许可

本项目采用 [MIT License](LICENSE) 开源。
