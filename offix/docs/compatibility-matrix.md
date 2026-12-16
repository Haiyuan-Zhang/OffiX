# 兼容性矩阵

更新日期：2026-12-15。**只有在本机真实跑过的格子才标 `verified`**，其余为 `pending` / `limited`，不得据本文宣称跨平台完成。

## 1. 平台 × 架构（Agent 本体）

| 平台 / 架构 | 构建 | 启动与端口 | `/interact` | 状态 |
|---|---|---|---|---|
| macOS arm64 | `cargo build --release` | 已实测 | 已实测（e2e） | verified |
| macOS x86_64 | 目标三元组可构建 | 未实测 | 未实测 | pending |
| Windows x64 | 脚本与 `cfg(windows)` 已预留 | 未实测 | 未实测 | pending |
| Windows arm64 | 同上 | 未实测 | 未实测 | pending |
| Linux x86_64 | 脚本已预留 | 未实测 | 未实测 | pending |

## 2. 宿主 × 能力

图例：`native` 原生可用；`limited` 有条件；`file-mode` 只能走文件级；`unsupported` 不支持；`pending` 未实测。

| 能力 | WPS 文字 | WPS 表格 | WPS 演示 | MS Word | MS Excel | MS PowerPoint |
|---|---|---|---|---|---|---|
| 读取选区文字 | limited（待真机） | limited（选区值） | limited（选中形状） | native（Office.js） | native | pending |
| 读取文档名/路径 | limited | limited | limited | native | native | pending |
| 替换选区 | limited | – | – | native | – | – |
| 插入文本 | limited | – | – | native | – | – |
| 写入单元格范围 | – | limited | – | – | native | – |
| 写公式 | – | limited | – | – | native | – |
| 单元格格式（粗体/字号/数字格式） | – | limited | – | – | native | – |
| 幻灯片文本写回 | – | – | limited | – | – | unsupported（需 PowerPointApi 1.3+） |
| 演讲备注写回 | – | – | limited | – | – | unsupported |
| 宿主脚本（JSA） | limited（ES5） | limited | limited | unsupported（改为窄接口） | unsupported | unsupported |
| 批注 / 修订 | limited（JSA 通道） | – | – | pending | – | – |
| 文档文字提取（docx/xlsx/pptx） | native（Rust 解析） | native | native | native | native | native |

说明：

- WPS 侧能力依赖 `wps.WpsApplication()/EtApplication()/WppApplication()`；不同版本暴露面不同，适配器对缺失方法直接报错，不静默模拟成功。
- Office 侧 PowerPoint 写回需要 `PowerPointApi 1.3` 及以上；未满足时明确返回 `unsupported`。
- `host_jsa_exec` 在 WPS 中按 ES5 执行；Office 中不开放任意脚本，只提供选区读取的窄接口。

## 3. 功能闭环验收（本机已跑）

| 用例 | 结果 | 证据 |
|---|---|---|
| Agent 启动、写端口文件 | 通过 | `scripts/e2e.sh` |
| `/v1/health` 与 `/v1/bootstrap` | 通过 | e2e |
| `session/new` → `session/prompt` 流式回复 | 通过（mock provider） | e2e 校验首帧 `result.turn_id` 与 `agent_message_chunk` |
| 工具调用 `list_dir` 并回填结果 | 通过 | e2e 触发 `__tool__ list_dir {}` |
| Action Plan 生成与校验 | 通过 | 单元测试 + e2e 触发 `propose_action_plan` |
| 非法 Action Plan 被拒绝 | 通过 | 单元测试 `rejects_bad_address_and_ragged_rows` |
| 无令牌拒绝 `/interact` | 通过 | e2e 检查 401 |
| 本地 only 拦截公网 Provider | 通过 | 单元测试 `local_only_blocks_public_hosts` |
| API Key 加密落盘 | 通过 | 单元测试 `encrypted_file_roundtrip` |
| WPS 任务窗格真实渲染 | 未实测 | 需在 WPS 中打开 sideload 页面 |
| Office 加载项真实加载 | 未实测 | 需 sideload `office/manifest.xml` |

## 4. 待真机验证清单

1. WPS macOS：功能区按钮打开任务窗格、读取选区、Action Plan 替换选区。
2. WPS macOS 表格：读取选区地址与值、写入范围、写公式。
3. WPS macOS 演示：读取当前页文本、写回文本框与备注。
4. Word for Mac：sideload manifest → 读选区 → 替换文本。
5. Excel for Mac：读选区 → 写范围 → 写公式。
6. PowerPoint for Mac（PowerPointApi 1.3+）：读幻灯片文本 → 写回。
7. Windows x64 / arm64：安装脚本、端口文件、WPS 注册、Office sideload。
8. 断网 + 本地 Ollama：`local-only` 模式下完成一次总结。
9. 无钥匙串环境：API Key 直接存本地配置文件 `providers.json`，不依赖也不调用系统钥匙串。
10. 多窗口同时打开不同文档：会话上下文不串。