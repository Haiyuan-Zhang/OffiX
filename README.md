# OffiX

OffiX 是一个本地优先的办公 AI 助手：在 WPS 或 Microsoft Office 里打开右侧任务窗格，就能让模型理解当前文档/选区、生成内容、分析表格，并在你确认后把修改写回文档。

- **无需登录**：没有账号、云端鉴权、设备绑定或订阅接口；装好即用。
- **本地优先**：Agent 只监听 `127.0.0.1`，模型服务由你自己配置（云端 API 或本地 Ollama）。
- **写回需确认**：模型不能直接改文档，所有写入先形成结构化「修改方案」，预览确认后才执行。
- **双办公宿主**：WPS JS 加载项 + Microsoft Office.js 加载项共用同一套任务窗格。

## 功能

| 能力 | 说明 |
|---|---|
| 文档理解 | 读取当前文档名/路径、选区文字、Excel 选区地址与值、幻灯片文本 |
| 内容生成 | 总结、改写、扩写、翻译、公文风格转换等 |
| 表格分析 | 解释公式、整理区域数据、生成公式与格式建议 |
| 写回文档 | 替换选区、插入文本、写单元格范围/公式/格式、写幻灯片文本与备注（按宿主能力） |
| 修改方案 | 结构化 Action Plan，逐条预览、校验、确认后执行，带审计记录 |
| 技能 | `SKILL.md` 技能包，按当前宿主（文字/表格/演示）过滤并自动加载；支持上传 `.md`/`.zip` 安装；内置文字、表格、演示示例技能 |
| 多模型 | OpenAI 兼容接口、Ollama、本地模拟；API Key 存本地配置文件 |

## 系统要求

- macOS 12+（Apple Silicon / Intel），或 Windows 10/11（x64 / ARM64）。
- WPS Office 或 Microsoft Office（可选，用于任务窗格与文档写回）。
- 模型服务：任选其一——OpenAI 兼容云端 API、本机 Ollama、或内置离线模拟模型。

## 安装

安装包由 GitHub Actions 自动构建，共四个：

```
OffiX-<版本>-macos-arm64.tar.gz
OffiX-<版本>-macos-x64.tar.gz
OffiX-<版本>-windows-x64.zip
OffiX-<版本>-windows-arm64.zip
```

推送 `v*` tag 会生成 GitHub Release；日常构建可在 Actions 的 Artifacts 中下载。

### macOS

```bash
tar xzf OffiX-<版本>-macos-arm64.tar.gz
cd OffiX-<版本>-macos-arm64
bash install.sh                 # 安装 + 启动 + 注册 WPS 插件
bash install.sh --no-start      # 只安装，稍后手动启动
bash install.sh --port 25682    # 指定端口
```

安装位置：程序 `~/.local/share/offix`，数据 `~/.offix/local`。

> macOS 会拦截从浏览器下载、未经签名的可执行文件。`install.sh` 安装时会自动清除隔离属性并做本地 ad-hoc 签名；如果之前已被拦截，先重跑 `bash install.sh` 即可。

### Windows

```powershell
Expand-Archive OffiX-<版本>-windows-x64.zip -DestinationPath .
cd OffiX-<版本>-windows-x64
powershell -ExecutionPolicy Bypass -File install.ps1
```

安装位置：程序 `%LOCALAPPDATA%\OffiX`，数据 `%USERPROFILE%\.offix\local`；无需管理员权限。

### 安装包内容

```text
install.sh / install.ps1        安装入口
uninstall.sh / uninstall.ps1    卸载入口
bin/offix-agent                 Agent 可执行文件
addins/wps/                     WPS 任务窗格与 Office.js 加载项
skills/                         示例技能
scripts/                        WPS 注册脚本
docs/                           架构、接口、兼容性等文档
VERSION                         版本与平台信息
```

## 首次使用

1. **打开任务窗格**
   - WPS：功能区「OffiX」→「右侧面板」。
   - Office：sideload `addins/wps/office/manifest.xml`（安装脚本已把端口写入清单），从「AI 助手」按钮打开。
   - 也可以直接在浏览器打开 `http://127.0.0.1:<端口>/offix-wps/pages/sidebar/index.html`。
2. **配置模型**：切到「模型」页 →「添加模型服务」，填写名称、类型、Base URL、API Key 与模型名 →「设为当前」。
3. **开始对话**：在输入框描述要做的事，例如：
   - 「总结当前选区」
   - 「把这段改成正式公文风格」
   - 「解释这个公式并给出等价写法」
   - 「把 A1:C10 的数据整理成三列表格」
4. **确认写回**：AI 给出「修改方案」卡片，逐条查看后点「应用修改」；不确认就不会改动文档。应用或取消后方案会折叠，点击标题栏可再次展开或折叠。

端口写在 `~/.offix/local/gateway/gateway.port`（Windows 为 `%USERPROFILE%\.offix\local\gateway\gateway.port`）。

## 配置模型服务

「模型」页支持三种类型：

| 类型 | Base URL 示例 | 说明 |
|---|---|---|
| OpenAI 兼容 | `https://api.deepseek.com/v1` | 任何 `/chat/completions` 兼容服务；模型名如 `deepseek-chat` |
| Ollama | `http://127.0.0.1:11434` | 本机模型，如 `qwen2.5:7b` |
| 本地模拟 | — | 离线演示，无需密钥 |

- API Key 直接保存在本地配置文件 `~/.offix/local/agent/providers.json`（Unix 权限 0600），不访问系统钥匙串，不会弹出钥匙串授权；API 返回与日志中只暴露 `has_api_key`，不返回明文。
- 每个服务可「测试」健康状态；可单独开关某个模型。
- 勾选设置里的 **local-only** 后，服务端会拒绝任何非回环/非私网的模型地址（适合只连本机 Ollama）。

## 文档写回规则

写入必须经过 Action Plan，支持的操作：

| 操作 | 适用宿主 |
|---|---|
| `replace-text` 替换选区 | WPS 文字 / Word |
| `insert-text` 插入文本 | WPS 文字 / Word |
| `set-range-values` 写单元格区域 | WPS 表格 / Excel |
| `set-formula` 写公式 | WPS 表格 / Excel |
| `set-cell-format` 粗体/字号/数字格式 | WPS 表格 / Excel |
| `set-slide-text` 写幻灯片文本 | WPS 演示（Office 需 PowerPointApi 1.3+） |
| `set-speaker-notes` 写演讲备注 | WPS 演示（Office 同上） |

限制：单次最多 500 个操作、文本 200KB、20 万单元格；地址必须是 `A1` 或 `A1:B20`。任何一项不合规，方案会被拒绝并说明原因。

## 技能

技能是带 YAML frontmatter 的 `SKILL.md` 目录，放在 `~/.offix/local/agent/skills/<name>/`：

```markdown
---
name: my-skill
description: 一句话说明适用场景
required-tools: [read, host_jsa_exec]
display_name: 我的技能
summary: 列表里显示的一句话
---
正文：模型激活该技能后看到的操作说明。
```

在任务窗格「技能」页可以上传 `SKILL.md` 文件或包含 `SKILL.md` 的 `.zip` 技能包进行安装，也可以启用/停用和删除技能。技能页只显示适用于当前宿主（文字/表格/演示）的技能；已启用的技能会自动加载到匹配宿主的对话上下文中。内置示例 `wps-word-helper`、`wps-spreadsheet-helper`、`wps-presentation-helper` 分别演示三类宿主的 ES5 JSA 写法和兼容性注意事项。

## 卸载

```bash
bash uninstall.sh              # 停止、注销 WPS 插件、删除程序（询问是否删数据）
bash uninstall.sh --stop-only  # 只停止 Agent，保留全部数据
```

```powershell
powershell -ExecutionPolicy Bypass -File uninstall.ps1 -StopOnly
powershell -ExecutionPolicy Bypass -File uninstall.ps1              # 卸载程序，保留数据
powershell -ExecutionPolicy Bypass -File uninstall.ps1 -PurgeData   # 连数据一起删除
```

## 从源码构建

```bash
cd offix
cargo build --release
bash scripts/dev.sh              # 开发运行，数据目录 .devdata
bash scripts/install.sh          # 安装到用户目录并注册 WPS
cargo test                       # 单元测试
bash scripts/e2e.sh              # 端到端：健康检查、会话、流式、工具、Action Plan
bash scripts/package.sh          # 本机打包（Windows 用 scripts/package.ps1）
```

## 目录与数据

| 路径 | 内容 |
|---|---|
| `~/.offix/local/gateway/` | `gateway.yaml`、端口文件、Agent 进程信息 |
| `~/.offix/local/agent/` | 配置、会话、技能、凭据、日志、审计、工作区 |
| `~/.offix/local/agent/sessions/` | 每个会话一个 JSON |
| `~/.offix/local/agent/logs/` | 按日滚动的 JSON 日志（默认保留 14 天） |
| `~/.offix/local/agent/audit/` | 修改方案与工具调用审计 |
| `~/.offix/local/agent/workspace/` | 文件工具的默认围栏目录 |

`gateway.yaml` 常用项：

```yaml
http:
  bind: "127.0.0.1"
  bodyLimitBytes: 8388608
logging:
  level: info
  retentionDays: 14
agentLoop:
  maxIterations: 40
privacy:
  localOnly: false        # true = 禁止访问公网模型
permissions:
  mode: bypassPermissions # 或 default（写操作逐次确认）、readOnly、plan
```

修改后重启 Agent 生效。

## 故障排查

| 现象 | 处理 |
|---|---|
| 任务窗格显示「未连接本地 Agent」 | 确认 `offix-agent` 在运行；执行 `bash install.sh`；或手动 `~/.local/share/offix/bin/offix-agent --root ~/.offix/local` |
| WPS 里看不到「OffiX」标签 | 重新执行 `bash scripts/register-wps.sh --port <端口>`（Windows 用 `register-wps.ps1`），然后重启 WPS |
| 模型不可用 | 「模型」页点「测试」查看错误；检查 Base URL、密钥、模型名；local-only 模式下公网地址会被拒绝 |
| 文档写回失败 | 查看方案卡片里的错误；Office 的 PowerPoint 写回需要较新 API，可改用 WPS 或文件级处理 |
| 端口冲突 | 用 `--port` 指定端口重装，或查看 `gateway.port` 实际端口 |
| macOS 提示「无法验证开发者」或「已损坏」 | 重跑 `bash install.sh`；仍不行则手动 `xattr -dr com.apple.quarantine ~/.local/share/offix` 和 `codesign --force --sign - ~/.local/share/offix/bin/offix-agent` |
| Windows SmartScreen 拦截 | 右键安装包「属性」勾选「解除锁定」，或 `Unblock-File .\install.ps1` |
| 查看日志 | `~/.offix/local/agent/logs/`；任务窗格「诊断」页可直接看状态与日志末尾 |

## 安全与隐私

- Agent 只监听回环地址；每次运行生成随机令牌，插件通过同源 `/v1/bootstrap` 获取。
- 只允许同源页面调用；跨源请求被拒绝。
- `local-only` 在服务端拦截公网模型地址，不只是隐藏选项。
- 模型密钥保存在本地配置文件 `providers.json`（权限 0600，不访问系统钥匙串）；日志只记录方法名、耗时与错误码，不记录文档内容。
- 所有文档写入都经过 Action Plan 校验与确认，并留有审计记录。

## 许可证

本项目采用 [MIT License](LICENSE)（最宽松的主流开源许可证之一，可自由使用、修改、分发和商用，仅需保留版权与许可声明）。

## 文档

- `offix/docs/architecture.md` — 组件、数据流与扩展点
- `offix/docs/api-contracts.md` — `/interact` 方法表、SSE 帧、`/v1` 接口、Action Plan Schema
- `offix/docs/no-login-removal.md` — 无登录设计说明
- `offix/docs/compatibility-matrix.md` — 平台/宿主能力矩阵与验证状态