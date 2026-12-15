//! Built-in tools available to the model.
//!
//! Every filesystem tool is fenced to the session workspace (plus configured
//! extra roots) and every risky tool passes the permission policy first.
//! Host tools (`host_jsa_exec`) are executed in the office host by the plugin
//! and come back over the client-tool broker.

use crate::docs;
use crate::paths::Paths;
use crate::privacy_policy::{EgressDecision, Policy};
use crate::skills::SkillStore;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use model_router::ToolSpec;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionMode {
    Bypass,
    Default,
    ReadOnly,
    Plan,
}

impl PermissionMode {
    pub fn parse(mode: &str) -> Self {
        match mode {
            "default" => PermissionMode::Default,
            "readOnly" => PermissionMode::ReadOnly,
            "plan" => PermissionMode::Plan,
            _ => PermissionMode::Bypass,
        }
    }

    pub fn allows_write(self) -> bool {
        matches!(self, PermissionMode::Bypass | PermissionMode::Default)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            PermissionMode::Bypass => "bypassPermissions",
            PermissionMode::Default => "default",
            PermissionMode::ReadOnly => "readOnly",
            PermissionMode::Plan => "plan",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ToolOutcome {
    pub output: String,
    pub is_error: bool,
}

impl ToolOutcome {
    pub fn ok(text: impl Into<String>) -> Self {
        Self {
            output: text.into(),
            is_error: false,
        }
    }
    pub fn err(text: impl Into<String>) -> Self {
        Self {
            output: text.into(),
            is_error: true,
        }
    }
}

/// Everything a tool may touch. Cloned per turn.
pub struct ToolContext {
    pub session_id: String,
    pub turn_id: String,
    pub fences: Vec<PathBuf>,
    pub policy: Policy,
    pub permission: PermissionMode,
    pub skills: std::sync::Arc<SkillStore>,
    pub paths: Paths,
    pub client: Option<crate::client_broker::ClientToolBroker>,
    pub artifacts_dir: PathBuf,
    pub activated_skills: parking_lot::Mutex<Vec<String>>,
    pub todos: parking_lot::Mutex<Vec<crate::session::TodoItem>>,
}

impl ToolContext {
    fn resolve(&self, path: &str) -> Result<PathBuf> {
        let p = PathBuf::from(path);
        let candidate = if p.is_absolute() {
            p
        } else {
            self.fences
                .first()
                .cloned()
                .unwrap_or_else(|| self.paths.workspace_dir())
                .join(p)
        };
        if !self.is_allowed(&candidate) {
            return Err(anyhow!(
                "path {} is outside the workspace fence",
                candidate.display()
            ));
        }
        Ok(candidate)
    }

    fn is_allowed(&self, candidate: &Path) -> bool {
        // `..` traversal is rejected before canonicalisation.
        if candidate
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return false;
        }
        let canon = candidate
            .canonicalize()
            .unwrap_or_else(|_| candidate.to_path_buf());
        self.fences.iter().any(|fence| {
            let fence = fence.canonicalize().unwrap_or_else(|_| fence.clone());
            canon.starts_with(&fence) || candidate.starts_with(&fence)
        })
    }
}

#[async_trait]
pub trait Tool: Send + Sync {
    fn name(&self) -> &'static str;
    fn description(&self) -> &'static str;
    fn parameters(&self) -> Value;
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.name().to_string(),
            description: self.description().to_string(),
            parameters: self.parameters(),
        }
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutcome;
}

pub struct ToolRegistry {
    tools: Vec<Box<dyn Tool>>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        let tools: Vec<Box<dyn Tool>> = vec![
            Box::new(ReadTool),
            Box::new(WriteTool),
            Box::new(EditTool),
            Box::new(ListDirTool),
            Box::new(GlobTool),
            Box::new(GrepTool),
            Box::new(DocReadTool),
            Box::new(WebFetchTool),
            Box::new(ActivateSkillTool),
            Box::new(TodoWriteTool),
            Box::new(ProposeActionPlanTool),
            Box::new(HostJsaTool),
        ];
        Self { tools }
    }

    pub fn specs(&self) -> Vec<ToolSpec> {
        self.tools.iter().map(|t| t.spec()).collect()
    }

    pub fn names(&self) -> Vec<String> {
        self.tools.iter().map(|t| t.name().to_string()).collect()
    }

    pub fn get(&self, name: &str) -> Option<&dyn Tool> {
        self.tools
            .iter()
            .find(|t| t.name() == name)
            .map(|t| t.as_ref())
    }
}

impl Default for ToolRegistry {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// Filesystem tools
// ---------------------------------------------------------------------------

struct ReadTool;

#[async_trait]
impl Tool for ReadTool {
    fn name(&self) -> &'static str {
        "read"
    }
    fn description(&self) -> &'static str {
        "读取工作区内一个文本文件的内容。可用 offset/limit 读取指定行区间。"
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "文件路径（相对工作区或绝对路径）"},
                "offset": {"type": "integer", "description": "起始行号（从 1 开始）"},
                "limit": {"type": "integer", "description": "最多读取行数，默认 400"}
            },
            "required": ["path"]
        })
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(path) = args.get("path").and_then(|v| v.as_str()) else {
            return ToolOutcome::err("missing `path`");
        };
        let resolved = match ctx.resolve(path) {
            Ok(p) => p,
            Err(e) => return ToolOutcome::err(e.to_string()),
        };
        let offset = args.get("offset").and_then(|v| v.as_u64()).unwrap_or(1).max(1) as usize;
        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(400).clamp(1, 4000) as usize;
        match std::fs::read_to_string(&resolved) {
            Ok(text) => {
                let lines: Vec<&str> = text.lines().collect();
                let start = (offset - 1).min(lines.len());
                let end = (start + limit).min(lines.len());
                let body = lines[start..end]
                    .iter()
                    .enumerate()
                    .map(|(i, l)| format!("{:>5}\t{}", start + i + 1, l))
                    .collect::<Vec<_>>()
                    .join("\n");
                ToolOutcome::ok(format!(
                    "{}\n({} lines total, showing {}-{})",
                    body,
                    lines.len(),
                    start + 1,
                    end
                ))
            }
            Err(e) => ToolOutcome::err(format!("read {} failed: {e}", resolved.display())),
        }
    }
}

struct WriteTool;

#[async_trait]
impl Tool for WriteTool {
    fn name(&self) -> &'static str {
        "write"
    }
    fn description(&self) -> &'static str {
        "在工作区内创建或完整覆盖一个文本文件。修改已打开文档请用 propose_action_plan。"
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {"type": "string"},
                "content": {"type": "string"}
            },
            "required": ["path", "content"]
        })
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        if !ctx.permission.allows_write() {
            return ToolOutcome::err(format!(
                "permission mode {} forbids writing files",
                ctx.permission.as_str()
            ));
        }
        let (Some(path), Some(content)) = (
            args.get("path").and_then(|v| v.as_str()),
            args.get("content").and_then(|v| v.as_str()),
        ) else {
            return ToolOutcome::err("missing `path` or `content`");
        };
        let resolved = match ctx.resolve(path) {
            Ok(p) => p,
            Err(e) => return ToolOutcome::err(e.to_string()),
        };
        if let Some(parent) = resolved.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                return ToolOutcome::err(format!("mkdir failed: {e}"));
            }
        }
        match std::fs::write(&resolved, content) {
            Ok(()) => ToolOutcome::ok(format!(
                "wrote {} bytes to {}",
                content.len(),
                resolved.display()
            )),
            Err(e) => ToolOutcome::err(format!("write failed: {e}")),
        }
    }
}

struct EditTool;

#[async_trait]
impl Tool for EditTool {
    fn name(&self) -> &'static str {
        "edit"
    }
    fn description(&self) -> &'static str {
        "在文本文件中精确替换一段内容。old_string 必须唯一匹配，或设置 replace_all=true。"
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {"type": "string"},
                "old_string": {"type": "string"},
                "new_string": {"type": "string"},
                "replace_all": {"type": "boolean"}
            },
            "required": ["path", "old_string", "new_string"]
        })
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        if !ctx.permission.allows_write() {
            return ToolOutcome::err(format!(
                "permission mode {} forbids editing files",
                ctx.permission.as_str()
            ));
        }
        let (Some(path), Some(old), Some(new)) = (
            args.get("path").and_then(|v| v.as_str()),
            args.get("old_string").and_then(|v| v.as_str()),
            args.get("new_string").and_then(|v| v.as_str()),
        ) else {
            return ToolOutcome::err("missing `path`, `old_string` or `new_string`");
        };
        let replace_all = args
            .get("replace_all")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let resolved = match ctx.resolve(path) {
            Ok(p) => p,
            Err(e) => return ToolOutcome::err(e.to_string()),
        };
        let text = match std::fs::read_to_string(&resolved) {
            Ok(t) => t,
            Err(e) => return ToolOutcome::err(format!("read failed: {e}")),
        };
        let count = text.matches(old).count();
        if count == 0 {
            return ToolOutcome::err("old_string not found in file");
        }
        if count > 1 && !replace_all {
            return ToolOutcome::err(format!(
                "old_string matches {count} locations; add context or set replace_all=true"
            ));
        }
        let updated = if replace_all {
            text.replace(old, new)
        } else {
            text.replacen(old, new, 1)
        };
        match std::fs::write(&resolved, &updated) {
            Ok(()) => ToolOutcome::ok(format!(
                "replaced {count} occurrence(s) in {}",
                resolved.display()
            )),
            Err(e) => ToolOutcome::err(format!("write failed: {e}")),
        }
    }
}

struct ListDirTool;

#[async_trait]
impl Tool for ListDirTool {
    fn name(&self) -> &'static str {
        "list_dir"
    }
    fn description(&self) -> &'static str {
        "列出工作区内一个目录的条目（最多 300 项）。"
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "目录路径，默认工作区根目录"}
            }
        })
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let raw = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
        let resolved = if raw == "." {
            ctx.fences
                .first()
                .cloned()
                .unwrap_or_else(|| ctx.paths.workspace_dir())
        } else {
            match ctx.resolve(raw) {
                Ok(p) => p,
                Err(e) => return ToolOutcome::err(e.to_string()),
            }
        };
        let mut entries = Vec::new();
        match std::fs::read_dir(&resolved) {
            Ok(iter) => {
                for entry in iter.flatten().take(300) {
                    let meta = entry.metadata().ok();
                    let kind = if meta.as_ref().map(|m| m.is_dir()).unwrap_or(false) {
                        "dir"
                    } else {
                        "file"
                    };
                    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
                    entries.push(format!("{kind}\t{size}\t{}", entry.file_name().to_string_lossy()));
                }
            }
            Err(e) => return ToolOutcome::err(format!("list {} failed: {e}", resolved.display())),
        }
        entries.sort();
        ToolOutcome::ok(format!("{}\n({} entries)", entries.join("\n"), entries.len()))
    }
}

struct GlobTool;

#[async_trait]
impl Tool for GlobTool {
    fn name(&self) -> &'static str {
        "glob"
    }
    fn description(&self) -> &'static str {
        "按通配符查找工作区内文件，如 `**/*.docx`。"
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "pattern": {"type": "string"},
                "path": {"type": "string"}
            },
            "required": ["pattern"]
        })
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(pattern) = args.get("pattern").and_then(|v| v.as_str()) else {
            return ToolOutcome::err("missing `pattern`");
        };
        let root = match args.get("path").and_then(|v| v.as_str()) {
            Some(p) => match ctx.resolve(p) {
                Ok(p) => p,
                Err(e) => return ToolOutcome::err(e.to_string()),
            },
            None => ctx
                .fences
                .first()
                .cloned()
                .unwrap_or_else(|| ctx.paths.workspace_dir()),
        };
        let glob = match globset::GlobBuilder::new(pattern).literal_separator(false).build() {
            Ok(g) => g.compile_matcher(),
            Err(e) => return ToolOutcome::err(format!("invalid pattern: {e}")),
        };
        let mut hits = Vec::new();
        walk(&root, 8, &mut |path| {
            if hits.len() >= 300 {
                return;
            }
            let rel = path.strip_prefix(&root).unwrap_or(path);
            if glob.is_match(rel) || glob.is_match(path) {
                hits.push(rel.display().to_string());
            }
        });
        ToolOutcome::ok(format!("{}\n({} matches)", hits.join("\n"), hits.len()))
    }
}

struct GrepTool;

#[async_trait]
impl Tool for GrepTool {
    fn name(&self) -> &'static str {
        "grep"
    }
    fn description(&self) -> &'static str {
        "在工作区内按正则搜索文本，返回匹配的文件:行号:内容（最多 200 条）。"
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "pattern": {"type": "string"},
                "path": {"type": "string"},
                "include": {"type": "string", "description": "文件名通配，如 *.md"}
            },
            "required": ["pattern"]
        })
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(pattern) = args.get("pattern").and_then(|v| v.as_str()) else {
            return ToolOutcome::err("missing `pattern`");
        };
        let re = match regex::Regex::new(pattern) {
            Ok(r) => r,
            Err(e) => return ToolOutcome::err(format!("invalid regex: {e}")),
        };
        let include = args
            .get("include")
            .and_then(|v| v.as_str())
            .map(|s| globset::Glob::new(s).ok())
            .flatten();
        let root = match args.get("path").and_then(|v| v.as_str()) {
            Some(p) => match ctx.resolve(p) {
                Ok(p) => p,
                Err(e) => return ToolOutcome::err(e.to_string()),
            },
            None => ctx
                .fences
                .first()
                .cloned()
                .unwrap_or_else(|| ctx.paths.workspace_dir()),
        };
        let mut hits: Vec<String> = Vec::new();
        walk(&root, 8, &mut |path| {
            if hits.len() >= 200 || !path.is_file() {
                return;
            }
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if let Some(glob) = &include {
                if !glob.compile_matcher().is_match(name) {
                    return;
                }
            }
            let Ok(meta) = path.metadata() else { return };
            if meta.len() > 2 * 1024 * 1024 {
                return;
            }
            let Ok(text) = std::fs::read_to_string(path) else { return };
            for (idx, line) in text.lines().enumerate() {
                if re.is_match(line) {
                    let rel = path.strip_prefix(&root).unwrap_or(path);
                    hits.push(format!("{}:{}:{}", rel.display(), idx + 1, line.trim()));
                    if hits.len() >= 200 {
                        break;
                    }
                }
            }
        });
        ToolOutcome::ok(format!("{}\n({} matches)", hits.join("\n"), hits.len()))
    }
}

fn walk(root: &Path, max_depth: usize, f: &mut dyn FnMut(&Path)) {
    fn inner(path: &Path, depth: usize, max: usize, f: &mut dyn FnMut(&Path)) {
        if depth > max {
            return;
        }
        f(path);
        if let Ok(entries) = std::fs::read_dir(path) {
            for entry in entries.flatten() {
                let p = entry.path();
                if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    if entry.file_name().to_string_lossy().starts_with('.') {
                        continue;
                    }
                    inner(&p, depth + 1, max, f);
                } else {
                    f(&p);
                }
            }
        }
    }
    inner(root, 0, max_depth, f);
}

struct DocReadTool;

#[async_trait]
impl Tool for DocReadTool {
    fn name(&self) -> &'static str {
        "doc_read"
    }
    fn description(&self) -> &'static str {
        "读取 docx/xlsx/pptx 文档的文字内容（只读，用于理解文件）。"
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {"type": "string"},
                "max_bytes": {"type": "integer"}
            },
            "required": ["path"]
        })
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(path) = args.get("path").and_then(|v| v.as_str()) else {
            return ToolOutcome::err("missing `path`");
        };
        let resolved = match ctx.resolve(path) {
            Ok(p) => p,
            Err(e) => return ToolOutcome::err(e.to_string()),
        };
        let max_bytes = args
            .get("max_bytes")
            .and_then(|v| v.as_u64())
            .unwrap_or(60_000)
            .min(200_000) as usize;
        match docs::extract(&resolved, max_bytes) {
            Ok(doc) => ToolOutcome::ok(format!(
                "[{}] {}{}\n{}",
                doc.kind,
                resolved.display(),
                if doc.truncated { " (truncated)" } else { "" },
                doc.text
            )),
            Err(e) => ToolOutcome::err(e.to_string()),
        }
    }
}

struct WebFetchTool;

#[async_trait]
impl Tool for WebFetchTool {
    fn name(&self) -> &'static str {
        "web_fetch"
    }
    fn description(&self) -> &'static str {
        "抓取一个网页的纯文本内容（local-only 模式下默认禁用）。"
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {"url": {"type": "string"}},
            "required": ["url"]
        })
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(url) = args.get("url").and_then(|v| v.as_str()) else {
            return ToolOutcome::err("missing `url`");
        };
        match ctx.policy.check_egress(url) {
            EgressDecision::Allow => {}
            EgressDecision::Deny(reason) => return ToolOutcome::err(reason),
        }
        let client = match reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
        {
            Ok(c) => c,
            Err(e) => return ToolOutcome::err(format!("http client failed: {e}")),
        };
        match client.get(url).send().await {
            Ok(resp) => {
                let status = resp.status();
                match resp.text().await {
                    Ok(text) => {
                        let (text, truncated) = ctx.policy.clamp_context(&strip_html(&text));
                        ToolOutcome::ok(format!(
                            "HTTP {status}{}\n{}",
                            if truncated { " (truncated)" } else { "" },
                            text
                        ))
                    }
                    Err(e) => ToolOutcome::err(format!("read body failed: {e}")),
                }
            }
            Err(e) => ToolOutcome::err(format!("request failed: {e}")),
        }
    }
}

fn strip_html(input: &str) -> String {
    let re = regex::Regex::new(r"(?is)<(script|style)[^>]*>.*?</\1>|<[^>]+>").unwrap();
    let text = re.replace_all(input, " ");
    let ws = regex::Regex::new(r"[ \t]{2,}").unwrap();
    let nl = regex::Regex::new(r"\n{3,}").unwrap();
    nl.replace_all(&ws.replace_all(&text, " "), "\n\n").to_string()
}

struct ActivateSkillTool;

#[async_trait]
impl Tool for ActivateSkillTool {
    fn name(&self) -> &'static str {
        "activate_skill"
    }
    fn description(&self) -> &'static str {
        "激活一个已安装的技能，把它的说明注入后续上下文。"
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {"name": {"type": "string"}},
            "required": ["name"]
        })
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(name) = args.get("name").and_then(|v| v.as_str()) else {
            return ToolOutcome::err("missing `name`");
        };
        match ctx.skills.get(name) {
            Some(skill) => {
                ctx.activated_skills.lock().push(name.to_string());
                ToolOutcome::ok(format!(
                    "技能 {} 已激活：{}\n\n{}",
                    skill.meta.name,
                    skill.meta.description,
                    skill.body
                ))
            }
            None => ToolOutcome::err(format!("skill {name} not found or disabled")),
        }
    }
}

struct TodoWriteTool;

#[async_trait]
impl Tool for TodoWriteTool {
    fn name(&self) -> &'static str {
        "todo_write"
    }
    fn description(&self) -> &'static str {
        "维护当前会话的任务清单（多步任务时使用）。"
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "items": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "text": {"type": "string"},
                            "status": {"type": "string", "enum": ["pending", "in_progress", "completed"]}
                        },
                        "required": ["text", "status"]
                    }
                }
            },
            "required": ["items"]
        })
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(items) = args.get("items").and_then(|v| v.as_array()) else {
            return ToolOutcome::err("missing `items`");
        };
        let mut todos = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let text = item.get("text").and_then(|v| v.as_str()).unwrap_or("");
            let status = item.get("status").and_then(|v| v.as_str()).unwrap_or("pending");
            todos.push(crate::session::TodoItem {
                id: format!("t{i}"),
                text: text.to_string(),
                status: status.to_string(),
            });
        }
        *ctx.todos.lock() = todos.clone();
        let rendered = todos
            .iter()
            .map(|t| {
                let mark = match t.status.as_str() {
                    "completed" => "[x]",
                    "in_progress" => "[~]",
                    _ => "[ ]",
                };
                format!("{mark} {}", t.text)
            })
            .collect::<Vec<_>>()
            .join("\n");
        ToolOutcome::ok(rendered)
    }
}

struct ProposeActionPlanTool;

#[async_trait]
impl Tool for ProposeActionPlanTool {
    fn name(&self) -> &'static str {
        "propose_action_plan"
    }
    fn description(&self) -> &'static str {
        "对当前打开的文档提出结构化修改方案。模型不得直接写文档，所有写入都要先产出 Action Plan，经用户预览确认后由宿主执行。"
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "summary": {"type": "string", "description": "一句话说明这次修改做什么"},
                "operations": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "type": {
                                "type": "string",
                                "enum": ["replace-text","insert-text","set-range-values","set-formula","set-cell-format","set-slide-text","set-speaker-notes"]
                            },
                            "target": {"type": "string"},
                            "replacement": {"type": "string"},
                            "location": {"type": "string"},
                            "text": {"type": "string"},
                            "sheet": {"type": "string"},
                            "address": {"type": "string"},
                            "values": {"type": "array", "items": {"type": "array"}},
                            "formula": {"type": "string"},
                            "format": {"type": "object"},
                            "slide_index": {"type": "integer"},
                            "shape_id": {"type": "string"}
                        },
                        "required": ["type"]
                    }
                },
                "warnings": {"type": "array", "items": {"type": "string"}}
            },
            "required": ["summary", "operations"]
        })
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        if !ctx.permission.allows_write() {
            return ToolOutcome::err(format!(
                "permission mode {} forbids document writes",
                ctx.permission.as_str()
            ));
        }
        let plan_value = json!({
            "version": 1,
            "task_id": ctx.turn_id,
            "summary": args.get("summary").cloned().unwrap_or(json!("")),
            "operations": args.get("operations").cloned().unwrap_or(json!([])),
            "warnings": args.get("warnings").cloned().unwrap_or(json!([])),
        });
        let mut plan: action_plan::ActionPlan = match serde_json::from_value(plan_value) {
            Ok(p) => p,
            Err(e) => return ToolOutcome::err(format!("invalid action plan: {e}")),
        };
        plan.ensure_id();
        match plan.validate(action_plan::Limits::default()) {
            Ok(preview) => ToolOutcome::ok(format!(
                "已生成修改方案（待用户在界面确认后才会写入）：\n{preview}"
            )),
            Err(issues) => {
                let lines: Vec<String> = issues
                    .iter()
                    .map(|i| format!("{:?}: {}", i.severity, i.message))
                    .collect();
                ToolOutcome::err(format!("action plan rejected:\n{}", lines.join("\n")))
            }
        }
    }
}

struct HostJsaTool;

#[async_trait]
impl Tool for HostJsaTool {
    fn name(&self) -> &'static str {
        "host_jsa_exec"
    }
    fn description(&self) -> &'static str {
        "在用户当前打开的 WPS/Office 文档中执行一小段 JSA/Office.js 脚本并返回结果。用于需要宿主对象模型的操作（读取选区、批注、修订、表格单元格等）。"
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "code": {"type": "string", "description": "函数体；可用 Application/doc/console，返回可 JSON 序列化的值"},
                "rationale": {"type": "string"}
            },
            "required": ["code"]
        })
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        // Dispatched by the agent loop, which owns the event stream needed to
        // ask the plugin to run the snippet.
        let code = args.get("code").and_then(|v| v.as_str()).unwrap_or("");
        if code.trim().is_empty() {
            return ToolOutcome::err("missing `code`");
        }
        if ctx.client.is_none() {
            return ToolOutcome::err("当前插件未连接，无法执行宿主脚本");
        }
        ToolOutcome::err("host_jsa_exec 必须由会话循环分发到插件执行")
    }
}