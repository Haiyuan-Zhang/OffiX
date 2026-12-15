//! Skill packages (`SKILL.md` with YAML frontmatter).
//!
//! A skill is a folder containing `SKILL.md`; the frontmatter declares metadata
//! and the body is injected into the model context when activated. This mirrors
//! the reference distribution's `skills/<name>/SKILL.md` layout, without the
//! cloud "skill share" endpoints.

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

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
}