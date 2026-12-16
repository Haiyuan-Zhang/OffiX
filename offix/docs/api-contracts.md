# 接口契约

## 1. `POST /interact`

请求头：

```
Content-Type: application/json
Accept: text/event-stream
X-Agent-Token: <本次运行令牌>      # 或 Authorization: Bearer <token>
X-Host-Kind: wps-writer | wps-spreadsheet | wps-presentation | ms-word | ms-excel | ms-powerpoint
```

请求体（JSON-RPC 2.0）：

```json
{"jsonrpc":"2.0","id":1,"method":"session/new","params":{"cwd":"","task_work_dir":"","host_kind":"wps-writer"}}
```

响应为 `text/event-stream`，每帧一行 `data: <json>`，空行分隔：

```text
data: {"jsonrpc":"2.0","id":1,"result":{"session_id":"...","protocol_version":1}}

data: {"jsonrpc":"2.0","method":"session/update","params":{"session_id":"...","turn_id":"...","seq":0,"update":{"type":"agent_message_chunk","content":{"type":"text","text":"好的"}}}}

data: {"jsonrpc":"2.0","id":1,"result":{"turn_id":"...","stop_reason":"stop","iterations":1,"assistant_text":"..."}}
```

错误帧：`{"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"..."}}`。
令牌缺失/错误返回 HTTP 401（普通 JSON，不是 SSE）。

## 2. 方法表

### 会话

| 方法 | 参数 | 返回 |
|---|---|---|
| `session/new` | `cwd?, task_work_dir?, host_kind?` | `{session_id, protocol_version, host_kind, cwd}` |
| `session/load` / `session/history` | `session_id` | `{session_id, title, messages, todos, activated_skills, ...}` |
| `session/list` | – | `{sessions:[SessionMeta]}` |
| `session/prompt` | `session_id, content, provider?{id,model}, thinking?, context?, skill?` | SSE 流（见上） |
| `session/cancel` | `session_id` | `{cancelled:n}` |
| `session/close` | `session_id` | `{closed:true}` |
| `session/discard` | `session_id` | 删除会话文件 |
| `session/tool_result` | `session_id, tool_call_id, ok, output` | `{accepted:bool}` |
| `session/action_result` | `session_id, plan_id, applied, applied_operations, errors?` | `{recorded:true}` |
| `permission/response` | `correlation_id, allow` | `{accepted, allow}` |

`context` 字段（可选）：`host_kind, app_version, document_name, document_path, selection_text, selection_address, active_sheet, slide_index, capabilities`。

### 模型

| 方法 | 参数 |
|---|---|
| `model/custom/list` / `models/list` | – → `{providers:[{id,name,kind,base_url,models,default_model,enabled,has_api_key}]}` |
| `model/custom/add` | `name, kind(openai\|ollama\|mock), base_url, api_key?, models[{id,enabled}], default_model?, headers?, timeout_secs?, id?` |
| `model/custom/update` | `id` + 任意可改字段 + `api_key?` / `clear_key?` |
| `model/custom/remove` | `id` |
| `model/custom/toggle_model` | `provider_id, model, enabled` |
| `model/custom/probe` | 与 add 相同的连接参数（不落盘）→ `ProviderHealth` |
| `model/custom/health` | `id, model?` → `{ok, latency_ms, models, message?}` |

### 技能 / 工具 / 设置 / 诊断

| 方法 | 说明 |
|---|---|
| `skill/catalog` | `host_kind?` → `{skills:[{name,description,display_name,summary,required_tools,terminals,source,path}], collisions}`，传入宿主时只返回适用技能 |
| `skill/preview` | `path` → 解析 SKILL.md 但不安装 |
| `skill/import` | `path, display_name?, name?, replace?` |
| `skill/upload` | `filename, content_base64, display_name?, name?, replace?`（支持 SKILL.md 或 .zip 技能包） |
| `skill/delete` | `name` |
| `skill/toggle` | `name, enabled` |
| `tools/list` | 已注册工具名与描述 |
| `settings/get` | `{settings, local_only, permission_mode, max_context_bytes, workspace, allowed_roots}` |
| `settings/update` | `local_only?, thinking?, show_reasoning?, language?, provider_id?, model?, max_context_bytes?` |
| `diagnostics/status` | 版本、端口、会话数、活动 turn、待处理宿主请求、数据目录 |
| `diagnostics/logs` | `max_bytes?` → `{lines:[...]}` |
| `diagnostics/report` | 状态 + 设置 + 备注 |
| `workspace/local_path` / `workspace/get_file` | `path`（须在围栏内）→ 元数据与（小文件）内容 |
| `legacy/prompts/*` | 兼容旧客户端：`{supported:false}` / 空列表 |
| `ping` | `{pong, version, protocol_version}` |

## 3. `session/update` 的 `update.type`

| type | 字段 | 含义 |
|---|---|---|
| `_turn_started` | – | turn 开始 |
| `agent_message_chunk` | `content:{type:text,text}` | 正文增量 |
| `agent_thought_chunk` | `content:{type:text,text}` | 推理增量（show_reasoning 开启时） |
| `tool_call` | `tool_call_id, tool_name, input, status` | `status=requires_client` 表示宿主执行 |
| `tool_call_update` | `tool_call_id, status, output, duration_ms` | 工具结果 |
| `permission_request` | `correlation_id, kind, message, timeout_secs` | 需用户允许/拒绝 |
| `action_plan` | `plan_id, plan, preview` | 待确认的修改方案 |
| `todos` | `items:[{text,status}]` | 任务清单 |
| `_turn_finished` | `stop_reason, assistant_text, iterations` | 结束 |
| `_error` | `code, message` | 失败 |

## 4. `/v1/*`

| 方法 | 路径 | 鉴权 | 说明 |
|---|---|---|---|
| GET | `/v1/health` | 可选 | 精简状态 |
| GET | `/v1/bootstrap` | 无（回环 + Origin 白名单） | `{token, port, version, protocol_version, auth:"none", local_only, hosts, workspace}` |
| GET | `/v1/providers` | Token | Provider 列表（脱敏） |
| POST | `/v1/actions/validate` | Token | 传 Action Plan，返回预览或 422 + issues |
| POST | `/v1/actions/audit` | Token | 记录 apply 结果 |
| GET | `/v1/diagnostics/report` | Token | 支持报告 |

## 5. Action Plan Schema

```json
{
  "version": 1,
  "task_id": "turn 或外部 id",
  "summary": "一句话说明",
  "operations": [
    {"type":"replace-text","target":"selection","replacement":"新内容"},
    {"type":"insert-text","location":"end","text":"追加内容"},
    {"type":"set-range-values","sheet":"Sheet1","address":"A1:B2","values":[[1,2],[3,4]]},
    {"type":"set-formula","sheet":"Sheet1","address":"C1","formula":"=SUM(A1:B2)"},
    {"type":"set-cell-format","sheet":"Sheet1","address":"A1","format":{"bold":true,"number_format":"0.00"}},
    {"type":"set-slide-text","slide_index":0,"shape_id":"Title 1","text":"新标题"},
    {"type":"set-speaker-notes","slide_index":0,"text":"备注内容"}
  ],
  "warnings": []
}
```

校验规则：`version==1`、至少 1 个操作、≤500 操作、文本 ≤200KB、单元格 ≤20 万、地址匹配 `A1` / `A1:B2`、`set-range-values` 不允许参差行。