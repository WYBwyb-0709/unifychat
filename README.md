# UnifyChat（Rust 版）—— 跨 AI 编程工具会话聚合器

用 **Rust + Tauri** 重写的 UnifyChat（原 Electron/JS 版已保留在 `/workspace/unifychat` 作参考）。把电脑上 **WorkBuddy（CLI 命令仍为 codebuddy）、Trae、DeepSeek Harness (DSH)、OpenCode** 四个 AI 编程工具的对话聚合到一个桌面应用：统一浏览/搜索、一键跳回原工具继续、跨工具迁移上下文、云端项目文件自动下载（含积分不足中断的用户选择处理）。

> 注：CodeBuddy 已并入 WorkBuddy，本项目将其数据目录（`~/.codebuddy`）作为 WorkBuddy 的数据源解析，界面统一显示为 WorkBuddy；provider 内部 id `codebuddy` 沿用历史存储值以保持索引库兼容。

## 为什么是 Rust

- 会话解析/索引/搜索全在 Rust 原生线程中完成，无 Node/JS 运行时开销
- `rusqlite`（bundled SQLite，带 FTS5）+ `aes/hmac/pbkdf2` 纯 Rust 加密实现，内存占用与启动速度远优于 Electron 方案
- HTML 界面原样复用（仅少量 JS 胶水调 `invoke`），紫色主题不变

## 快速开始

```bash
# 系统依赖（Linux）：libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev
cargo build -p unifychat        # 编译
cargo test -p unifychat-core    # 测试（15 项）
cargo run -p unifychat          # 启动
```

Windows 打包：`cargo tauri build`（NSIS 安装包，targets 已在 tauri.conf.json 配置）。

## 架构

```
crates/core/            纯 Rust 核心库（无 UI 依赖，可独立测试）
├── common.rs           消息规范化（统一 Message/Role/Block 模型，手写 ISO8601 解析零 chrono）
├── paths.rs            四工具数据路径（Windows 优先 + Config 覆盖）
├── providers/
│   ├── codebuddy.rs    WorkBuddy：~/.codebuddy/projects/<URL编码项目>/<id>.jsonl
│   ├── trae.rs         SQLCipher 加密库 + 旧版 state.vscdb 双模式（四级降级链）
│   ├── dsh.rs          ~/.dsh/sessions/*.jsonl（宽松 schema）
│   └── opencode.rs     opencode.db（列名嗅探）+ 旧版 JSON 双模式
├── sqlcipher.rs        SQLCipher 4 纯 Rust 解密（AES-256-CBC + HMAC-SHA512 + PBKDF2，AES-NI 加速）
├── store.rs            索引库：Mutex<Connection>（Connection 非 Sync）+ FTS5 + LIKE 中文兜底
├── scanner.rs          后台线程 10s 增量扫描（先判增量再 upsert，避免误判）
├── cloud.rs            云端识别 / 下载（ureq）/ 积分不足中断 → 用户四选（retry/partial/manual/ignore）
├── resume.rs           LaunchSpec + Windows 新终端窗口启动
└── migration.rs        ContextBundle（Markdown + front-matter）导出
src-tauri/              Tauri 2 壳：15 个 IPC 命令 + 后台扫描线程 + 剪贴板/对话框插件
ui/                     复用 HTML/CSS，app.js 胶水层（无 Tauri 时自动 mock，浏览器可预览）
```

## 与 Electron 版的差异

| 项 | Electron/JS | Rust/Tauri |
|---|---|---|
| 运行时 | Node + Chromium | 原生（WebView 只跑 UI） |
| 全文搜索 | LIKE（node:sqlite 无 FTS5） | **FTS5 + snippet 高亮**，CJK 短词 LIKE 兜底 |
| SQLCipher | 纯 JS crypto | 纯 Rust（aes crate 走 AES-NI 硬件指令） |
| 安装包 | ~150MB | ~10MB 级 |
| 中文日期解析 | Date.parse | 零依赖手写 ISO8601 |

## 测试结果（沙箱实测）

- **15 项测试全通过**：11 单测（规范化/解密/索引/云端检测/迁移/跳回）+ 集成测试（四适配器真实 fixture + 扫描聚合 8 会话 + FTS 搜索 + resume spec）
- **SQLCipher 端到端**：真 sqlcipher 4.5.6 加密库 → Rust 解密 → rusqlite 读出 → `integrity_check: ok`
- **应用冒烟**：xvfb 无头运行 Tauri 二进制，fixture 数据 8 个会话全部聚合入库（含 Trae 加密库解密），后台扫描线程正常

## 云端积分中断处理（用户需求）

检测正文中的中断模式（积分不足/额度不足/insufficient credits 等）且无已下载产物时，会话详情页弹出选择卡片：
- 🔄 重试下载（已充值后重新拉取）
- 📦 下载已有部分
- 🌐 打开云端页面手动导出（SOLO 无公开 API 的兜底，自动打开任务页）
- 忽略

## 在 Windows 上使用

```powershell
cargo tauri build   # 产出 NSIS 安装包
```
数据路径自动适配（`%APPDATA%\Trae CN\...`、`%USERPROFILE%\.codebuddy\...` 等）；Trae 新版加密库需在设置页粘贴密钥（`x'<64位hex>'`，MyToken 等社区工具可从内存提取一次）。

开发/测试环境变量重定向（优先级：设置页配置 > 环境变量 > 默认路径）：

| 环境变量 | 作用 |
|---|---|
| `UNIFY_CODEBUDDY_HOME` | WorkBuddy 数据目录（默认 `~/.codebuddy`） |
| `UNIFY_DSH_HOME` | DSH 会话目录（默认 `~/.dsh`） |
| `UNIFY_OPENCODE_HOME` | OpenCode 数据目录（默认 `~/.local/share/opencode`） |
| `UNIFY_TRAE_ROOTS` | Trae 产品族根目录（`:` 分隔多个） |
| `UNIFY_TRAE_KEY` | Trae 加密库解密密钥（64 位 hex） |

### CLI headless 自检（跨环境验证）

不开 GUI、直接输出聚合结果与环境指纹，用于在不同 Windows/macOS/Linux 机器上自动化采集差异证据：

```bash
unifychat --scan-json --out scan.json   # 聚合 JSON + OS 版本 + WebView2 版本 + 四工具 detect 状态
unifychat --export ./exports            # 全部会话导出 Markdown
```

配合仓库外的 `UnifyChat-环境自检.ps1`（Windows）/ `UnifyChat-环境自检-mac.sh`（macOS）一键采集报告。

## 隐私

所有会话数据仅在本机处理与索引；注入操作会把上下文交给目标工具自身的模型服务（UI 已提示）；云端下载默认不自动触发。

## 许可

本项目以 [MIT License](LICENSE) 开源。注意事项：

- UnifyChat 是独立的第三方工具，与 WorkBuddy、Trae、DeepSeek、OpenCode 均无官方关联，各工具名称与徽标仅用于标识支持的数据源
- 各工具会话格式无公开规范，适配基于对本地数据格式的逆向观察，工具升级可能导致解析失效（欢迎 Issue/PR）
- 参与/复刻时请勿把本机真实会话数据、密钥（如 Trae 解密密钥）提交进仓库；测试一律使用 `fixtures/` 下的脱敏样例
