# 去登录改动清单

本次改动只做一件事：**移除登录/云端账号体系，保留其余功能**。下面是逐项对照。

## 1. 删除的接口与能力

| 分类 | 参考实现中的接口/能力 | 本实现 |
|---|---|---|
| 账号 | `/api/v1/auth/login/encrypted`、`login-conf`、`refresh`、`me`、`pubkey`、`change-password` | 不实现 |
| 单点登录 | `/api/v1/auth/sso/authorize`、`sso/token` | 不实现 |
| 设备身份 | `identity token store`、设备 ID 生成、`offix-server-url.dat` | 不实现 |
| 会员/积分 | `/api/v1/growth/*`（credits、plans、subscription、payment、wechat login） | 不实现 |
| 遥测上报 | `/api/v1/telemetry/events`、`installations/register`、`consent` | 不实现（日志只落本地文件） |
| 云端模型目录 | `/api/v1/models`、`models/auto/resolve`、`model/official/*` | 改为本地 Provider 配置 |
| 云端技能 | `/api/v1/skills/cloud/list`、`skills/share/*` | 改为本地 `SKILL.md` 目录，`skill/share*` 返回未支持 |
| 云端模板/知识库/工作流 | `content-templates`、`kb`、`workflows`、`nav`、`settings/*` | 不实现（本地技能与工具替代） |
| 登录 UI | `pages/login`、`PersonalLoginPage`、`authSync`、`creditsSync` | 任务窗格不再有登录页与账号页 |

`legacy/prompts/*` 仍保留：旧客户端会调用，返回 `{supported:false}` / 空列表，不报错。

## 2. 保留的功能

- 会话：新建、加载、列表、取消、关闭、丢弃、历史。
- 模型：自定义 Provider（OpenAI 兼容 / Ollama / Mock）增删改查、探测、健康检查、模型开关、默认模型选择。
- 工具：文件读写编辑、目录/通配/正则检索、文档文字提取（docx/xlsx/pptx）、网页抓取（local-only 下禁用）、技能激活、任务清单、Action Plan、宿主脚本。
- 技能：`SKILL.md` 目录扫描、预览、导入、删除、启停。
- 文档写回：结构化 Action Plan → 预览 → 用户确认 → 宿主执行 → 审计。
- 插件形态：WPS 功能区与任务窗格、`publish.xml` 注册、诊断日志页；新增 Office.js 加载项入口。
- 诊断：滚动 JSON 日志、状态、日志尾读、支持报告、apply 审计。

## 3. 新增的本地安全机制

登录态原本也承担了「谁能调本地服务」的职责。移除后由以下机制替代：

1. **仅回环监听**：默认 `127.0.0.1`，非回环绑定需显式配置。
2. **本次运行令牌**：启动生成 32 字节随机令牌，写入 `agent.token`（0600）；插件页面经 `/v1/bootstrap`（仅回环 + Origin 白名单）获取，之后所有 `/interact` 与受保护 `/v1/*` 都校验。
3. **Origin 白名单**：只允许同源 `http://127.0.0.1:<port>`、`http://localhost:<port>` 与 WPS/Office webview 的自定义 scheme；其余返回 403。
4. **出站策略**：`local-only` 在服务端拦截公网 Provider；上下文按预算裁剪。

## 4. 配置与数据兼容

- `gateway.yaml` 保留 ref 的字段名（`http.bind`、`http.bodyLimitBytes`、`http.webRoot`、`logging.*`、`agentLoop.*`、`workspace.allowedPaths`、`permissions.mode`），新增 `privacy` 段；旧文件可直接复用，未识别字段被忽略。
- 目录改为 `~/.offix/local/{gateway,agent}`；不再读取 `offix-server-url.dat`。
- 不再生成/读取 `auth.json`、`remember_account`、`credits` 相关文件。

## 5. 升级影响

| 场景 | 影响 |
|---|---|
| 从 ref 版本升级 | 需重新注册插件（端口/名字不同）；历史 `auth.json` 无效但不影响启动 |
| 已有云端模型配置 | 需在「模型」页重新添加 Provider 与 API Key（Key 只存本地配置文件 `providers.json`） |
| 云端技能/模板 | 不再同步；可把 `SKILL.md` 包放进 `agent/skills/` 使用 |
| 遥测 | 完全关闭；诊断信息只存在本地 `agent/logs` 与 `agent/audit` |