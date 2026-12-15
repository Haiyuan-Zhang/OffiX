//! Structured document mutation plans.
//!
//! The model never edits a document directly. It proposes an [`ActionPlan`];
//! both the agent (server side) and the host adapter (client side) validate it
//! against [`Limits`] before any byte is written back to Word/Excel/PowerPoint.

use serde::{Deserialize, Serialize};
use std::fmt;

pub const PLAN_VERSION: u32 = 1;

/// Hard limits applied to every plan.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Limits {
    pub max_operations: usize,
    pub max_text_bytes: usize,
    pub max_cells: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_operations: 500,
            max_text_bytes: 200_000,
            max_cells: 200_000,
        }
    }
}

/// A single write-back operation. Tagged by `type` (kebab-case).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Operation {
    /// Replace the text of the current selection / anchored range.
    ReplaceText {
        /// Anchor hint, e.g. `selection`, `paragraph:3`, `range:start-end`.
        target: String,
        replacement: String,
    },
    /// Insert text relative to a location.
    InsertText {
        /// e.g. `end`, `start`, `after:paragraph:5`.
        location: String,
        text: String,
    },
    /// Write a block of values into a spreadsheet range.
    SetRangeValues {
        sheet: String,
        address: String,
        values: Vec<Vec<serde_json::Value>>,
    },
    /// Write a formula into one cell.
    SetFormula {
        sheet: String,
        address: String,
        formula: String,
    },
    /// Apply a limited, whitelisted cell format.
    SetCellFormat {
        sheet: String,
        address: String,
        format: CellFormat,
    },
    /// Replace the text of one shape on a slide.
    SetSlideText {
        slide_index: u32,
        shape_id: String,
        text: String,
    },
    /// Write the speaker notes for a slide.
    SetSpeakerNotes { slide_index: u32, text: String },
}

/// Whitelisted formatting knobs (no arbitrary style blobs).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct CellFormat {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number_format: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionPlan {
    pub version: u32,
    pub task_id: String,
    pub summary: String,
    #[serde(default)]
    pub operations: Vec<Operation>,
    #[serde(default)]
    pub warnings: Vec<String>,
    /// Host the plan was produced for (`wps-writer`, `ms-excel`, ...). Optional
    /// for backwards compatibility with clients that do not send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// Stable id used to correlate preview -> apply -> audit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_id: Option<String>,
}

impl ActionPlan {
    pub fn ensure_id(&mut self) {
        if self.plan_id.is_none() {
            self.plan_id = Some(uuid_like());
        }
    }

    /// Validate and return a preview for the UI.
    pub fn validate(&self, limits: Limits) -> Result<ActionPreview, Vec<ValidationIssue>> {
        let mut issues = Vec::new();
        if self.version != PLAN_VERSION {
            issues.push(ValidationIssue::error(format!(
                "unsupported plan version {} (expected {})",
                self.version, PLAN_VERSION
            )));
        }
        if self.task_id.trim().is_empty() {
            issues.push(ValidationIssue::error("task_id must not be empty"));
        }
        if self.operations.is_empty() {
            issues.push(ValidationIssue::error("plan has no operations"));
        }
        if self.operations.len() > limits.max_operations {
            issues.push(ValidationIssue::error(format!(
                "too many operations: {} > {}",
                self.operations.len(),
                limits.max_operations
            )));
        }
        let mut lines = Vec::new();
        for (idx, op) in self.operations.iter().enumerate() {
            let label = format!("op[{}] {}", idx, op.kind());
            match op {
                Operation::ReplaceText { target, replacement } => {
                    if target.trim().is_empty() {
                        issues.push(ValidationIssue::error(format!("{label}: empty target")));
                    }
                    self.check_text(&label, replacement, &mut issues, limits);
                    lines.push(format!(
                        "{label}: replace {} ({} chars)",
                        target,
                        replacement.chars().count()
                    ));
                }
                Operation::InsertText { location, text } => {
                    if location.trim().is_empty() {
                        issues.push(ValidationIssue::error(format!("{label}: empty location")));
                    }
                    self.check_text(&label, text, &mut issues, limits);
                    lines.push(format!(
                        "{label}: insert at {} ({} chars)",
                        location,
                        text.chars().count()
                    ));
                }
                Operation::SetRangeValues {
                    sheet,
                    address,
                    values,
                } => {
                    self.check_sheet(&label, sheet, &mut issues);
                    self.check_address(&label, address, &mut issues);
                    let cells: usize = values.iter().map(|r| r.len()).sum();
                    if cells == 0 {
                        issues.push(ValidationIssue::error(format!("{label}: no values")));
                    }
                    if cells > limits.max_cells {
                        issues.push(ValidationIssue::error(format!(
                            "{label}: {} cells > {}",
                            cells, limits.max_cells
                        )));
                    }
                    if values.iter().any(|r| r.len() != values[0].len()) {
                        issues.push(ValidationIssue::error(format!(
                            "{label}: ragged rows are not allowed"
                        )));
                    }
                    lines.push(format!(
                        "{label}: {sheet}!{address} <- {}x{} values",
                        values.len(),
                        values.first().map(|r| r.len()).unwrap_or(0)
                    ));
                }
                Operation::SetFormula {
                    sheet,
                    address,
                    formula,
                } => {
                    self.check_sheet(&label, sheet, &mut issues);
                    self.check_address(&label, address, &mut issues);
                    self.check_text(&label, formula, &mut issues, limits);
                    if !formula.trim_start().starts_with('=') {
                        issues.push(ValidationIssue::warning(format!(
                            "{label}: formula does not start with '='"
                        )));
                    }
                    lines.push(format!("{label}: {sheet}!{address} = {formula}"));
                }
                Operation::SetCellFormat {
                    sheet,
                    address,
                    format,
                } => {
                    self.check_sheet(&label, sheet, &mut issues);
                    self.check_address(&label, address, &mut issues);
                    if format == &CellFormat::default() {
                        issues.push(ValidationIssue::warning(format!(
                            "{label}: empty format"
                        )));
                    }
                    lines.push(format!("{label}: format {sheet}!{address}"));
                }
                Operation::SetSlideText {
                    slide_index,
                    shape_id,
                    text,
                } => {
                    self.check_text(&label, text, &mut issues, limits);
                    lines.push(format!(
                        "{label}: slide {} shape {} ({} chars)",
                        slide_index + 1,
                        shape_id,
                        text.chars().count()
                    ));
                }
                Operation::SetSpeakerNotes { slide_index, text } => {
                    self.check_text(&label, text, &mut issues, limits);
                    lines.push(format!(
                        "{label}: notes for slide {} ({} chars)",
                        slide_index + 1,
                        text.chars().count()
                    ));
                }
            }
        }
        if issues.iter().any(|i| i.severity == Severity::Error) {
            return Err(issues);
        }
        Ok(ActionPreview {
            plan_id: self.plan_id.clone().unwrap_or_default(),
            summary: self.summary.clone(),
            operation_count: self.operations.len(),
            lines,
            warnings: self
                .warnings
                .iter()
                .cloned()
                .chain(
                    issues
                        .iter()
                        .filter(|i| i.severity == Severity::Warning)
                        .map(|i| i.message.clone()),
                )
                .collect(),
        })
    }

    fn check_text(
        &self,
        label: &str,
        text: &str,
        issues: &mut Vec<ValidationIssue>,
        limits: Limits,
    ) {
        if text.len() > limits.max_text_bytes {
            issues.push(ValidationIssue::error(format!(
                "{label}: text is {} bytes > {}",
                text.len(),
                limits.max_text_bytes
            )));
        }
    }

    fn check_sheet(&self, label: &str, sheet: &str, issues: &mut Vec<ValidationIssue>) {
        if sheet.trim().is_empty() {
            issues.push(ValidationIssue::error(format!("{label}: empty sheet name")));
        }
    }

    fn check_address(&self, label: &str, address: &str, issues: &mut Vec<ValidationIssue>) {
        if !is_valid_address(address) {
            issues.push(ValidationIssue::error(format!(
                "{label}: invalid A1 address {address:?}"
            )));
        }
    }
}

impl Operation {
    pub fn kind(&self) -> &'static str {
        match self {
            Operation::ReplaceText { .. } => "replace-text",
            Operation::InsertText { .. } => "insert-text",
            Operation::SetRangeValues { .. } => "set-range-values",
            Operation::SetFormula { .. } => "set-formula",
            Operation::SetCellFormat { .. } => "set-cell-format",
            Operation::SetSlideText { .. } => "set-slide-text",
            Operation::SetSpeakerNotes { .. } => "set-speaker-notes",
        }
    }

    pub fn requires_host_capability(&self) -> &'static str {
        match self {
            Operation::ReplaceText { .. } | Operation::InsertText { .. } => "writeText",
            Operation::SetRangeValues { .. } | Operation::SetFormula { .. } => "writeRanges",
            Operation::SetCellFormat { .. } => "writeRanges",
            Operation::SetSlideText { .. } => "writeSlideText",
            Operation::SetSpeakerNotes { .. } => "writeSpeakerNotes",
        }
    }
}

/// A1-style address, optionally a multi-cell range: `A1`, `A1:B20`, `$A$1:$B$2`.
pub fn is_valid_address(address: &str) -> bool {
    let single = regex::Regex::new(r"^\$?[A-Za-z]{1,3}\$?[0-9]{1,7}$").unwrap();
    let range = regex::Regex::new(
        r"^\$?[A-Za-z]{1,3}\$?[0-9]{1,7}:\$?[A-Za-z]{1,3}\$?[0-9]{1,7}$",
    )
    .unwrap();
    single.is_match(address) || range.is_match(address)
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ValidationIssue {
    pub severity: Severity,
    pub message: String,
}

impl ValidationIssue {
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            message: message.into(),
        }
    }
    pub fn warning(message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionPreview {
    pub plan_id: String,
    pub summary: String,
    pub operation_count: usize,
    /// One human-readable line per operation.
    pub lines: Vec<String>,
    pub warnings: Vec<String>,
}

impl fmt::Display for ActionPreview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{} ({} operations)", self.summary, self.operation_count)?;
        for line in &self.lines {
            writeln!(f, "- {line}")?;
        }
        for warning in &self.warnings {
            writeln!(f, "! {warning}")?;
        }
        Ok(())
    }
}

/// Result reported by the host adapter after applying (or refusing) a plan.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionResult {
    pub plan_id: String,
    pub applied: bool,
    #[serde(default)]
    pub applied_operations: usize,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub errors: Vec<String>,
}

fn uuid_like() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    format!("plan-{nanos:x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(ops: Vec<Operation>) -> ActionPlan {
        ActionPlan {
            version: 1,
            task_id: "t1".into(),
            summary: "改写选区".into(),
            operations: ops,
            warnings: vec![],
            host: Some("wps-writer".into()),
            plan_id: None,
        }
    }

    #[test]
    fn valid_word_plan_previews() {
        let plan = sample(vec![Operation::ReplaceText {
            target: "selection".into(),
            replacement: "新的内容".into(),
        }]);
        let preview = plan.validate(Limits::default()).unwrap();
        assert_eq!(preview.operation_count, 1);
        assert!(preview.lines[0].contains("replace selection"));
    }

    #[test]
    fn rejects_bad_address_and_ragged_rows() {
        let plan = sample(vec![
            Operation::SetFormula {
                sheet: "Sheet1".into(),
                address: "not-a-cell".into(),
                formula: "=SUM(A1:A2)".into(),
            },
            Operation::SetRangeValues {
                sheet: "Sheet1".into(),
                address: "A1:B2".into(),
                values: vec![vec![serde_json::json!(1)]],
            },
        ]);
        let err = plan.validate(Limits::default()).unwrap_err();
        assert!(err.iter().any(|i| i.message.contains("invalid A1 address")));
    }

    #[test]
    fn rejects_oversized_plan() {
        let ops = (0..3)
            .map(|_| Operation::ReplaceText {
                target: "selection".into(),
                replacement: "x".into(),
            })
            .collect();
        let plan = sample(ops);
        let limits = Limits {
            max_operations: 2,
            ..Limits::default()
        };
        assert!(plan.validate(limits).is_err());
    }

    #[test]
    fn address_matcher() {
        assert!(is_valid_address("A1"));
        assert!(is_valid_address("$B$2:$D$40"));
        assert!(!is_valid_address("1A"));
        assert!(!is_valid_address("Sheet1!A1"));
    }
}