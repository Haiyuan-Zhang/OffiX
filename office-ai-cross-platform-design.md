# 跨平台 Office AI 助手：产品设计与工程实施规格

**版本：** 1.0  
**编制日期：** 2026-12-15  
**目标平台：** macOS Intel / Apple Silicon；Windows x86-64 / ARM64  
**目标办公套件：** Microsoft Office / Microsoft 365、WPS Office  
**目标宿主应用：** Word、Excel、PowerPoint；Outlook 留作后续扩展

---

## 0. 决策摘要

本项目不是把某个 Windows 插件简单移植到 Mac，而是做一个**共享 AI 核心、双办公宿主适配器、跨平台桌面代理**的产品。

推荐技术路线：

- **桌面 Agent：** Tauri 2 + Rust，分别构建 macOS `arm64/x86_64`、Windows `x64/arm64`。
- **插件前端：** React + TypeScript + Vite，共享同一套任务窗格 UI。
- **Microsoft Office：** 使用 Office.js Add-ins，不使用 COM/VSTO。
- **WPS：** 使用 WPS JS 加载项（wpsjs），通过独立的 `WpsHostAdapter` 封装 WPS API。
- **AI 服务层：** Rust 本地服务管理模型提供商、凭据、上下文、工具调用和审计；支持云端 API 与 OpenAI-compatible 本地模型服务。
- **文档操作：** 所有写入先形成结构化 Action Plan，经过预览/确认后再写回；默认只读，不允许模型直接无确认地批量覆盖文档。

### 0.1 必须先验证的技术风险

WPS 官方资料存在一个需要实机验证的边界：WPS 客户端集成总览列出 Windows、Linux、macOS 等平台，但 WPS JS 加载项概述页目前明确列举已适配 Windows/Linux。不能因此直接承诺所有 Mac 版 WPS 都支持相同 JS 加载项 API。项目启动时必须先做 Mac WPS 的最小插件验证，未通过则采用“Mac WPS 桌面侧边栏 + 文件级处理”作为兼容降级，并在产品页面明确标注功能差异。

Microsoft Office Add-ins 官方采用 Web 技术，支持 Windows、Mac 和 Web。其 API 能力会随 Word/Excel/PowerPoint 版本及 Requirement Sets 不同而变化，因此必须用 Capability Detection 控制功能，而不是假定所有版本功能一致。

---

## 1. 产品目标与范围

### 1.1 产品目标

在用户已经安装的 Microsoft Office 或 WPS 内提供统一 AI 工作台，实现：

1. 理解当前文档、选区、工作表区域或当前幻灯片。
2. 用自然语言生成内容、解释内容、分析数据、提出修改建议。
3. 把经过确认的修改写回原生 Office/WPS 文档。
4. 在不同操作系统、CPU 架构和办公套件之间保持一致的主要交互体验。
5. 允许用户选择云端模型、自建模型或本地模型，不绑定单一模型供应商。

### 1.2 本期必须支持

| 维度 | 目标范围 | 说明 |
|---|---|---|
| macOS | Intel x86_64、Apple Silicon arm64 | 两种架构均提供原生构建；必要时提供 Universal 发行包 |
| Windows | x86-64、ARM64 | 32 位 Windows x86 不纳入首发验收；如确有客户需求另设兼容分支 |
| Microsoft Office | Word、Excel、PowerPoint | 桌面版为主；Web 版可作为额外兼容目标 |
| WPS Office | 文字、表格、演示 | Windows 与 macOS；不同平台能力按实机 API 验证结果分级 |
| 语言 | 简体中文优先 | 界面预留英文及繁体中文国际化 |
| AI 后端 | 云端 API、本地/局域网模型 | OpenAI-compatible API 为首要通用协议，另提供 Ollama 适配 |

### 1.3 本期不做

- 不实现完整 Office 编辑器，不替代 Word/Excel/PowerPoint/WPS。
- 不把 COM/VSTO 作为跨平台核心技术。
- 不默认上传整个文档；仅按任务所需读取最小上下文。
- 不在第一阶段承诺完全覆盖所有旧版 Office/WPS 的高级排版 API。
- 不在首发版本中实现 Outlook、邮件和日历 Agent。
- 不把“模型生成代码后直接执行宏/VBA”作为默认能力。

### 1.4 核心使用场景

**Word：** 总结、提纲、续写、改写、润色、校对、翻译、格式建议、选区替换、批注建议、生成会议纪要和报告。

**Excel：** 解释公式、生成公式、分析选区、数据清洗、拆分/合并、去重、分类、填充、表格翻译、图表建议、统计分析。大型工作簿需要分块读取，禁止一次性将全工作簿无上限传给模型。

**PowerPoint：** 总结演示文稿、生成演讲备注、重写选中文本、翻译、提出结构与版式建议、根据确认的大纲创建/更新幻灯片。首发先完成读取、文本写回和备注能力；复杂版式和整套 PPT 生成进入后续阶段。

---

## 2. 现有产品调研结论

截至 2026-12-15，市场上已经有相似产品，但没有从公开资料中找到一款能够明确证明满足“macOS Intel/Apple Silicon + Windows x64/ARM64 + MS Office/WPS 的 Word/Excel/PPT 全部完整支持”的产品。

| 产品 | 已公开的覆盖情况 | 与目标的差距/待核实 | 判断 |
|---|---|---|---|
| OfficeAI 1.0.1.5 | 官网下载页标注自动识别 Windows/Mac/Linux 与 CPU 架构；Mac 安装指南列出 WPS 文字、WPS 表格插件及表格智能体 | Mac 指南没有证明 Microsoft Office for Mac 插件，也未列出 WPS 演示；各 CPU 架构实际功能矩阵未完整公开 | 值得先试新版，但暂不能视为完整满足 |
| Sally Suite / Sally Desktop | 厂商列出 Windows/macOS；覆盖 Microsoft Word/Excel/PowerPoint，以及 WPS 文字/表格/演示 | 公开页面未明确 Windows ARM64、Windows x64、Mac Intel 的逐项认证结果 | 现成产品中最接近要求，建议优先实测 |
| Kimi for Office | MS Office Word/Excel/PowerPoint 加载项；WPS 文字/表格/演示；WPS 支持 Windows 10/11 与 Apple Silicon macOS | 需要 Kimi 付费会员；未明确 Windows ARM64 和 Intel Mac 的 WPS 支持 | 可作为模型服务/插件体验参考，不满足完整架构承诺 |

**建议：** 先下载 OfficeAI 1.0.1.5 并试用 Sally Desktop，避免在没有必要的情况下重复造轮子。但若产品需要长期可控、接入自有模型、统一 Office/WPS API，或必须明确验收四种 CPU/系统组合，则按本文规格自研。

---

## 3. 总体架构

### 3.1 架构原则

1. **UI 共享，宿主 API 分离。** Office.js 与 WPS JS API 不强行合并；通过统一接口适配。
2. **模型与办公软件解耦。** 模型服务不直接依赖 Word/Excel/PPT 的对象模型。
3. **桌面代理不依赖 CPU 特定推理库。** Tauri/Rust 只负责本地服务、配置、凭据和文件权限；模型推理可在远端或本机其他服务。
4. **默认只读，修改需确认。** 先读取上下文，再生成操作计划，最后由宿主适配器执行。
5. **能力检测优先于平台判断。** 同一操作系统上的不同 Office/WPS 版本可能提供不同 API。
6. **插件脱离桌面 Agent 时仍有基础功能。** 通过明确错误提示区分“插件未安装”“Agent 未启动”“模型不可用”。

### 3.2 组件关系

```mermaid
flowchart TB
  subgraph Hosts[办公软件宿主]
    MW[Microsoft Word]
    MX[Microsoft Excel]
    MP[Microsoft PowerPoint]
    WW[WPS 文字]
    WX[WPS 表格]
    WP[WPS 演示]
  end

  subgraph Addins[宿主插件层]
    OA[Office.js Add-in]
    WA[WPS JS Add-in]
    UI[Shared React TaskPane UI]
    HA[Host Adapter Interface]
  end

  subgraph Desktop[跨平台桌面 Agent]
    TA[Tauri 2 Shell]
    RS[Rust Local Service]
    CFG[Provider / Settings / Keychain]
    CTX[Context & Policy Engine]
    ACT[Action Plan / Preview / Undo]
  end

  subgraph Model[模型连接层]
    OAAPI[OpenAI-compatible API]
    OL[Ollama]
    LM[LM Studio / llama.cpp / 自建服务]
    CL[Cloud Providers]
  end

  MW --> OA
  MX --> OA
  MP --> OA
  WW --> WA
  WX --> WA
  WP --> WA
  OA --> UI
  WA --> UI
  UI --> HA
  HA <--> RS
  TA --> RS
  RS --> CFG
  RS --> CTX
  RS --> ACT
  RS <--> OAAPI
  RS <--> OL
  RS <--> LM
  RS <--> CL
```

### 3.3 两种运行形态

**形态 A：嵌入式插件（主形态）**

用户在 Word/Excel/PowerPoint/WPS 中点击功能区按钮，右侧打开任务窗格。插件读取当前选区或用户授权的文档上下文，通过本机 Agent 请求 AI，再把经确认的操作写回宿主。

**形态 B：独立桌面 Agent（辅助形态）**

用于模型配置、提供商管理、会话管理、插件修复、日志诊断、全局对话、文件级任务和版本更新。它不负责替代 Office 的编辑能力。

---

## 4. 技术选型

| 层 | 推荐技术 | 说明 |
|---|---|---|
| 桌面容器 | Tauri 2 | Rust 后端；构建 macOS Intel/ARM 与 Windows x64/ARM64 |
| 桌面后端 | Rust | 本地 HTTP/WebSocket、权限控制、加密配置、日志、文件任务 |
| 插件 UI | React + TypeScript + Vite | Office/WPS 共用 UI 包 |
| 状态管理 | Zustand 或 Redux Toolkit（二选一） | 选择一个，避免多套状态体系 |
| 请求缓存 | TanStack Query | 模型请求、任务状态和连接检测 |
| 输入校验 | Zod | Action Plan、模型响应、配置文件 Schema |
| Microsoft Office | Office.js + `@types/office-js` | Word/Excel/PowerPoint 独立 Host Adapter |
| WPS | WPS JS Add-in / wpsjs | 独立 Host Adapter；安装与发布遵循 WPS 当前官方流程 |
| 构建管理 | pnpm workspace + Turborepo（可选） | 管理共享 UI、插件、桌面应用 |
| Rust 序列化 | serde / serde_json | 桌面服务协议与配置 |
| Rust HTTP | axum + tokio | 本地服务；如 Tauri 命令足够，可减少 HTTP 层，但插件需要稳定通信协议 |
| 凭据存储 | OS Keychain / Credential Manager | 禁止明文存放 API Key |
| 测试 | Vitest、Playwright、Rust tests | Mock 测试 + 各宿主真实应用回归 |

### 4.1 不建议的路线

- **COM/VSTO：** 仅适合 Windows，不可作为 Mac/WPS 共用基础。
- **仅做浏览器扩展：** 无法可靠访问 Office/WPS 当前选区并执行原生文档修改。
- **仅做独立 Tauri 窗口：** 可以分析文件，但缺少 Office 内上下文、选择区和原生写回体验。
- **直接用 python-docx/openpyxl 替代宿主 API：** 适合离线文件级批处理，不适合用户正在打开的文档实时交互；还可能损失复杂排版、宏、外部链接或扩展信息。

---

## 5. 仓库结构

```text
office-ai-cross-platform/
├── apps/
│   ├── desktop/                  # Tauri 2 + Rust Agent
│   │   ├── src/                  # React 桌面 UI
│   │   └── src-tauri/            # Rust commands、local server、keychain
│   ├── office-addin/             # Microsoft Office Add-in 入口与 manifests
│   │   ├── manifests/            # Word/Excel/PowerPoint manifest
│   │   └── src/                  # Office host bootstrap
│   └── wps-addin/                # WPS JS Add-in 入口与发布配置
│       ├── wps-config/           # wpsjs 配置/manifest
│       └── src/                  # WPS host bootstrap
├── packages/
│   ├── taskpane-ui/              # 共用侧边栏 UI
│   ├── host-contracts/           # HostAdapter、类型和能力声明
│   ├── host-officejs/            # Office.js Adapter
│   ├── host-wps/                 # WPS JS Adapter
│   ├── ai-client/                # 与本机 Agent 通信的 TS Client
│   ├── action-schema/            # Zod Action Plan Schema
│   ├── prompt-library/           # 系统提示词、任务模板
│   ├── localization/             # i18n
│   └── shared-ui/                # 基础组件与主题
├── crates/
│   ├── app-core/                 # Rust 业务核心
│   ├── local-api/                # 本地 HTTP/WebSocket API
│   ├── model-router/             # 模型供应商路由
│   ├── credential-store/         # 系统凭据存储
│   ├── privacy-policy/           # 数据脱敏、出站策略
│   ├── task-engine/              # 任务编排、取消、重试
│   └── diagnostics/              # 日志、诊断和自检
├── docs/
│   ├── architecture.md
│   ├── compatibility-matrix.md
│   ├── api-contracts.md
│   ├── security-model.md
│   ├── host-adapter-guide.md
│   └── release-checklist.md
├── tests/
│   ├── contract/
│   ├── host-mocks/
│   └── e2e/
├── scripts/
├── package.json
├── pnpm-workspace.yaml
├── Cargo.toml
└── README.md
```

---

## 6. 宿主适配层设计

### 6.1 统一 Host Adapter 接口

所有插件前端只能依赖 `HostAdapter`，不能在业务组件里直接调用 `Office.context` 或 WPS 全局对象。

```ts
export type HostKind = "ms-word" | "ms-excel" | "ms-powerpoint"
  | "wps-writer" | "wps-spreadsheet" | "wps-presentation";

export interface HostCapabilities {
  readSelection: boolean;
  readDocumentText: boolean;
  replaceSelection: boolean;
  insertText: boolean;
  comments: boolean;
  trackedChanges: boolean;
  readTables: boolean;
  readWorkbookRanges: boolean;
  writeWorkbookRanges: boolean;
  createChart: boolean;
  readSlides: boolean;
  writeSlideText: boolean;
  writeSpeakerNotes: boolean;
  createSlides: boolean;
}

export interface OfficeContext {
  host: HostKind;
  appVersion?: string;
  documentName?: string;
  selectionText?: string;
  selectionAddress?: string;
  activeSheetName?: string;
  activeSlideIndex?: number;
  capabilities: HostCapabilities;
}

export interface HostAdapter {
  detect(): Promise<OfficeContext>;
  getContext(options?: { includeSelection?: boolean; maxChars?: number }): Promise<OfficeContext>;
  readSelection(): Promise<unknown>;
  createActionPreview(plan: ActionPlan): Promise<ActionPreview>;
  applyAction(plan: ActionPlan): Promise<ActionResult>;
  undoLastAction?(): Promise<void>;
}
```

以上为跨宿主业务接口的基准定义。实际实现要按 Word、Excel、PowerPoint 拆分能力接口，避免一个大接口中存在大量无意义的空实现。

### 6.2 Office.js Adapter

- 单独实现 Word、Excel、PowerPoint 三个 Adapter。
- 启动时读取 `Office.context.host`、平台、版本、Requirement Sets。
- 使用 `Office.context.requirements.isSetSupported(...)` 检查 API 能力。
- Word 优先使用 Word JavaScript API；必要时通过 Common API 读取选区。
- Excel 通过 Workbook/Worksheet/Range API 批量读取和写入；避免逐单元格往返调用。
- PowerPoint 优先实现选区文本和幻灯片内容读取/写回；未验证的版式能力必须返回不支持状态。
- Manifest 与应用代码分离管理；开发环境可本地 sideload，正式环境再决定集中部署或 Marketplace 发布。

### 6.3 WPS Adapter

- 使用 WPS JS 加载项机制，不复用 Office.js 对象模型。
- 通过 `WpsHostAdapter` 隐藏 WPS JS API 差异。
- 将 WPS 的菜单、功能区、任务窗格和事件接口封装成内部统一方法。
- 采用 WPS 官方当前支持的发布/加载项部署方式，不依赖修改安装目录配置文件的旧方法。
- Mac WPS 为独立验收项：验证加载项安装、任务窗格渲染、读取选区、写回文本、Excel Range 读写和 PPT 文本读写。
- 如 Mac WPS 某个宿主 API 不可用，能力矩阵必须明确降级，不得静默模拟成功。

### 6.4 能力分级

每个功能按以下状态呈现：

- `native`：宿主 API 原生支持，正式可用。
- `limited`：可用但有范围、版本或格式限制。
- `file-mode`：通过用户授权的文件级读写完成，不具备实时选区上下文。
- `unsupported`：当前宿主不支持，隐藏入口或给出清晰说明。

---

## 7. AI 服务与模型路由

### 7.1 Provider 接口

```rust
#[async_trait::async_trait]
pub trait ModelProvider: Send + Sync {
    async fn list_models(&self) -> anyhow::Result<Vec<ModelInfo>>;
    async fn chat(&self, request: ChatRequest) -> anyhow::Result<ChatResponse>;
    async fn test_connection(&self) -> anyhow::Result<ProviderHealth>;
}
```

首批 Provider：

1. OpenAI-compatible：用于兼容各类第三方 API、自建推理服务和本地推理服务。
2. Ollama：原生模型枚举与聊天接口。
3. 自定义 HTTP Provider：可配置 Base URL、API Key、模型名、请求头和超时。

配置要求：

- API Key 存入系统凭据管理器，不进入普通 JSON 配置文件。
- 支持多个 Provider、模型别名、任务默认模型和手动切换。
- 连接测试必须检查模型响应结构，不只检查 HTTP 200。
- 超时、429、上下文长度超限和服务不可达必须返回可读错误。
- 允许按任务设置温度、最大输出长度和上下文预算。

### 7.2 请求数据结构

```ts
export interface AIRequest {
  taskId: string;
  taskType: "chat" | "summarize" | "rewrite" | "proofread" | "translate"
    | "excel-formula" | "excel-analysis" | "ppt-outline" | "ppt-rewrite";
  host: HostKind;
  userInstruction: string;
  context: {
    mimeType: string;
    text?: string;
    structuredData?: unknown;
    truncated: boolean;
    sourceDescription: string;
  };
  policy: {
    dataMode: "local-only" | "user-selected-provider";
    allowDocumentWrite: boolean;
    includeComments: boolean;
  };
}
```

### 7.3 模型输出必须结构化

禁止把模型自然语言回复直接当作办公软件操作指令。所有写回动作必须返回符合 Schema 的 Action Plan：

```ts
export type ActionPlan = {
  version: 1;
  taskId: string;
  summary: string;
  operations: Array<
    | { type: "replace-text"; target: string; replacement: string }
    | { type: "insert-text"; location: string; text: string }
    | { type: "set-range-values"; sheet: string; address: string; values: unknown[][] }
    | { type: "set-formula"; sheet: string; address: string; formula: string }
    | { type: "set-cell-format"; sheet: string; address: string; format: Record<string, unknown> }
    | { type: "set-slide-text"; slideIndex: number; shapeId: string; text: string }
    | { type: "set-speaker-notes"; slideIndex: number; text: string }
  >;
  warnings: string[];
};
```

Action Plan 在 Rust 服务端与插件端都要进行 Schema 校验，并检查目标是否仍然存在、选区是否发生变化、写入范围是否超过限制。

---

## 8. 本机 Agent API 契约

桌面 Agent 启动一个只监听 loopback 的本地服务。不得默认监听 `0.0.0.0` 或局域网地址。

### 8.1 连接安全

- 监听 `127.0.0.1`，启动时随机选择可用端口。
- Agent 启动时产生短期随机连接令牌；插件通过一次性配对流程拿到 Token。
- Token 使用短有效期并可撤销；不允许仅凭固定端口信任请求。
- CORS 只放行已登记的 Office/WPS 插件来源；不得使用 `*`。
- 对每个请求检查 Origin、Token、请求大小和频率。
- 插件不得把 API Key 传给前端；模型请求由 Rust 服务代理。
- WebSocket 仅用于任务进度和取消，不传输未授权的完整文件内容。

### 8.2 REST API

| 方法 | 路径 | 功能 |
|---|---|---|
| GET | `/v1/health` | Agent 健康状态与版本 |
| POST | `/v1/pair/start` | 建立插件配对会话 |
| POST | `/v1/pair/complete` | 完成一次性配对并签发短期 Token |
| GET | `/v1/providers` | 返回已配置 Provider 的脱敏信息 |
| POST | `/v1/providers/test` | 测试 Provider 连接 |
| POST | `/v1/tasks` | 创建 AI 任务 |
| GET | `/v1/tasks/{id}` | 查询任务状态 |
| POST | `/v1/tasks/{id}/cancel` | 取消任务 |
| POST | `/v1/actions/validate` | 校验 Action Plan 与目标状态 |
| POST | `/v1/actions/audit` | 写入最小化操作审计记录 |

### 8.3 任务状态

`queued -> reading-context -> model-running -> awaiting-confirmation -> applying -> completed`

异常状态：`cancelled`、`failed`、`needs-user-input`、`stale-context`。

插件 UI 必须以状态机呈现进度，禁止在模型请求失败后一直显示无限等待。

---

## 9. 功能规格与验收标准

### 9.1 Word AI

| 功能 | MVP 验收 |
|---|---|
| 读取选区 | 能读取当前选中文字；未选中时可在用户确认后读取有限长度正文 |
| 文档问答 | 回答必须基于读取到的上下文；无法确定时明确说明 |
| 总结/提纲 | 生成结构化结果，可复制或插入新位置 |
| 润色/改写 | 显示原文与建议文；用户接受后替换选区 |
| 校对 | 每条修改可接受/拒绝；不默认整篇覆盖 |
| 翻译 | 支持选区和用户指定范围；保留段落边界 |
| 格式化 | 首期先提供格式建议和有限安全格式操作；复杂排版后续实现 |

### 9.2 Excel AI

| 功能 | MVP 验收 |
|---|---|
| 识别选区 | 返回工作表名、区域地址、行列数和数据摘要 |
| 公式生成/解释 | 输出公式、适用范围、参数解释；用户确认后写入单元格 |
| 表格问答 | 对大区域先做列名/数据类型/样本摘要，不默认上传全量数据 |
| 数据清洗 | 生成预览表，显示变更行数和示例，用户确认后批量写入 |
| 拆分/合并 | 支持明确的字段规则；遇到合并单元格、公式或隐藏行时给出风险提示 |
| 图表建议 | 推荐图表类型与数据范围；创建图表前预览 |
| 翻译 | 保留原数据区域或创建副本，禁止无确认覆盖原始列 |

### 9.3 PowerPoint AI

| 功能 | MVP 验收 |
|---|---|
| 读取幻灯片 | 能读取当前幻灯片文本和索引；逐步扩展为整份演示文稿摘要 |
| 改写/翻译 | 用户选择文本后生成建议，确认后写回对应文本框 |
| 演讲备注 | 生成备注预览，用户确认后写入 |
| 大纲 | 根据当前演示文稿生成结构化大纲 |
| 创建幻灯片 | 第二阶段；必须先显示大纲和页面结构预览 |

### 9.4 通用验收

- 同一任务窗格在 Word/Excel/PPT/WPS 的视觉和交互尽量一致。
- 任意写入操作都能显示修改摘要，并在执行前由用户确认。
- 选区或工作表发生变化时，旧任务不得错误写回新位置。
- 用户关闭任务窗格或取消任务时，长任务必须可取消。
- 无 Agent、无网络、无模型、无权限时，分别给出明确故障原因。
- 不记录完整文档正文、单元格内容和 API Key 到普通日志。

---

## 10. 隐私、安全与数据边界

### 10.1 默认策略

- 默认只读取当前选区；整份文档读取必须由用户明确选择。
- 请求模型前显示数据范围摘要，例如“将发送 12 段文本”或“将发送当前选区 50 行 × 8 列”。
- 设置中提供 `local-only` 模式：只允许连接回环地址或用户明确登记的局域网模型服务，禁用云端 Provider。
- `local-only` 模式启用后，Agent 必须在服务端拒绝任何非允许地址，不仅依赖 UI 隐藏选项。
- 日志只存任务 ID、耗时、模型名、错误码和字节数；默认不记录正文。
- 文件附件和文档快照使用临时目录，完成后按策略清除。

### 10.2 重要的离线限制

“模型请求不联网”与“办公插件完全离线运行”不是同一件事。Microsoft Office Add-ins 的加载项页面和 Office.js 运行依赖必须在目标 Office 版本上单独验证；若需要绝对断网环境，必须把插件资源本地化并实测宿主是否允许加载。不能仅凭模型使用本地服务，就宣称整套软件完全离线。

### 10.3 写回安全

- 写回前检查目标文档/工作表/幻灯片是否仍为原对象。
- 大范围修改先生成新工作表或副本；原地覆盖必须明确确认。
- Excel 写入保留公式与值的类型，不把数字、日期、布尔值无差别转换成字符串。
- 所有 Action Plan 限制最大操作数、最大单次写入单元格数和最大文本长度。
- 禁止自动执行 VBA、宏、Shell 命令或模型生成的任意脚本。

---

## 11. 安装、打包和更新

### 11.1 桌面 Agent

| 平台 | 发行物 | 架构 |
|---|---|---|
| macOS | `.dmg` / `.pkg`，签名与公证 | `arm64`、`x86_64`；可选 Universal |
| Windows | `.msi` 或签名安装程序 | `x64`、`arm64` |

安装后执行：检测办公软件、注册插件、生成诊断报告、创建插件入口。插件安装失败不得导致 Agent 主程序无法打开。

### 11.2 Office Add-in

- 开发期使用 Microsoft Office Add-in sideload。
- 生产部署根据用户类型决定 Marketplace、Microsoft 365 管理中心集中部署或组织内清单部署。
- Word、Excel、PowerPoint 的清单和权限范围应最小化，避免为一个功能申请不必要的文档权限。

### 11.3 WPS Add-in

- 遵循 WPS 官方当前版本的 JS 加载项发布/安装机制。
- 提供 WPS Windows 与 macOS 独立安装检测。
- 对无法通过标准部署方式安装的客户端，显示支持版本及升级建议；不采用修改 WPS 安装目录配置文件的非标准绕过方式。

### 11.4 更新策略

- Agent 与插件 UI 使用同一版本号，兼容协议版本单独编号。
- 插件和 Agent 不兼容时显示升级提示，不执行文档写回。
- 自动更新必须支持签名校验、下载校验和失败回滚。

---

## 12. 兼容性矩阵与实机验证

本项目必须维护 `docs/compatibility-matrix.md`，记录精确版本、系统构建号、CPU、办公软件位数和 API 能力。

### 12.1 第一阶段验证矩阵

| OS / 架构 | Microsoft Word | Microsoft Excel | Microsoft PowerPoint | WPS 文字 | WPS 表格 | WPS 演示 |
|---|---|---|---|---|---|---|
| macOS Intel x86_64 | P0 验证 | P0 验证 | P0 验证 | P0 验证 | P0 验证 | P0 验证 |
| macOS Apple Silicon arm64 | P0 验证 | P0 验证 | P0 验证 | P0 验证 | P0 验证 | P0 验证 |
| Windows x64 | P0 验证 | P0 验证 | P0 验证 | P0 验证 | P0 验证 | P0 验证 |
| Windows ARM64 | P0 验证 | P0 验证 | P0 验证 | P0 验证 | P0 验证 | P0 验证 |

### 12.2 每个格子的验收用例

1. Agent 安装、首次启动、卸载、升级。
2. 插件安装、加载、重新打开 Office/WPS 后状态保持。
3. 打开任务窗格、登录本机 Agent、模型连通性测试。
4. 读取选区/区域/幻灯片内容。
5. 完成一次只读总结任务。
6. 预览一次修改并确认写回。
7. 取消任务、超时、Agent 崩溃重启和插件重连。
8. 多实例 Office/WPS 同时打开时，确认上下文不会串文档。
9. 睡眠唤醒、网络切换和局域网模型断连后的恢复。
10. 检查日志、临时文件、凭据存储与网络出站行为。

### 12.3 发布门槛

- 任何标记为“正式支持”的矩阵项，都必须通过真实宿主应用测试；模拟器测试不算通过。
- Mac WPS 任一关键 API 不可用时，将该能力标为 `limited` 或 `file-mode`，不能用产品宣传掩盖差异。
- Windows ARM64 至少需要一台原生 ARM64 设备测试；x64 仿真通过不能替代原生 ARM64 验收。

---

## 13. 分阶段实施任务

### Phase 0：技术可行性 Spike（最先做）

目标：确认双宿主路径，不急于先做完整 UI。

- [ ] 建立 Office.js Word/Excel/PPT 三个最小任务窗格，完成读取选区与写入一段文本。
- [ ] 建立 WPS JS 加载项最小项目，分别验证 Windows WPS 文字/表格/演示。
- [ ] 在 macOS Intel 与 Apple Silicon 上分别验证 WPS 加载项能否安装、加载和调用核心 API。
- [ ] 在 Windows ARM64 上验证 Office 与 WPS 插件运行情况。
- [ ] 验证 Tauri 2 在 macOS arm64/x86_64、Windows x64/arm64 的打包与签名链路。
- [ ] 形成真实兼容性矩阵和技术风险清单。

**Phase 0 通过条件：** 至少在目标平台中找到一条可持续维护的 Office.js 路径和一条 WPS JS 路径；若 Mac WPS 不通过，先决定是否接受 `file-mode` 降级，不能直接进入“全平台完全一致”的承诺。

### Phase 1：基础工程与 Agent

- [ ] 建立 pnpm workspace 和 Cargo workspace。
- [ ] 搭建 Tauri 桌面主窗口、设置页和托盘/菜单入口。
- [ ] 实现 Rust 本地服务、随机端口、一次性配对、Token 生命周期和 CORS allowlist。
- [ ] 实现 Provider 管理、系统凭据存储、连接测试。
- [ ] 实现任务状态机、取消、超时、诊断日志。
- [ ] 实现插件连接状态页和故障自检。

### Phase 2：Word 最小闭环

- [ ] 建立 HostAdapter 契约与 Office.js/WPS Adapter。
- [ ] 实现选区读取、只读问答、总结、润色。
- [ ] 实现结构化 Action Plan、预览、接受/拒绝和撤销策略。
- [ ] 完成 Word 四种平台组合的读写回归测试。

### Phase 3：Excel

- [ ] 实现工作簿、工作表、选区和区域元数据读取。
- [ ] 实现公式生成/解释、数据摘要和表格问答。
- [ ] 实现分块读取、上下文预算和最大行列限制。
- [ ] 实现数据清洗预览与批量写回。
- [ ] 实现图表建议及基础图表创建。
- [ ] 验证公式、日期、数字、空值、合并单元格和隐藏行的处理。

### Phase 4：PowerPoint

- [ ] 实现当前幻灯片与选中文本读取。
- [ ] 实现文本改写、翻译和备注生成。
- [ ] 实现幻灯片大纲提取。
- [ ] 在 API 能力允许的宿主中实现创建幻灯片与文本框。
- [ ] 建立复杂版式差异的降级提示。

### Phase 5：发布质量

- [ ] 完成四种 OS/CPU 目标构建和安装器。
- [ ] 完成自动更新、签名校验和回滚。
- [ ] 建立兼容性自动报告。
- [ ] 完成隐私审查、依赖许可证清单和安全测试。
- [ ] 准备中文用户手册、故障排除和版本支持政策。

---

## 14. Definition of Done

只有满足以下条件，才可宣称达到跨平台 Office AI v1.0：

1. macOS Intel、macOS Apple Silicon、Windows x64、Windows ARM64 均有可安装的 Agent。
2. Microsoft Office Word/Excel/PowerPoint 在上述平台的受支持客户端上，完成至少一项读取、一项 AI 任务和一项确认写回。
3. WPS 文字/表格/演示在所有标记为正式支持的平台上完成同样的基本闭环。
4. WPS Mac API 能力差异已经如实写入兼容性矩阵。
5. 所有文档修改均经过预览与用户确认。
6. API Key 不落入普通配置文件和日志。
7. 插件与 Agent 通信仅限本机回环地址，并采用短期认证。
8. 安装失败、模型不可用、API 不支持等情况有明确提示。
9. 依赖许可证、第三方模型服务条款和隐私说明已归档。

---

## 15. Codex / Claude Code 执行规则

将本文件作为仓库根目录 `SPEC.md`。Agent 开始实施时必须遵守：

1. 先完成 Phase 0，不允许跳过 Mac WPS 与 Windows ARM64 的真实环境验证。
2. 未经用户确认，不得把功能标为“跨平台支持完成”。
3. 每次实现 Host Adapter 功能，都同步补充能力矩阵、接口测试和真实宿主测试步骤。
4. 不允许在 React 组件中直接调用 Office.js/WPS 全局 API。
5. 不允许将模型输出直接执行；模型输出必须通过 Zod/Rust Schema 双重校验。
6. 不允许默认上传完整文档或完整工作簿。
7. 不允许把 API Key 写入 `.env` 后打包进安装程序、前端 bundle 或日志。
8. 每个 Phase 完成后输出：变更文件、构建命令、测试结果、未解决问题和兼容性矩阵更新。
9. 先建立可运行的最小垂直切片，再扩展功能；不要一次性生成大量未验证代码。

---

## 16. 官方资料与调研来源

以下链接用于工程实现时核对最新 API、支持平台和发布要求。正式开发前应再次检查其版本更新。

- OfficeAI 产品介绍：<https://www.office-ai.cn/static/introductions/officeai/introduction.html>
- OfficeAI 下载页：<https://www.office-ai.cn/static/introductions/officeai/download.html>
- OfficeAI 1.0.1.5 更新日志：<https://office-ai.cn/static/introductions/officeai/update-log-v2.html>
- OfficeAI Mac 安装指南：<https://www.office-ai.cn/static/introductions/officeai/get-js-mac.html>
- Sally Suite：<https://www.sally.bot/zh-CN>
- Sally Desktop：<https://www.sally.bot/zh-CN/sally>
- Kimi for Office：<https://www.kimi.ai/zh-hans/products/kimi-for-office>
- Microsoft Office Add-ins 文档：<https://learn.microsoft.com/office/dev/add-ins/>
- Office Add-ins 平台可用性：<https://learn.microsoft.com/en-us/office/dev/add-ins/overview/office-add-in-availability>
- Office Add-ins 运行要求：<https://learn.microsoft.com/en-us/office/dev/add-ins/concepts/requirements-for-running-office-add-ins>
- WPS 客户端开发概述：<https://open.wps.cn/documents/app-integration-dev/wps365/client/wpsoffice/wps-integration-mode/wps-client-dev-introduction>
- WPS 加载项概述：<https://open.wps.cn/documents/app-integration-dev/wps365/client/wpsoffice/wps-integration-mode/wps-addin-development/addin-overview>

