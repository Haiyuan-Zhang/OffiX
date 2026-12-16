//! Skill packages (`SKILL.md` with YAML frontmatter).
//!
//! A skill is a folder containing `SKILL.md`; the frontmatter declares metadata
//! and the body is injected into the model context when activated. This mirrors
//! the reference distribution's `skills/<name>/SKILL.md` layout, without the
//! cloud "skill share" endpoints.

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MAX_SKILL_UPLOAD_BYTES: usize = 5 * 1024 * 1024;
const MAX_SKILL_UNZIPPED_BYTES: usize = 20 * 1024 * 1024;
const MAX_SKILL_ZIP_ENTRIES: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SkillMeta {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default, rename = "required-tools")]
    pub required_tools: Vec<String>,
    #[serde(default)]
    pub terminals: Vec<String>,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub path: String,
}

impl SkillMeta {
    /// Whether this skill is relevant to the given host kind.
    ///
    /// Skills without a `terminals` list apply everywhere. Known host kinds are
    /// grouped into writer / spreadsheet / presentation so both `wps-spreadsheet`
    /// and terms like `excel` or `et` match the same family.
    pub fn applies_to_host(&self, host_kind: &str) -> bool {
        if self.terminals.is_empty() {
            return true;
        }
        let Some(group) = host_group(host_kind) else {
            return true;
        };
        self.terminals.iter().any(|t| {
            host_group(t) == Some(group) || t.trim().eq_ignore_ascii_case(host_kind.trim())
        })
    }
}

/// Map a host kind or terminal name to its document family.
pub fn host_group(value: &str) -> Option<&'static str> {
    let v = value.trim().to_ascii_lowercase();
    if v.is_empty() || v == "unknown" {
        return None;
    }
    if v.contains("spreadsheet")
        || v.contains("excel")
        || v == "et"
        || v.contains("表格")
        || v.contains("sheet")
    {
        return Some("spreadsheet");
    }
    if v.contains("presentation")
        || v.contains("powerpoint")
        || v.contains("ppt")
        || v == "wpp"
        || v.contains("演示")
        || v.contains("slide")
    {
        return Some("presentation");
    }
    if v.contains("writer")
        || v.contains("word")
        || v == "wps"
        || v.contains("文字")
        || v.contains("文档")
    {
        return Some("writer");
    }
    None
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Skill {
    #[serde(flatten)]
    pub meta: SkillMeta,
    #[serde(skip_serializing)]
    pub body: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillCatalog {
    pub skills: Vec<SkillMeta>,
    #[serde(default)]
    pub collisions: Vec<String>,
}

pub struct SkillStore {
    dir: PathBuf,
    disabled_path: PathBuf,
}

impl SkillStore {
    pub fn new(dir: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&dir)?;
        let disabled_path = dir.join("disabled.json");
        Ok(Self { dir, disabled_path })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn disabled(&self) -> Vec<String> {
        std::fs::read_to_string(&self.disabled_path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn set_disabled(&self, names: Vec<String>) -> Result<()> {
        std::fs::write(&self.disabled_path, serde_json::to_string_pretty(&names)?)?;
        Ok(())
    }

    pub fn load_all(&self) -> Vec<Skill> {
        let mut out = Vec::new();
        let disabled = self.disabled();
        if let Ok(entries) = std::fs::read_dir(&self.dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let skill_md = path.join("SKILL.md");
                if !skill_md.exists() {
                    continue;
                }
                if let Ok(skill) = parse_skill(&skill_md) {
                    let enabled = !disabled.iter().any(|d| d == &skill.meta.name);
                    out.push(Skill { enabled, ..skill });
                }
            }
        }
        out.sort_by(|a, b| a.meta.name.cmp(&b.meta.name));
        out
    }

    pub fn catalog(&self) -> SkillCatalog {
        self.catalog_for_host(None)
    }

    pub fn catalog_for_host(&self, host_kind: Option<&str>) -> SkillCatalog {
        let host = host_kind.map(str::trim).filter(|h| !h.is_empty());
        let mut seen = std::collections::BTreeMap::<String, usize>::new();
        let mut collisions = Vec::new();
        for skill in self.load_all() {
            *seen.entry(skill.meta.name.clone()).or_insert(0) += 1;
        }
        for (name, count) in seen {
            if count > 1 {
                collisions.push(name);
            }
        }
        SkillCatalog {
            skills: self
                .load_all()
                .into_iter()
                .filter(|s| host.map_or(true, |h| s.meta.applies_to_host(h)))
                .map(|s| {
                    let mut meta = s.meta;
                    meta.source = if s.enabled { "local".into() } else { "disabled".into() };
                    meta
                })
                .collect(),
            collisions,
        }
    }

    pub fn get(&self, name: &str) -> Option<Skill> {
        self.load_all()
            .into_iter()
            .find(|s| s.meta.name == name && s.enabled)
    }

    /// Parse a candidate package without installing it (used by `skill/preview`).
    pub fn preview(&self, path: &Path) -> Result<SkillMeta> {
        let skill_md = if path.is_dir() {
            path.join("SKILL.md")
        } else {
            path.to_path_buf()
        };
        let skill = parse_skill(&skill_md)?;
        Ok(skill.meta)
    }

    pub fn import(&self, source: &Path, display_name: Option<String>, name: Option<String>, replace: bool) -> Result<SkillMeta> {
        if !source.exists() {
            return Err(anyhow!("skill path does not exist: {}", source.display()));
        }
        let src_dir = if source.is_dir() {
            source.to_path_buf()
        } else {
            source
                .parent()
                .map(|p| p.to_path_buf())
                .ok_or_else(|| anyhow!("invalid skill path"))?
        };
        let skill_md = src_dir.join("SKILL.md");
        let mut skill = parse_skill(&skill_md)?;
        if let Some(name) = name.filter(|n| !n.trim().is_empty()) {
            skill.meta.name = sanitize_name(&name)?;
        }
        if let Some(display) = display_name.filter(|d| !d.trim().is_empty()) {
            skill.meta.display_name = Some(display);
        }
        validate_name(&skill.meta.name)?;
        let dest = self.dir.join(&skill.meta.name);
        if dest.exists() && !replace {
            return Err(anyhow!("skill {} already exists (pass replace=true)", skill.meta.name));
        }
        if dest.exists() {
            std::fs::remove_dir_all(&dest)?;
        }
        copy_dir(&src_dir, &dest)?;
        // Rewrite the frontmatter name/display_name if they were overridden.
        let mut disabled = self.disabled();
        disabled.retain(|d| d != &skill.meta.name);
        self.set_disabled(disabled)?;
        Ok(self.preview(&dest)?)
    }

    /// Install a skill from uploaded content: either a `SKILL.md` file or a
    /// zip archive containing a skill folder (root or single top-level folder).
    pub fn import_upload(
        &self,
        filename: &str,
        content_base64: &str,
        display_name: Option<String>,
        name: Option<String>,
        replace: bool,
    ) -> Result<SkillMeta> {
        use base64::Engine as _;
        let encoded = content_base64.trim();
        let payload = encoded
            .split_once(',')
            .map(|(_, rest)| rest)
            .unwrap_or(encoded)
            .trim();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(payload)
            .context("上传内容不是有效的 Base64 数据")?;
        self.import_bytes(filename, &bytes, display_name, name, replace)
    }

    pub fn import_bytes(
        &self,
        filename: &str,
        bytes: &[u8],
        display_name: Option<String>,
        name: Option<String>,
        replace: bool,
    ) -> Result<SkillMeta> {
        if bytes.is_empty() {
            return Err(anyhow!("上传的技能文件为空"));
        }
        if bytes.len() > MAX_SKILL_UPLOAD_BYTES {
            return Err(anyhow!(
                "技能文件过大（{} KB），最大允许 {} MB",
                bytes.len() / 1024,
                MAX_SKILL_UPLOAD_BYTES / (1024 * 1024)
            ));
        }
        let lower = filename.trim().to_ascii_lowercase();
        let is_zip = lower.ends_with(".zip")
            || lower.ends_with(".skill")
            || bytes.starts_with(b"PK\x03\x04")
            || bytes.starts_with(b"PK\x05\x06");
        let temp = std::env::temp_dir().join(format!(
            "offix-skill-upload-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&temp)?;
        let outcome = (|| -> Result<SkillMeta> {
            let skill_dir = if is_zip {
                extract_skill_zip(bytes, &temp)?;
                find_skill_root(&temp)?
            } else {
                let stem = Path::new(filename)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("skill");
                let dir_name = sanitize_name(stem).unwrap_or_else(|_| "uploaded-skill".into());
                let dir = temp.join(dir_name);
                std::fs::create_dir_all(&dir)?;
                std::fs::write(dir.join("SKILL.md"), bytes)?;
                dir
            };
            self.import(&skill_dir, display_name, name, replace)
        })();
        let _ = std::fs::remove_dir_all(&temp);
        outcome
    }

    pub fn delete(&self, name: &str) -> Result<()> {
        validate_name(name)?;
        let dir = self.dir.join(name);
        if !dir.exists() {
            return Err(anyhow!("skill {name} not found"));
        }
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    /// Disable/enable a skill persistently.
    pub fn set_enabled(&self, name: &str, enabled: bool) -> Result<()> {
        let mut disabled = self.disabled();
        if enabled {
            disabled.retain(|d| d != name);
        } else if !disabled.iter().any(|d| d == name) {
            disabled.push(name.to_string());
        }
        self.set_disabled(disabled)
    }

    /// Build the system-prompt section for the given activated skills.
    pub fn prompt_section(&self, names: &[String]) -> String {
        let mut parts = Vec::new();
        for name in names {
            if let Some(skill) = self.get(name) {
                parts.push(format!(
                    "## Skill: {}\n{}\n\n{}",
                    skill.meta.name,
                    skill.meta.description,
                    skill.body.trim()
                ));
            }
        }
        parts.join("\n\n")
    }
}

pub fn parse_skill(skill_md: &Path) -> Result<Skill> {
    let raw = std::fs::read_to_string(skill_md)
        .with_context(|| format!("read {}", skill_md.display()))?;
    let (front, body) = split_frontmatter(&raw);
    let mut meta: SkillMeta = serde_yaml::from_str(front).context("parse SKILL.md frontmatter")?;
    if meta.name.trim().is_empty() {
        meta.name = skill_md
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("skill")
            .to_string();
    }
    if meta.description.trim().is_empty() {
        meta.description = body.lines().take(3).collect::<Vec<_>>().join(" ");
    }
    meta.path = skill_md.display().to_string();
    Ok(Skill {
        meta,
        body: body.to_string(),
        enabled: true,
    })
}

fn split_frontmatter(raw: &str) -> (&str, &str) {
    let trimmed = raw.trim_start_matches('\u{feff}');
    if let Some(rest) = trimmed.strip_prefix("---") {
        let rest = rest.strip_prefix('\n').unwrap_or(rest);
        if let Some(idx) = rest.find("\n---") {
            let front = &rest[..idx];
            let after = &rest[idx + 4..];
            let body = after.strip_prefix('\n').unwrap_or(after);
            return (front, body);
        }
    }
    ("", trimmed)
}

fn extract_skill_zip(bytes: &[u8], dest: &Path) -> Result<()> {
    let cursor = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(cursor).context("不是有效的 zip 技能包")?;
    if archive.len() > MAX_SKILL_ZIP_ENTRIES {
        return Err(anyhow!("压缩包文件数量过多（最大 {} 个）", MAX_SKILL_ZIP_ENTRIES));
    }
    let mut total = 0usize;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .with_context(|| format!("读取压缩包条目失败 (index {i})"))?;
        let raw = entry.name().to_string();
        let rel = entry.enclosed_name().map(|p| p.to_path_buf());
        let Some(rel) = rel else {
            return Err(anyhow!("压缩包包含不安全的路径：{raw}"));
        };
        let names: Vec<String> = rel
            .components()
            .filter_map(|c| match c {
                std::path::Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect();
        if names.is_empty() {
            continue;
        }
        if names
            .iter()
            .any(|n| n == "__MACOSX" || n == ".DS_Store" || n == "Thumbs.db")
        {
            continue;
        }
        let out = dest.join(&rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out)?;
            continue;
        }
        total = total.saturating_add(entry.size() as usize);
        if total > MAX_SKILL_UNZIPPED_BYTES {
            return Err(anyhow!(
                "技能包解压后过大（最大 {} MB）",
                MAX_SKILL_UNZIPPED_BYTES / (1024 * 1024)
            ));
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = std::fs::File::create(&out)?;
        std::io::copy(&mut entry, &mut file)?;
    }
    Ok(())
}

fn find_skill_root(dir: &Path) -> Result<PathBuf> {
    if dir.join("SKILL.md").is_file() {
        return Ok(dir.to_path_buf());
    }
    let mut found = Vec::new();
    collect_skill_mds(dir, 0, &mut found);
    match found.len() {
        0 => Err(anyhow!("压缩包内没有找到 SKILL.md")),
        1 => Ok(found[0]
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| dir.to_path_buf())),
        _ => Err(anyhow!("压缩包内包含多个 SKILL.md，请每次安装一个技能")),
    }
}

fn collect_skill_mds(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "__MACOSX" || name == ".DS_Store" || name == "Thumbs.db" {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            collect_skill_mds(&path, depth + 1, out);
        } else if name == "SKILL.md" {
            out.push(path);
        }
    }
}

fn validate_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    if ok {
        Ok(())
    } else {
        Err(anyhow!(
            "invalid skill name {name:?}: use lowercase letters, digits, '-' or '_'"
        ))
    }
}

fn sanitize_name(name: &str) -> Result<String> {
    let cleaned: String = name
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let cleaned = cleaned.trim_matches('-').to_string();
    validate_name(&cleaned)?;
    Ok(cleaned)
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_frontmatter_and_body() {
        let dir = tempfile::tempdir().unwrap();
        let skill_dir = dir.path().join("demo");
        std::fs::create_dir_all(&skill_dir).unwrap();
        std::fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: demo\ndescription: 演示技能\nrequired-tools: [read]\nterminals: [word]\n---\n\n# demo\n正文内容\n",
        )
        .unwrap();
        let store = SkillStore::new(dir.path().to_path_buf()).unwrap();
        let catalog = store.catalog();
        assert_eq!(catalog.skills.len(), 1);
        assert_eq!(catalog.skills[0].name, "demo");
        assert_eq!(catalog.skills[0].required_tools, vec!["read"]);
        let prompt = store.prompt_section(&["demo".into()]);
        assert!(prompt.contains("正文内容"));
    }

    #[test]
    fn rejects_bad_names() {
        assert!(validate_name("Bad Name").is_err());
        assert!(validate_name("ok-name_1").is_ok());
    }

    #[test]
    fn filters_catalog_by_host() {
        let dir = tempfile::tempdir().unwrap();
        for (name, terminals) in [
            ("word-skill", "[word]"),
            ("sheet-skill", "[excel]"),
            ("slide-skill", "[ppt]"),
            ("any-skill", "[]"),
        ] {
            let skill_dir = dir.path().join(name);
            std::fs::create_dir_all(&skill_dir).unwrap();
            std::fs::write(
                skill_dir.join("SKILL.md"),
                format!("---\nname: {name}\ndescription: demo\nterminals: {terminals}\n---\nbody\n"),
            )
            .unwrap();
        }
        let store = SkillStore::new(dir.path().to_path_buf()).unwrap();
        let sheet = store.catalog_for_host(Some("wps-spreadsheet"));
        let names: Vec<&str> = sheet.skills.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["any-skill", "sheet-skill"]);
        let all = store.catalog_for_host(None);
        assert_eq!(all.skills.len(), 4);
    }

    #[test]
    fn imports_uploaded_markdown_and_zip() {
        use base64::Engine as _;
        use std::io::Write as _;

        let dir = tempfile::tempdir().unwrap();
        let store = SkillStore::new(dir.path().join("skills")).unwrap();

        let md = "---\nname: uploaded-md\ndescription: md upload\nterminals: [excel]\n---\nbody\n";
        let meta = store
            .import_upload(
                "uploaded-md.md",
                &base64::engine::general_purpose::STANDARD.encode(md),
                None,
                None,
                false,
            )
            .unwrap();
        assert_eq!(meta.name, "uploaded-md");

        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("pack/SKILL.md", options).unwrap();
            zip.write_all(b"---\nname: zipped-skill\ndescription: zip upload\nterminals: [ppt]\n---\nzip body\n")
                .unwrap();
            zip.start_file("pack/reference.md", options).unwrap();
            zip.write_all(b"extra reference").unwrap();
            zip.finish().unwrap();
        }
        let bytes = buf.into_inner();
        let meta = store
            .import_upload(
                "pack.zip",
                &base64::engine::general_purpose::STANDARD.encode(&bytes),
                None,
                None,
                false,
            )
            .unwrap();
        assert_eq!(meta.name, "zipped-skill");
        assert!(store.dir().join("zipped-skill/reference.md").is_file());
        assert_eq!(store.load_all().len(), 2);
    }
}