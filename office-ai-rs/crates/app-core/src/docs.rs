//! Document text extraction for `.docx`, `.xlsx`, `.pptx` and plain text.
//!
//! The reference distribution bundles `officecli`/`docextract` Go binaries for
//! this. For the cross-platform Rust agent we read the OOXML containers
//! directly (zip + XML), which keeps the binary self-contained and avoids a
//! second runtime. Complex layout fidelity (typesetting, revisions) stays a
//! host-side (`wps_jsa_exec`) or file-level task.

use anyhow::{anyhow, Context, Result};
use quick_xml::events::Event;
use quick_xml::Reader as XmlReader;
use std::io::Read;
use std::path::Path;

#[derive(Debug, Clone, serde::Serialize)]
pub struct ExtractedDoc {
    pub kind: String,
    pub text: String,
    pub truncated: bool,
    pub warnings: Vec<String>,
}

/// Extract a text representation of the file, truncated to `max_bytes`.
pub fn extract(path: &Path, max_bytes: usize) -> Result<ExtractedDoc> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "docx" => extract_docx(path, max_bytes),
        "xlsx" | "xls" | "xlsm" => extract_xlsx(path, max_bytes),
        "pptx" => extract_pptx(path, max_bytes),
        "txt" | "md" | "csv" | "json" | "log" => {
            let text = std::fs::read_to_string(path).unwrap_or_default();
            Ok(clamp(text, max_bytes, "text"))
        }
        _ => Err(anyhow!(
            "unsupported document type .{ext} (supported: docx, xlsx, pptx, txt, md, csv)"
        )),
    }
}

fn clamp(text: String, max_bytes: usize, kind: &str) -> ExtractedDoc {
    let truncated = text.len() > max_bytes;
    let mut end = max_bytes.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    ExtractedDoc {
        kind: kind.to_string(),
        text: text[..end].to_string(),
        truncated,
        warnings: vec![],
    }
}

fn xml_text(xml: &str, break_tags: &[&str]) -> String {
    let mut reader = XmlReader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut out = String::new();
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Text(t)) => {
                if let Ok(text) = t.decode() {
                    out.push_str(&text);
                }
            }
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if break_tags.iter().any(|t| name.ends_with(t)) && !out.ends_with('\n') {
                    out.push('\n');
                }
                if name == "w:tab" || name == "a:br" {
                    out.push('\t');
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if name == "w:p" || name == "a:p" {
                    out.push('\n');
                } else if name == "w:tc" {
                    out.push('\t');
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

fn read_zip_entry<R: Read + std::io::Seek>(zip: &mut zip::ZipArchive<R>, name: &str) -> Option<String> {
    let mut file = zip.by_name(name).ok()?;
    let mut buf = String::new();
    file.read_to_string(&mut buf).ok()?;
    Some(buf)
}

fn extract_docx(path: &Path, max_bytes: usize) -> Result<ExtractedDoc> {
    let file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut zip = zip::ZipArchive::new(file)?;
    let xml = read_zip_entry(&mut zip, "word/document.xml")
        .ok_or_else(|| anyhow!("word/document.xml missing; not a valid docx"))?;
    let text = xml_text(&xml, &[]);
    let text = text.replace("\n\n\n", "\n\n");
    Ok(clamp(text, max_bytes, "docx"))
}

fn extract_pptx(path: &Path, max_bytes: usize) -> Result<ExtractedDoc> {
    let file = std::fs::File::open(path)?;
    let mut zip = zip::ZipArchive::new(file)?;
    let mut slide_names: Vec<String> = (0..zip.len())
        .filter_map(|i| zip.by_index(i).ok().map(|f| f.name().to_string()))
        .filter(|n| n.starts_with("ppt/slides/slide") && n.ends_with(".xml"))
        .collect();
    slide_names.sort_by_key(|n| {
        n.rsplit('/')
            .next()
            .and_then(|s| s.trim_start_matches("slide").trim_end_matches(".xml").parse::<u32>().ok())
            .unwrap_or(0)
    });
    let mut out = String::new();
    for (idx, name) in slide_names.iter().enumerate() {
        if let Some(xml) = read_zip_entry(&mut zip, name) {
            out.push_str(&format!("## 幻灯片 {}\n", idx + 1));
            out.push_str(&xml_text(&xml, &[]));
            out.push('\n');
            let notes = format!("ppt/notesSlides/notesSlide{}.xml", idx + 1);
            if let Some(notes_xml) = read_zip_entry(&mut zip, &notes) {
                out.push_str("### 备注\n");
                out.push_str(&xml_text(&notes_xml, &[]));
                out.push('\n');
            }
        }
    }
    Ok(clamp(out, max_bytes, "pptx"))
}

fn extract_xlsx(path: &Path, max_bytes: usize) -> Result<ExtractedDoc> {
    let file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut zip = zip::ZipArchive::new(file)?;
    let workbook = read_zip_entry(&mut zip, "xl/workbook.xml")
        .ok_or_else(|| anyhow!("xl/workbook.xml missing; not a valid xlsx"))?;
    let rels = read_zip_entry(&mut zip, "xl/_rels/workbook.xml.rels").unwrap_or_default();
    let shared = read_zip_entry(&mut zip, "xl/sharedStrings.xml").unwrap_or_default();
    let shared_strings = parse_shared_strings(&shared);
    let sheets = parse_sheet_index(&workbook, &rels);

    let mut out = String::new();
    for (name, target) in sheets {
        out.push_str(&format!("## 工作表: {name}\n"));
        let entry = normalize_sheet_target(&target);
        if let Some(xml) = read_zip_entry(&mut zip, &entry) {
            out.push_str(&render_sheet(&xml, &shared_strings, 500));
        }
        if out.len() > max_bytes {
            break;
        }
    }
    Ok(clamp(out, max_bytes, "xlsx"))
}

/// Map `<sheet name r:id="rId1">` to the worksheet part via workbook rels.
fn parse_sheet_index(workbook_xml: &str, rels_xml: &str) -> Vec<(String, String)> {
    let mut rel_map = std::collections::HashMap::new();
    let mut reader = XmlReader::from_str(rels_xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                if local_name(e.name().as_ref()) == "Relationship" {
                    let mut id = None;
                    let mut target = None;
                    for attr in e.attributes().flatten() {
                        let key = local_name(attr.key.as_ref());
                        let value = String::from_utf8_lossy(&attr.value).to_string();
                        if key == "Id" {
                            id = Some(value);
                        } else if key == "Target" {
                            target = Some(value);
                        }
                    }
                    if let (Some(id), Some(target)) = (id, target) {
                        rel_map.insert(id, target);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    let mut sheets = Vec::new();
    let mut reader = XmlReader::from_str(workbook_xml);
    reader.config_mut().trim_text(true);
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                if local_name(e.name().as_ref()) == "sheet" {
                    let mut name = None;
                    let mut rid = None;
                    for attr in e.attributes().flatten() {
                        let key = local_name(attr.key.as_ref());
                        let value = String::from_utf8_lossy(&attr.value).to_string();
                        match key.as_str() {
                            "name" => name = Some(value),
                            "id" => rid = Some(value),
                            _ => {}
                        }
                    }
                    if let Some(name) = name {
                        let target = rid
                            .and_then(|r| rel_map.get(&r).cloned())
                            .unwrap_or_else(|| format!("worksheets/sheet{}.xml", sheets.len() + 1));
                        sheets.push((name, target));
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    sheets
}

fn normalize_sheet_target(target: &str) -> String {
    let t = target.trim_start_matches('/');
    if t.starts_with("xl/") {
        t.to_string()
    } else {
        format!("xl/{t}")
    }
}

fn parse_shared_strings(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut reader = XmlReader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut current: Option<String> = None;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                if local_name(e.name().as_ref()) == "si" {
                    current = Some(String::new());
                }
            }
            Ok(Event::Text(t)) => {
                if let Some(cur) = current.as_mut() {
                    if let Ok(text) = t.decode() {
                        cur.push_str(&text);
                    }
                }
            }
            Ok(Event::End(e)) => {
                if local_name(e.name().as_ref()) == "si" {
                    if let Some(cur) = current.take() {
                        out.push(cur);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

fn render_sheet(xml: &str, shared: &[String], max_rows: usize) -> String {
    let mut out = String::new();
    let mut reader = XmlReader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut rows = 0usize;
    let mut row: Vec<String> = Vec::new();
    let mut cell_ref = String::new();
    let mut cell_type = String::new();
    let mut cell_text = String::new();
    let mut in_value = false;
    let mut in_cell = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = local_name(e.name().as_ref());
                match name.as_str() {
                    "row" => {
                        row.clear();
                        rows += 1;
                    }
                    "c" => {
                        in_cell = true;
                        cell_ref.clear();
                        cell_type.clear();
                        cell_text.clear();
                        for attr in e.attributes().flatten() {
                            let key = local_name(attr.key.as_ref());
                            let value = String::from_utf8_lossy(&attr.value).to_string();
                            match key.as_str() {
                                "r" => cell_ref = value,
                                "t" => cell_type = value,
                                _ => {}
                            }
                        }
                    }
                    "v" | "t" => in_value = true,
                    _ => {}
                }
            }
            Ok(Event::Text(t)) => {
                if in_value {
                    if let Ok(text) = t.decode() {
                        cell_text.push_str(&text);
                    }
                }
            }
            Ok(Event::End(e)) => {
                let name = local_name(e.name().as_ref());
                match name.as_str() {
                    "v" | "t" => in_value = false,
                    "c" => {
                        in_cell = false;
                        let value = if cell_type == "s" {
                            cell_text
                                .trim()
                                .parse::<usize>()
                                .ok()
                                .and_then(|i| shared.get(i).cloned())
                                .unwrap_or_default()
                        } else if cell_type == "b" {
                            if cell_text.trim() == "1" { "TRUE".into() } else { "FALSE".into() }
                        } else {
                            cell_text.clone()
                        };
                        let col = column_index(&cell_ref);
                        if col >= row.len() {
                            row.resize(col + 1, String::new());
                        }
                        row[col] = value;
                    }
                    "row" => {
                        out.push_str(&row.join("\t"));
                        out.push('\n');
                        if rows >= max_rows {
                            out.push_str("... (超过行数上限，已截断)\n");
                            return out;
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    if in_cell && !row.is_empty() {
        out.push_str(&row.join("\t"));
        out.push('\n');
    }
    out
}

fn column_index(reference: &str) -> usize {
    let mut col = 0usize;
    for ch in reference.chars() {
        if ch.is_ascii_alphabetic() {
            col = col * 26 + (ch.to_ascii_uppercase() as usize - 'A' as usize + 1);
        } else {
            break;
        }
    }
    col.saturating_sub(1)
}

fn local_name(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw);
    s.rsplit(':').next().unwrap_or(&s).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_zip(path: &Path, entries: &[(&str, &str)]) {
        let file = std::fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        for (name, content) in entries {
            zip.start_file(*name, options).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn extracts_docx_paragraphs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.docx");
        let xml = r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>第一段</w:t></w:r></w:p><w:p><w:r><w:t>第二段</w:t></w:r></w:p></w:body></w:document>"#;
        write_zip(&path, &[("word/document.xml", xml)]);
        let doc = extract(&path, 10_000).unwrap();
        assert!(doc.text.contains("第一段"));
        assert!(doc.text.contains("第二段"));
    }

    #[test]
    fn truncation_respects_utf8() {
        let doc = clamp("中文内容很长".into(), 4, "text");
        assert!(doc.truncated);
        assert!(doc.text.is_char_boundary(doc.text.len()));
    }
}