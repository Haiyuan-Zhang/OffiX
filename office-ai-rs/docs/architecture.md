# 架构

## 1. 进程模型

单一 Rust 进程 `officeai-agent` 承担参考实现里 `gateway` + `office-agent` 的职责：

```text
┌──────────────── 办公宿主（WPS / Word / Excel / PowerPoint）────────────────┐
│  任务窗格 UI（addins/wps）                                                   │
│    agent-client.js  ── JSON-RPC/SSE ──┐                                     │
│    host-wps.js / host-office.js       │ 宿主适配：选区、写回、JSA/Office.js │
└───────────────────────────────────────┼─────────────────────────────────────┘
                                        │  POST /interact (loopback + token)
┌───────────────────────────────────────▼─────────────────────────────────────┐
│ officeai-agent                                                              │
│  local-api: axum 路由 / SSE / 静态托管 / 回环 + Origin + Token 校验          │
│  app-core:  AgentRunner（上下文→模型流→工具→持久化）                        │
│             SessionStore / ProviderStore / SkillStore / ToolRegistry        │
│             ClientToolBroker（宿主工具与权限确认的往返）                    │
│             TaskEngine（状态机 + 取消）/ AuditLog / PrivacyPolicy            │
│  model-router: OpenAI 兼容 | Ollama | Mock                                  │
│  credential-store: 钥匙串 → AES-GCM 文件兜底                                │
└─────────────────────────────────────────────────────────────────────────────┘
```

选择单进程而不是 ref 的「gateway + 每会话子进程」，原因：

1. 无 python 工具子运行时后，隔离带来的收益小于复杂度；
2. 单进程可用 `TaskEngine` + `watch` 通道完成取消，延迟更低；
3. 跨平台打包只需一个二进制，安装器与签名链路更简单。

会话隔离通过 `SessionStore`（每会话一个 JSON）与 `ToolContext` 的文件围栏实现。

## 2. 一次对话的生命周期

1. 插件 `POST /interact`，方法 `session/new` → 返回 `session_id`。
2. `session/prompt`：服务端立即回一条 `result` 帧（含 `turn_id`），随后以 `session/update` 通知流式返回。
3. `AgentRunner` 组装系统提示（身份、工具规则、宿主上下文、已激活技能、可用技能），按上下文预算裁剪历史。
4. 调用所选 Provider 的 `chat_stream`，把 `text` / `thought` / `tool_call` 增量转成事件。
5. 有工具调用时逐个执行：
   - 服务端工具在文件围栏内执行；
   - `host_jsa_exec` 发 `tool_call`（`status: requires_client`），插件执行后回 `session/tool_result`；
   - `propose_action_plan` 校验后发 `action_plan` 事件，进入「等待确认」。
6. 全部工具结果回填为 `tool` 消息，继续下一轮，直到模型不再调用工具或达到迭代上限。
7. 结束帧带 `stop_reason`、`iterations`、`assistant_text`；会话与审计已落盘。

## 3. 权限与写回

- 权限模式：`bypassPermissions`（默认）/ `default`（写类工具逐次确认）/ `readOnly` / `plan`。
- 写入文档只有两条路：`propose_action_plan`（结构化、可预览）或用户明确批准的 `host_jsa_exec`。
- Action Plan 限制：最多 500 个操作、单段文本 200KB、单次写入 20 万单元格、地址必须是 A1 或 A1:B2 形式。
- 插件端在执行前再校验一次预览（`/v1/actions/validate` 也可单独调用），执行结果回 `session/action_result` 写审计。

## 4. 文件围栏

- 主围栏：`~/.officeai/local/agent/workspace`（或 `--root` 下同名目录）。
- 额外根：`workspace.allowedPaths`（必须是绝对路径）。
- 拒绝 `..` 穿越与非围栏绝对路径；`read`/`write`/`edit`/`glob`/`grep`/`doc_read` 均走同一检查。

## 5. 凭据与隐私

- API Key 只进 `CredentialStore`：优先 OS 钥匙串（macOS Keychain / Windows Credential Manager / Secret Service），不可用时写 `credentials.enc`（AES-256-GCM，密钥文件 0600）。
- 配置与日志只出现 `api_key_ref`（如 `deepseek.api_key`），不出现明文。
- `local-only` 在 `ProviderStore::build_provider` 阶段检查 egress，公网 host 直接拒绝。
- 日志只记录方法名、耗时、错误码；正文与单元格内容不入日志，`redact_secrets` 兜底。

## 6. 插件静态托管

- `webRoot` 优先级：CLI `--web-root` > `gateway.yaml` 的 `http.webRoot` > 二进制旁的 `addins/wps` > 仓库 `addins/wps`。
- 路径：`/officeai-wps/**`；入口 `pages/sidebar/index.html`，ribbon 入口 `pages/plugin/`。
- 所有资源同源，避免 WPS webview 的跨域限制；`/v1/bootstrap` 只对回环来源发放本次运行令牌。

## 7. 可扩展点

- 新 Provider：实现 `model_router::Provider`（`list_models` / `chat` / `chat_stream` / `health`）。
- 新工具：实现 `app_core::tools::Tool` 并加入 `ToolRegistry::new`。
- 新技能：把 `SKILL.md` 放进数据目录 `agent/skills/<name>/`，通过 `skill/catalog` 可见。
- 宿主能力：在 `host-wps.js` / `host-office.js` 增补方法，服务端 Action Plan 增加对应操作类型并补校验测试。