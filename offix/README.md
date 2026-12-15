# OffiX（Rust 跨平台版，无登录）

用 Rust 重写的办公软件 AI 助手：在 WPS / Microsoft Office 内提供任务窗格，本地 Agent 负责模型调用、工具、技能与文档写回。**登录功能已整体移除** —— 没有账号、没有云端鉴权、没有设备身份、没有积分/订阅接口；模型服务在本机配置，API Key 存系统凭据库。

本仓库是对 `本地参考包`（OfficeAI 1.0.1.5 release 分发包）的分析工程结果与重新实现，架构遵循 `../office-ai-cross-platform-design.md`：共享 UI、宿主适配器分离、本地回环服务、结构化 Action Plan、Provider 抽象。

## 安装包

GitHub Actions 按 push/tag 自动构建 4 个安装包（见 `.github/workflows/build.yml`）：

| 平台 | 架构 | 产物 |
|---|---|---|
| macOS | arm64 | `OffiX-<ver>-macos-arm64.tar.gz` |
| macOS | x64 (Intel) | `OffiX-<ver>-macos-x64.tar.gz` |
| Windows | x64 | `OffiX-<ver>-windows-x64.zip` |
| Windows | arm64 | `OffiX-<ver>-windows-arm64.zip` |

推送 `v*` tag 时会自动创建 GitHub Release 并附上 4 个包；普通 push 可在 Actions 的 Artifacts 中下载。

### macOS / Linux

```bash
tar xzf OffiX-0.1.0-macos-arm64.tar.gz
cd OffiX-0.1.0-macos-arm64
bash install.sh                  # 安装 + 启动 + 注册 WPS；加 --no-start 只安装
bash uninstall.sh --stop-only    # 只停止；不带参数则卸载并注销 WPS
```

### Windows

```powershell
Expand-Archive OffiX-0.1.0-windows-x64.zip -DestinationPath .
cd OffiX-0.1.0-windows-x64
powershell -ExecutionPolicy Bypass -File install.ps1
powershell -ExecutionPolicy Bypass -File uninstall.ps1 -StopOnly
```

安装到 `%LOCALAPPDATA%\OffiX`，数据在 `%USERPROFILE%\.offix\local`；无需管理员权限。

### 从源码开发

```bash
cargo build --release
bash scripts/dev.sh              # 开发模式：数据目录 .devdata，打印监听地址
bash scripts/install.sh          # 或安装到用户目录并注册 WPS 插件
```

打开 <http://127.0.0.1:<port>/offix-wps/pages/sidebar/index.html> 即可使用；在 WPS 里从功能区「OffiX」打开右侧面板。

## 组成

| 目录 | 作用 |
|---|---|
| `apps/agent` | `offix-agent` 二进制：解析参数、绑定回环端口、写端口文件、启动 HTTP 服务 |
| `crates/local-api` | `POST /interact` JSON-RPC + SSE、`/v1/*` REST、静态托管插件 |
| `crates/app-core` | 配置、路径、会话、Provider、凭据、技能、工具、Agent 循环、审计 |
| `crates/model-router` | OpenAI 兼容 / Ollama / Mock 三种 Provider，统一流式增量 |
| `crates/action-plan` | Action Plan Schema、校验、预览（前后端共用） |
| `crates/credential-store` | 系统钥匙串优先，AES-GCM 加密文件兜底 |
| `crates/privacy-policy` | local-only 出站管控、上下文裁剪、日志脱敏 |
| `crates/task-engine` | 任务状态机与取消 |
| `crates/diagnostics` | 滚动 JSON 日志、诊断报告、apply-trace |
| `addins/wps` | WPS JS 加载项（任务窗格、ribbon、宿主适配器）与 Office.js 入口 |
| `skills/` | 示例技能（`SKILL.md`） |
| `scripts/` | 安装 / 卸载 / WPS 注册 / 开发运行 |

## 核心设计

1. **无登录**：不存在 `/api/v1/auth/*`、SSO、设备绑定、积分/订阅/增长接口。启动即用，插件通过 `/v1/bootstrap` 获取本次运行的本地令牌。
2. **本地优先**：默认只监听 `127.0.0.1`；`local-only` 模式在服务端拒绝任何非回环/非私网 Provider，不只是隐藏 UI 选项。
3. **写回需确认**：模型不能直接改文档，必须调用 `propose_action_plan`；服务端与插件端各自校验 Schema，用户在任务窗格预览后点击「应用修改」才写回。
4. **宿主适配分离**：`HostAdapter` 接口由 `host-wps.js` 与 `host-office.js` 实现，业务代码不直接触碰 `Application` 或 `Office.context`。
5. **能力分级**：读选区、写选区、表格范围、幻灯片文本、演讲备注、批注/修订、宿主脚本；Office.js 侧未验证的能力明确报错，不静默模拟成功。

## 验证

```bash
cargo test                 # 单元测试：配置、Action Plan、Provider、会话、凭据、策略
bash scripts/e2e.sh        # 端到端：启动 Agent → 会话 → 流式对话 → 工具 → Action Plan
```

## 文档

- `docs/architecture.md` — 组件与数据流
- `docs/api-contracts.md` — `/interact` 方法表与帧格式、`/v1/*`
- `docs/reverse-engineering.md` — 对 外部参考包的分析结论（协议、配置、插件、目录）
- `docs/no-login-removal.md` — 去登录的改动清单与兼容性说明
- `docs/compatibility-matrix.md` — 平台 / 宿主能力矩阵与验证状态

## 已知边界

- 本机仅实测 macOS arm64；Windows/Linux 目标已按 `cfg` 与脚本预留，未在真机验证。
- WPS for Mac 的 JS 加载项 API 覆盖需逐版本实测；不可用能力在矩阵中标为 `limited` / `file-mode`。
- 复杂排版、修订接受/拒绝、整套 PPT 生成仍属后续阶段；当前提供选区读写、Action Plan 写回、文档文字提取与宿主脚本通道。