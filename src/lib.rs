//! Javis — the visual Java / Jakarta EE / Spring Boot guru.
//! A local-first aio-rs desktop app: scans Java projects into a rich model and
//! renders entities, ER schema, beans, endpoints, flows, messaging, config and source.

pub mod analyzer;
pub mod examples;
pub mod model;
pub mod report;
pub mod ui;

use aio::ui::prelude::*;
use aio::{Big, Cx, Effect, Handle, ensure, reject};
use model::*;
use std::time::Duration;

pub const VIEWS: &[(&str, &str, &str)] = &[
    ("overview", "Overview", "◈"),
    ("entities", "Entities", "▣"),
    ("er", "ER & Database", "▤"),
    ("beans", "Beans & DI", "⬡"),
    ("endpoints", "Endpoints", "⇄"),
    ("flows", "Flows", "≡"),
    ("messaging", "Messaging", "✦"),
    ("config", "Configuration", "⚙"),
    ("dependencies", "Dependencies", "❖"),
    ("source", "Source", "❮❯"),
    ("issues", "Insights", "⚠"),
];

/// Raised when the analyzer reads projects differently: saved examples are then analyzed again.
const ANALYSIS: u32 = 1;

/// The version this build reports, set by the launcher.
pub static APP_VERSION: std::sync::OnceLock<&str> = std::sync::OnceLock::new();

#[aio::cell(persist, coalesce, id = "javis", retire_methods = ["patched", "read_run_log", "run_log_loaded"])]
pub struct Javis {
    pub booted: bool,
    /// The [`ANALYSIS`] the built-in examples were analyzed with.
    pub analysis: u32,
    pub projects: Big<Vec<Project>>,
    pub active: String,
    pub view: String,
    pub selection: Selection,
    pub search: String,
    pub busy: bool,
    pub notice: String,
    pub run_project: String,
    pub run_status: String,
    // Cleared by `resume`; saved because a scan, whose files stay out of the event log, changes them.
    pub source_line: u32,
    pub nav_back: Vec<NavLocation>,
    pub nav_forward: Vec<NavLocation>,
}

impl Javis {
    fn project(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|p| p.id == id)
    }
    fn project_mut(&mut self, id: &str) -> Option<&mut Project> {
        self.projects.iter_mut().find(|p| p.id == id)
    }
    fn has_active_run(&self) -> bool {
        self.run_status.starts_with("running")
            || self.run_status.starts_with("starting")
            || self.run_status.starts_with("stopping")
    }
    fn current_location(&self) -> NavLocation {
        NavLocation {
            project: self.active.clone(),
            view: self.view.clone(),
            kind: self.selection.kind.clone(),
            id: self.selection.id.clone(),
            line: self.source_line,
        }
    }
    fn apply_location(&mut self, loc: NavLocation) {
        if !loc.project.is_empty() && self.active != loc.project && self.projects.iter().any(|p| p.id == loc.project) {
            self.active = loc.project.clone();
            self.search.clear();
        }
        if VIEWS.iter().any(|(v, _, _)| *v == loc.view) {
            self.view = loc.view;
        }
        let mut sel = Selection { kind: loc.kind, id: loc.id };
        if let Some(p) = self.project(&self.active)
            && !selection_valid(p, &sel)
        {
            sel = Selection::default();
        }
        self.selection = sel;
        self.source_line = loc.line;
    }
    fn record_location(&mut self) {
        let cur = self.current_location();
        if self.nav_back.last() != Some(&cur) {
            self.nav_back.push(cur);
            if self.nav_back.len() > 80 {
                self.nav_back.remove(0);
            }
        }
        self.nav_forward.clear();
    }
    fn navigate(&mut self, view: String, kind: String, id: String, line: u32) {
        let target = NavLocation { project: self.active.clone(), view, kind, id, line };
        if target == self.current_location() {
            return;
        }
        self.record_location();
        self.apply_location(target);
    }
    fn location_label(&self, loc: &NavLocation) -> String {
        let view_label = VIEWS
            .iter()
            .find(|(v, _, _)| *v == loc.view)
            .map(|(_, l, _)| (*l).to_string())
            .unwrap_or_else(|| loc.view.clone());
        if loc.kind.is_empty() {
            return view_label;
        }
        let Some(p) = self.project(&loc.project) else { return view_label };
        let short = match loc.kind.as_str() {
            "entity" => p.entities.iter().find(|e| e.id == loc.id).map(|e| e.name.clone()),
            "field" => loc.id.split_once('#').and_then(|(eid, fname)| {
                p.entities.iter().find(|e| e.id == eid).map(|e| format!("{}.{}", e.name, fname))
            }),
            "bean" => p.beans.iter().find(|b| b.id == loc.id).map(|b| b.name.clone()),
            "endpoint" => p.endpoints.iter().find(|e| e.id == loc.id).map(|e| format!("{} {}", e.method, e.path)),
            "table" => p.tables.iter().find(|t| t.id == loc.id).map(|t| t.name.clone()),
            "column" => loc.id.split_once('#').map(|(tid, cname)| {
                let tname = p.tables.iter().find(|t| t.id == tid).map(|t| t.name.clone()).unwrap_or(tid.to_string());
                format!("{tname}.{cname}")
            }),
            "flow" => p.flows.iter().find(|f| f.id == loc.id).map(|f| f.name.clone()),
            "step" => loc.id.rsplit_once('#').and_then(|(fid, sid)| {
                p.flows
                    .iter()
                    .find(|f| f.id == fid)
                    .and_then(|f| f.steps.iter().find(|s| s.id == sid))
                    .map(|s| s.label.clone())
            }),
            "message" => p.messages.iter().find(|m| m.id == loc.id).map(|m| format!("{} · {}", m.kind, m.channel)),
            "config" => p.configs.iter().find(|c| c.id == loc.id).map(|c| c.key.clone()),
            "dependency" => p
                .dependencies
                .iter()
                .find(|d| format!("dep:{}:{}", d.group, d.artifact) == loc.id)
                .map(|d| d.artifact.clone()),
            "file" => loc.id.rsplit('/').next().map(|s| s.to_string()),
            "issue" => p.issues.iter().find(|i| i.id == loc.id).map(|i| i.title.clone()),
            _ => None,
        };
        match short {
            Some(s) if !s.is_empty() => format!("{view_label} · {s}"),
            _ => view_label,
        }
    }
}

fn is_java_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else { return false };
    if !(first.is_ascii_alphabetic() || first == '_' || first == '$') {
        return false;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$') {
        return false;
    }
    !matches!(
        s,
        "abstract"
            | "assert"
            | "boolean"
            | "break"
            | "byte"
            | "case"
            | "catch"
            | "char"
            | "class"
            | "const"
            | "continue"
            | "default"
            | "do"
            | "double"
            | "else"
            | "enum"
            | "extends"
            | "final"
            | "finally"
            | "float"
            | "for"
            | "goto"
            | "if"
            | "implements"
            | "import"
            | "instanceof"
            | "int"
            | "interface"
            | "long"
            | "native"
            | "new"
            | "package"
            | "private"
            | "protected"
            | "public"
            | "return"
            | "short"
            | "static"
            | "strictfp"
            | "super"
            | "switch"
            | "synchronized"
            | "this"
            | "throw"
            | "throws"
            | "transient"
            | "try"
            | "void"
            | "volatile"
            | "while"
    )
}

fn is_sql_ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Replace whole-word occurrences of `old` with `new`.
fn replace_word(src: &str, old: &str, new: &str) -> String {
    if old.is_empty() || old == new {
        return src.to_string();
    }
    let b = src.as_bytes();
    let ob = old.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0usize;
    while i < b.len() {
        if b[i..].starts_with(ob) {
            let before_ok = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_' || b[i - 1] == b'$');
            let after = i + ob.len();
            let after_ok =
                after >= b.len() || !(b[after].is_ascii_alphanumeric() || b[after] == b'_' || b[after] == b'$');
            if before_ok && after_ok {
                out.push_str(new);
                i = after;
                continue;
            }
        }
        let ch = src[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn folder_name(path: &str) -> String {
    let trimmed = path.trim().trim_end_matches('/');
    let base = trimmed.rsplit('/').next().unwrap_or(trimmed);
    if base.is_empty() { "Java Project".into() } else { base.to_string() }
}

/// PID recorded in a `running · pid 123 · …` run status.
fn parse_run_pid(status: &str) -> Option<i32> {
    if !status.starts_with("running") {
        return None;
    }
    let rest = status.split_once("pid ")?.1;
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<i32>().ok().filter(|p| *p > 0)
}

fn line_spans(content: &str) -> Vec<usize> {
    std::iter::once(0).chain(content.match_indices('\n').map(|(i, _)| i + 1)).collect()
}

fn line_at<'a>(content: &'a str, starts: &[usize], i: usize) -> &'a str {
    let start = starts[i];
    let end = starts.get(i + 1).map(|e| e.saturating_sub(1)).unwrap_or(content.len());
    &content[start..end]
}

fn line_count(content: &str, starts: &[usize]) -> usize {
    if content.is_empty() {
        0
    } else if content.ends_with('\n') {
        starts.len().saturating_sub(1)
    } else {
        starts.len()
    }
}

/// Replace the value of a top-level `name = "..."` annotation argument, preserving other args.
fn replace_named_arg(args: &str, new: &str) -> Option<String> {
    let parts = split_annotation_args(args);
    let mut changed = false;
    let mut out: Vec<String> = Vec::new();
    for part in parts {
        if !changed && annotation_arg_key(&part) == Some("name") {
            let (k, _) = part.split_once('=')?;
            out.push(format!("{} = \"{new}\"", k.trim()));
            changed = true;
            continue;
        }
        out.push(part);
    }
    if changed { Some(out.join(", ")) } else { None }
}

fn patch_table_name(content: &str, new: &str) -> String {
    let starts = line_spans(content);
    let nlines = line_count(content, &starts);
    let code_masked = strip_java_code(content);
    let code_lines: Vec<&str> = code_masked.split('\n').collect();
    let comment_masked = strip_java_comments(content);
    let mut table_pos = None;
    for (i, &line_start) in starts.iter().take(nlines).enumerate() {
        let line = code_lines.get(i).copied().unwrap_or("");
        if let Some(p) = find_annotation_at(line, "Table") {
            table_pos = Some(line_start + p);
            break;
        }
    }
    if let Some(pos) = table_pos {
        let token_end = pos + "@Table".len();
        let after = &comment_masked[token_end..];
        let ws: usize = after.chars().take_while(|c| *c == ' ' || *c == '\t').map(|c| c.len_utf8()).sum();
        if after[ws..].starts_with('(') {
            let open = token_end + ws;
            let Some(close) = find_close_paren(&comment_masked, open) else {
                return content.to_string();
            };
            let args = &content[open + 1..close];
            let new_args = if let Some(updated) = replace_named_arg(args, new) {
                updated
            } else if args.trim().is_empty() {
                format!("name = \"{new}\"")
            } else {
                format!("name = \"{new}\", {}", args.trim_start())
            };
            return format!("{}@Table({}){}", &content[..pos], new_args, &content[close + 1..]);
        }
        return format!("{}@Table(name = \"{new}\"){}", &content[..pos], &content[token_end..]);
    }
    // No @Table annotation yet: add one beside @Entity, or before the class declaration.
    for i in 0..nlines {
        let line = code_lines.get(i).copied().unwrap_or("");
        if find_annotation_at(line, "Entity").is_some() {
            let orig = line_at(content, &starts, i);
            let indent: String = orig.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            return format!("{}{indent}@Table(name = \"{new}\")\n{}", &content[..starts[i]], &content[starts[i]..]);
        }
    }
    for i in 0..nlines {
        let line = code_lines.get(i).copied().unwrap_or("");
        if class_decl_keyword_pos(line).is_some() {
            let orig = line_at(content, &starts, i);
            let indent: String = orig.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            return format!("{}{indent}@Table(name = \"{new}\")\n{}", &content[..starts[i]], &content[starts[i]..]);
        }
    }
    content.to_string()
}

/// Byte offset of a YAML mapping colon (at end of line or followed by whitespace), outside quotes.
fn yaml_mapping_colon(line: &str) -> Option<usize> {
    let b = line.as_bytes();
    let mut quote: Option<u8> = None;
    let mut i = 0usize;
    while i < b.len() {
        let c = b[i];
        if let Some(q) = quote {
            if c == b'\\' && q == b'"' {
                i += 2;
                continue;
            }
            if c == q {
                quote = None;
            }
        } else if c == b'"' || c == b'\'' {
            quote = Some(c);
        } else if c == b':' && (i + 1 == b.len() || b[i + 1].is_ascii_whitespace()) {
            return Some(i);
        } else if c == b'#' && (i == 0 || b[i - 1].is_ascii_whitespace()) {
            break;
        }
        i += 1;
    }
    None
}

fn clean_yaml_key(raw: &str) -> &str {
    let t = raw.trim();
    if t.len() >= 2 && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\''))) {
        &t[1..t.len() - 1]
    } else {
        t
    }
}

fn xml_name_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':' | b'.')
}

/// Span of one XML attribute value (inside its quotes) within a tag slice.
fn xml_attr_span(tag: &str, attr: &str) -> Option<(usize, usize)> {
    let b = tag.as_bytes();
    let ab = attr.as_bytes();
    let mut i = 0usize;
    while i + ab.len() <= b.len() {
        let after = i + ab.len();
        if &b[i..after] == ab && (i == 0 || !xml_name_char(b[i - 1])) && (after == b.len() || !xml_name_char(b[after]))
        {
            let mut j = after;
            while j < b.len() && (b[j] as char).is_ascii_whitespace() {
                j += 1;
            }
            if j < b.len() && b[j] == b'=' {
                j += 1;
                while j < b.len() && (b[j] as char).is_ascii_whitespace() {
                    j += 1;
                }
                if j < b.len() && (b[j] == b'"' || b[j] == b'\'') {
                    let q = b[j] as char;
                    let start = j + 1;
                    if let Some(end) = tag[start..].find(q) {
                        return Some((start, start + end));
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// Replace XML comments with spaces while preserving byte offsets and newlines.
fn xml_comments_spaced(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0usize;
    while i + 3 < b.len() {
        if &b[i..i + 4] == b"<!--" {
            for byte in out.iter_mut().take(i + 4).skip(i) {
                *byte = b' ';
            }
            i += 4;
            while i < b.len() {
                if i + 2 < b.len() && &b[i..i + 3] == b"-->" {
                    for byte in out.iter_mut().take(i + 3).skip(i) {
                        *byte = b' ';
                    }
                    i += 3;
                    break;
                }
                if b[i] != b'\n' {
                    out[i] = b' ';
                }
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    String::from_utf8(out).unwrap_or_default()
}

/// Offset of the `>` closing the XML tag started at `start` (relative to `start`), skipping quoted values.
fn xml_tag_end(s: &str, start: usize) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = start;
    while i < b.len() {
        let c = b[i];
        if c == b'"' || c == b'\'' {
            i += 1;
            while i < b.len() && b[i] != c {
                i += 1;
            }
            if i < b.len() {
                i += 1;
            }
            continue;
        }
        if c == b'>' {
            return Some(i - start);
        }
        i += 1;
    }
    None
}

fn patch_persistence_properties(content: &str, key: &str, new_value: &str) -> Option<String> {
    let cleaned = xml_comments_spaced(content);
    let mut repls: Vec<(usize, usize, String)> = Vec::new();
    let mut search = 0usize;
    while let Some(rel) = cleaned[search..].find("<property") {
        let tag_start = search + rel;
        let Some(gt_rel) = xml_tag_end(&cleaned, tag_start) else { break };
        let tag_end = tag_start + gt_rel + 1;
        let tag = &cleaned[tag_start..tag_end];
        if let Some((ns, ne)) = xml_attr_span(tag, "name")
            && &tag[ns..ne] == key
            && let Some((vs, ve)) = xml_attr_span(tag, "value")
        {
            let escaped = new_value
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;")
                .replace('\'', "&apos;");
            if cleaned[tag_start + vs..tag_start + ve] != escaped {
                repls.push((tag_start + vs, tag_start + ve, escaped));
            }
        }
        search = tag_end;
    }
    if repls.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(content.len());
    let mut cursor = 0usize;
    for (s, e, new) in repls {
        if s < cursor {
            continue;
        }
        out.push_str(&content[cursor..s]);
        out.push_str(&new);
        cursor = e;
    }
    out.push_str(&content[cursor..]);
    Some(out)
}

/// Trailing YAML `# comment` (with whitespace before it) outside quotes in a mapping value.
fn yaml_comment_suffix(s: &str) -> &str {
    let b = s.as_bytes();
    let mut quote: Option<u8> = None;
    let mut i = 0usize;
    while i < b.len() {
        let c = b[i];
        if let Some(q) = quote {
            if c == b'\\' && q == b'"' {
                i += 2;
                continue;
            }
            if c == q {
                quote = None;
            }
        } else if c == b'"' || c == b'\'' {
            quote = Some(c);
        } else if c == b'#' && (i == 0 || b[i - 1].is_ascii_whitespace()) {
            let mut start = i;
            while start > 0 && b[start - 1].is_ascii_whitespace() {
                start -= 1;
            }
            return &s[start..];
        }
        i += 1;
    }
    ""
}

fn patch_config_value(content: &str, key: &str, new_value: &str) -> String {
    let cleaned = xml_comments_spaced(content);
    let xml_mode = cleaned.lines().any(|l| {
        let t = l.trim_start();
        !t.starts_with('#') && !t.starts_with('!') && (t.contains("<property") || t.contains("<jta-data-source>"))
    });
    if xml_mode {
        if key == "jakarta.persistence.jta-data-source"
            && let Some(open) = cleaned.find("<jta-data-source>")
        {
            let from = open + "<jta-data-source>".len();
            if let Some(e) = cleaned[from..].find("</jta-data-source>") {
                return format!("{}{}{}", &content[..from], new_value, &content[from + e..]);
            }
        }
        if let Some(patched) = patch_persistence_properties(content, key, new_value) {
            return patched;
        }
        return content.to_string();
    }
    let ending = if content.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = Vec::new();
    let mut stack: Vec<(usize, String)> = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim_start();
        let indent = &line[..line.len() - trimmed.len()];
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
            lines.push(line.to_string());
            continue;
        }
        let yaml_colon = yaml_mapping_colon(trimmed);
        if !trimmed.starts_with('-')
            && yaml_colon.is_none()
            && let Some((ke, vs)) = analyzer::properties_split(trimmed)
        {
            let key_part = trimmed[..ke].trim_end();
            if key_part == key {
                let mut sep = trimmed[ke..vs].to_string();
                if sep.is_empty() {
                    sep = "=".into();
                } else if sep == ":" {
                    sep = ": ".into();
                }
                lines.push(format!("{indent}{key_part}{sep}{new_value}"));
                continue;
            }
        }
        if trimmed.starts_with('-') {
            lines.push(line.to_string());
            continue;
        }
        let Some(colon) = yaml_colon else {
            lines.push(line.to_string());
            continue;
        };
        let raw_key = trimmed[..colon].trim_end();
        let local = clean_yaml_key(raw_key);
        let after_colon = &trimmed[colon + 1..];
        let value_part = after_colon.trim();
        let indent_len = indent.chars().count();
        while stack.last().is_some_and(|(i, _)| *i >= indent_len) {
            stack.pop();
        }
        let mut parts: Vec<&str> = stack.iter().map(|(_, k)| k.as_str()).collect();
        parts.push(local);
        let full_key = parts.join(".");
        if full_key == key {
            let spaces = &after_colon[..after_colon.len() - after_colon.trim_start().len()];
            let gap = if spaces.is_empty() { " " } else { spaces };
            let comment = yaml_comment_suffix(after_colon);
            lines.push(format!("{indent}{raw_key}:{gap}{new_value}{comment}"));
            continue;
        }
        if value_part.is_empty() || value_part.starts_with('#') {
            stack.push((indent_len, local.to_string()));
        }
        lines.push(line.to_string());
    }
    let mut out = lines.join(ending);
    if content.ends_with('\n') {
        out.push_str(ending);
    }
    out
}

fn find_close_paren(s: &str, open: usize) -> Option<usize> {
    let b = s.as_bytes();
    let mut depth = 0i32;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' => {
                let q = b[i];
                i += 1;
                while i < b.len() {
                    if b[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    let ch = b[i];
                    i += 1;
                    if ch == q {
                        break;
                    }
                }
                continue;
            }
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Split annotation arguments at top-level commas, respecting strings and nested groups.
fn split_annotation_args(inner: &str) -> Vec<String> {
    let b = inner.as_bytes();
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    let mut round = 0i32;
    let mut curly = 0i32;
    let mut square = 0i32;
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' => {
                let q = b[i];
                i += 1;
                while i < b.len() {
                    if b[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    let ch = b[i];
                    i += 1;
                    if ch == q {
                        break;
                    }
                }
                continue;
            }
            b'(' => round += 1,
            b')' => round -= 1,
            b'{' => curly += 1,
            b'}' => curly -= 1,
            b'[' => square += 1,
            b']' => square -= 1,
            b',' if round == 0 && curly == 0 && square == 0 => {
                let part = inner[start..i].trim();
                if !part.is_empty() {
                    out.push(part.to_string());
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    let part = inner[start..].trim();
    if !part.is_empty() {
        out.push(part.to_string());
    }
    out
}

/// Key of a named annotation argument (`name = ...`), or None for positional/complex args.
fn annotation_arg_key(part: &str) -> Option<&str> {
    let (k, _) = part.split_once('=')?;
    let kt = k.trim();
    if !kt.is_empty() && kt.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$') {
        Some(kt)
    } else {
        None
    }
}

fn paren_counts(line: &str) -> (i32, i32) {
    let b = line.as_bytes();
    let mut i = 0usize;
    let mut opens = 0i32;
    let mut closes = 0i32;
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' => {
                let q = b[i];
                i += 1;
                while i < b.len() {
                    if b[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    let ch = b[i];
                    i += 1;
                    if ch == q {
                        break;
                    }
                }
                continue;
            }
            b'/' if i + 1 < b.len() && b[i + 1] == b'/' => break,
            b'/' if i + 1 < b.len() && b[i + 1] == b'*' => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
                continue;
            }
            b'(' => opens += 1,
            b')' => closes += 1,
            _ => {}
        }
        i += 1;
    }
    (opens, closes)
}

/// Line index of the class field declaration for `field_name`. Scans masked code (comments and
/// literals blanked) and tracks brace/paren nesting so method parameters, locals, comments and
/// strings cannot match; the shallowest class-body declaration wins.
fn find_field_line(content: &str, field_name: &str) -> Option<usize> {
    if field_name.is_empty() {
        return None;
    }
    let masked = strip_java_code(content);
    let lines: Vec<&str> = masked.split('\n').collect();
    let mut depth = 0i32;
    let mut paren = 0i32;
    let mut best: Option<(i32, usize)> = None;
    for (li, line) in lines.iter().enumerate() {
        let b = line.as_bytes();
        let mut line_depth = depth;
        let mut line_paren = paren;
        let mut i = 0usize;
        while i < b.len() {
            let c = b[i];
            if c.is_ascii_alphabetic() || c == b'_' || c == b'$' {
                let start = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$') {
                    i += 1;
                }
                if &line[start..i] != field_name || line_depth <= 0 || line_paren != 0 {
                    continue;
                }
                let mut j = i;
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < b.len() && !matches!(b[j], b';' | b'=' | b',') {
                    continue;
                }
                let prev = line[..start].trim_end();
                let Some(last) = prev.chars().last() else { continue };
                if !(last.is_alphanumeric() || matches!(last, '_' | '$' | '>' | ']' | '?')) {
                    continue;
                }
                let last_word =
                    prev.rsplit(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$')).next().unwrap_or("");
                if matches!(
                    last_word,
                    "return"
                        | "new"
                        | "throw"
                        | "case"
                        | "yield"
                        | "else"
                        | "do"
                        | "try"
                        | "if"
                        | "while"
                        | "for"
                        | "switch"
                        | "assert"
                        | "instanceof"
                        | "package"
                        | "import"
                ) {
                    continue;
                }
                if best.is_none_or(|(bd, _)| line_depth < bd) {
                    best = Some((line_depth, li));
                }
                continue;
            }
            match c {
                b'(' => line_paren += 1,
                b')' => line_paren -= 1,
                b'{' if line_paren == 0 => line_depth += 1,
                b'}' if line_paren == 0 => line_depth -= 1,
                _ => {}
            }
            i += 1;
        }
        // Identifiers were skipped by the scanning branch above; still consume other punctuation.
        depth = line_depth;
        paren = line_paren;
    }
    best.map(|(_, li)| li)
}

/// Set `key = value` on the field's `@Column` annotation, adding one if the field has none.
fn patch_column_attr(content: &str, field_name: &str, key: &str, value: &str) -> String {
    patch_annotation_attr(content, field_name, "Column", key, value)
}

/// Set `key = value` on one field annotation (`@Column`, `@JoinColumn`, ...) or add it when missing.
/// Handles annotations on preceding lines or inline with the field declaration.
fn patch_annotation_attr(content: &str, field_name: &str, ann_name: &str, key: &str, value: &str) -> String {
    let starts = line_spans(content);
    let Some(fi) = find_field_line(content, field_name) else {
        return content.to_string();
    };
    if let Some((start, end)) = find_field_annotation_span(content, &starts, fi, ann_name) {
        let ann = &content[start..end];
        let after_name = 1 + ann_name.len();
        let rest = &ann[after_name..];
        let ws: usize = rest.chars().take_while(|c| *c == ' ' || *c == '\t').map(|c| c.len_utf8()).sum();
        if rest[ws..].starts_with('(') {
            let open = after_name + ws;
            let Some(close) = find_close_paren(ann, open) else { return content.to_string() };
            let inner = &ann[open + 1..close];
            let mut parts = split_annotation_args(inner);
            let mut replaced = false;
            for p in &mut parts {
                if annotation_arg_key(p) == Some(key) {
                    *p = format!("{key} = {value}");
                    replaced = true;
                    break;
                }
            }
            if !replaced {
                parts.push(format!("{key} = {value}"));
            }
            let head = ann[..open].trim_end();
            let suffix = &ann[close + 1..];
            let updated = format!("{head}({}){suffix}", parts.join(", "));
            return format!("{}{updated}{}", &content[..start], &content[end..]);
        }
        return format!("{}@{ann_name}({key} = {value}){}", &content[..start], &content[end..]);
    }
    let line_start = starts[fi];
    let indent: String = content[line_start..].chars().take_while(|c| c.is_whitespace()).collect();
    format!("{}{indent}@{ann_name}({key} = {value})\n{}", &content[..line_start], &content[line_start..])
}

/// Find an annotation token (plus its argument list if present) on a field declaration or its preceding lines.
fn find_field_annotation_span(content: &str, starts: &[usize], fi: usize, name: &str) -> Option<(usize, usize)> {
    let nlines = line_count(content, starts);
    let masked = strip_java_comments(content);
    let code = strip_java_code(content);
    let code_lines: Vec<&str> = code.split('\n').collect();
    let mut order = vec![fi];
    let mut i = fi;
    let mut scanned = 0usize;
    while i > 0 && scanned < 12 {
        i -= 1;
        scanned += 1;
        if i >= nlines {
            break;
        }
        let t = code_lines.get(i).copied().unwrap_or("").trim();
        if t.ends_with(';') || t.ends_with('}') || t.ends_with('{') {
            break;
        }
        order.push(i);
    }
    for idx in order {
        if idx >= nlines {
            continue;
        }
        let line = code_lines.get(idx).copied().unwrap_or("");
        if let Some(p) = find_annotation_at(line, name) {
            let abs = starts[idx] + p;
            let token_end = abs + 1 + name.len();
            let after = &masked[token_end..];
            let ws: usize = after.chars().take_while(|c| *c == ' ' || *c == '\t').map(|c| c.len_utf8()).sum();
            let end = if after[ws..].starts_with('(') {
                find_close_paren(&masked, token_end + ws).map(|c| c + 1).unwrap_or(token_end)
            } else {
                token_end
            };
            return Some((abs, end));
        }
    }
    None
}

/// Add or remove `@GeneratedValue` on an entity field declaration.
fn patch_generated_attr(content: &str, field_name: &str, on: bool) -> String {
    let starts = line_spans(content);
    let Some(fi) = find_field_line(content, field_name) else {
        return content.to_string();
    };
    if on {
        if find_field_annotation_span(content, &starts, fi, "GeneratedValue").is_some() {
            return content.to_string();
        }
        let line_start = starts[fi];
        let indent: String = content[line_start..].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        return format!("{}{indent}@GeneratedValue\n{}", &content[..line_start], &content[line_start..]);
    }
    let Some((start, end)) = find_field_annotation_span(content, &starts, fi, "GeneratedValue") else {
        return content.to_string();
    };
    let li = starts.partition_point(|&s| s <= start).saturating_sub(1);
    let line_start = starts[li];
    let line_end = starts.get(li + 1).map(|e| e.saturating_sub(1)).unwrap_or(content.len());
    if end <= line_end {
        let before = &content[line_start..start];
        let after = &content[end..line_end];
        if before.trim().is_empty() && after.trim().is_empty() {
            let cut_to = starts.get(li + 1).copied().unwrap_or(content.len());
            return format!("{}{}", &content[..line_start], &content[cut_to..]);
        }
        let indent: String = before.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let b_rest = before[indent.len()..].trim();
        let a_rest = after.trim();
        let combined = match (b_rest.is_empty(), a_rest.is_empty()) {
            (true, true) => indent,
            (true, false) => format!("{indent}{a_rest}"),
            (false, true) => format!("{indent}{b_rest}"),
            (false, false) => format!("{indent}{b_rest} {a_rest}"),
        };
        return format!("{}{combined}{}", &content[..line_start], &content[line_end..]);
    }
    format!("{}{}", &content[..start], &content[end..])
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum JavaTokKind {
    Ident,
    Punct,
}

struct JavaTok {
    start: usize,
    end: usize,
    kind: JavaTokKind,
}

/// Skip a Java string/char literal (including `"""` text blocks) starting at `i`.
fn skip_java_literal(b: &[u8], i: usize) -> usize {
    if b[i] == b'"' && i + 2 < b.len() && b[i + 1] == b'"' && b[i + 2] == b'"' {
        let mut j = i + 3;
        while j + 2 < b.len() {
            if b[j] == b'\\' {
                j = (j + 2).min(b.len());
                continue;
            }
            if b[j] == b'"' && b[j + 1] == b'"' && b[j + 2] == b'"' {
                return j + 3;
            }
            j += 1;
        }
        return b.len();
    }
    let q = b[i];
    let mut j = i + 1;
    while j < b.len() {
        if b[j] == b'\\' {
            j = (j + 2).min(b.len());
            continue;
        }
        if b[j] == q {
            return j + 1;
        }
        j += 1;
    }
    b.len()
}

/// Replace Java comments with spaces, preserving byte positions and newlines.
fn strip_java_comments(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'"' || b[i] == b'\'' {
            i = skip_java_literal(b, i);
            continue;
        }
        if b[i] == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            while i < b.len() && b[i] != b'\n' {
                out[i] = b' ';
                i += 1;
            }
            continue;
        }
        if b[i] == b'/' && i + 1 < b.len() && b[i + 1] == b'*' {
            out[i] = b' ';
            out[i + 1] = b' ';
            i += 2;
            while i < b.len() {
                if b[i] == b'*' && i + 1 < b.len() && b[i + 1] == b'/' {
                    out[i] = b' ';
                    out[i + 1] = b' ';
                    i += 2;
                    break;
                }
                if b[i] != b'\n' {
                    out[i] = b' ';
                }
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    String::from_utf8(out).unwrap_or_default()
}

/// Replace Java comments and string/char literal contents with spaces, preserving byte
/// positions and newlines, so declaration/method lookup never matches code-like text
/// inside comments, strings or text blocks.
fn strip_java_code(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'"' || b[i] == b'\'' {
            let end = skip_java_literal(b, i).min(b.len());
            for byte in out.iter_mut().take(end).skip(i) {
                if *byte != b'\n' {
                    *byte = b' ';
                }
            }
            i = end;
            continue;
        }
        if b[i] == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            while i < b.len() && b[i] != b'\n' {
                out[i] = b' ';
                i += 1;
            }
            continue;
        }
        if b[i] == b'/' && i + 1 < b.len() && b[i + 1] == b'*' {
            out[i] = b' ';
            out[i + 1] = b' ';
            i += 2;
            while i < b.len() {
                if b[i] == b'*' && i + 1 < b.len() && b[i + 1] == b'/' {
                    out[i] = b' ';
                    out[i + 1] = b' ';
                    i += 2;
                    break;
                }
                if b[i] != b'\n' {
                    out[i] = b' ';
                }
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    String::from_utf8(out).unwrap_or_default()
}

/// Identifier/punctuation tokens of Java code, skipping comments, literals and whitespace.
fn java_tokens(src: &str) -> Vec<JavaTok> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            i += 2;
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && i + 1 < b.len() && b[i + 1] == b'*' {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            i = if i + 1 < b.len() { i + 2 } else { b.len() };
            continue;
        }
        if c == b'"' || c == b'\'' {
            i = skip_java_literal(b, i);
            continue;
        }
        if c.is_ascii_alphanumeric() || c == b'_' || c == b'$' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$') {
                i += 1;
            }
            out.push(JavaTok { start, end: i, kind: JavaTokKind::Ident });
            continue;
        }
        out.push(JavaTok { start: i, end: i + 1, kind: JavaTokKind::Punct });
        i += 1;
    }
    out
}

fn tok_punct(src: &str, t: &JavaTok, ch: u8) -> bool {
    t.kind == JavaTokKind::Punct && src.as_bytes().get(t.start).copied() == Some(ch)
}

fn accessor_map(old: &str, new: &str) -> Vec<(String, String)> {
    let old_cap = capitalize_first(old);
    let new_cap = capitalize_first(new);
    ["get", "set", "is"].iter().map(|p| (format!("{p}{old_cap}"), format!("{p}{new_cap}"))).collect()
}

/// Update `mappedBy = "old"` annotation values in an inverse-side entity source.
fn patch_mapped_by(content: &str, old: &str, new: &str) -> String {
    if old.is_empty() || old == new {
        return content.to_string();
    }
    let b = content.as_bytes();
    let mut out = String::with_capacity(content.len());
    let mut cursor = 0usize;
    let mut i = 0usize;
    while i < b.len() {
        let c = b[i];
        if c == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            i += 2;
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && i + 1 < b.len() && b[i + 1] == b'*' {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            i = if i + 1 < b.len() { i + 2 } else { b.len() };
            continue;
        }
        if c == b'"' || c == b'\'' {
            i = skip_java_literal(b, i);
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' || c == b'$' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$') {
                i += 1;
            }
            if &content[start..i] == "mappedBy" {
                let mut j = i;
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < b.len() && b[j] == b'=' {
                    j += 1;
                    while j < b.len() && b[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j < b.len() && (b[j] == b'"' || b[j] == b'\'') {
                        let end = skip_java_literal(b, j);
                        if end >= j + 2 && b[end - 1] == b[j] && &content[j + 1..end - 1] == old {
                            out.push_str(&content[cursor..j + 1]);
                            out.push_str(new);
                            cursor = end - 1;
                        }
                        i = end;
                        continue;
                    }
                }
            }
            continue;
        }
        i += 1;
    }
    out.push_str(&content[cursor..]);
    out
}

/// Rename JavaBean getter/setter/is-accessors for a field inside the owning entity's source file.
/// Declaration/unqualified/`this.`/`Entity::` accessors follow; accessors on other receivers stay.
fn replace_field_accessors(content: &str, entity_name: &str, old: &str, new: &str) -> String {
    if old == new {
        return content.to_string();
    }
    let map = accessor_map(old, new);
    let toks = java_tokens(content);
    let mut out = String::with_capacity(content.len());
    let mut cursor = 0usize;
    for (i, t) in toks.iter().enumerate() {
        if t.kind != JavaTokKind::Ident {
            continue;
        }
        let word = &content[t.start..t.end];
        let Some((_, repl)) = map.iter().find(|(from, _)| from == word) else { continue };
        let prev = i.checked_sub(1).map(|p| &toks[p]);
        if prev.is_some_and(|p| tok_punct(content, p, b'.')) {
            let receiver_is_this = i >= 2
                && toks[i - 2].kind == JavaTokKind::Ident
                && &content[toks[i - 2].start..toks[i - 2].end] == "this";
            if !receiver_is_this {
                continue;
            }
        } else if i >= 3 && tok_punct(content, &toks[i - 1], b':') && tok_punct(content, &toks[i - 2], b':') {
            let owner = &content[toks[i - 3].start..toks[i - 3].end];
            if toks[i - 3].kind != JavaTokKind::Ident || !(owner == "this" || owner == entity_name) {
                continue;
            }
        }
        out.push_str(&content[cursor..t.start]);
        out.push_str(repl);
        cursor = t.end;
    }
    out.push_str(&content[cursor..]);
    out
}

/// Update `mappedBy = "old"` only on annotations attached to one inverse relation field.
fn patch_mapped_by_field(content: &str, field_name: &str, old: &str, new: &str) -> String {
    if old.is_empty() || old == new {
        return content.to_string();
    }
    let starts = line_spans(content);
    let Some(fi) = find_field_line(content, field_name) else {
        return content.to_string();
    };
    let masked = strip_java_comments(content);
    let lines: Vec<&str> = masked.split('\n').collect();
    let mut first = fi;
    let mut i = fi;
    let mut scanned = 0usize;
    while i > 0 && scanned < 24 {
        i -= 1;
        scanned += 1;
        let t = lines.get(i).copied().unwrap_or("").trim();
        if t.ends_with(';') || t.ends_with('}') || t.ends_with('{') {
            break;
        }
        first = i;
    }
    let start = starts[first];
    let end = starts.get(fi + 1).copied().unwrap_or(content.len());
    let region = &content[start..end];
    let patched = patch_mapped_by(region, old, new);
    if patched == region { content.to_string() } else { format!("{}{patched}{}", &content[..start], &content[end..]) }
}

/// Rename the field identifier in its entity file, skipping comments, literals, annotation
/// argument keys, method names and qualified accesses on other objects.
fn replace_field_identifiers(content: &str, old: &str, new: &str) -> String {
    if old.is_empty() || old == new {
        return content.to_string();
    }
    let toks = java_tokens(content);
    let mut out = String::with_capacity(content.len());
    let mut cursor = 0usize;
    for (i, t) in toks.iter().enumerate() {
        if t.kind != JavaTokKind::Ident {
            continue;
        }
        if &content[t.start..t.end] != old {
            continue;
        }
        let prev = i.checked_sub(1).map(|p| &toks[p]);
        let next = toks.get(i + 1);
        if prev.is_some_and(|p| tok_punct(content, p, b'(') || tok_punct(content, p, b','))
            && next.is_some_and(|n| tok_punct(content, n, b'='))
        {
            continue;
        }
        if next.is_some_and(|n| tok_punct(content, n, b'(')) {
            continue;
        }
        if let Some(p) = prev
            && tok_punct(content, p, b'.')
        {
            let receiver_is_this = i >= 2
                && toks[i - 2].kind == JavaTokKind::Ident
                && &content[toks[i - 2].start..toks[i - 2].end] == "this";
            if !receiver_is_this {
                continue;
            }
        }
        if i >= 2 && tok_punct(content, &toks[i - 1], b':') && tok_punct(content, &toks[i - 2], b':') {
            continue;
        }
        out.push_str(&content[cursor..t.start]);
        out.push_str(new);
        cursor = t.end;
    }
    out.push_str(&content[cursor..]);
    out
}

/// Collect local variable names declared with `entity_name` as their type (including arrays and
/// fully qualified types), plus `var x = new Entity(...)` / `(Entity)` cast declarations. Container
/// generics (`List<Entity>`) and nested constructor calls (`mapper.toDto(new Entity())`) are not
/// treated as `Entity`-typed variables.
fn entity_typed_vars(content: &str, entity_name: &str) -> Vec<String> {
    let toks = java_tokens(content);
    let mut vars: Vec<String> = Vec::new();
    let push = |vars: &mut Vec<String>, var: &str| {
        if is_java_ident(var) && !vars.iter().any(|v| v == var) {
            vars.push(var.to_string());
        }
    };
    let word_of = |t: &JavaTok| -> &str { &content[t.start..t.end] };
    for (i, t) in toks.iter().enumerate() {
        if t.kind != JavaTokKind::Ident || word_of(t) != entity_name {
            continue;
        }
        if i >= 1 {
            let p = &toks[i - 1];
            if tok_punct(content, p, b'@') || tok_punct(content, p, b'<') {
                continue;
            }
            if p.kind == JavaTokKind::Ident
                && matches!(
                    word_of(p),
                    "class"
                        | "interface"
                        | "record"
                        | "enum"
                        | "new"
                        | "import"
                        | "package"
                        | "extends"
                        | "implements"
                        | "throws"
                        | "instanceof"
                )
            {
                continue;
            }
        }
        let mut j = i + 1;
        while j < toks.len() {
            if tok_punct(content, &toks[j], b'[') && toks.get(j + 1).is_some_and(|x| tok_punct(content, x, b']')) {
                j += 2;
                continue;
            }
            if tok_punct(content, &toks[j], b'.')
                && toks.get(j + 1).is_some_and(|x| tok_punct(content, x, b'.'))
                && toks.get(j + 2).is_some_and(|x| tok_punct(content, x, b'.'))
            {
                j += 3;
                continue;
            }
            break;
        }
        let Some(var_tok) = toks.get(j) else { continue };
        if var_tok.kind != JavaTokKind::Ident {
            continue;
        }
        let var = word_of(var_tok);
        let follow = toks.get(j + 1);
        let ok_follow = match follow {
            None => true,
            Some(f) if f.kind == JavaTokKind::Punct => {
                matches!(content.as_bytes()[f.start], b'=' | b';' | b',' | b')' | b':')
            }
            _ => false,
        };
        if ok_follow {
            push(&mut vars, var);
        }
    }
    // `var x = new Entity(...)` or `var x = (Entity) value`
    for (i, t) in toks.iter().enumerate() {
        if t.kind != JavaTokKind::Ident || word_of(t) != "var" {
            continue;
        }
        if i > 0 && tok_punct(content, &toks[i - 1], b'.') {
            continue;
        }
        let Some(name_tok) = toks.get(i + 1) else { continue };
        if name_tok.kind != JavaTokKind::Ident || !toks.get(i + 2).is_some_and(|x| tok_punct(content, x, b'=')) {
            continue;
        }
        let var = word_of(name_tok);
        let j = i + 3;
        let mut found = false;
        if toks.get(j).is_some_and(|x| tok_punct(content, x, b'('))
            && toks.get(j + 1).is_some_and(|x| x.kind == JavaTokKind::Ident && word_of(x) == entity_name)
            && toks.get(j + 2).is_some_and(|x| tok_punct(content, x, b')'))
        {
            found = true;
        } else if toks.get(j).is_some_and(|x| x.kind == JavaTokKind::Ident && word_of(x) == "new") {
            let mut m = j + 1;
            let mut last = String::new();
            while let Some(tk) = toks.get(m) {
                if tk.kind != JavaTokKind::Ident {
                    break;
                }
                last = word_of(tk).to_string();
                m += 1;
                if toks.get(m).is_some_and(|x| tok_punct(content, x, b'.')) {
                    m += 1;
                    continue;
                }
                break;
            }
            if last == entity_name {
                let mut n = m;
                if toks.get(n).is_some_and(|x| tok_punct(content, x, b'<')) {
                    let mut depth = 0i32;
                    while n < toks.len() {
                        if tok_punct(content, &toks[n], b'<') {
                            depth += 1;
                        } else if tok_punct(content, &toks[n], b'>') {
                            depth -= 1;
                            if depth == 0 {
                                n += 1;
                                break;
                            }
                        }
                        n += 1;
                    }
                }
                if toks.get(n).is_some_and(|x| tok_punct(content, x, b'(') || tok_punct(content, x, b'[')) {
                    found = true;
                }
            }
        }
        if found {
            push(&mut vars, var);
        }
    }
    vars
}

/// Replace all occurrences of a Java identifier in code, skipping comments and literals.
fn replace_java_identifier(content: &str, old: &str, new: &str) -> String {
    if old.is_empty() || old == new {
        return content.to_string();
    }
    let toks = java_tokens(content);
    let mut out = String::with_capacity(content.len());
    let mut cursor = 0usize;
    for t in &toks {
        if t.kind != JavaTokKind::Ident || &content[t.start..t.end] != old {
            continue;
        }
        out.push_str(&content[cursor..t.start]);
        out.push_str(new);
        cursor = t.end;
    }
    out.push_str(&content[cursor..]);
    out
}

/// Rename getter/setter/is-accessor calls on `entity_name`-typed receivers in another Java file.
fn replace_entity_accessors(content: &str, entity_name: &str, old: &str, new: &str) -> String {
    if old == new {
        return content.to_string();
    }
    let map = accessor_map(old, new);
    let toks = java_tokens(content);
    let vars = entity_typed_vars(content, entity_name);
    let mut out = String::with_capacity(content.len());
    let mut cursor = 0usize;
    for (i, t) in toks.iter().enumerate() {
        if t.kind != JavaTokKind::Ident {
            continue;
        }
        let word = &content[t.start..t.end];
        let Some((_, repl)) = map.iter().find(|(from, _)| from == word) else { continue };
        let mut receiver_ok = false;
        if i >= 2 && tok_punct(content, &toks[i - 1], b'.') && toks[i - 2].kind == JavaTokKind::Ident {
            let recv = &content[toks[i - 2].start..toks[i - 2].end];
            if recv == entity_name || vars.iter().any(|v| v == recv) {
                receiver_ok = true;
            }
        }
        if i >= 3
            && tok_punct(content, &toks[i - 1], b':')
            && tok_punct(content, &toks[i - 2], b':')
            && toks[i - 3].kind == JavaTokKind::Ident
        {
            let recv = &content[toks[i - 3].start..toks[i - 3].end];
            if recv == entity_name || vars.iter().any(|v| v == recv) {
                receiver_ok = true;
            }
        }
        if !receiver_ok {
            continue;
        }
        out.push_str(&content[cursor..t.start]);
        out.push_str(repl);
        cursor = t.end;
    }
    out.push_str(&content[cursor..]);
    out
}

/// Whether an entity source declares an explicit table name via `@Table(name = ...)`.
fn table_annotation_has_name(content: &str) -> bool {
    let starts = line_spans(content);
    let nlines = line_count(content, &starts);
    let code_masked = strip_java_code(content);
    let code_lines: Vec<&str> = code_masked.split('\n').collect();
    let comment_masked = strip_java_comments(content);
    for (i, &line_start) in starts.iter().take(nlines).enumerate() {
        let line = code_lines.get(i).copied().unwrap_or("");
        if let Some(p) = find_annotation_at(line, "Table") {
            let abs = line_start + p;
            let token_end = abs + 1 + "Table".len();
            let after = &comment_masked[token_end..];
            let ws: usize = after.chars().take_while(|c| *c == ' ' || *c == '\t').map(|c| c.len_utf8()).sum();
            if after[ws..].starts_with('(') {
                let open = token_end + ws;
                if let Some(close) = find_close_paren(&comment_masked, open) {
                    let inner = &comment_masked[open + 1..close];
                    return split_annotation_args(inner).iter().any(|p| annotation_arg_key(p) == Some("name"));
                }
            }
            return false;
        }
    }
    false
}

/// Keep flow step labels/details and insight text in sync with a table rename.
/// The tables an entity's columns land in: its own, or those of the entities extending a mapped superclass.
fn tables_of(proj: &Project, eidx: usize) -> Vec<String> {
    let e = &proj.entities[eidx];
    if analyzer::is_persistent(e) {
        return vec![e.table.clone()];
    }
    let mut names = vec![e.name.as_str()];
    let mut tables = Vec::new();
    while let Some(parent) = names.pop() {
        for child in proj.entities.iter().filter(|c| c.parent == parent) {
            names.push(&child.name);
            if analyzer::is_persistent(child) {
                tables.push(child.table.clone());
            }
        }
    }
    tables
}

fn rename_table_in_flows(proj: &mut Project, old_table: &str, new_table: &str) {
    if old_table == new_table {
        return;
    }
    for flow in &mut proj.flows {
        for step in &mut flow.steps {
            if step.label.contains(old_table) {
                step.label = replace_word(&step.label, old_table, new_table);
            }
            if step.detail.contains(old_table) {
                step.detail = replace_word(&step.detail, old_table, new_table);
            }
        }
    }
    for issue in &mut proj.issues {
        if issue.detail.contains(old_table) {
            issue.detail = replace_word(&issue.detail, old_table, new_table);
        }
        if issue.title.contains(old_table) {
            issue.title = replace_word(&issue.title, old_table, new_table);
        }
    }
}

/// Recompute a source file's line/byte metadata after its content is patched in place.
fn sync_file_meta(f: &mut SourceFile) {
    f.lines = f.content.lines().count() as u32;
    f.size = f.content.len() as u32;
}

fn refresh_stats_loc(proj: &mut Project) {
    proj.stats.loc = proj.files.iter().map(|f| f.lines).sum();
}

/// Whether a selection still resolves to an item in the analyzed model.
fn selection_valid(proj: &Project, sel: &Selection) -> bool {
    match sel.kind.as_str() {
        "" => true,
        "entity" => proj.entities.iter().any(|e| e.id == sel.id),
        "field" => sel.id.split_once('#').is_some_and(|(eid, fname)| {
            proj.entities.iter().any(|e| e.id == eid && e.fields.iter().any(|f| f.name == fname))
        }),
        "bean" => proj.beans.iter().any(|b| b.id == sel.id),
        "endpoint" => proj.endpoints.iter().any(|e| e.id == sel.id),
        "table" => proj.tables.iter().any(|t| t.id == sel.id),
        "column" => sel.id.split_once('#').is_some_and(|(tid, cname)| {
            proj.tables.iter().any(|t| t.id == tid && t.columns.iter().any(|c| c.name == cname))
        }),
        "flow" => proj.flows.iter().any(|f| f.id == sel.id),
        "step" => sel
            .id
            .rsplit_once('#')
            .is_some_and(|(fid, sid)| proj.flows.iter().any(|f| f.id == fid && f.steps.iter().any(|s| s.id == sid))),
        "message" => proj.messages.iter().any(|m| m.id == sel.id),
        "config" => proj.configs.iter().any(|c| c.id == sel.id),
        "dependency" => proj.dependencies.iter().any(|d| format!("dep:{}:{}", d.group, d.artifact) == sel.id),
        "file" => proj.files.iter().any(|f| f.path == sel.id),
        "issue" => proj.issues.iter().any(|i| i.id == sel.id),
        _ => false,
    }
}

/// Replace a renamed class/bean/entity name in model type strings and flow text so the live model
/// matches the source after Java-aware renames.
fn sync_renamed_type_in_model(proj: &mut Project, old: &str, new_name: &str) {
    proj.main_class = replace_word(&proj.main_class, old, new_name);
    proj.run_command = replace_word(&proj.run_command, old, new_name);
    for e in &mut proj.entities {
        for f in &mut e.fields {
            f.ty = replace_word(&f.ty, old, new_name);
        }
    }
    for t in &mut proj.tables {
        for c in &mut t.columns {
            c.ty = replace_word(&c.ty, old, new_name);
        }
    }
    for b in &mut proj.beans {
        for m in &mut b.methods {
            m.signature = replace_word(&m.signature, old, new_name);
            m.returns = replace_word(&m.returns, old, new_name);
        }
    }
    for ep in &mut proj.endpoints {
        for p in &mut ep.params {
            *p = replace_word(p, old, new_name);
        }
        ep.returns = replace_word(&ep.returns, old, new_name);
    }
    for flow in &mut proj.flows {
        for st in &mut flow.steps {
            st.label = replace_word(&st.label, old, new_name);
            st.detail = replace_word(&st.detail, old, new_name);
        }
        flow.id = replace_word(&flow.id, old, new_name);
        flow.trigger = replace_word(&flow.trigger, old, new_name);
        flow.description = replace_word(&flow.description, old, new_name);
    }
}

/// Rebuild duplicate-endpoint findings from the current endpoint list after a route edit.
fn refresh_duplicate_endpoint_issues(proj: &mut Project) {
    proj.issues.retain(|i| i.title != "Duplicate endpoint path");
    let mut groups: Vec<((String, String), Vec<String>, String)> = Vec::new();
    for ep in &proj.endpoints {
        let key = (ep.method.clone(), ep.path.clone());
        if let Some(g) = groups.iter_mut().find(|(k, _, _)| k.0 == ep.method && k.1 == ep.path) {
            g.1.push(format!("{}.{}", ep.controller, ep.handler));
        } else {
            groups.push((key, vec![format!("{}.{}", ep.controller, ep.handler)], ep.id.clone()));
        }
    }
    let mut n = 0usize;
    for ((method, path), handlers, target) in groups {
        if handlers.len() > 1 {
            n += 1;
            let mut id = format!("issue:dup:{n}");
            while proj.issues.iter().any(|i| i.id == id) {
                n += 1;
                id = format!("issue:dup:{n}");
            }
            proj.issues.push(Issue {
                id,
                severity: "error".into(),
                title: "Duplicate endpoint path".into(),
                detail: format!("{method} {path} is mapped by {} handlers: {}", handlers.len(), handlers.join(", ")),
                target_kind: "endpoint".into(),
                target_id: target,
            });
        }
    }
}

fn is_route_path(s: &str) -> bool {
    s.starts_with('/')
        && !s.chars().any(|c| c.is_whitespace() || c.is_control())
        && s.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.' | '{' | '}' | ':' | '*' | '~' | '+' | '$')
        })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SqlTokKind {
    Word,
    Ident,
    Punct,
}

struct SqlTok {
    start: usize,
    end: usize,
    kind: SqlTokKind,
}

/// SQL tokens with comments and string literals skipped; quoted identifiers stay one token.
fn sql_tokens(src: &str) -> Vec<SqlTok> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'-' && i + 1 < b.len() && b[i + 1] == b'-' {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && i + 1 < b.len() && b[i + 1] == b'*' {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(b.len());
            continue;
        }
        if c == b'\'' {
            let mut j = i + 1;
            while j < b.len() {
                if b[j] == b'\\' {
                    j = (j + 2).min(b.len());
                    continue;
                }
                if b[j] == b'\'' {
                    if j + 1 < b.len() && b[j + 1] == b'\'' {
                        j += 2;
                        continue;
                    }
                    j += 1;
                    break;
                }
                j += 1;
            }
            i = j;
            continue;
        }
        if c == b'"' || c == b'`' || c == b'[' {
            let close = if c == b'[' { b']' } else { c };
            let start = i;
            i += 1;
            while i < b.len() {
                if b[i] == close {
                    if close != b']' && i + 1 < b.len() && b[i + 1] == close {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.push(SqlTok { start, end: i, kind: SqlTokKind::Ident });
            continue;
        }
        if c.is_ascii_alphanumeric() || c == b'_' || c == b'$' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$') {
                i += 1;
            }
            out.push(SqlTok { start, end: i, kind: SqlTokKind::Word });
            continue;
        }
        out.push(SqlTok { start: i, end: i + 1, kind: SqlTokKind::Punct });
        i += 1;
    }
    out
}

fn sql_ident_name(raw: &str) -> &str {
    let t = raw.trim();
    if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"'))
            || (t.starts_with('`') && t.ends_with('`'))
            || (t.starts_with('[') && t.ends_with(']')))
    {
        &t[1..t.len() - 1]
    } else {
        t
    }
}

fn sql_quoted_like(raw: &str, new: &str) -> String {
    let t = raw.trim();
    if t.starts_with('"') {
        format!("\"{new}\"")
    } else if t.starts_with('`') {
        format!("`{new}`")
    } else if t.starts_with('[') {
        format!("[{new}]")
    } else {
        new.to_string()
    }
}

/// Rename table references in DDL/DML (CREATE/ALTER/DROP TABLE, REFERENCES, CREATE INDEX ON)
/// while leaving comments, string literals, column names and schema qualifiers untouched.
fn patch_sql_table(content: &str, old_table: &str, new_table: &str) -> String {
    if old_table.is_empty() || old_table == new_table {
        return content.to_string();
    }
    let toks = sql_tokens(content);
    let mut repls: Vec<(usize, usize, String)> = Vec::new();
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Ctx {
        None,
        AfterCreate,
        AfterAlterDrop,
        AfterInsert,
        AfterDelete,
        ExpectTable { allow_if: bool },
    }
    let mut ctx = Ctx::None;
    let mut in_create_index = false;
    let mut stmt_start = true;
    for (ti, tok) in toks.iter().enumerate() {
        let raw = &content[tok.start..tok.end];
        if tok.kind == SqlTokKind::Punct {
            let ch = content.as_bytes()[tok.start];
            if ch == b';' {
                ctx = Ctx::None;
                in_create_index = false;
                stmt_start = true;
            } else {
                if ctx != Ctx::None && ch == b'.' {
                    // qualifier separator
                } else if matches!(ctx, Ctx::ExpectTable { .. }) {
                    ctx = Ctx::None;
                }
                if ch != b'.' {
                    stmt_start = false;
                }
            }
            continue;
        }
        let lower = raw.to_ascii_lowercase();
        let at_stmt_start = stmt_start;
        stmt_start = false;
        match ctx {
            Ctx::ExpectTable { allow_if } => {
                if tok.kind == SqlTokKind::Word && allow_if && matches!(lower.as_str(), "if" | "not" | "exists") {
                    continue;
                }
                let next_dot = toks
                    .get(ti + 1)
                    .is_some_and(|n| n.kind == SqlTokKind::Punct && content.as_bytes()[n.start] == b'.');
                if next_dot {
                    continue;
                }
                if sql_ident_name(raw).eq_ignore_ascii_case(old_table) {
                    repls.push((tok.start, tok.end, sql_quoted_like(raw, new_table)));
                }
                ctx = Ctx::None;
                continue;
            }
            Ctx::AfterCreate => {
                if matches!(lower.as_str(), "or" | "replace" | "temporary" | "temp" | "global" | "local" | "unique") {
                    continue;
                }
                if lower == "table" {
                    ctx = Ctx::ExpectTable { allow_if: true };
                } else {
                    if lower == "index" {
                        in_create_index = true;
                    }
                    ctx = Ctx::None;
                }
                continue;
            }
            Ctx::AfterAlterDrop => {
                if lower == "table" {
                    ctx = Ctx::ExpectTable { allow_if: true };
                } else {
                    ctx = Ctx::None;
                }
                continue;
            }
            Ctx::AfterInsert => {
                if lower == "into" {
                    ctx = Ctx::ExpectTable { allow_if: false };
                } else {
                    ctx = Ctx::None;
                }
                continue;
            }
            Ctx::AfterDelete => {
                if lower == "from" {
                    ctx = Ctx::ExpectTable { allow_if: false };
                } else {
                    ctx = Ctx::None;
                }
                continue;
            }
            Ctx::None => {}
        }
        if at_stmt_start && lower == "update" {
            ctx = Ctx::ExpectTable { allow_if: false };
        } else if lower == "create" {
            ctx = Ctx::AfterCreate;
        } else if matches!(lower.as_str(), "alter" | "drop" | "truncate") {
            ctx = Ctx::AfterAlterDrop;
        } else if at_stmt_start && matches!(lower.as_str(), "insert" | "merge") {
            ctx = Ctx::AfterInsert;
        } else if at_stmt_start && lower == "delete" {
            ctx = Ctx::AfterDelete;
        } else if lower == "references" {
            ctx = Ctx::ExpectTable { allow_if: false };
        } else if in_create_index && lower == "on" {
            in_create_index = false;
            ctx = Ctx::ExpectTable { allow_if: false };
        }
    }
    if repls.is_empty() {
        return content.to_string();
    }
    let mut out = String::with_capacity(content.len());
    let mut cursor = 0usize;
    for (s, e, new) in repls {
        out.push_str(&content[cursor..s]);
        out.push_str(&new);
        cursor = e;
    }
    out.push_str(&content[cursor..]);
    out
}

/// Index of the token closing the parenthesis opened at `open`.
fn sql_paren_close(content: &str, toks: &[SqlTok], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (idx, t) in toks.iter().enumerate().skip(open) {
        if t.kind != SqlTokKind::Punct {
            continue;
        }
        match content.as_bytes()[t.start] {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(idx);
                }
            }
            _ => {}
        }
    }
    None
}

/// Consume a possibly schema-qualified table name from tokens; returns its leaf name and next index.
fn sql_consume_table_name(content: &str, toks: &[SqlTok], mut i: usize) -> Option<(String, usize)> {
    let first = toks.get(i)?;
    if first.kind == SqlTokKind::Punct {
        return None;
    }
    let mut leaf = sql_ident_name(&content[first.start..first.end]).to_string();
    i += 1;
    while i + 1 < toks.len() {
        let dot = &toks[i];
        if !(dot.kind == SqlTokKind::Punct && content.as_bytes()[dot.start] == b'.') {
            break;
        }
        let next = &toks[i + 1];
        if next.kind == SqlTokKind::Punct {
            break;
        }
        leaf = sql_ident_name(&content[next.start..next.end]).to_string();
        i += 2;
    }
    Some((leaf, i))
}

/// Replacement text for a matched column token, keeping quote style and unquoted upper-case style.
fn sql_col_replacement(raw: &str, new_col: &str) -> String {
    let t = raw.trim();
    let unquoted = !(t.starts_with('"') || t.starts_with('`') || t.starts_with('['));
    let all_upper = t.chars().any(|c| c.is_ascii_alphabetic()) && !t.chars().any(|c| c.is_ascii_lowercase());
    if unquoted && all_upper { new_col.to_ascii_uppercase() } else { sql_quoted_like(raw, new_col) }
}

#[allow(clippy::too_many_arguments)]
fn collect_sql_col_repls(
    content: &str,
    toks: &[SqlTok],
    start: usize,
    end: usize,
    old_col: &str,
    new_col: &str,
    skip_references: bool,
    repls: &mut Vec<(usize, usize, String)>,
) {
    let mut i = start;
    while i < end {
        let t = &toks[i];
        if t.kind == SqlTokKind::Punct {
            i += 1;
            continue;
        }
        let raw = &content[t.start..t.end];
        let lower = raw.to_ascii_lowercase();
        let prev_dot = i > 0 && toks[i - 1].kind == SqlTokKind::Punct && content.as_bytes()[toks[i - 1].start] == b'.';
        if skip_references
            && !prev_dot
            && t.kind == SqlTokKind::Word
            && lower == "references"
            && let Some((_, after_name)) = sql_consume_table_name(content, toks, i + 1)
        {
            let mut ni = after_name;
            if ni < end
                && toks[ni].kind == SqlTokKind::Punct
                && content.as_bytes()[toks[ni].start] == b'('
                && let Some(close) = sql_paren_close(content, toks, ni)
            {
                ni = (close + 1).min(end);
            }
            i = ni.max(i + 1);
            continue;
        }
        if !prev_dot && sql_ident_name(raw).eq_ignore_ascii_case(old_col) {
            repls.push((t.start, t.end, sql_col_replacement(raw, new_col)));
        }
        i += 1;
    }
}

/// Patch one CREATE statement (table definition or index) when it targets `table`.
/// Returns the token index after the patched statement body when handled.
fn patch_sql_create_column(
    content: &str,
    toks: &[SqlTok],
    create: usize,
    table: &str,
    old_col: &str,
    new_col: &str,
    repls: &mut Vec<(usize, usize, String)>,
) -> Option<usize> {
    let mut j = create + 1;
    let mut kind: Option<bool> = None; // Some(false) = table, Some(true) = index
    while j < toks.len() {
        let w = &toks[j];
        if w.kind != SqlTokKind::Word {
            break;
        }
        let wl = content[w.start..w.end].to_ascii_lowercase();
        match wl.as_str() {
            "or" | "replace" | "temporary" | "temp" | "global" | "local" | "unique" => j += 1,
            "table" => {
                kind = Some(false);
                j += 1;
                break;
            }
            "index" => {
                kind = Some(true);
                j += 1;
                break;
            }
            _ => break,
        }
    }
    match kind? {
        false => {
            while j < toks.len() && toks[j].kind == SqlTokKind::Word {
                let wl = content[toks[j].start..toks[j].end].to_ascii_lowercase();
                if matches!(wl.as_str(), "if" | "not" | "exists") {
                    j += 1;
                } else {
                    break;
                }
            }
            let (name, open) = sql_consume_table_name(content, toks, j)?;
            if !name.eq_ignore_ascii_case(table) {
                return None;
            }
            let open_tok = toks.get(open)?;
            if !(open_tok.kind == SqlTokKind::Punct && content.as_bytes()[open_tok.start] == b'(') {
                return None;
            }
            let close = sql_paren_close(content, toks, open)?;
            collect_sql_col_repls(content, toks, open + 1, close, old_col, new_col, true, repls);
            Some(close + 1)
        }
        true => {
            let mut k = j;
            while k < toks.len() {
                let tk = &toks[k];
                if tk.kind == SqlTokKind::Punct {
                    let c = content.as_bytes()[tk.start];
                    if c == b';' || c == b'(' {
                        break;
                    }
                    k += 1;
                    continue;
                }
                if tk.kind == SqlTokKind::Word && content[tk.start..tk.end].eq_ignore_ascii_case("on") {
                    let (name, open) = sql_consume_table_name(content, toks, k + 1)?;
                    if !name.eq_ignore_ascii_case(table) {
                        return None;
                    }
                    let open_tok = toks.get(open)?;
                    if !(open_tok.kind == SqlTokKind::Punct && content.as_bytes()[open_tok.start] == b'(') {
                        return None;
                    }
                    let close = sql_paren_close(content, toks, open)?;
                    collect_sql_col_repls(content, toks, open + 1, close, old_col, new_col, false, repls);
                    return Some(close + 1);
                }
                k += 1;
            }
            None
        }
    }
}

/// Replace a column name inside `CREATE TABLE <table> (...)`, in `CREATE INDEX ... ON <table>(...)`
/// lists, and in `REFERENCES <table>(...)` targets across the schema. Comments, literals and
/// other tables/statements stay untouched.
fn patch_sql_column(content: &str, table: &str, old_col: &str, new_col: &str) -> String {
    if old_col.is_empty() || old_col == new_col || table.is_empty() {
        return content.to_string();
    }
    let toks = sql_tokens(content);
    let mut repls: Vec<(usize, usize, String)> = Vec::new();

    // Foreign keys that reference the renamed table's column follow the rename.
    for (i, t) in toks.iter().enumerate() {
        if t.kind != SqlTokKind::Word || !content[t.start..t.end].eq_ignore_ascii_case("references") {
            continue;
        }
        let prev_dot = i > 0 && toks[i - 1].kind == SqlTokKind::Punct && content.as_bytes()[toks[i - 1].start] == b'.';
        if prev_dot {
            continue;
        }
        let Some((name, open)) = sql_consume_table_name(content, &toks, i + 1) else { continue };
        if !name.eq_ignore_ascii_case(table) {
            continue;
        }
        let open_ok =
            toks.get(open).is_some_and(|x| x.kind == SqlTokKind::Punct && content.as_bytes()[x.start] == b'(');
        if !open_ok {
            continue;
        }
        let Some(close) = sql_paren_close(content, &toks, open) else { continue };
        collect_sql_col_repls(content, &toks, open + 1, close, old_col, new_col, false, &mut repls);
    }

    let mut i = 0usize;
    let mut stmt_start = true;
    while i < toks.len() {
        let t = &toks[i];
        if t.kind == SqlTokKind::Punct {
            stmt_start = content.as_bytes()[t.start] == b';';
            i += 1;
            continue;
        }
        let at_start = stmt_start;
        stmt_start = false;
        let is_word = t.kind == SqlTokKind::Word;
        let lower = if is_word { content[t.start..t.end].to_ascii_lowercase() } else { String::new() };
        if at_start
            && lower == "create"
            && let Some(next) = patch_sql_create_column(content, &toks, i, table, old_col, new_col, &mut repls)
        {
            i = next;
            continue;
        }
        i += 1;
    }

    if repls.is_empty() {
        return content.to_string();
    }
    repls.sort_by_key(|(s, _, _)| *s);
    repls.dedup_by_key(|(s, _, _)| *s);
    let mut out = String::with_capacity(content.len());
    let mut cursor = 0usize;
    for (s, e, new) in repls {
        if s < cursor {
            continue;
        }
        out.push_str(&content[cursor..s]);
        out.push_str(&new);
        cursor = e;
    }
    out.push_str(&content[cursor..]);
    out
}

fn find_annotation_at(line: &str, name: &str) -> Option<usize> {
    let b = line.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'"' || b[i] == b'\'' {
            i = skip_java_literal(b, i);
            continue;
        }
        if b[i] == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            break;
        }
        if b[i] == b'/' && i + 1 < b.len() && b[i + 1] == b'*' {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            i = if i + 1 < b.len() { i + 2 } else { b.len() };
            continue;
        }
        if b[i] == b'@' {
            let after = i + 1;
            if line[after..].starts_with(name) {
                let end = after + name.len();
                let boundary = end >= b.len() || !(b[end].is_ascii_alphanumeric() || b[end] == b'_');
                if boundary {
                    return Some(i);
                }
            }
        }
        i += 1;
    }
    None
}

/// Rewrite the path argument inside one `@Annotation(...)` token, preserving other args.
fn rewrite_path_annotation(ann: &str, name: &str, val: &str) -> Option<String> {
    let at = find_annotation_at(ann, name)?;
    let after_name = at + 1 + name.len();
    let head = &ann[..after_name];
    let rest = &ann[after_name..];
    let ws: usize = rest.chars().take_while(|c| *c == ' ' || *c == '\t').map(|c| c.len_utf8()).sum();
    let after_ws = &rest[ws..];
    if !after_ws.starts_with('(') {
        if val.is_empty() {
            return Some(ann.to_string());
        }
        return Some(format!("{head}{}(\"{val}\")", &rest[..ws]));
    }
    let close = find_close_paren(after_ws, 0)?;
    let inner = &after_ws[1..close];
    let suffix = &after_ws[close + 1..];
    let parts = split_annotation_args(inner);
    let mut out_parts: Vec<String> = Vec::new();
    let mut replaced = false;
    for p in &parts {
        let key = annotation_arg_key(p);
        let is_positional = key.is_none() && !p.trim_start().starts_with('@');
        if !replaced && (is_positional || matches!(key, Some("value") | Some("path"))) {
            if !val.is_empty() {
                out_parts.push(if is_positional {
                    format!("\"{val}\"")
                } else {
                    format!("{} = \"{val}\"", key.unwrap_or("value"))
                });
            }
            replaced = true;
            continue;
        }
        out_parts.push(p.clone());
    }
    if !replaced {
        if val.is_empty() {
            return Some(ann.to_string());
        }
        if name == "Path" {
            out_parts.insert(0, format!("\"{val}\""));
        } else {
            out_parts.insert(0, format!("value = \"{val}\""));
        }
    }
    if out_parts.is_empty() {
        return Some(format!("{head}{suffix}"));
    }
    Some(format!("{head}{}({}){suffix}", &rest[..ws], out_parts.join(", ")))
}

fn first_quoted(s: &str) -> Option<(usize, usize)> {
    let start = s.find('"')? + 1;
    let b = s.as_bytes();
    let mut i = start;
    while i < b.len() {
        if b[i] == b'\\' {
            i += 2;
            continue;
        }
        if b[i] == b'"' {
            return Some((start, i));
        }
        i += 1;
    }
    None
}

/// Path argument of one mapping annotation (`value`/`path` or positional), quotes stripped.
fn annotation_path_value(ann: &str, name: &str) -> String {
    let Some(at) = find_annotation_at(ann, name) else { return String::new() };
    let after = at + 1 + name.len();
    let rest = &ann[after..];
    let ws: usize = rest.chars().take_while(|c| c.is_whitespace()).map(|c| c.len_utf8()).sum();
    let trimmed = &rest[ws..];
    if !trimmed.starts_with('(') {
        return String::new();
    }
    let Some(close) = find_close_paren(trimmed, 0) else { return String::new() };
    let inner = &trimmed[1..close];
    for part in split_annotation_args(inner) {
        let key = annotation_arg_key(&part);
        if (matches!(key, Some("value") | Some("path")) || (key.is_none() && !part.trim_start().starts_with('@')))
            && let Some((a, b)) = first_quoted(&part)
        {
            return part[a..b].to_string();
        }
    }
    String::new()
}

/// Byte offset of a Java type declaration keyword (`class`, `interface`, `record`, `enum`)
/// on a line, skipping string/char literals and comments. `@interface` is not treated as a class.
fn class_decl_keyword_pos(line: &str) -> Option<usize> {
    let b = line.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' => {
                i = skip_java_literal(b, i);
                continue;
            }
            b'/' if i + 1 < b.len() && b[i + 1] == b'/' => return None,
            b'/' if i + 1 < b.len() && b[i + 1] == b'*' => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(b.len());
                continue;
            }
            _ => {}
        }
        if b[i].is_ascii_alphabetic() {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$') {
                i += 1;
            }
            let word = &line[start..i];
            if matches!(word, "class" | "interface" | "record" | "enum")
                && (start == 0 || !(b[start - 1].is_ascii_alphanumeric() || matches!(b[start - 1], b'_' | b'$' | b'@')))
            {
                let mut j = i;
                while j < b.len() && (b[j] as char).is_ascii_whitespace() {
                    j += 1;
                }
                if j < b.len() && (b[j].is_ascii_alphabetic() || matches!(b[j], b'_' | b'$')) {
                    return Some(start);
                }
            }
            continue;
        }
        i += 1;
    }
    None
}

/// Class-level `@RequestMapping` / `@Path` value in a controller source file, and whether it is JAX-RS.
/// `code_lines` has comments and literals masked for declaration lookup; `comment_lines` has only
/// comments masked (annotation string values intact) for reading paths. Both preserve byte offsets.
fn controller_class_mapping(code_lines: &[&str], comment_lines: &[&str]) -> (String, bool) {
    let mut decl: Option<(usize, usize)> = None;
    for (i, line) in code_lines.iter().enumerate() {
        if let Some(pos) = class_decl_keyword_pos(line) {
            decl = Some((i, pos));
            break;
        }
    }
    // Only the part before the class keyword can hold class-level annotations, so a one-line
    // `public class C { @GetMapping(...) ... }` does not leak a method mapping into the base path.
    let mut segments: Vec<&str> = Vec::new();
    if let Some((ci, pos)) = decl {
        segments.extend_from_slice(&comment_lines[..ci]);
        let mut cut = pos.min(comment_lines[ci].len());
        while cut > 0 && !comment_lines[ci].is_char_boundary(cut) {
            cut -= 1;
        }
        segments.push(&comment_lines[ci][..cut]);
    } else {
        segments.extend_from_slice(comment_lines);
    }
    let region = segments.join("\n");
    let mut off = 0usize;
    for line in &segments {
        let mut best: Option<(usize, &str)> = None;
        for name in ["Path", "RequestMapping"] {
            if let Some(p) = find_annotation_at(line, name)
                && best.is_none_or(|(bp, _)| p < bp)
            {
                best = Some((p, name));
            }
        }
        if let Some((p, name)) = best
            && let Some((s, e)) = annotation_span_in_region(&region, off + p, name)
        {
            return (annotation_path_value(&region[s..e], name), name == "Path");
        }
        off += line.len() + 1;
    }
    (String::new(), false)
}

/// Byte offset of the `handler` method-name token on its declaration line.
fn method_name_offset(line: &str, handler: &str) -> Option<usize> {
    let t = line.trim();
    if t.starts_with("//") || t.starts_with('*') || t.starts_with("/*") {
        return None;
    }
    let lead = line.len() - line.trim_start().len();
    let b = t.as_bytes();
    let h = handler.as_bytes();
    let mut i = 0usize;
    while i + h.len() <= b.len() {
        if b[i] == b'"' || b[i] == b'\'' {
            i = skip_java_literal(b, i);
            continue;
        }
        if b[i] == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            break;
        }
        if b[i] == b'/' && i + 1 < b.len() && b[i + 1] == b'*' {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            i = if i + 1 < b.len() { i + 2 } else { b.len() };
            continue;
        }
        if &b[i..i + h.len()] == h
            && i > 0
            && !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_' || b[i - 1] == b'$')
        {
            let mut j = i + h.len();
            let after_ok = j >= b.len() || !(b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'$');
            if after_ok {
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                let pre = t[..i].trim_end();
                let pre_ok = !pre.is_empty()
                    && !pre.ends_with('.')
                    && !pre.ends_with("->")
                    && !matches!(
                        pre,
                        "return"
                            | "new"
                            | "throw"
                            | "assert"
                            | "if"
                            | "while"
                            | "for"
                            | "switch"
                            | "catch"
                            | "synchronized"
                            | "super"
                            | "this"
                            | "case"
                            | "yield"
                            | "else"
                            | "do"
                            | "try"
                            | "instanceof"
                    )
                    && pre.chars().last().is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '>' | ']'));
                if j < b.len() && b[j] == b'(' && pre_ok {
                    return Some(lead + i);
                }
            }
        }
        i += 1;
    }
    None
}

fn line_defines_method(line: &str, handler: &str) -> bool {
    method_name_offset(line, handler).is_some()
}

/// Byte span of an annotation token (with its argument list, possibly across lines) in `region`.
fn annotation_span_in_region(region: &str, pos: usize, name: &str) -> Option<(usize, usize)> {
    let token_end = pos + 1 + name.len();
    if token_end > region.len() {
        return None;
    }
    let after = &region[token_end..];
    let ws: usize = after.chars().take_while(|c| *c == ' ' || *c == '\t').map(|c| c.len_utf8()).sum();
    let end = if after[ws..].starts_with('(') { find_close_paren(region, token_end + ws)? + 1 } else { token_end };
    Some((pos, end))
}

/// Patch the route path of `handler`'s endpoint mapping annotation. Returns None when the method
/// annotation cannot be located or the new path escapes the controller's class-level base path.
fn patch_endpoint_path(content: &str, handler: &str, old_path: &str, new_path: &str) -> Option<String> {
    let had_nl = content.ends_with('\n');
    let body = content.strip_suffix('\n').unwrap_or(content);
    let lines: Vec<&str> = body.split('\n').collect();
    let comment_masked = strip_java_comments(body);
    let comment_lines: Vec<&str> = comment_masked.split('\n').collect();
    let code_masked = strip_java_code(body);
    let code_lines: Vec<&str> = code_masked.split('\n').collect();
    let method_line = code_lines.iter().position(|l| line_defines_method(l, handler))?;
    let (prefix, class_jaxrs) = controller_class_mapping(&code_lines, &comment_lines);
    let is_jaxrs = class_jaxrs || comment_masked.contains("jakarta.ws.rs") || comment_masked.contains("javax.ws.rs");
    let base = {
        let p = prefix.trim().trim_end_matches('/');
        if p.is_empty() {
            String::new()
        } else if p.starts_with('/') {
            p.to_string()
        } else {
            format!("/{p}")
        }
    };
    if !base.is_empty() && !(new_path == base || new_path.starts_with(&format!("{base}/"))) {
        return None;
    }
    let new_sub = if base.is_empty() {
        new_path.to_string()
    } else if new_path == base {
        String::new()
    } else {
        new_path[base.len()..].to_string()
    };
    let _ = old_path;
    // Collect the method's annotation block, including comments, blank lines and multi-line annotations.
    let mut region_start = method_line;
    let mut need = 0i32;
    let mut j = method_line;
    while j > 0 {
        j -= 1;
        let t = code_lines[j].trim();
        if t.is_empty() {
            continue;
        }
        let (opens, closes) = paren_counts(code_lines[j]);
        let new_need = need + closes - opens;
        if need == 0 && (t.ends_with('{') || t.ends_with('}') || t.ends_with(';')) {
            break;
        }
        if t.starts_with('@') && new_need <= 0 {
            region_start = j;
            need = 0;
            continue;
        }
        if new_need > 0 {
            need = new_need;
            continue;
        }
        break;
    }
    let spring_names = ["GetMapping", "PostMapping", "PutMapping", "DeleteMapping", "PatchMapping", "RequestMapping"];
    let region = lines[region_start..=method_line].join("\n");
    let region_comment = comment_lines[region_start..=method_line].join("\n");
    let last_idx = method_line - region_start;
    let mut path_span: Option<(usize, usize)> = None;
    let mut mapping_span: Option<(usize, usize, &'static str)> = None;
    let mut off = 0usize;
    for (idx, line) in comment_lines[region_start..=method_line].iter().enumerate() {
        let limit = if idx == last_idx {
            method_name_offset(code_lines[region_start + idx], handler).unwrap_or(line.len())
        } else {
            line.len()
        };
        let scan = &line[..limit];
        if path_span.is_none()
            && let Some(p) = find_annotation_at(scan, "Path")
            && let Some(span) = annotation_span_in_region(&region_comment, off + p, "Path")
        {
            path_span = Some(span);
        }
        if mapping_span.is_none() {
            for name in spring_names {
                if let Some(p) = find_annotation_at(scan, name)
                    && let Some((s, e)) = annotation_span_in_region(&region_comment, off + p, name)
                {
                    mapping_span = Some((s, e, name));
                    break;
                }
            }
        }
        off += line.len() + 1;
    }
    if path_span.is_some() || mapping_span.is_some() {
        let mut patched = region;
        if let Some((ps, pe)) = path_span {
            if new_sub.is_empty() {
                let line_start = patched[..ps].rfind('\n').map(|i| i + 1).unwrap_or(0);
                let line_end = patched[pe..].find('\n').map(|i| pe + i).unwrap_or(patched.len());
                if patched[line_start..ps].trim().is_empty() && patched[pe..line_end].trim().is_empty() {
                    if line_end < patched.len() {
                        patched = format!("{}{}", &patched[..line_start], &patched[line_end + 1..]);
                    } else if line_start > 0 {
                        patched.truncate(line_start - 1);
                    } else {
                        patched.clear();
                    }
                } else {
                    patched = format!("{}{}", &patched[..ps], &patched[pe..]);
                }
            } else {
                let updated = rewrite_path_annotation(&patched[ps..pe], "Path", &new_sub)?;
                patched = format!("{}{}{}", &patched[..ps], updated, &patched[pe..]);
            }
        } else if let Some((ms, me, name)) = mapping_span {
            let updated = rewrite_path_annotation(&patched[ms..me], name, &new_sub)?;
            patched = format!("{}{}{}", &patched[..ms], updated, &patched[me..]);
        }
        let mut out: Vec<String> = lines[..region_start].iter().map(|s| s.to_string()).collect();
        if !patched.is_empty() {
            out.extend(patched.split('\n').map(|s| s.to_string()));
        }
        out.extend(lines[method_line + 1..].iter().map(|s| s.to_string()));
        let mut result = out.join("\n");
        if had_nl {
            result.push('\n');
        }
        return Some(result);
    }
    if new_sub.is_empty() {
        return Some(content.to_string());
    }
    if !is_jaxrs {
        return None;
    }
    // JAX-RS method without a method-level @Path: add one under the class-level base.
    let indent: String = lines[method_line].chars().take_while(|c| c.is_whitespace()).collect();
    let mut out: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
    out.insert(method_line, format!("{indent}@Path(\"{new_sub}\")"));
    let mut result = out.join("\n");
    if had_nl {
        result.push('\n');
    }
    Some(result)
}

#[cfg(not(target_arch = "wasm32"))]
async fn blocking_scan(path: String) -> ScanOutcome {
    let task = move || {
        let expanded = if let Some(rest) = path.strip_prefix("~/") {
            format!("{}/{rest}", aio::paths::user_home().to_string_lossy())
        } else {
            path.clone()
        };
        Ok::<ScanOutcome, std::io::Error>(analyzer::scan_directory(&expanded))
    };
    match aio::rt().spawn_blocking(task).await {
        Ok(Ok(outcome)) => outcome,
        Ok(Err(e)) => ScanOutcome { path: String::new(), files: Vec::new(), error: format!("Scan failed: {e}") },
        Err(e) => ScanOutcome { path: String::new(), files: Vec::new(), error: format!("Scan failed: {e}") },
    }
}

/// One file of an edit: written at `path` only while the file it came from still holds `before`.
#[derive(Clone, Debug, PartialEq)]
struct SourceEdit {
    path: String,
    /// The file's path before a rename; the same as `path` otherwise.
    from: String,
    before: String,
    after: String,
}

/// Write edits to a project folder, all or none: a file changed since the scan refuses the whole edit.
#[cfg(not(target_arch = "wasm32"))]
fn write_edits(root: &std::path::Path, edits: &[SourceEdit]) -> Result<usize, String> {
    // Beside the target, then renamed over it: a crash never leaves half a file.
    fn replace(target: &std::path::Path, content: &str) -> std::io::Result<()> {
        let target = std::fs::canonicalize(target).unwrap_or_else(|_| target.to_path_buf());
        let name = target.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let temp = target.with_file_name(format!(".{name}.javis-tmp"));
        std::fs::write(&temp, content)?;
        let done = match std::fs::metadata(&target) {
            Ok(m) => std::fs::set_permissions(&temp, m.permissions()),
            Err(_) => Ok(()),
        }
        .and_then(|()| std::fs::rename(&temp, &target));
        if done.is_err() {
            _ = std::fs::remove_file(&temp);
        }
        done
    }
    for e in edits {
        let now = std::fs::read_to_string(root.join(&e.from)).map_err(|err| format!("{}: {err}", e.from))?;
        if now != e.before {
            return Err(format!("{} changed on disk since it was scanned", e.from));
        }
        if e.path != e.from && root.join(&e.path).exists() {
            return Err(format!("{} already exists", e.path));
        }
    }
    for (i, e) in edits.iter().enumerate() {
        let written = replace(&root.join(&e.path), &e.after)
            .and_then(|()| if e.path == e.from { Ok(()) } else { std::fs::remove_file(root.join(&e.from)) });
        if let Err(err) = written {
            for done in &edits[..=i] {
                _ = replace(&root.join(&done.from), &done.before);
                if done.path != done.from {
                    _ = std::fs::remove_file(root.join(&done.path));
                }
            }
            return Err(format!("{}: {err}", e.path));
        }
    }
    Ok(edits.len())
}

#[cfg(not(target_arch = "wasm32"))]
async fn blocking_write(root: String, edits: Vec<SourceEdit>) -> Result<usize, String> {
    match aio::rt().spawn_blocking(move || write_edits(std::path::Path::new(&root), &edits)).await {
        Ok(r) => r,
        Err(e) => Err(e.to_string()),
    }
}

/// Write an edit's files, then read the folder again: the model always shows what is on disk,
/// also after a refused write.
fn save_sources(
    cx: &Cx,
    proj: &Project,
    before: &[SourceFile],
    changes: Vec<(String, String)>,
    moves: Vec<(String, String)>,
    what: String,
) {
    let edits: Vec<SourceEdit> = changes
        .into_iter()
        .filter_map(|(path, after)| {
            let from = moves.iter().find(|(_, to)| *to == path).map(|(from, _)| from.clone()).unwrap_or(path.clone());
            let before = before.iter().find(|f| f.path == from)?.content.clone();
            Some(SourceEdit { path, from, before, after })
        })
        .collect();
    let (root, id) = (proj.path.clone(), proj.id.clone());
    cx.run(
        Effect::new("write_sources", move |h: Handle<Javis>| async move {
            let msg = match blocking_write(root.clone(), edits).await {
                Ok(n) => format!("Saved {n} file(s) · {what}"),
                Err(e) => format!("Nothing was written: {e}. Showing the files as they are now"),
            };
            let outcome = blocking_scan(root).await;
            _ = h.rescanned(id, outcome, msg);
        })
        .timeout(Duration::from_secs(90)),
    );
}

/// Whether a class rename may touch this file: not when `name` there is another package's class.
fn names_project_type(content: &str, package: &str, name: &str) -> bool {
    !strip_java_comments(content).lines().any(|l| {
        l.trim().strip_prefix("import ").is_some_and(|i| {
            let i = i.trim_end().trim_end_matches(';').trim();
            i.strip_suffix(name).and_then(|p| p.strip_suffix('.')).is_some_and(|p| p != package)
        })
    })
}

/// How many source files declare a type of this name.
fn declaring_files(files: &[SourceFile], name: &str) -> usize {
    let declares = |content: &str| {
        let toks = java_tokens(content);
        let word = |t: &JavaTok| &content[t.start..t.end];
        toks.windows(2).any(|w| matches!(word(&w[0]), "class" | "interface" | "enum" | "record") && word(&w[1]) == name)
    };
    files.iter().filter(|f| f.path.ends_with(".java") && f.content.contains(name) && declares(&f.content)).count()
}

#[cfg(not(target_arch = "wasm32"))]
async fn blocking_run(cwd: String, command: String, log_path: String) -> Result<String, String> {
    let task = move || {
        let log = std::fs::File::create(&log_path).map_err(|e| format!("Could not write the log {log_path}: {e}"))?;
        let errors = log.try_clone().map_err(|e| e.to_string())?;
        let mut run = std::process::Command::new("bash");
        run.arg("-lc").arg(&command).current_dir(&cwd).stdin(std::process::Stdio::null()).stdout(log).stderr(errors);
        // Its own process group: stop signals the whole tree and nothing else.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut run, 0);
        let mut child = run.spawn().map_err(|e| format!("Could not start command: {e}"))?;
        let pid = child.id();
        // Collect its exit, or it stays a zombie that looks alive.
        std::thread::spawn(move || child.wait());
        Ok(format!("running · pid {pid} · log {log_path}"))
    };
    match aio::rt().spawn_blocking(task).await {
        Ok(r) => r,
        Err(e) => Err(e.to_string()),
    }
}

/// Whether a process works inside a project's folder (a recycled pid does not).
#[cfg(not(target_arch = "wasm32"))]
fn runs_in(folder: &str, pid: i32) -> bool {
    match (std::fs::canonicalize(folder), std::fs::read_link(format!("/proc/{pid}/cwd"))) {
        (Ok(folder), Ok(cwd)) => cwd.starts_with(folder),
        _ => false,
    }
}

/// Stop the process group started for a project, only if its PID still runs in that project's folder.
#[cfg(not(target_arch = "wasm32"))]
async fn blocking_stop(cwd: String, pid: i32) -> Result<String, String> {
    fn group_alive(pid: i32) -> bool {
        std::process::Command::new("bash")
            .arg("-c")
            .arg(format!("kill -0 -- -{pid} 2>/dev/null"))
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
    fn signal_group(pid: i32, sig: &str) {
        let _ = std::process::Command::new("bash")
            .arg("-c")
            .arg(format!("kill -{sig} -- -{pid} 2>/dev/null || kill -{sig} -- {pid} 2>/dev/null"))
            .status();
    }
    let task = move || {
        if pid <= 0 || !std::path::Path::new(&format!("/proc/{pid}")).exists() {
            return Ok(format!("not running · pid {pid} already exited"));
        }
        if !runs_in(&cwd, pid) {
            return Err(format!("Refusing to stop pid {pid}: its working directory no longer matches this project"));
        }
        // Only signal a process group we created (setsid makes its PGID equal to its PID).
        let pgid: i32 = std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|s| s.rsplit_once(") ").map(|(_, rest)| rest.to_string()))
            .and_then(|rest| rest.split_whitespace().nth(2).and_then(|p| p.parse().ok()))
            .unwrap_or(0);
        if pgid != pid {
            return Err(format!("Refusing to stop pid {pid}: it is not running in its own process group"));
        }
        signal_group(pid, "TERM");
        for _ in 0..15 {
            if !group_alive(pid) {
                return Ok(format!("stopped · pid {pid}"));
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        // Escalate only when the same process still sits in the project folder.
        if runs_in(&cwd, pid) {
            signal_group(pid, "KILL");
            std::thread::sleep(Duration::from_millis(200));
        }
        if group_alive(pid) {
            Err(format!("pid {pid} did not exit after TERM and KILL"))
        } else {
            Ok(format!("stopped · pid {pid}"))
        }
    };
    match aio::rt().spawn_blocking(task).await {
        Ok(r) => r,
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(not(target_arch = "wasm32"))]
async fn blocking_health(port: u16) -> String {
    let task = move || {
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        match std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(600)) {
            Ok(_) => format!("healthy · localhost:{port} accepting connections"),
            Err(_) => format!("unreachable · nothing listening on localhost:{port} yet"),
        }
    };
    match aio::rt().spawn_blocking(task).await {
        Ok(r) => r,
        Err(e) => format!("unreachable · {e}"),
    }
}

/// What a started command is doing: whether it still runs in the project's folder, and the end of its log.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) async fn watch_run(project_id: String, cwd: String, status: String) -> (bool, String) {
    let task = move || {
        let alive = parse_run_pid(&status).is_some_and(|pid| runs_in(&cwd, pid));
        (alive, read_tail(&run_log_path(&project_id), 12_000).unwrap_or_default())
    };
    aio::rt().spawn_blocking(task).await.unwrap_or_default()
}

/// The last `max` bytes of a file as text, without reading the rest.
#[cfg(not(target_arch = "wasm32"))]
fn read_tail(path: &str, max: u64) -> std::io::Result<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(max)))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(if len > max {
        format!("…\n{}", text.split_once('\n').map(|(_, t)| t).unwrap_or(&text))
    } else {
        text.into_owned()
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn run_log_path(project_id: &str) -> String {
    aio::paths::app_dirs()
        .map(|d| d.logs.clone())
        .unwrap_or_else(|_| std::env::temp_dir())
        .join(format!("run-{project_id}.log"))
        .to_string_lossy()
        .into_owned()
}

#[cfg(target_arch = "wasm32")]
async fn blocking_scan(_path: String) -> ScanOutcome {
    ScanOutcome { error: "Local folder scanning is available in the desktop app".into(), ..Default::default() }
}

#[cfg(target_arch = "wasm32")]
async fn blocking_write(_root: String, _edits: Vec<SourceEdit>) -> Result<usize, String> {
    Err("source patching is available in the desktop app".into())
}

#[cfg(target_arch = "wasm32")]
async fn blocking_run(_cwd: String, _command: String, _log_path: String) -> Result<String, String> {
    Err("Running projects is available in the desktop app".into())
}

#[cfg(target_arch = "wasm32")]
async fn blocking_stop(_cwd: String, _pid: i32) -> Result<String, String> {
    Err("Stopping projects is available in the desktop app".into())
}

#[cfg(target_arch = "wasm32")]
async fn blocking_health(_port: u16) -> String {
    "unreachable · health checks are available in the desktop app".into()
}

#[cfg(target_arch = "wasm32")]
pub(crate) async fn watch_run(_project_id: String, _cwd: String, _status: String) -> (bool, String) {
    (false, String::new())
}

#[cfg(target_arch = "wasm32")]
fn run_log_path(_project_id: &str) -> String {
    String::new()
}

#[aio::methods]
impl Javis {
    /// First-run seeding: load the ten enterprise examples.
    pub fn boot(&mut self) {
        if self.booted && !self.projects.is_empty() {
            return;
        }
        let examples = analyzer::all_examples();
        if (self.active.is_empty() || !examples.iter().any(|p| p.id == self.active))
            && let Some(first) = examples.first()
        {
            self.active = first.id.clone();
        }
        // keep any disk projects already present, refresh builtin examples
        self.projects.retain(|p| p.source != "builtin");
        let mut merged = examples;
        merged.append(&mut self.projects);
        self.projects = merged.into();
        if self.view.is_empty() {
            self.view = "overview".into();
        }
        if self.active.is_empty()
            && let Some(first) = self.projects.first()
        {
            self.active = first.id.clone();
        }
        self.booted = true;
        self.analysis = ANALYSIS;
        self.busy = false;
        self.notice = format!("Loaded {} enterprise examples — pick a project to explore", self.projects.len());
    }

    /// Fresh mount over restored state: drop transient scan/run status and show a ready notice.
    /// Local projects are read again, so what is shown is what is on disk now.
    pub fn resume(&mut self, cx: &Cx) {
        self.busy = false;
        // A command outlives the window: keep it, and the overview finds out whether it still runs.
        if parse_run_pid(&self.run_status).is_none() {
            self.run_project = String::new();
            self.run_status = String::new();
        }
        self.source_line = 0;
        self.nav_back.clear();
        self.nav_forward.clear();
        self.notice = match self.projects.iter().find(|p| p.id == self.active) {
            Some(p) => format!("Reopened {} — {} projects ready", p.name, self.projects.len()),
            None => format!("{} projects ready — pick a project to explore", self.projects.len()),
        };
        // Examples analyzed by an older version are analyzed again.
        if self.analysis != ANALYSIS {
            self.analysis = ANALYSIS;
            self.restore_examples();
            self.notice = "Updated the built-in examples for this version".into();
        }
        let local: Vec<(String, String)> =
            self.projects.iter().filter(|p| p.source == "disk").map(|p| (p.id.clone(), p.path.clone())).collect();
        if !local.is_empty() {
            cx.run(
                Effect::new("scan", move |h: Handle<Javis>| async move {
                    for (id, path) in local {
                        let outcome = blocking_scan(path).await;
                        _ = h.rescanned(id, outcome, String::new());
                    }
                })
                .timeout(Duration::from_secs(90)),
            );
        }
    }

    /// Restore the built-in examples while keeping scanned local projects.
    pub fn restore_examples(&mut self) {
        let active = self.active.clone();
        let mut disk: Vec<Project> = self.projects.iter().filter(|p| p.source != "builtin").cloned().collect();
        let mut all = analyzer::all_examples();
        all.append(&mut disk);
        self.projects = all.into();
        if !self.projects.iter().any(|p| p.id == active)
            && let Some(first) = self.projects.first()
        {
            self.active = first.id.clone();
        }
        self.notice = "Restored the ten built-in examples".into();
    }

    pub fn set_view(&mut self, view: String) {
        if !VIEWS.iter().any(|(id, _, _)| *id == view) {
            return;
        }
        let cur_view = self.view.clone();
        self.navigate(view, String::new(), String::new(), 0);
        if cur_view == self.view {
            self.source_line = 0;
        }
    }

    pub fn select(&mut self, kind: String, id: String) {
        let view = self.view.clone();
        self.navigate(view, kind, id, 0);
    }

    /// Jump to a view with a specific item selected (used by overview cards & cross-links).
    pub fn focus(&mut self, view: String, kind: String, id: String) {
        if VIEWS.iter().any(|(v, _, _)| *v == view) {
            self.navigate(view, kind, id, 0);
        }
    }

    pub fn clear_selection(&mut self) {
        let view = self.view.clone();
        self.navigate(view, String::new(), String::new(), 0);
    }

    /// Go back through the navigation history (projects, views, selections and source lines).
    pub fn back(&mut self) {
        while let Some(prev) = self.nav_back.pop() {
            if !prev.project.is_empty() && !self.projects.iter().any(|p| p.id == prev.project) {
                continue;
            }
            let cur = self.current_location();
            self.nav_forward.push(cur);
            self.apply_location(prev.clone());
            self.notice = format!("Back → {}", self.location_label(&prev));
            return;
        }
    }

    /// Go forward through the navigation history.
    pub fn forward(&mut self) {
        while let Some(next) = self.nav_forward.pop() {
            if !next.project.is_empty() && !self.projects.iter().any(|p| p.id == next.project) {
                continue;
            }
            let cur = self.current_location();
            self.nav_back.push(cur);
            self.apply_location(next.clone());
            self.notice = format!("Forward → {}", self.location_label(&next));
            return;
        }
    }

    pub fn set_search(&mut self, query: String) {
        self.search = query;
    }

    pub fn set_active(&mut self, id: String) {
        if self.projects.iter().any(|p| p.id == id) {
            let target =
                NavLocation { project: id, view: self.view.clone(), kind: String::new(), id: String::new(), line: 0 };
            if target != self.current_location() {
                self.record_location();
                self.apply_location(target);
            }
            self.selection = Selection::default();
            self.source_line = 0;
            self.search = String::new();
            // Keep the active run session owned by its project: switching tabs must not lose Stop/log control.
            let name = self.project(&self.active).map(|p| p.name.clone()).unwrap_or_default();
            self.notice = format!("Opened {name}");
        }
    }

    /// Scan a local Java project folder. I/O happens in an effect; `scanned` receives the files.
    pub fn scan_path(&mut self, cx: &Cx, path: String) -> aio::Result {
        let path = path.trim().to_string();
        ensure!(!path.is_empty(), "Enter a folder path to scan");
        let id = analyzer::id_for_path(&path);
        self.busy = true;
        self.notice = format!("Scanning {path}…");
        let p = path.clone();
        let pid = id.clone();
        cx.run(
            Effect::new("scan", move |h: Handle<Javis>| async move {
                let outcome = blocking_scan(p.clone()).await;
                _ = h.scanned(pid, p, outcome);
            })
            .timeout(Duration::from_secs(90)),
        );
        Ok(())
    }

    /// Called by the scan effect with the files read from disk (pure analysis here).
    #[redact]
    pub fn scanned(&mut self, id: String, path: String, outcome: ScanOutcome) {
        self.busy = false;
        if !outcome.error.is_empty() {
            self.notice = outcome.error;
            return;
        }
        // Store the path the scanner actually resolved (e.g. `~/…` expanded to an absolute path),
        // so later source writes and run/stop checks target the same folder. The project id follows
        // the resolved path too, so scanning the same folder via `~` and via its absolute path reuses one entry.
        let resolved = if outcome.path.trim().is_empty() { path } else { outcome.path };
        let canonical = analyzer::id_for_path(&resolved);
        let name = folder_name(&resolved);
        let limited = outcome.files.len() >= analyzer::MAX_FILES;
        let mut project =
            analyzer::analyze_project(canonical.clone(), name.clone(), resolved.clone(), "disk".into(), outcome.files);
        if project.description.contains("application ·") || project.description.is_empty() {
            project.description = format!(
                "Local project · {} · {} · {} entities, {} endpoints",
                project.framework, project.database, project.stats.entities, project.stats.endpoints
            );
        }
        let existing = self
            .projects
            .iter()
            .position(|p| p.id == canonical || p.id == id || (p.source == "disk" && p.path == resolved));
        let was_active = existing.is_some_and(|pos| self.projects[pos].id == self.active) || self.active == id;
        if let Some(pos) = existing {
            let old = &self.projects[pos];
            if old.run_custom {
                project.run_custom = true;
                project.run_command = old.run_command.clone();
            }
            if *old != project {
                self.projects[pos] = project;
            }
        } else {
            self.projects.push(project);
        }
        if !was_active {
            self.record_location();
            self.active = canonical;
            self.view = "overview".into();
            self.selection = Selection::default();
            self.source_line = 0;
            self.search = String::new();
        } else {
            self.active = canonical;
            // Refreshing the open project keeps the current aspect view and any selection that still exists.
            let p = self.project(&self.active).cloned().unwrap_or_default();
            if !selection_valid(&p, &self.selection) {
                self.selection = Selection::default();
            }
        }
        let p = self.project(&self.active).cloned().unwrap_or_default();
        let verb = if existing.is_some() && was_active { "Refreshed" } else { "Loaded" };
        self.notice = format!(
            "{verb} {name} — {} entities, {} beans, {} endpoints{}",
            p.stats.entities,
            p.stats.beans,
            p.stats.endpoints,
            if limited { format!(" · only the first {} files were read", analyzer::MAX_FILES) } else { String::new() }
        );
    }

    /// Called after an edit wrote (or refused to write) source files, with the folder read again.
    #[redact]
    pub fn rescanned(&mut self, project_id: String, outcome: ScanOutcome, msg: String) {
        let (active, shown, busy) = (self.active.clone(), self.notice.clone(), self.busy);
        if outcome.error.is_empty() && self.projects.iter().any(|p| p.id == project_id) {
            // Another project's selection is not this one's to check.
            let other = (active != project_id).then(|| (self.selection.clone(), self.source_line));
            self.active = project_id.clone();
            self.scanned(project_id, outcome.path.clone(), outcome);
            self.active = active;
            self.busy = busy;
            if let Some((selection, line)) = other {
                self.selection = selection;
                self.source_line = line;
            }
        }
        self.notice = if msg.is_empty() { shown } else { msg };
    }

    /// Change the command that starts a local project; an empty one goes back to the detected command.
    pub fn set_run_command(&mut self, project_id: String, command: String) -> aio::Result {
        let command = command.trim().to_string();
        let Some(p) = self.project_mut(&project_id) else { reject!("project not found") };
        ensure!(p.source == "disk", "Built-in examples cannot be run");
        ensure!(!command.is_empty(), "Enter a command");
        p.run_custom = true;
        p.run_command = command;
        self.notice = "Run command saved".into();
        Ok(())
    }

    pub fn refresh_project(&mut self, cx: &Cx, project_id: String) -> aio::Result {
        let Some(project) = self.project(&project_id) else { reject!("project not found") };
        ensure!(project.source == "disk", "Built-in examples cannot be refreshed — restore them instead");
        let path = project.path.clone();
        let pname = project.name.clone();
        self.busy = true;
        self.notice = format!("Refreshing {pname}…");
        let pid = project_id.clone();
        let p = path.clone();
        cx.run(
            Effect::new("scan", move |h: Handle<Javis>| async move {
                let outcome = blocking_scan(p.clone()).await;
                _ = h.scanned(pid, p, outcome);
            })
            .timeout(Duration::from_secs(90)),
        );
        Ok(())
    }

    pub fn remove_project(&mut self, project_id: String) -> aio::Result {
        let Some(pos) = self.projects.iter().position(|p| p.id == project_id) else { reject!("project not found") };
        ensure!(self.projects[pos].source == "disk", "Built-in examples stay available — use Restore examples");
        ensure!(
            !(self.run_project == project_id && self.has_active_run()),
            "Stop the running project before removing it"
        );
        self.projects.remove(pos);
        self.nav_back.retain(|l| l.project != project_id);
        self.nav_forward.retain(|l| l.project != project_id);
        if self.run_project == project_id {
            self.run_project = String::new();
            self.run_status = String::new();
        }
        if self.active == project_id {
            self.active = self.projects.first().map(|p| p.id.clone()).unwrap_or_default();
            self.selection = Selection::default();
            self.source_line = 0;
        }
        self.notice = "Removed project from workspace".into();
        Ok(())
    }

    // ------------------------------------------------------------------ editing (model + source patch)

    pub fn rename_entity(&mut self, cx: &Cx, project_id: String, entity_id: String, new_name: String) -> aio::Result {
        let new_name = new_name.trim().to_string();
        ensure!(is_java_ident(&new_name), "Class name must be a valid Java identifier (letters, digits, _, $)");
        let mut sel = self.selection.clone();
        let msg: String;
        {
            let Some(proj) = self.project_mut(&project_id) else { reject!("project not found") };
            let Some(eidx) = proj.entities.iter().position(|e| e.id == entity_id) else { reject!("entity not found") };
            let old = proj.entities[eidx].name.clone();
            ensure!(old != new_name, "Already named {old}");
            ensure!(
                declaring_files(&proj.files, &old) <= 1,
                "Several classes are named {old} — rename this one in your editor"
            );
            let package = proj.entities[eidx].package.clone();
            ensure!(!proj.entities.iter().any(|e| e.name == new_name), "Another entity is already named {new_name}");
            let is_disk = proj.source == "disk";
            ensure!(!is_disk || !proj.beans.iter().any(|b| b.name == new_name), "A bean is already named {new_name}");
            let old_file = proj.entities[eidx].file.clone();
            let new_file = if is_disk && old_file.ends_with(&format!("/{old}.java")) {
                format!("{}/{new_name}.java", old_file.rsplit_once('/').map(|(d, _)| d).unwrap_or(""))
            } else {
                old_file.clone()
            };
            let moving = new_file != old_file;
            ensure!(
                !moving || !proj.files.iter().any(|f| f.path == new_file),
                "A source file already exists at {new_file}"
            );
            // JPA derives an implicit table name from the entity class when @Table has no name.
            let entity_src = proj.files.iter().find(|f| f.path == old_file).map(|f| f.content.clone());
            let old_table = proj.entities[eidx].table.clone();
            let implicit_table_rename = entity_src
                .as_deref()
                .filter(|src| !table_annotation_has_name(src))
                .map(|_| (old_table.clone(), analyzer::implicit_name(&proj.framework, &new_name)))
                .filter(|(old_t, new_t)| old_t != new_t);
            let mut moves: Vec<(String, String)> = Vec::new();
            if moving {
                moves.push((old_file.clone(), new_file.clone()));
            }
            let before = proj.files.clone();
            let mut changes: Vec<(String, String)> = Vec::new();
            if is_disk {
                for f in proj.files.iter_mut() {
                    if f.path.ends_with(".java") || f.path.ends_with(".sql") || f.path.ends_with(".xml") {
                        let mut replaced = f.content.clone();
                        if f.path.ends_with(".java") {
                            if names_project_type(&f.content, &package, &old) {
                                replaced = replace_java_identifier(&replaced, &old, &new_name);
                            }
                        } else if f.path.ends_with(".sql") {
                            if let Some((old_t, new_t)) = &implicit_table_rename {
                                replaced = patch_sql_table(&replaced, old_t, new_t);
                            }
                        } else if f.path.ends_with(".xml") {
                            replaced = replace_word(&replaced, &old, &new_name);
                        }
                        let renamed = moving && f.path == old_file;
                        if renamed {
                            f.path = new_file.clone();
                        }
                        if replaced != f.content {
                            f.content = replaced.clone();
                            sync_file_meta(f);
                            changes.push((f.path.clone(), replaced));
                        } else if renamed {
                            changes.push((f.path.clone(), f.content.clone()));
                        }
                    }
                }
            }
            refresh_stats_loc(proj);
            let e = &mut proj.entities[eidx];
            e.name = new_name.clone();
            e.id = format!("entity:{new_name}");
            if moving {
                e.file = new_file.clone();
            }
            if let Some((old_t, new_t)) = &implicit_table_rename {
                proj.entities[eidx].table = new_t.clone();
                if let Some(t) = proj.tables.iter_mut().find(|t| t.name == *old_t) {
                    t.name = new_t.clone();
                    t.id = format!("table:{new_t}");
                }
                for t in &mut proj.tables {
                    for c in &mut t.columns {
                        if c.fk == *old_t {
                            c.fk = new_t.clone();
                        }
                    }
                }
                if sel.kind == "table" && sel.id == format!("table:{old_t}") {
                    sel.id = format!("table:{new_t}");
                }
                if sel.kind == "column"
                    && let Some(rest) = sel.id.strip_prefix(&format!("table:{old_t}#"))
                {
                    sel.id = format!("table:{new_t}#{rest}");
                }
            }
            let efile_old = old_file.clone();
            for r in &mut proj.relations {
                if r.from == old {
                    r.from = new_name.clone();
                }
                if r.to == old {
                    r.to = new_name.clone();
                }
                r.id = format!("rel:{}:{}:{}", r.from, r.field, r.to);
            }
            for t in &mut proj.tables {
                if t.entity == old {
                    t.entity = new_name.clone();
                }
            }
            for b in &mut proj.beans {
                if b.entity == old {
                    b.entity = new_name.clone();
                }
                if b.name == old {
                    b.name = new_name.clone();
                    b.id = format!("bean:{new_name}");
                }
                if b.file == efile_old {
                    b.file = new_file.clone();
                }
                b.dependencies =
                    b.dependencies.iter().map(|d| if d == &old { new_name.clone() } else { d.clone() }).collect();
            }
            for ep in &mut proj.endpoints {
                if ep.controller == old {
                    ep.controller = new_name.clone();
                    ep.id = format!("endpoint:{}:{}:{}#{}", ep.method, ep.path, ep.controller, ep.handler);
                }
                if ep.file == efile_old {
                    ep.file = new_file.clone();
                }
            }
            for msg in &mut proj.messages {
                if msg.bean == old {
                    msg.bean = new_name.clone();
                }
                if msg.file == efile_old {
                    msg.file = new_file.clone();
                }
                msg.id = replace_word(&msg.id, &old, &new_name);
            }
            for flow in &mut proj.flows {
                for step in &mut flow.steps {
                    if step.label.contains(&old) {
                        step.label = replace_word(&step.label, &old, &new_name);
                    }
                    if step.detail.contains(&old) {
                        step.detail = replace_word(&step.detail, &old, &new_name);
                    }
                    if step.file == efile_old {
                        step.file = new_file.clone();
                    }
                }
                flow.id = replace_word(&flow.id, &old, &new_name);
                flow.trigger = replace_word(&flow.trigger, &old, &new_name);
                flow.description = replace_word(&flow.description, &old, &new_name);
            }
            for issue in &mut proj.issues {
                if issue.target_id.contains(&old) {
                    issue.target_id = replace_word(&issue.target_id, &old, &new_name);
                }
                if issue.detail.contains(&old) {
                    issue.detail = replace_word(&issue.detail, &old, &new_name);
                }
                if issue.title.contains(&old) {
                    issue.title = replace_word(&issue.title, &old, &new_name);
                }
            }
            sync_renamed_type_in_model(proj, &old, &new_name);
            if let Some((old_t, new_t)) = &implicit_table_rename {
                rename_table_in_flows(proj, old_t, new_t);
            }
            if sel.kind == "entity" && sel.id == entity_id {
                sel.id = format!("entity:{new_name}");
            }
            if sel.kind == "field" && sel.id.starts_with(&format!("entity:{old}#")) {
                let rest = sel.id.split_once('#').map(|(_, r)| r.to_string()).unwrap_or_default();
                sel.id = format!("entity:{new_name}#{rest}");
            }
            if sel.kind == "bean" && sel.id == format!("bean:{old}") {
                sel.id = format!("bean:{new_name}");
            }
            if matches!(sel.kind.as_str(), "endpoint" | "flow" | "step" | "message") {
                sel.id = replace_word(&sel.id, &old, &new_name);
            }
            if !changes.is_empty() || !moves.is_empty() {
                let old_c = old.clone();
                let new_c = new_name.clone();
                save_sources(cx, proj, &before, changes, moves, format!("for rename {old_c} → {new_c}"));
                msg = format!("Renamed {old} → {new_name} · writing source…");
            } else {
                msg = format!("Renamed {old} → {new_name} in workspace");
            }
        }
        self.selection = sel;
        self.notice = msg;
        Ok(())
    }

    pub fn rename_field(
        &mut self,
        cx: &Cx,
        project_id: String,
        entity_id: String,
        field_name: String,
        new_name: String,
    ) -> aio::Result {
        let new_name = new_name.trim().to_string();
        ensure!(is_java_ident(&new_name), "Field name must be a valid Java identifier");
        let mut sel = self.selection.clone();
        let msg: String;
        {
            let Some(proj) = self.project_mut(&project_id) else { reject!("project not found") };
            let Some(eidx) = proj.entities.iter().position(|e| e.id == entity_id) else { reject!("entity not found") };
            let entity_name = proj.entities[eidx].name.clone();
            let table_name = proj.entities[eidx].table.clone();
            let sql_tables = tables_of(proj, eidx);
            let efile = proj.entities[eidx].file.clone();
            let Some(fidx) = proj.entities[eidx].fields.iter().position(|f| f.name == field_name) else {
                reject!("field not found")
            };
            let old = proj.entities[eidx].fields[fidx].name.clone();
            ensure!(old != new_name, "Field is already named {old}");
            ensure!(
                !proj.entities[eidx].fields.iter().any(|f| f.name == new_name),
                "Entity already has a field named {new_name}"
            );
            let old_col = proj.entities[eidx].fields[fidx].column.clone();
            let rel = proj.relations.iter().find(|r| r.from == entity_name && r.field == old).cloned();
            let is_relation = rel.is_some();
            let rel_has_column =
                rel.as_ref().is_some_and(|r| r.kind == "ManyToOne" || (r.kind == "OneToOne" && r.owning));
            let explicit_join = rel.as_ref().is_some_and(|r| !r.join_column.is_empty());
            let framework = proj.framework.clone();
            let implicit = |name: &str| analyzer::implicit_name(&framework, name);
            let new_col = if is_relation {
                if rel_has_column && !explicit_join { format!("{}_id", implicit(&new_name)) } else { old_col.clone() }
            } else if old_col == implicit(&old) {
                implicit(&new_name)
            } else {
                old_col.clone()
            };
            ensure!(
                new_col == old_col
                    || !proj.entities[eidx]
                        .fields
                        .iter()
                        .enumerate()
                        .any(|(i, f)| i != fidx && f.column.eq_ignore_ascii_case(&new_col)),
                "Entity {entity_name} already maps another field to column {new_col}"
            );
            let rename_sql_col =
                if is_relation { rel_has_column && !explicit_join && old_col != new_col } else { old_col != new_col };
            let inverse_fields: Vec<(String, String)> = proj
                .relations
                .iter()
                .filter(|r| r.to == entity_name && r.mapped_by == old)
                .filter_map(|r| {
                    proj.entities.iter().find(|e| e.name == r.from).map(|e| (e.file.clone(), r.field.clone()))
                })
                .collect();
            let is_disk = proj.source == "disk";
            let before = proj.files.clone();
            let mut changes = Vec::new();
            if is_disk {
                for f in proj.files.iter_mut() {
                    let path = f.path.clone();
                    let mut replaced = if f.path == efile {
                        let with_accessors = replace_field_accessors(&f.content, &entity_name, &old, &new_name);
                        let mut replaced = replace_field_identifiers(&with_accessors, &old, &new_name);
                        if !is_relation && old_col == implicit(&old) && new_col != old_col {
                            let quoted_col = format!("\"{new_col}\"");
                            replaced = patch_column_attr(&replaced, &new_name, "name", &quoted_col);
                        }
                        replaced
                    } else if f.path.ends_with(".java") {
                        replace_entity_accessors(&f.content, &entity_name, &old, &new_name)
                    } else if f.path.ends_with(".sql") && rename_sql_col {
                        sql_tables
                            .iter()
                            .fold(f.content.clone(), |sql: String, t| patch_sql_column(&sql, t, &old_col, &new_col))
                    } else {
                        f.content.clone()
                    };
                    for (inv_file, inv_field) in &inverse_fields {
                        if inv_file == &path {
                            replaced = patch_mapped_by_field(&replaced, inv_field, &old, &new_name);
                        }
                    }
                    if replaced != f.content {
                        f.content = replaced.clone();
                        sync_file_meta(f);
                        changes.push((f.path.clone(), replaced));
                    }
                }
            }
            refresh_stats_loc(proj);
            let f = &mut proj.entities[eidx].fields[fidx];
            f.name = new_name.clone();
            f.column = new_col.clone();
            let old_ref = format!("{entity_name}#{old}");
            let new_ref = format!("{entity_name}#{new_name}");
            for issue in &mut proj.issues {
                if issue.detail.contains(&old_ref) {
                    issue.detail = issue.detail.replace(&old_ref, &new_ref);
                }
                if issue.title.contains(&old_ref) {
                    issue.title = issue.title.replace(&old_ref, &new_ref);
                }
            }
            for r in &mut proj.relations {
                if r.from == entity_name && r.field == old {
                    r.field = new_name.clone();
                    r.id = format!("rel:{}:{}:{}", r.from, r.field, r.to);
                }
                if r.to == entity_name && r.mapped_by == old {
                    r.mapped_by = new_name.clone();
                }
            }
            if old_col != new_col {
                for t in &mut proj.tables {
                    if t.name == table_name
                        && let Some(c) = t.columns.iter_mut().find(|c| c.name == old_col)
                    {
                        c.name = new_col.clone();
                    }
                }
            }
            if sel.kind == "field" && sel.id == format!("{entity_id}#{old}") {
                sel.id = format!("{entity_id}#{new_name}");
            }
            if sel.kind == "column" && sel.id == format!("table:{table_name}#{old_col}") {
                sel.id = format!("table:{table_name}#{new_col}");
            }
            if !changes.is_empty() {
                let new_c = new_name.clone();
                save_sources(cx, proj, &before, changes, Vec::new(), format!("field renamed to {new_c}"));
                msg = format!("Renamed field {old} → {new_name} · writing source…");
            } else {
                msg = format!("Renamed field {old} → {new_name} in workspace");
            }
        }
        self.selection = sel;
        self.notice = msg;
        Ok(())
    }

    pub fn set_table_name(&mut self, cx: &Cx, project_id: String, entity_id: String, new_table: String) -> aio::Result {
        let new_table = new_table.trim().to_string();
        ensure!(is_sql_ident(&new_table), "Table name must be a valid SQL identifier (letters, digits, _)");
        let msg: String;
        {
            let Some(proj) = self.project_mut(&project_id) else { reject!("project not found") };
            let Some(eidx) = proj.entities.iter().position(|e| e.id == entity_id) else { reject!("entity not found") };
            let efile = proj.entities[eidx].file.clone();
            let old_table = proj.entities[eidx].table.clone();
            let ename = proj.entities[eidx].name.clone();
            ensure!(analyzer::is_persistent(&proj.entities[eidx]), "{ename} has no table of its own");
            ensure!(old_table != new_table, "Table is already named {old_table}");
            ensure!(
                !proj.tables.iter().any(|t| t.name == new_table && t.entity != ename),
                "Another table is already named {new_table}"
            );
            let is_disk = proj.source == "disk";
            let before = proj.files.clone();
            let mut changes = Vec::new();
            if is_disk {
                for f in proj.files.iter_mut() {
                    let replaced = if f.path == efile {
                        patch_table_name(&f.content, &new_table)
                    } else if f.path.ends_with(".sql") {
                        patch_sql_table(&f.content, &old_table, &new_table)
                    } else {
                        f.content.clone()
                    };
                    if replaced != f.content {
                        f.content = replaced.clone();
                        sync_file_meta(f);
                        changes.push((f.path.clone(), replaced));
                    }
                }
            }
            refresh_stats_loc(proj);
            proj.entities[eidx].table = new_table.clone();
            if let Some(t) = proj.tables.iter_mut().find(|t| t.name == old_table) {
                t.name = new_table.clone();
                t.id = format!("table:{new_table}");
            }
            for t in &mut proj.tables {
                for c in &mut t.columns {
                    if c.fk == old_table {
                        c.fk = new_table.clone();
                    }
                }
            }
            rename_table_in_flows(proj, &old_table, &new_table);
            if !changes.is_empty() {
                let new_c = new_table.clone();
                save_sources(cx, proj, &before, changes, Vec::new(), format!("table renamed to {new_c}"));
                msg = format!("Renamed table {old_table} → {new_table} · writing source…");
            } else {
                msg = format!("Renamed table {old_table} → {new_table} in workspace");
            }
        }
        self.selection = Selection { kind: "entity".into(), id: entity_id };
        self.notice = msg;
        Ok(())
    }

    pub fn set_column_name(
        &mut self,
        cx: &Cx,
        project_id: String,
        entity_id: String,
        field_name: String,
        new_column: String,
    ) -> aio::Result {
        let new_column = new_column.trim().to_string();
        ensure!(is_sql_ident(&new_column), "Column name must be a valid SQL identifier");
        let mut sel = self.selection.clone();
        let msg: String;
        {
            let Some(proj) = self.project_mut(&project_id) else { reject!("project not found") };
            let Some(eidx) = proj.entities.iter().position(|e| e.id == entity_id) else { reject!("entity not found") };
            let entity_name = proj.entities[eidx].name.clone();
            let efile = proj.entities[eidx].file.clone();
            let table_name = proj.entities[eidx].table.clone();
            let sql_tables = tables_of(proj, eidx);
            let Some(fidx) = proj.entities[eidx].fields.iter().position(|f| f.name == field_name) else {
                reject!("field not found")
            };
            let old_col = proj.entities[eidx].fields[fidx].column.clone();
            ensure!(old_col != new_column, "Column is already named {old_col}");
            ensure!(
                !proj.entities[eidx].fields[fidx].on_getter,
                "{field_name} is mapped on its getter — edit it there"
            );
            if let Some(t) = proj.tables.iter().find(|t| t.name == table_name) {
                ensure!(
                    !t.columns.iter().any(|c| c.name != old_col && c.name.eq_ignore_ascii_case(&new_column)),
                    "Table {table_name} already has a column named {new_column}"
                );
            }
            let rel = proj.relations.iter().find(|r| r.from == entity_name && r.field == field_name).cloned();
            let rel_has_column =
                rel.as_ref().is_some_and(|r| r.kind == "ManyToOne" || (r.kind == "OneToOne" && r.owning));
            if rel.is_some() && !rel_has_column {
                reject!("Relation {field_name} has no column on {table_name} — rename the owning side instead");
            }
            let is_disk = proj.source == "disk";
            let before = proj.files.clone();
            let mut changes = Vec::new();
            let quoted_new = format!("\"{new_column}\"");
            let ann_name = if rel.is_some() { "JoinColumn" } else { "Column" };
            if is_disk {
                for f in proj.files.iter_mut() {
                    let replaced = if f.path == efile {
                        patch_annotation_attr(&f.content, &field_name, ann_name, "name", &quoted_new)
                    } else if f.path.ends_with(".sql") {
                        sql_tables
                            .iter()
                            .fold(f.content.clone(), |sql: String, t| patch_sql_column(&sql, t, &old_col, &new_column))
                    } else {
                        f.content.clone()
                    };
                    if replaced != f.content {
                        f.content = replaced.clone();
                        sync_file_meta(f);
                        changes.push((f.path.clone(), replaced));
                    }
                }
            }
            refresh_stats_loc(proj);
            proj.entities[eidx].fields[fidx].column = new_column.clone();
            if let Some(r) = proj.relations.iter_mut().find(|r| r.from == entity_name && r.field == field_name) {
                r.join_column = new_column.clone();
            }
            if let Some(t) = proj.tables.iter_mut().find(|t| t.name == table_name)
                && let Some(c) = t.columns.iter_mut().find(|c| c.name == old_col)
            {
                c.name = new_column.clone();
            }
            let old_col_sel = format!("table:{table_name}#{old_col}");
            let new_col_sel = format!("table:{table_name}#{new_column}");
            if sel.kind == "column" && sel.id == old_col_sel {
                sel.id = new_col_sel;
            }
            if !changes.is_empty() {
                let new_c = new_column.clone();
                save_sources(cx, proj, &before, changes, Vec::new(), format!("column renamed to {new_c}"));
                msg = format!("Renamed column {old_col} → {new_column} · writing source…");
            } else {
                msg = format!("Renamed column {old_col} → {new_column} in workspace");
            }
        }
        self.selection = sel;
        self.notice = msg;
        Ok(())
    }

    pub fn set_field_prop(
        &mut self,
        cx: &Cx,
        project_id: String,
        entity_id: String,
        field_name: String,
        prop: String,
        value: String,
    ) -> aio::Result {
        let msg: String;
        {
            let Some(proj) = self.project_mut(&project_id) else { reject!("project not found") };
            let Some(eidx) = proj.entities.iter().position(|e| e.id == entity_id) else { reject!("entity not found") };
            let efile = proj.entities[eidx].file.clone();
            let table_name = proj.entities[eidx].table.clone();
            let Some(fidx) = proj.entities[eidx].fields.iter().position(|f| f.name == field_name) else {
                reject!("field not found")
            };
            let old_col = proj.entities[eidx].fields[fidx].column.clone();
            let entity_name = proj.entities[eidx].name.clone();
            let rel = proj.relations.iter().find(|r| r.from == entity_name && r.field == field_name).cloned();
            let rel_has_column =
                rel.as_ref().is_some_and(|r| r.kind == "ManyToOne" || (r.kind == "OneToOne" && r.owning));
            match prop.as_str() {
                "nullable" | "unique" if rel.is_some() && !rel_has_column => {
                    reject!("Relation {field_name} is mapped by the owning side — edit constraints there")
                }
                "generated" if rel.is_some() => {
                    reject!("Generated values apply to scalar fields, not relations")
                }
                "nullable" | "unique" | "generated" => {}
                other => reject!("Unknown field property {other}"),
            }
            ensure!(
                !proj.entities[eidx].fields[fidx].on_getter,
                "{field_name} is mapped on its getter — edit it there"
            );
            let flag = value == "true";
            match prop.as_str() {
                "nullable" => proj.entities[eidx].fields[fidx].nullable = flag,
                "unique" => proj.entities[eidx].fields[fidx].unique = flag,
                "generated" => {
                    let field = &mut proj.entities[eidx].fields[fidx];
                    field.generated = flag;
                    if flag {
                        if !field.annotations.iter().any(|a| a == "@GeneratedValue") {
                            field.annotations.push("@GeneratedValue".into());
                        }
                    } else {
                        field.annotations.retain(|a| a != "@GeneratedValue");
                    }
                }
                other => reject!("Unknown field property {other}"),
            }
            if let Some(t) = proj.tables.iter_mut().find(|t| t.name == table_name)
                && let Some(c) = t.columns.iter_mut().find(|c| c.name == old_col)
            {
                match prop.as_str() {
                    "nullable" => c.nullable = flag,
                    "unique" => c.unique = flag,
                    _ => {}
                }
            }
            let before = proj.files.clone();
            let mut changes = Vec::new();
            if proj.source == "disk" {
                let val = if flag { "true" } else { "false" };
                let ann_name = if rel.is_some() { "JoinColumn" } else { "Column" };
                for f in proj.files.iter_mut() {
                    if f.path != efile {
                        continue;
                    }
                    let replaced = match prop.as_str() {
                        "nullable" | "unique" => patch_annotation_attr(&f.content, &field_name, ann_name, &prop, val),
                        "generated" => patch_generated_attr(&f.content, &field_name, flag),
                        _ => f.content.clone(),
                    };
                    if replaced != f.content {
                        f.content = replaced.clone();
                        sync_file_meta(f);
                        changes.push((f.path.clone(), replaced));
                    }
                }
            }
            refresh_stats_loc(proj);
            if changes.is_empty() {
                msg = format!("{field_name}.{prop} = {value} in workspace");
            } else {
                let fname = field_name.clone();
                let prop_c = prop.clone();
                save_sources(cx, proj, &before, changes, Vec::new(), format!("{fname}.{prop_c} updated"));
                msg = format!("{field_name}.{prop} = {value} · writing source…");
            }
        }
        self.notice = msg;
        Ok(())
    }

    /// Change an endpoint's route path, keeping endpoints, flows, issues, selection and disk source in sync.
    pub fn rename_endpoint(
        &mut self,
        cx: &Cx,
        project_id: String,
        endpoint_id: String,
        new_path: String,
    ) -> aio::Result {
        let new_path = new_path.trim().to_string();
        ensure!(is_route_path(&new_path), "Route path must start with / and contain no spaces");
        let mut sel = self.selection.clone();
        let msg: String;
        {
            let Some(proj) = self.project_mut(&project_id) else { reject!("project not found") };
            let Some(eidx) = proj.endpoints.iter().position(|e| e.id == endpoint_id) else {
                reject!("endpoint not found")
            };
            let ep = proj.endpoints[eidx].clone();
            ensure!(ep.path != new_path, "Endpoint already uses {}", ep.path);
            ensure!(
                !proj.endpoints.iter().any(|e| e.id != endpoint_id && e.method == ep.method && e.path == new_path),
                "Another {} endpoint already uses {}",
                ep.method,
                new_path
            );
            let before = proj.files.clone();
            let mut changes = Vec::new();
            if proj.source == "disk" {
                let mut patched_file = false;
                for f in proj.files.iter_mut() {
                    if f.path == ep.file {
                        let Some(replaced) = patch_endpoint_path(&f.content, &ep.handler, &ep.path, &new_path) else {
                            reject!(
                                "Could not safely patch the route annotation for {} — keep the new path under the controller base path",
                                ep.handler
                            );
                        };
                        if replaced == f.content {
                            reject!("Could not locate a route annotation to patch for {}", ep.handler);
                        }
                        f.content = replaced.clone();
                        sync_file_meta(f);
                        changes.push((f.path.clone(), replaced));
                        patched_file = true;
                    }
                }
                ensure!(patched_file, "Endpoint source file {} was not found", ep.file);
            }
            refresh_stats_loc(proj);
            let new_id = format!("endpoint:{}:{}:{}#{}", ep.method, new_path, ep.controller, ep.handler);
            let old_flow_id = format!("flow:{}", ep.id);
            let new_flow_id = format!("flow:{}", new_id);
            let description = format!("{} — handles {} {}", ep.handler, ep.method, new_path);
            let e = &mut proj.endpoints[eidx];
            e.path = new_path.clone();
            e.id = new_id.clone();
            e.description = description.clone();
            for flow in &mut proj.flows {
                if flow.id == old_flow_id {
                    flow.id = new_flow_id.clone();
                    flow.name = format!("{} {}", ep.method, new_path);
                    flow.description = description.clone();
                    if let Some(first) = flow.steps.first_mut()
                        && first.kind == "client"
                    {
                        first.label = format!("{} {}", ep.method, new_path);
                    }
                }
            }
            for issue in &mut proj.issues {
                if issue.target_id == endpoint_id {
                    issue.target_id = new_id.clone();
                }
            }
            refresh_duplicate_endpoint_issues(proj);
            if sel.kind == "endpoint" && sel.id == endpoint_id {
                sel.id = new_id.clone();
            }
            if sel.kind == "flow" && sel.id == old_flow_id {
                sel.id = new_flow_id.clone();
            }
            if sel.kind == "step"
                && let Some((fid, rest)) = sel.id.split_once('#')
                && fid == old_flow_id
            {
                sel.id = format!("{new_flow_id}#{rest}");
            }
            if !changes.is_empty() {
                let new_c = new_path.clone();
                save_sources(cx, proj, &before, changes, Vec::new(), format!("endpoint path set to {new_c}"));
                msg = format!("Renamed endpoint {} → {} · writing source…", ep.path, new_path);
            } else {
                msg = format!("Renamed endpoint {} → {} in workspace", ep.path, new_path);
            }
        }
        self.selection = sel;
        self.notice = msg;
        Ok(())
    }

    pub fn rename_bean(&mut self, cx: &Cx, project_id: String, bean_id: String, new_name: String) -> aio::Result {
        let new_name = new_name.trim().to_string();
        ensure!(is_java_ident(&new_name), "Class name must be a valid Java identifier");
        let mut sel = self.selection.clone();
        let msg: String;
        {
            let Some(proj) = self.project_mut(&project_id) else { reject!("project not found") };
            let Some(bidx) = proj.beans.iter().position(|b| b.id == bean_id) else { reject!("bean not found") };
            let old = proj.beans[bidx].name.clone();
            ensure!(old != new_name, "Already named {old}");
            ensure!(
                declaring_files(&proj.files, &old) <= 1,
                "Several classes are named {old} — rename this one in your editor"
            );
            let package = proj.beans[bidx].package.clone();
            ensure!(!proj.beans.iter().any(|b| b.name == new_name), "Another bean is already named {new_name}");
            let is_disk = proj.source == "disk";
            ensure!(
                !is_disk || !proj.entities.iter().any(|e| e.name == new_name),
                "An entity is already named {new_name}"
            );
            let old_file = proj.beans[bidx].file.clone();
            let new_file = if is_disk && old_file.ends_with(&format!("/{old}.java")) {
                format!("{}/{new_name}.java", old_file.rsplit_once('/').map(|(d, _)| d).unwrap_or(""))
            } else {
                old_file.clone()
            };
            let moving = new_file != old_file;
            ensure!(
                !moving || !proj.files.iter().any(|f| f.path == new_file),
                "A source file already exists at {new_file}"
            );
            let mut moves: Vec<(String, String)> = Vec::new();
            if moving {
                moves.push((old_file.clone(), new_file.clone()));
            }
            let before = proj.files.clone();
            let mut changes = Vec::new();
            if is_disk {
                for f in proj.files.iter_mut() {
                    if f.path.ends_with(".java") || f.path.ends_with(".xml") {
                        let replaced = if f.path.ends_with(".java") {
                            if names_project_type(&f.content, &package, &old) {
                                replace_java_identifier(&f.content, &old, &new_name)
                            } else {
                                f.content.clone()
                            }
                        } else {
                            replace_word(&f.content, &old, &new_name)
                        };
                        let renamed = moving && f.path == old_file;
                        if renamed {
                            f.path = new_file.clone();
                        }
                        if replaced != f.content {
                            f.content = replaced.clone();
                            sync_file_meta(f);
                            changes.push((f.path.clone(), replaced));
                        } else if renamed {
                            changes.push((f.path.clone(), f.content.clone()));
                        }
                    }
                }
            }
            refresh_stats_loc(proj);
            proj.beans[bidx].name = new_name.clone();
            proj.beans[bidx].id = format!("bean:{new_name}");
            if moving {
                proj.beans[bidx].file = new_file.clone();
            }
            let old_file_c = old_file.clone();
            for b in &mut proj.beans {
                for dep in &mut b.dependencies {
                    if dep == &old {
                        *dep = new_name.clone();
                    }
                }
                if b.file == old_file_c {
                    b.file = new_file.clone();
                }
            }
            for ep in &mut proj.endpoints {
                if ep.controller == old {
                    ep.controller = new_name.clone();
                    ep.id = format!("endpoint:{}:{}:{}#{}", ep.method, ep.path, ep.controller, ep.handler);
                }
                if ep.file == old_file_c {
                    ep.file = new_file.clone();
                }
            }
            for msg in &mut proj.messages {
                if msg.bean == old {
                    msg.bean = new_name.clone();
                }
                if msg.file == old_file_c {
                    msg.file = new_file.clone();
                }
                msg.id = replace_word(&msg.id, &old, &new_name);
            }
            for flow in &mut proj.flows {
                for step in &mut flow.steps {
                    if step.label.contains(&old) {
                        step.label = replace_word(&step.label, &old, &new_name);
                    }
                    if step.detail.contains(&old) {
                        step.detail = replace_word(&step.detail, &old, &new_name);
                    }
                    if step.file == old_file_c {
                        step.file = new_file.clone();
                    }
                }
                flow.trigger = replace_word(&flow.trigger, &old, &new_name);
                flow.id = replace_word(&flow.id, &old, &new_name);
            }
            for issue in &mut proj.issues {
                if issue.target_id.contains(&old) {
                    issue.target_id = replace_word(&issue.target_id, &old, &new_name);
                }
                if issue.detail.contains(&old) {
                    issue.detail = replace_word(&issue.detail, &old, &new_name);
                }
                if issue.title.contains(&old) {
                    issue.title = replace_word(&issue.title, &old, &new_name);
                }
            }
            sync_renamed_type_in_model(proj, &old, &new_name);
            if sel.kind == "bean" && sel.id == bean_id {
                sel.id = format!("bean:{new_name}");
            }
            if matches!(sel.kind.as_str(), "flow" | "step" | "endpoint" | "message") {
                sel.id = replace_word(&sel.id, &old, &new_name);
            }
            if !changes.is_empty() || !moves.is_empty() {
                let new_c = new_name.clone();
                save_sources(cx, proj, &before, changes, moves, format!("renamed bean to {new_c}"));
                msg = format!("Renamed bean {old} → {new_name} · writing source…");
            } else {
                msg = format!("Renamed bean {old} → {new_name} in workspace");
            }
        }
        self.selection = sel;
        self.notice = msg;
        Ok(())
    }

    pub fn update_config(&mut self, cx: &Cx, project_id: String, item_id: String, new_value: String) -> aio::Result {
        let msg: String;
        {
            let Some(proj) = self.project_mut(&project_id) else { reject!("project not found") };
            let Some(cidx) = proj.configs.iter().position(|c| c.id == item_id) else {
                reject!("config item not found")
            };
            let key = proj.configs[cidx].key.clone();
            let file = proj.configs[cidx].file.clone();
            let new_value = new_value.trim().to_string();
            ensure!(!new_value.is_empty(), "Value cannot be empty");
            ensure!(!new_value.contains(['\n', '\r']), "Value must be a single line");
            ensure!(
                proj.source != "disk"
                    || (!key.contains('[')
                        && proj.configs.iter().filter(|c| c.key == key && c.file == file).count() == 1),
                "{key} is a list item or appears more than once in {file} — edit it in the file"
            );
            let category = proj.configs[cidx].category.clone();
            proj.configs[cidx].value = new_value.clone();
            let key_lower = key.to_ascii_lowercase();
            if category == "datasource" && (key_lower.contains("url") || key_lower.contains("jndi")) {
                proj.db_url = new_value.clone();
            }
            if category == "datasource" || key_lower.contains("dialect") || key_lower.contains("database-platform") {
                let (db, _) = analyzer::detect_database(&proj.configs);
                if !db.is_empty() && db != proj.database {
                    let old_db = proj.database.clone();
                    proj.database = db.clone();
                    let mut seen_new = false;
                    proj.tags.retain(|t| {
                        if t == &old_db {
                            return false;
                        }
                        if t == &db {
                            if seen_new {
                                return false;
                            }
                            seen_new = true;
                        }
                        true
                    });
                    if !seen_new {
                        proj.tags.push(db);
                    }
                }
            }
            if key.eq_ignore_ascii_case("server.port") || key.eq_ignore_ascii_case("quarkus.http.port") {
                proj.server_port = new_value.clone();
            }
            let is_disk = proj.source == "disk";
            let before = proj.files.clone();
            let mut changes = Vec::new();
            if is_disk {
                for f in proj.files.iter_mut() {
                    if f.path == file {
                        let replaced = patch_config_value(&f.content, &key, &new_value);
                        if replaced != f.content {
                            f.content = replaced.clone();
                            sync_file_meta(f);
                            changes.push((f.path.clone(), replaced));
                        }
                    }
                }
            }
            refresh_stats_loc(proj);
            if !changes.is_empty() {
                let key_c = key.clone();
                save_sources(cx, proj, &before, changes, Vec::new(), format!("config {key_c} updated"));
                msg = format!("Updated {key} · writing source…");
            } else {
                msg = format!("Updated {key} in workspace");
            }
        }
        self.notice = msg;
        Ok(())
    }

    pub fn open_endpoint_flow(&mut self, endpoint_id: String) -> aio::Result {
        let want = format!("flow:{endpoint_id}");
        let found = self.project(&self.active).and_then(|proj| {
            proj.flows.iter().find(|f| f.id == want || f.id.ends_with(&endpoint_id)).map(|f| f.id.clone())
        });
        let Some(id) = found else { reject!("No flow found for this endpoint") };
        self.navigate("flows".into(), "flow".into(), id, 0);
        Ok(())
    }

    pub fn open_source(&mut self, path: String) {
        self.navigate("source".into(), "file".into(), path, 0);
    }

    /// Open a source file in the code viewer, highlighting and scrolling to `line` (1-based).
    pub fn open_source_at(&mut self, path: String, line: u32) {
        self.navigate("source".into(), "file".into(), path, line);
    }

    pub fn jump_issue(&mut self, issue_id: String) {
        let target = self.project(&self.active).and_then(|proj| {
            proj.issues.iter().find(|i| i.id == issue_id).map(|i| (i.target_kind.clone(), i.target_id.clone()))
        });
        let Some((kind, id)) = target else { return };
        let view = match kind.as_str() {
            "entity" => "entities",
            "bean" => "beans",
            "endpoint" => "endpoints",
            "table" => "er",
            "message" => "messaging",
            "config" => "config",
            _ => "overview",
        };
        self.navigate(view.into(), kind, id, 0);
    }

    // ------------------------------------------------------------------ run + monitor (local projects only)

    pub fn run_project(&mut self, cx: &Cx, project_id: String) -> aio::Result {
        let Some(project) = self.project(&project_id) else { reject!("project not found") };
        ensure!(
            project.source == "disk",
            "Built-in examples are embedded snapshots — scan a local project folder to run it"
        );
        ensure!(
            !project.run_command.is_empty(),
            "No build file was found to start this project with — enter a run command first"
        );
        ensure!(
            !self.has_active_run(),
            "A command is already running for this session — stop it, read the log or wait"
        );
        let cwd = project.path.clone();
        let command = project.run_command.clone();
        let log_path = run_log_path(&project.id);
        self.run_project = project_id.clone();
        self.run_status = format!("starting · {command}");
        self.notice = format!("Launching: {command}");
        let pid = project_id.clone();
        cx.run(
            Effect::new("run_project", move |h: Handle<Javis>| async move {
                let result = blocking_run(cwd, command, log_path).await;
                match result {
                    Ok(status) => _ = h.run_started(pid, status),
                    Err(e) => _ = h.run_started(pid, format!("failed · {e}")),
                }
            })
            .timeout(Duration::from_secs(30)),
        );
        Ok(())
    }

    pub fn run_started(&mut self, project_id: String, status: String) {
        self.run_project = project_id;
        self.run_status = status.clone();
        self.notice = format!("Run: {status}");
    }

    /// Stop the process group launched for a local project (SIGTERM, then SIGKILL after a grace period).
    pub fn stop_project(&mut self, cx: &Cx, project_id: String) -> aio::Result {
        let Some(project) = self.project(&project_id) else { reject!("project not found") };
        ensure!(project.source == "disk", "Built-in examples are not running");
        ensure!(
            self.run_project == project_id,
            "The active run belongs to another project — open that project to stop it"
        );
        ensure!(!self.run_status.starts_with("starting"), "Command is still starting — wait a moment");
        let Some(pid) = parse_run_pid(&self.run_status) else {
            reject!("No running process is recorded for this project")
        };
        let cwd = project.path.clone();
        self.run_status = format!("stopping · pid {pid}");
        self.notice = format!("Stopping pid {pid}…");
        let p = project_id.clone();
        cx.run(
            Effect::new("stop_project", move |h: Handle<Javis>| async move {
                match blocking_stop(cwd, pid).await {
                    Ok(status) => _ = h.run_stopped(p, status),
                    Err(e) => _ = h.run_stopped(p, format!("failed · {e}")),
                }
            })
            .timeout(Duration::from_secs(20)),
        );
        Ok(())
    }

    pub fn run_stopped(&mut self, project_id: String, status: String) {
        self.run_project = project_id;
        self.run_status = status.clone();
        self.notice = format!("Run: {status}");
    }

    /// Check whether the project's configured server port accepts local TCP connections.
    pub fn check_health(&mut self, cx: &Cx, project_id: String) -> aio::Result {
        let Some(project) = self.project(&project_id) else { reject!("project not found") };
        ensure!(
            project.source == "disk",
            "Built-in examples are embedded snapshots — scan a local folder to check health"
        );
        let port_text = project.server_port.trim().to_string();
        let Ok(port) = port_text.parse::<u16>() else {
            reject!("No server port configured — set server.port in configuration")
        };
        ensure!(port > 0, "No server port configured — set server.port in configuration");
        self.notice = format!("Checking health on localhost:{port}…");
        let p = project_id.clone();
        cx.run(
            Effect::new("check_health", move |h: Handle<Javis>| async move {
                let result = blocking_health(port).await;
                _ = h.health_checked(p, result);
            })
            .timeout(Duration::from_secs(10)),
        );
        Ok(())
    }

    pub fn health_checked(&mut self, project_id: String, result: String) {
        self.notice = format!("Health: {result}");
        if self.run_project == project_id
            && let Some(pid) = parse_run_pid(&self.run_status)
        {
            self.run_status = format!("running · pid {pid} · {result}");
        }
    }

    pub fn clear_run(&mut self) {
        self.run_project = String::new();
        self.run_status = String::new();
    }
}

aio::client!(Javis, javis);

#[component]
pub fn App() -> View {
    use_live();
    let projects = part(|s| &s.projects);
    once(move || {
        if projects.with(|ps| ps.is_empty()) {
            act!(boot());
        } else {
            act!(resume());
        }
    });
    rsx! {
        aio::kit::GlobalKeys {
            style { {aio::use_css!("assets/style.css")} }
            aio::kit::ToastHost {}
            ui::Shell {}
        }
    }
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn web() {
    let id = option_env!("AIORT_APP_ID").unwrap_or(env!("CARGO_PKG_NAME"));
    _ = SOURCE.set(aio::Source::Local(aio::Handle::saved(id)));
    aio::web::launch(App);
}

#[cfg(test)]
mod tests {
    use super::*;
    use aio::testing::TestCells;

    fn seeded() -> (TestCells, Handle<Javis>) {
        let mut t = TestCells::new();
        let h = t.cell::<Javis>();
        h.boot().unwrap();
        (t, h)
    }

    #[test]
    fn boot_loads_ten_examples() {
        let (_t, h) = seeded();
        assert_eq!(h.state().projects.len(), 10);
        assert_eq!(h.state().projects.iter().filter(|p| p.source == "builtin").count(), 10);
        assert!(!h.state().active.is_empty());
        assert_eq!(h.state().view, "overview");
        for p in h.state().projects.iter() {
            assert!(p.stats.entities >= 4, "{}", p.name);
            assert!(p.stats.endpoints >= 3, "{}", p.name);
        }
    }

    #[test]
    fn resume_clears_transient_notice_and_run_status() {
        let (_t, h) = seeded();
        let pid = h.state().active.clone();
        h.set_active(pid.clone()).unwrap();
        assert!(h.state().notice.starts_with("Opened"));
        h.run_started(pid, "running · demo".into()).unwrap();
        assert!(!h.state().run_status.is_empty());
        assert!(!h.state().run_project.is_empty());
        h.resume().unwrap();
        assert!(!h.state().busy);
        assert!(h.state().run_project.is_empty());
        assert!(h.state().run_status.is_empty());
        h.run_started(h.state().active.clone(), "running · pid 4242 · log x".into()).unwrap();
        h.resume().unwrap();
        assert_eq!(h.state().run_status, "running · pid 4242 · log x", "a started command survives a restart");
        h.clear_run().unwrap();
        h.resume().unwrap();
        assert_eq!(h.state().notice, "Reopened Core Banking Ledger — 10 projects ready");
    }

    #[test]
    fn switching_projects_keeps_run_owner() {
        let (_t, h) = seeded();
        let st = h.state();
        let first = st.projects[0].id.clone();
        let second = st.projects[1].id.clone();
        assert_eq!(first, st.active);
        h.run_started(first.clone(), "running · pid 4242 · log /tmp/x".into()).unwrap();
        h.set_active(second.clone()).unwrap();
        assert_eq!(h.state().run_project, first);
        assert!(h.state().run_status.starts_with("running · pid 4242"));
        assert!(h.stop_project(second.clone()).is_err(), "another project cannot stop this run");
        h.set_active(first.clone()).unwrap();
        assert_eq!(h.state().run_project, first);
        h.run_stopped(first.clone(), "stopped · pid 4242".into()).unwrap();
        assert_eq!(h.state().run_project, first);
        assert!(h.state().run_status.starts_with("stopped"));
        h.clear_run().unwrap();
        assert!(h.state().run_project.is_empty());
        assert!(h.state().run_status.is_empty());
    }

    #[test]
    fn every_example_is_robust() {
        for p in analyzer::all_examples() {
            assert!(p.stats.entities >= 4, "{} has {} entities", p.name, p.stats.entities);
            assert!(p.stats.relations >= 4, "{} has {} relations", p.name, p.stats.relations);
            assert!(p.stats.relations >= p.stats.entities - 1, "{} relations vs entities", p.name);
            assert!(p.stats.endpoints >= 3, "{} endpoints", p.name);
            assert!(p.stats.flows >= p.stats.endpoints, "{} flows", p.name);
            assert!(p.stats.messages >= 2, "{} messages", p.name);
            assert!(p.stats.issues <= 6, "{} issues", p.name);
            assert!(p.files.len() >= 15, "{} files", p.name);
            assert!(!p.main_class.is_empty() || p.framework.starts_with("Jakarta"), "{} main class", p.name);
            for e in &p.entities {
                assert!(e.fields.iter().any(|f| f.is_id), "{}.{} id", p.name, e.name);
                assert!(e.fields.len() >= 3, "{}.{} fields", p.name, e.name);
            }
            for ep in &p.endpoints {
                assert!(ep.path.starts_with('/'), "{}.{} path {}", p.name, ep.controller, ep.path);
            }
            for f in &p.flows {
                assert!(f.steps.len() >= 2, "{} flow {}", p.name, f.name);
            }
        }
    }

    #[test]
    fn rename_entity_updates_model_and_selection() {
        let (_t, h) = seeded();
        let pid = h.state().active.clone();
        let entity = h.state().projects.iter().find(|p| p.id == pid).unwrap().entities[0].clone();
        let old = entity.name.clone();
        h.select("entity".into(), entity.id.clone()).unwrap();
        h.rename_entity(pid.clone(), entity.id.clone(), "RenamedLedger".into()).unwrap();
        let st0 = h.state();
        let p = st0.projects.iter().find(|p| p.id == pid).unwrap();
        assert!(p.entities.iter().any(|e| e.name == "RenamedLedger"));
        assert!(!p.entities.iter().any(|e| e.name == old));
        assert!(p.relations.iter().all(|r| r.from != old && r.to != old));
        assert!(h.state().selection.id.contains("RenamedLedger"));
        // refusals
        let err = h.rename_entity(pid.clone(), entity.id.clone(), "bad name".into()).unwrap_err();
        assert!(format!("{err}").contains("identifier"));
        let err = h.rename_entity(pid.clone(), entity.id.clone(), "class".into()).unwrap_err();
        assert!(format!("{err}").contains("identifier"));
    }

    #[test]
    fn edit_field_table_column_config() {
        let (_t, h) = seeded();
        let pid = h.state().active.clone();
        let p = h.state().projects.iter().find(|p| p.id == pid).unwrap().clone();
        let entity = p.entities[0].clone();
        let field = entity.fields[1].clone();
        h.rename_field(pid.clone(), entity.id.clone(), field.name.clone(), "renamedField".into()).unwrap();
        let state2 = h.state();
        let p2 = state2.projects.iter().find(|p| p.id == pid).unwrap();
        let e2 = p2.entities.iter().find(|e| e.id == entity.id).unwrap();
        let f2 = e2.fields.iter().find(|f| f.name == "renamedField").unwrap();
        assert_eq!(f2.column, "renamed_field");
        h.set_field_prop(pid.clone(), entity.id.clone(), "renamedField".into(), "unique".into(), "true".into())
            .unwrap();
        let state3 = h.state();
        let p3 = state3.projects.iter().find(|p| p.id == pid).unwrap();
        assert!(
            p3.entities
                .iter()
                .find(|e| e.id == entity.id)
                .unwrap()
                .fields
                .iter()
                .any(|f| f.name == "renamedField" && f.unique)
        );
        let old_table = p2.entities.iter().find(|e| e.id == entity.id).unwrap().table.clone();
        let db_label = format!("DB · {old_table}");
        let had_flow_db = p2.flows.iter().any(|f| f.steps.iter().any(|s| s.label == db_label));
        h.set_table_name(pid.clone(), entity.id.clone(), "renamed_table".into()).unwrap();
        {
            let st = h.state();
            let p3 = st.projects.iter().find(|p| p.id == pid).unwrap();
            assert!(p3.tables.iter().any(|t| t.name == "renamed_table"));
            if had_flow_db {
                assert!(
                    !p3.flows.iter().any(|f| f.steps.iter().any(|s| s.label == db_label)),
                    "flow DB label should follow the table rename"
                );
                assert!(p3.flows.iter().any(|f| f.steps.iter().any(|s| s.label == "DB · renamed_table")));
            }
        }
        h.set_column_name(pid.clone(), entity.id.clone(), "renamedField".into(), "renamed_col".into()).unwrap();
        let state4 = h.state();
        let p4 = state4.projects.iter().find(|p| p.id == pid).unwrap();
        assert!(p4.tables.iter().any(|t| t.columns.iter().any(|c| c.name == "renamed_col")));
        let cfg = p4.configs.iter().find(|c| c.category == "server" || c.category == "datasource").unwrap().clone();
        h.update_config(pid.clone(), cfg.id.clone(), "9999".into()).unwrap();
        let state5 = h.state();
        let p5 = state5.projects.iter().find(|p| p.id == pid).unwrap();
        assert!(p5.configs.iter().any(|c| c.key == cfg.key && c.value == "9999"));
        // invalid values refused
        assert!(h.set_table_name(pid.clone(), entity.id.clone(), "bad table".into()).is_err());
        assert!(h.update_config(pid.clone(), cfg.id, "  ".into()).is_err());
    }

    #[test]
    fn rename_endpoint_updates_model_flows_and_selection() {
        let (_t, h) = seeded();
        let pid = h.state().active.clone();
        let p = h.state().projects.iter().find(|p| p.id == pid).unwrap().clone();
        let ep = p.endpoints[0].clone();
        let old_flow_id = format!("flow:{}", ep.id);
        h.select("endpoint".into(), ep.id.clone()).unwrap();
        let new_path = format!("{}/v2", ep.path);
        h.rename_endpoint(pid.clone(), ep.id.clone(), new_path.clone()).unwrap();
        let st = h.state();
        let p2 = st.projects.iter().find(|p| p.id == pid).unwrap();
        let new_id = format!("endpoint:{}:{}:{}#{}", ep.method, new_path, ep.controller, ep.handler);
        assert!(p2.endpoints.iter().any(|e| e.id == new_id && e.path == new_path));
        assert!(!p2.endpoints.iter().any(|e| e.id == ep.id));
        let expected_flow_id = format!("flow:{new_id}");
        assert!(p2.flows.iter().all(|f| f.id != old_flow_id));
        let flow = p2.flows.iter().find(|f| f.id == expected_flow_id).expect("renamed endpoint flow");
        assert_eq!(flow.name, format!("{} {}", ep.method, new_path));
        assert_eq!(flow.steps[0].label, format!("{} {}", ep.method, new_path));
        assert_eq!(st.selection.kind, "endpoint");
        assert_eq!(st.selection.id, new_id);
        assert_eq!(h.open_endpoint_flow(new_id.clone()).unwrap(), ());
        assert_eq!(h.state().selection.id, expected_flow_id);
        // duplicate / invalid / unchanged paths are refused
        assert!(h.rename_endpoint(pid.clone(), new_id.clone(), "bad path".into()).is_err());
        assert!(h.rename_endpoint(pid.clone(), new_id.clone(), new_path.clone()).is_err());
        let other = p2.endpoints.iter().find(|e| e.id != new_id && e.method == ep.method).cloned();
        if let Some(other) = other {
            assert!(h.rename_endpoint(pid.clone(), new_id, other.path.clone()).is_err());
        }
        assert!(h.state().projects.iter().find(|p| p.id == pid).unwrap().endpoints.iter().any(|e| e.path == new_path));
    }

    #[test]
    fn bean_rename_keeps_issue_targets_resolvable() {
        let (_t, h) = seeded();
        let pid = h.state().active.clone();
        let p = h.state().projects.iter().find(|p| p.id == pid).unwrap().clone();
        let issue = p.issues.iter().find(|i| i.target_kind == "bean").cloned().expect("bean-targeted issue");
        let bean = p.beans.iter().find(|b| b.id == issue.target_id).cloned().expect("issue bean");
        let new_name = format!("{}Renamed", bean.name);
        h.rename_bean(pid.clone(), bean.id.clone(), new_name.clone()).unwrap();
        let st = h.state();
        let p2 = st.projects.iter().find(|p| p.id == pid).unwrap();
        let updated = p2.issues.iter().find(|i| i.id == issue.id).unwrap();
        assert_eq!(updated.target_id, format!("bean:{new_name}"));
        assert!(p2.beans.iter().any(|b| b.id == updated.target_id));
        h.jump_issue(updated.id.clone()).unwrap();
        let st2 = h.state();
        assert_eq!(st2.selection.kind, "bean");
        assert_eq!(st2.selection.id, format!("bean:{new_name}"));
    }

    #[test]
    fn bean_rename_preserves_ids_of_names_sharing_a_prefix() {
        let (_t, h) = seeded();
        let pid = h.state().active.clone();
        let p = h.state().projects.iter().find(|p| p.id == pid).unwrap().clone();
        let ctrl = p.beans.iter().find(|b| b.name.ends_with("Controller")).expect("controller bean").clone();
        let prefix = ctrl.name.trim_end_matches("Controller").to_string();
        assert!(!prefix.is_empty());
        let svc = p
            .beans
            .iter()
            .find(|b| b.id != ctrl.id && b.layer == "service" && b.name != prefix && !b.name.contains(&prefix))
            .expect("unrelated service bean")
            .clone();
        let ep = p.endpoints.iter().find(|e| e.controller == ctrl.name).expect("controller endpoint").clone();
        // Rename an unrelated bean to a bare prefix that also starts the controller's name.
        h.rename_bean(pid.clone(), svc.id.clone(), prefix.clone()).unwrap();
        h.open_endpoint_flow(ep.id.clone()).unwrap();
        let before = h.state();
        let pb = before.projects.iter().find(|p| p.id == pid).unwrap().clone();
        let moved = format!("{prefix}Domain");
        assert!(!pb.beans.iter().any(|b| b.name == moved));
        h.rename_bean(pid.clone(), format!("bean:{prefix}"), moved.clone()).unwrap();
        let after = h.state();
        let pa = after.projects.iter().find(|p| p.id == pid).unwrap();
        assert_eq!(after.selection.kind, "flow");
        assert!(pa.flows.iter().any(|f| f.id == after.selection.id), "selection flow id stayed resolvable");
        assert_eq!(
            pa.flows.iter().map(|f| f.id.clone()).collect::<Vec<_>>(),
            pb.flows.iter().map(|f| f.id.clone()).collect::<Vec<_>>(),
            "other flow ids keep their controller prefix"
        );
        assert_eq!(
            pa.endpoints.iter().map(|e| e.id.clone()).collect::<Vec<_>>(),
            pb.endpoints.iter().map(|e| e.id.clone()).collect::<Vec<_>>()
        );
        assert!(pa.beans.iter().any(|b| b.name == moved));
        assert!(pa.beans.iter().all(|b| b.name != prefix));
    }

    #[test]
    fn open_project_flow_and_issue_jump() {
        let (_t, h) = seeded();
        let pid = h.state().active.clone();
        let ep = h.state().projects.iter().find(|p| p.id == pid).unwrap().endpoints[0].clone();
        h.open_endpoint_flow(ep.id.clone()).unwrap();
        assert_eq!(h.state().view, "flows");
        assert_eq!(h.state().selection.kind, "flow");
        assert!(
            h.state()
                .projects
                .iter()
                .find(|p| p.id == pid)
                .unwrap()
                .flows
                .iter()
                .any(|f| f.id == h.state().selection.id)
        );
        h.set_view("overview".into()).unwrap();
        assert_eq!(h.state().selection.kind, "");
    }

    #[test]
    fn scan_local_folder_effect_reads_project_and_edits_write_source() {
        let dir = std::env::temp_dir().join(format!("javis-scan-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("mini-shop");
        std::fs::create_dir_all(root.join("src/main/java/demo")).unwrap();
        std::fs::create_dir_all(root.join("src/main/resources/db")).unwrap();
        std::fs::write(root.join("pom.xml"), r#"<project><artifactId>mini-shop</artifactId><dependencies><dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-web</artifactId></dependency><dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-data-jpa</artifactId></dependency></dependencies></project>"#).unwrap();
        std::fs::write(root.join("src/main/java/demo/Item.java"), "package demo;\nimport jakarta.persistence.*;\n@Entity\n@Table(name = \"item\")\npublic class Item {\n    @Id @GeneratedValue private Long id;\n    @Column(name = \"item_name\", nullable = false) private String itemName;\n}\n").unwrap();
        std::fs::write(
            root.join("src/main/java/demo/ItemService.java"),
            "package demo;\npublic class ItemService {\n    String name(Item item) { return item.getItemName(); }\n    void rename(Item item) { item.setItemName(\"x\"); }\n}\n",
        )
        .unwrap();
        std::fs::write(
            root.join("src/main/resources/db/schema.sql"),
            "CREATE TABLE item (id BIGINT PRIMARY KEY, item_name VARCHAR(120));\n",
        )
        .unwrap();
        std::fs::write(root.join("src/main/java/demo/ItemController.java"), "package demo;\nimport org.springframework.web.bind.annotation.*;\n@RestController\n@RequestMapping(\"/api/items\")\npublic class ItemController {\n    @GetMapping\n    public String list() { return \"ok\"; }\n}\n").unwrap();
        std::fs::write(
            root.join("src/main/resources/application.properties"),
            "server.port=8089\nspring.datasource.url=jdbc:postgresql://localhost/shop\n",
        )
        .unwrap();

        let mut t = TestCells::new();
        let h = t.cell::<Javis>();
        h.boot().unwrap();
        let path = root.to_string_lossy().into_owned();
        h.scan_path(path.clone()).unwrap();
        assert!(h.state().busy);
        t.settle();
        assert!(!h.state().busy, "notice: {}", h.state().notice);
        let p = h.state().projects.iter().find(|p| p.source == "disk").unwrap().clone();
        assert_eq!(p.name, "mini-shop");
        assert_eq!(p.framework, "Spring Boot");
        assert_eq!(p.database, "PostgreSQL");
        assert_eq!(p.server_port, "8089");
        assert_eq!(p.entities.len(), 1);
        assert_eq!(p.endpoints.len(), 1);
        assert_eq!(h.state().active, p.id);

        // edit entity + field + config on disk → effect writes files
        let ent = p.entities[0].clone();
        h.rename_entity(p.id.clone(), ent.id.clone(), "CatalogItem".into()).unwrap();
        t.settle();
        assert!(!root.join("src/main/java/demo/Item.java").exists(), "entity source file should be renamed");
        let entity_java = root.join("src/main/java/demo/CatalogItem.java");
        let java = std::fs::read_to_string(&entity_java).unwrap();
        assert!(java.contains("CatalogItem"));
        h.rename_field(p.id.clone(), "entity:CatalogItem".into(), "itemName".into(), "displayName".into()).unwrap();
        t.settle();
        let java = std::fs::read_to_string(&entity_java).unwrap();
        assert!(java.contains("displayName"));
        assert!(java.contains("@Column(name = \"display_name\""), "java: {java}");
        let service = std::fs::read_to_string(root.join("src/main/java/demo/ItemService.java")).unwrap();
        assert!(
            service.contains("getDisplayName()") && service.contains("setDisplayName("),
            "accessors updated: {service}"
        );
        h.set_field_prop(
            p.id.clone(),
            "entity:CatalogItem".into(),
            "displayName".into(),
            "generated".into(),
            "true".into(),
        )
        .unwrap();
        t.settle();
        let java = std::fs::read_to_string(&entity_java).unwrap();
        assert!(java.contains("    @GeneratedValue\n    @Column(name = \"display_name\""), "generated added: {java}");
        let ent_now = h
            .state()
            .projects
            .iter()
            .find(|x| x.id == p.id)
            .unwrap()
            .entities
            .iter()
            .find(|e| e.id == "entity:CatalogItem")
            .unwrap()
            .clone();
        assert!(
            ent_now
                .fields
                .iter()
                .find(|f| f.name == "displayName")
                .unwrap()
                .annotations
                .iter()
                .any(|a| a == "@GeneratedValue")
        );
        h.set_field_prop(
            p.id.clone(),
            "entity:CatalogItem".into(),
            "displayName".into(),
            "generated".into(),
            "false".into(),
        )
        .unwrap();
        t.settle();
        let java = std::fs::read_to_string(&entity_java).unwrap();
        assert_eq!(java.matches("@GeneratedValue").count(), 1, "only id keeps generated: {java}");
        h.set_field_prop(
            p.id.clone(),
            "entity:CatalogItem".into(),
            "displayName".into(),
            "nullable".into(),
            "false".into(),
        )
        .unwrap();
        t.settle();
        h.set_table_name(p.id.clone(), "entity:CatalogItem".into(), "catalog_item".into()).unwrap();
        t.settle();
        h.set_column_name(p.id.clone(), "entity:CatalogItem".into(), "displayName".into(), "display_code".into())
            .unwrap();
        t.settle();
        let java = std::fs::read_to_string(&entity_java).unwrap();
        assert!(java.contains("@Table(name = \"catalog_item\")"), "java: {java}");
        assert!(java.contains("display_code"), "java: {java}");
        let sql = std::fs::read_to_string(root.join("src/main/resources/db/schema.sql")).unwrap();
        assert!(sql.contains("CREATE TABLE catalog_item"), "sql: {sql}");
        assert!(sql.contains("display_code"), "sql column rename should patch schema.sql: {sql}");
        assert!(!sql.contains("item_name") && !sql.contains("display_name"), "sql: {sql}");
        // endpoint rename patches the controller annotation and keeps flows in sync
        let ep = p.endpoints[0].clone();
        assert_eq!(ep.path, "/api/items");
        assert!(
            h.rename_endpoint(p.id.clone(), ep.id.clone(), "/v2/items".into()).is_err(),
            "paths outside the controller base are refused"
        );
        let ep_now = h.state().projects.iter().find(|x| x.id == p.id).unwrap().endpoints[0].clone();
        assert_eq!(ep_now.path, "/api/items");
        h.rename_endpoint(p.id.clone(), ep.id.clone(), "/api/items/v2".into()).unwrap();
        t.settle();
        let ctrl = std::fs::read_to_string(root.join("src/main/java/demo/ItemController.java")).unwrap();
        assert!(ctrl.contains("@GetMapping(\"/v2\")"), "controller: {ctrl}");
        let cfg = p.configs.iter().find(|c| c.key == "server.port").unwrap().clone();
        h.update_config(p.id.clone(), cfg.id.clone(), "9091".into()).unwrap();
        t.settle();
        assert_eq!(h.state().projects.iter().find(|x| x.id == p.id).unwrap().server_port, "9091");
        let props = std::fs::read_to_string(root.join("src/main/resources/application.properties")).unwrap();
        assert!(
            props.contains("server.port= 9091")
                || props.contains("server.port=9091")
                || props.contains("server.port: 9091"),
            "props: {props}"
        );
        let ds = p.configs.iter().find(|c| c.key == "spring.datasource.url").unwrap().clone();
        h.update_config(p.id.clone(), ds.id.clone(), "jdbc:postgresql://localhost/shop_v2".into()).unwrap();
        t.settle();
        assert_eq!(
            h.state().projects.iter().find(|x| x.id == p.id).unwrap().db_url,
            "jdbc:postgresql://localhost/shop_v2"
        );
        let props = std::fs::read_to_string(root.join("src/main/resources/application.properties")).unwrap();
        assert!(props.contains("jdbc:postgresql://localhost/shop_v2"), "props: {props}");
        assert!(
            h.state().notice.contains("Saved") || h.state().notice.contains("Updated"),
            "notice {}",
            h.state().notice
        );
        // refresh re-reads disk
        h.refresh_project(p.id.clone()).unwrap();
        t.settle();
        let st1 = h.state();
        let refreshed = st1.projects.iter().find(|x| x.id == p.id).unwrap();
        assert_eq!(refreshed.server_port, "9091");
        assert!(
            refreshed.endpoints.iter().any(|e| e.method == "GET" && e.path == "/api/items/v2"),
            "endpoints: {:?}",
            refreshed.endpoints.iter().map(|e| e.path.clone()).collect::<Vec<_>>()
        );
        assert!(!refreshed.endpoints.iter().any(|e| e.path == "/api/items"));
        let refreshed_entity =
            refreshed.entities.iter().find(|e| e.name == "CatalogItem").expect("entity after refresh");
        assert_eq!(refreshed_entity.table, "catalog_item");
        assert_eq!(refreshed_entity.file, "src/main/java/demo/CatalogItem.java");
        assert!(
            refreshed_entity.fields.iter().any(|f| f.name == "displayName" && f.column == "display_code"),
            "fields after refresh: {:?}",
            refreshed_entity.fields
        );
        let catalog = refreshed.tables.iter().find(|t| t.name == "catalog_item").expect("catalog table");
        assert!(catalog.columns.iter().any(|c| c.name == "display_code"), "columns: {:?}", catalog.columns);
        assert!(!catalog.columns.iter().any(|c| c.name == "item_name" || c.name == "display_name"));
        // run rejected for builtin
        let builtin = h.state().projects.iter().find(|x| x.source == "builtin").unwrap().id.clone();
        assert!(h.run_project(builtin.clone()).is_err());
        assert!(h.stop_project(builtin.clone()).is_err());
        assert!(h.check_health(builtin).is_err());
        // health check effect reports the local port state; nothing is running yet so stop is refused
        assert!(h.stop_project(p.id.clone()).is_err());
        h.check_health(p.id.clone()).unwrap();
        t.settle();
        assert!(h.state().notice.starts_with("Health:"), "notice {}", h.state().notice);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ------------------------------------------------------------------ UI (headless real page)

    use aio::testing::TestUi;

    #[test]
    fn ui_boots_and_edits_entity_in_inspector() {
        let mut ui = TestUi::new(App);
        ui.until_contains("projects-panel", "Core Banking Ledger");
        ui.click("nav-entities");
        ui.until_contains("entities-canvas", "Customer");
        ui.click("entity-Customer");
        ui.until_contains("inspector", "Customer");
        ui.until_contains("inspector", "Fields");
        ui.set_value("entity-name-input", "BankCustomer");
        ui.click("rename-entity");
        ui.until_contains("inspector", "BankCustomer");
        let state = HANDLE.read_untracked().state();
        let p = state.projects.iter().find(|p| p.id == state.active).unwrap();
        assert!(p.entities.iter().any(|e| e.name == "BankCustomer"));
        assert!(p.relations.iter().all(|r| r.from != "Customer" && r.to != "Customer"));
        // drill into a field
        ui.click("field-fullName");
        ui.until_contains("inspector", "FIELD");
        ui.until_contains("inspector", "Column constraints");
        ui.set_value("field-name-input", "legalName");
        ui.click("rename-field");
        ui.until_contains("inspector", "legalName");
        // toggle unique
        ui.click("toggle-unique");
        ui.until_contains("inspector", "Unique · on");
        let state = HANDLE.read_untracked().state();
        let p = state.projects.iter().find(|p| p.id == state.active).unwrap();
        assert!(
            p.entities
                .iter()
                .find(|e| e.name == "BankCustomer")
                .unwrap()
                .fields
                .iter()
                .any(|f| f.name == "legalName" && f.unique)
        );
        // back to entity
        ui.click("back-link");
        // wait: back link selects entity, inspector shows entity
        ui.until_contains("inspector", "ENTITY");
    }

    #[test]
    fn ui_renames_endpoint_in_inspector() {
        let mut ui = TestUi::new(App);
        ui.until_contains("projects-panel", "Core Banking Ledger");
        ui.click("nav-endpoints");
        ui.until_contains("doc-area", "AccountController.list()");
        ui.click("endpoint-open-GET-AccountController-list");
        ui.until_contains("inspector", "ENDPOINT");
        ui.until_contains("inspector", "Rename route");
        ui.set_value("endpoint-path-input", "/api/accounts/all");
        ui.click("rename-endpoint");
        ui.until_contains("notice", "Renamed endpoint /api/accounts → /api/accounts/all");
        let state = HANDLE.read_untracked().state();
        let p = state.projects.iter().find(|p| p.id == state.active).unwrap();
        assert!(
            p.endpoints.iter().any(|e| e.method == "GET" && e.handler == "list" && e.path == "/api/accounts/all"),
            "endpoints: {:?}",
            p.endpoints.iter().map(|e| e.path.clone()).collect::<Vec<_>>()
        );
        assert!(p.flows.iter().any(|f| f.name == "GET /api/accounts/all"));
        assert_eq!(state.selection.kind, "endpoint");
        assert!(state.selection.id.contains("/api/accounts/all"));
    }

    #[test]
    fn ui_navigates_every_aspect_and_edits_config() {
        let mut ui = TestUi::new(App);
        ui.until_contains("projects-panel", "Core Banking Ledger");
        ui.click("nav-er");
        ui.until_contains("er-canvas", "ledger_entry");
        ui.click("table-customer");
        ui.until_contains("inspector", "TABLE");
        ui.click("nav-beans");
        ui.until_contains("beans-canvas", "LedgerService");
        ui.click("bean-LedgerService");
        ui.until_contains("inspector", "Injected dependencies");
        ui.click("nav-endpoints");
        ui.until_contains("doc-area", "AccountController.list()");
        ui.click("nav-flows");
        ui.until_contains("sequence-canvas", "AccountController");
        ui.click("flow-0");
        ui.until_contains("inspector", "FLOW");
        ui.click("step-0");
        ui.until_contains("inspector", "STEP");
        ui.click("nav-messaging");
        ui.until_contains("messaging-canvas", "ledger.posted");
        ui.click("nav-config");
        ui.until_contains("doc-area", "spring.datasource.url");
        ui.click("config-0-spring.datasource.url");
        ui.until_contains("inspector", "CONFIG");
        ui.set_value("config-value-input", "jdbc:postgresql://db.internal:5432/ledger_v2");
        ui.click("apply-config");
        ui.until_contains("notice", "Updated spring.datasource.url");
        let state = HANDLE.read_untracked().state();
        let p = state.projects.iter().find(|p| p.id == state.active).unwrap();
        assert_eq!(p.db_url, "jdbc:postgresql://db.internal:5432/ledger_v2");
        assert!(p.configs.iter().any(|c| c.key == "spring.datasource.url" && c.value.contains("ledger_v2")));
        ui.click("nav-dependencies");
        ui.until_contains("doc-area", "spring-boot-starter-web");
        ui.click("nav-source");
        ui.until_contains("doc-area", "Source explorer");
        ui.click("file-src/main/java/com/bank/ledger/domain/Account.java");
        ui.until_contains("doc-area", "class Account");
        ui.click("nav-issues");
        ui.until_contains("doc-area", "Insights & code health");
        ui.click("issue-0");
        ui.until_contains("inspector", "Inspect target");
        let state = HANDLE.read_untracked().state();
        assert_eq!(state.selection.kind, "issue");
        ui.click("jump-issue");
        ui.settle();
        let state = HANDLE.read_untracked().state();
        assert_ne!(state.selection.kind, "issue", "Inspect jumps to the finding's target");
        ui.click("nav-overview");
        ui.until_contains("doc-area", "Architecture at a glance");
    }

    #[test]
    fn ui_switches_project_search_and_opens_modal() {
        let mut ui = TestUi::new(App);
        ui.until_contains("projects-panel", "Core Banking Ledger");
        // switch to Jakarta EE example
        ui.click("project-example-insurance-claims");
        ui.until_contains("doc-area", "Insurance Claims");
        ui.until_contains("inspector", "Jakarta EE 11");
        ui.click("nav-messaging");
        ui.until_contains("messaging-canvas", "java:/jms/queue/claims");
        // search filters + count
        ui.click("project-example-core-banking-ledger");
        ui.until_contains("notice", "Opened Core Banking Ledger");
        ui.click("nav-overview");
        ui.until_contains("doc-area", "Core Banking Ledger");
        ui.press("window", "mod+k");
        ui.settle();
        assert_eq!(ui.focused().as_deref(), Some("global-search"), "mod+k focuses the search box");
        ui.set_value("global-search", "Kafka");
        ui.until_contains("topbar", "match");
        let state = HANDLE.read_untracked().state();
        assert_eq!(state.search, "Kafka");
        ui.press("global-search", "Escape");
        ui.settle();
        let state = HANDLE.read_untracked().state();
        assert!(state.search.is_empty(), "Escape clears the search query");
        assert!(ui.absent("match-pill"));
        ui.set_value("global-search", "Kafka");
        ui.until_contains("topbar", "match");
        ui.click("clear-search");
        let state = HANDLE.read_untracked().state();
        assert!(state.search.is_empty());
        assert!(ui.absent("match-pill"));
        // open modal: the path field takes focus, Enter submits, cancel clears the draft
        ui.click("open-project");
        assert!(ui.present("project-path-input"));
        assert!(ui.present("scan-folder"));
        ui.settle();
        assert_eq!(ui.focused().as_deref(), Some("project-path-input"), "modal focuses the path field");
        ui.press("project-path-input", "Enter");
        ui.settle();
        assert!(ui.present("project-path-input"), "empty path keeps the modal open");
        ui.set_value("project-path-input", "/tmp/not-a-project");
        ui.click("cancel-open");
        assert!(ui.absent("scan-folder"));
        ui.click("open-project");
        assert_eq!(ui.value("project-path-input"), "", "closing resets the draft path");
        ui.click("cancel-open");
    }

    #[test]
    fn navigation_history_tracks_projects_views_selections_and_source_lines() {
        let (_t, h) = seeded();
        let p1 = h.state().active.clone();
        let project = h.state().projects.iter().find(|p| p.id == p1).unwrap().clone();
        let entity = project.entities.first().expect("entity").clone();
        h.focus("entities".into(), "entity".into(), entity.id.clone()).unwrap();
        assert_eq!(h.state().view, "entities");
        assert_eq!(h.state().selection.kind, "entity");
        h.open_source_at(entity.file.clone(), entity.line.max(3)).unwrap();
        assert_eq!(h.state().view, "source");
        assert_eq!(h.state().selection.kind, "file");
        assert_eq!(h.state().selection.id, entity.file);
        assert_eq!(h.state().source_line, entity.line.max(3));
        h.back().unwrap();
        assert_eq!(h.state().view, "entities");
        assert_eq!(h.state().selection.id, entity.id);
        assert_eq!(h.state().source_line, 0);
        h.back().unwrap();
        assert_eq!(h.state().view, "overview");
        assert_eq!(h.state().selection.kind, "");
        h.forward().unwrap();
        assert_eq!(h.state().view, "entities");
        assert_eq!(h.state().selection.id, entity.id);
        h.forward().unwrap();
        assert_eq!(h.state().view, "source");
        assert_eq!(h.state().selection.id, entity.file);
        assert_eq!(h.state().source_line, entity.line.max(3));
        // Project switches are part of history too.
        let p2 = h.state().projects.iter().find(|p| p.id != p1).unwrap().id.clone();
        h.set_active(p2.clone()).unwrap();
        assert_eq!(h.state().active, p2);
        h.back().unwrap();
        assert_eq!(h.state().active, p1);
        assert_eq!(h.state().view, "source");
        assert_eq!(h.state().selection.id, entity.file);
        assert_eq!(h.state().source_line, entity.line.max(3));
    }

    #[test]
    fn ui_search_palette_jumps_and_source_link_opens_at_line() {
        let mut ui = TestUi::new(App);
        ui.until_contains("projects-panel", "Core Banking Ledger");
        ui.click("nav-overview");
        ui.until_contains("doc-area", "Core Banking Ledger");
        assert!(ui.disabled("nav-back"));
        ui.press("window", "mod+k");
        ui.set_value("global-search", "/api/accounts");
        ui.until_contains("search-results", "/api/accounts");
        assert!(ui.present("search-hit-0"));
        ui.press("global-search", "Enter");
        ui.settle();
        let state = HANDLE.read_untracked().state();
        assert_eq!(state.view, "endpoints", "search jump opens the endpoint view");
        assert_eq!(state.selection.kind, "endpoint");
        assert!(state.search.is_empty(), "palette closes after jump");
        ui.until_contains("doc-area", "AccountController.list()");
        assert!(!ui.disabled("nav-back"));
        ui.click("nav-back");
        ui.settle();
        let state = HANDLE.read_untracked().state();
        assert_eq!(state.view, "overview");
        assert!(ui.disabled("nav-back"));
        assert!(!ui.disabled("nav-forward"));
        ui.click("nav-forward");
        ui.settle();
        assert_eq!(HANDLE.read_untracked().state().view, "endpoints");

        // Entity inspector source link jumps to the entity's line in source view.
        ui.click("nav-entities");
        ui.until_contains("entities-canvas", "Customer");
        ui.click("entity-Customer");
        ui.until_contains("inspector", "ENTITY");
        ui.click("source-link");
        ui.settle();
        let state = HANDLE.read_untracked().state();
        assert_eq!(state.view, "source");
        assert_eq!(state.selection.kind, "file");
        let line = state.source_line;
        assert!(line > 0, "source link carries the entity source line");
        ui.until_contains("doc-area", "class Customer");
        ui.settle();
        assert!(ui.present(&format!("source-line-{line}")), "target source line is rendered");
        assert!(ui.present("source-outline"), "source outline lists symbols in the file");
        ui.set_value("source-goto-input", "1");
        ui.click("source-goto-line");
        ui.settle();
        assert_eq!(HANDLE.read_untracked().state().source_line, 1, "go-to-line jumps in the open file");
        assert!(ui.present("source-line-1"));
        // Step through an endpoint flow from the flow header.
        ui.click("nav-endpoints");
        ui.until_contains("doc-area", "AccountController.list()");
        ui.click("flow-btn-AccountController-list");
        ui.settle();
        assert_eq!(HANDLE.read_untracked().state().selection.kind, "flow");
        assert!(ui.disabled("flow-prev-step"));
        ui.click("flow-next-step");
        ui.settle();
        let state = HANDLE.read_untracked().state();
        assert_eq!(state.selection.kind, "step");
        assert!(state.selection.id.contains('#'));
        assert!(ui.disabled("flow-prev-step"), "first step has no previous step");
        ui.click("flow-next-step");
        ui.settle();
        assert!(!ui.disabled("flow-prev-step"), "second step can step back");
        ui.click("flow-prev-step");
        ui.settle();
        let state = HANDLE.read_untracked().state();
        assert_eq!(state.selection.kind, "step");
        assert!(ui.disabled("flow-prev-step"));

        // Entity relations navigate to the related entity; double-click opens source.
        ui.click("nav-entities");
        ui.until_contains("entities-canvas", "Customer");
        ui.click("entity-Customer");
        ui.until_contains("inspector", "Relations");
        ui.click("relation-Customer-accounts");
        ui.settle();
        let state = HANDLE.read_untracked().state();
        assert_eq!(state.selection.kind, "entity");
        assert_eq!(state.selection.id, "entity:Account");
        ui.until_contains("inspector", "Account");
        ui.dblclick("entity-Customer");
        ui.settle();
        let state = HANDLE.read_untracked().state();
        assert_eq!(state.view, "source");
        assert_eq!(state.selection.kind, "file");
        assert!(state.selection.id.ends_with("Customer.java"));
        assert!(state.source_line > 0);
    }

    #[test]
    fn ui_renders_new_examples_across_views() {
        let mut ui = TestUi::new(App);
        ui.until_contains("projects-panel", "Orbital Mission Control");
        let cases = [
            (
                "real-estate-portal",
                "Real Estate Portal",
                "Listing",
                "listing",
                "ListingService",
                "/api/listings",
                "listings.published",
                "server.port",
                "spring-kafka",
                "Listing.java",
            ),
            (
                "eshop",
                "eShop",
                "Product",
                "product",
                "ProductService",
                "/products",
                "java:/jms/queue/orders",
                "eshop.datasource.url",
                "jakarta.jakartaee-api",
                "Product.java",
            ),
            (
                "orbital-mission-control",
                "Orbital Mission Control",
                "Mission",
                "mission",
                "MissionService",
                "/api/missions",
                "telemetry.incoming",
                "server.port",
                "spring-kafka",
                "Mission.java",
            ),
        ];
        for (slug, title, entity, table, bean, endpoint, message, config, dep, source) in cases {
            ui.click(&format!("project-example-{slug}"));
            ui.until_contains("doc-area", title);
            ui.click("nav-entities");
            ui.until_contains("entities-canvas", entity);
            ui.click("nav-er");
            ui.until_contains("er-canvas", table);
            ui.click("nav-beans");
            ui.until_contains("beans-canvas", bean);
            ui.click("nav-endpoints");
            ui.until_contains("doc-area", endpoint);
            ui.click("nav-flows");
            ui.until_contains("sequence-canvas", "Client");
            ui.click("nav-messaging");
            ui.until_contains("messaging-canvas", message);
            ui.click("nav-config");
            ui.until_contains("doc-area", config);
            ui.click("nav-dependencies");
            ui.until_contains("doc-area", dep);
            ui.click("nav-source");
            ui.until_contains("doc-area", source);
            ui.click("nav-issues");
            ui.settle();
            assert!(ui.present("doc-area"), "{slug} issues view renders");
            ui.click("nav-overview");
            ui.until_contains("doc-area", title);
        }
    }

    #[test]
    fn ui_disk_run_controls_follow_run_status() {
        let dir = std::env::temp_dir().join(format!("javis-ui-run-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("mini-shop");
        std::fs::create_dir_all(root.join("src/main/java/demo")).unwrap();
        std::fs::write(
            root.join("pom.xml"),
            r#"<project><artifactId>mini-shop</artifactId><dependencies><dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-web</artifactId></dependency></dependencies></project>"#,
        )
        .unwrap();
        std::fs::write(
            root.join("src/main/java/demo/ItemController.java"),
            "package demo;\nimport org.springframework.web.bind.annotation.*;\n@RestController\n@RequestMapping(\"/api/items\")\npublic class ItemController {\n    @GetMapping\n    public String list() { return \"ok\"; }\n}\n",
        )
        .unwrap();

        let mut ui = TestUi::new(App);
        ui.until_contains("projects-panel", "Core Banking Ledger");
        let path = root.to_string_lossy().into_owned();
        ui.run(move || {
            let _ = act!(scan_path(path));
        });
        ui.until_contains("doc-area", "mini-shop");
        assert!(!ui.disabled("run-project"));
        assert!(ui.disabled("stop-project"), "Stop must stay disabled until a run is recorded");

        let id = HANDLE.read_untracked().state().active.clone();
        let start = |ui: &mut TestUi, command: &str| {
            let (id, command) = (id.clone(), command.to_string());
            ui.run(move || {
                let _ = act!(set_run_command(id, command));
            });
            ui.click("run-project");
        };
        start(&mut ui, "echo server-up; exec sleep 30");
        ui.until_contains("run-log", "server-up");
        assert!(ui.disabled("run-project"), "Run must lock while a command is running");
        ui.click("stop-project");
        ui.until_contains("run-status", "stopped");
        assert!(!ui.disabled("run-project"), "Run must unlock after stop");
        assert!(ui.disabled("stop-project"), "Stop must lock after stop");
        // a command that ends by itself is noticed without asking
        start(&mut ui, "echo boom; exit 3");
        ui.until_contains("run-status", "exited");
        ui.until_contains("run-log", "boom");
        assert!(!ui.disabled("run-project"));
        _ = std::fs::remove_file(run_log_path(&id));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn endpoint_path_patch_handles_spring_and_jaxrs() {
        let spring = "@RestController\n@RequestMapping(\"/api/accounts\")\npublic class AccountController {\n    @GetMapping\n    public List<Account> list() { return null; }\n    @GetMapping(\"/{id}\")\n    public Account get(Long id) { return null; }\n}\n";
        let p1 = patch_endpoint_path(spring, "list", "/api/accounts", "/api/accounts/all").unwrap();
        assert!(p1.contains("@GetMapping(\"/all\")"), "{p1}");
        assert!(p1.contains("@GetMapping(\"/{id}\")"), "unrelated endpoint untouched: {p1}");
        let p2 = patch_endpoint_path(spring, "get", "/api/accounts/{id}", "/api/accounts/{accountId}").unwrap();
        assert!(p2.contains("@GetMapping(\"/{accountId}\")"), "{p2}");
        let p3 = patch_endpoint_path(spring, "get", "/api/accounts/{id}", "/api/accounts").unwrap();
        assert!(p3.contains("    @GetMapping\n") && !p3.contains("@GetMapping(\"\")"), "{p3}");
        assert!(patch_endpoint_path(spring, "get", "/api/accounts/{id}", "/v2/accounts/{id}").is_none());

        let jaxrs = "package a;\nimport jakarta.ws.rs.*;\n@Path(\"/claims\")\npublic class ClaimResource {\n    @GET\n    public List<Claim> list() { return null; }\n    @GET\n    @Path(\"/{id}\")\n    public Claim get(@PathParam(\"id\") Long id) { return null; }\n}\n";
        let j1 = patch_endpoint_path(jaxrs, "list", "/claims", "/claims/all").unwrap();
        assert!(j1.contains("@GET\n    @Path(\"/all\")\n    public List<Claim> list()"), "{j1}");
        let j2 = patch_endpoint_path(jaxrs, "get", "/claims/{id}", "/claims/{claimId}").unwrap();
        assert!(j2.contains("@Path(\"/{claimId}\")"), "{j2}");
        let j3 = patch_endpoint_path(jaxrs, "get", "/claims/{id}", "/claims").unwrap();
        assert!(j3.contains("@Path(\"/claims\")") && !j3.contains("@Path(\"/{id}\")"), "{j3}");
        assert!(patch_endpoint_path(jaxrs, "get", "/claims/{id}", "/policies/{id}").is_none());

        let complex = "@RestController\n@RequestMapping(\"/api\")\npublic class C {\n    @GetMapping(\n        value = \"/one\",\n        produces = {\"application/json\", \"application/xml\"}\n    )\n    public String one() { return \"\"; }\n    @GetMapping(path = \"/two\") // trailing note\n    // between annotation and method\n    public String two() { return \"\"; }\n    public String unmapped() { return \"\"; }\n}\n";
        let c1 = patch_endpoint_path(complex, "one", "/api/one", "/api/uno").unwrap();
        assert!(
            c1.contains("@GetMapping(value = \"/uno\", produces = {\"application/json\", \"application/xml\"})"),
            "{c1}"
        );
        let c2 = patch_endpoint_path(complex, "two", "/api/two", "/api/dos").unwrap();
        assert!(c2.contains("@GetMapping(path = \"/dos\") // trailing note"), "{c2}");
        assert!(c2.contains("// between annotation and method"), "{c2}");
        assert!(!c2.contains("@Path"), "must not add @Path to a Spring controller: {c2}");
        assert!(patch_endpoint_path(complex, "unmapped", "/api/x", "/api/y").is_none());
        let ml_jaxrs = "import jakarta.ws.rs.*;\n@Path(\"/claims\")\npublic class R {\n    @GET\n    @Path(\n        \"/{id}\"\n    )\n    public String get() { return \"\"; }\n}\n";
        let mj = patch_endpoint_path(ml_jaxrs, "get", "/claims/{id}", "/claims/{cid}").unwrap();
        assert!(mj.contains("@Path(\"/{cid}\")"), "{mj}");
        assert!(!mj.contains("/{id}"), "{mj}");
        let array_spring = "@RestController\n@RequestMapping(\"/api\")\npublic class A {\n    @PostMapping({\"/old\", \"/legacy\"})\n    public String create() { return \"\"; }\n}\n";
        let ma = patch_endpoint_path(array_spring, "create", "/api/old", "/api/new").unwrap();
        assert!(ma.contains("@PostMapping(\"/new\")"), "{ma}");
        assert!(!ma.contains("/legacy") && !ma.contains("/old"), "{ma}");
        let inline_spring = "@RestController\n@RequestMapping(produces = \"application/json\", value = \"/api\")\npublic class C {\n    @GetMapping(\"/old\") public String one() { return \"\"; }\n    @PostMapping(path = \"/new\") public String two() { return \"\"; }\n}\n";
        let il1 = patch_endpoint_path(inline_spring, "one", "/api/old", "/api/uno").unwrap();
        assert!(il1.contains("@GetMapping(\"/uno\") public String one()"), "{il1}");
        let il2 = patch_endpoint_path(inline_spring, "two", "/api/new", "/api/dos").unwrap();
        assert!(il2.contains("@PostMapping(path = \"/dos\") public String two()"), "{il2}");
        assert!(patch_endpoint_path(inline_spring, "one", "/api/old", "/v2/uno").is_none());
        let inline_jaxrs = "import jakarta.ws.rs.*;\n@Path(\"/claims\")\npublic class R {\n    @GET @Path(\"/{id}\") public Claim get() { return null; }\n    @GET @Path(\"/list\") public List<Claim> list() { return null; }\n}\n";
        let ij = patch_endpoint_path(inline_jaxrs, "get", "/claims/{id}", "/claims/{cid}").unwrap();
        assert!(ij.contains("@GET @Path(\"/{cid}\") public Claim get()"), "{ij}");
        assert!(ij.contains("@GET @Path(\"/list\") public List<Claim> list()"), "other endpoint untouched: {ij}");
        let inline_class = "@RestController @RequestMapping(\"/api\") public class C { @GetMapping(\"/x\") public String x() { return \"\"; } }\n";
        let ic = patch_endpoint_path(inline_class, "x", "/api/x", "/api/y").unwrap();
        assert!(ic.contains("@RequestMapping(\"/api\")") && ic.contains("@GetMapping(\"/y\")"), "{ic}");
        assert!(
            patch_endpoint_path(inline_class, "x", "/api/x", "/v2/y").is_none(),
            "inline class-level mapping still bounds the route"
        );
        let no_base = "@RestController public class D { @GetMapping(\"/x\") public String x() { return \"\"; } }\n";
        let nb = patch_endpoint_path(no_base, "x", "/x", "/v2/x").unwrap();
        assert!(nb.contains("@GetMapping(\"/v2/x\")"), "class-body mapping is not a base path: {nb}");
        let javadoc = "import org.springframework.web.bind.annotation.*;\n/**\n * This class handles orders.\n * Use list() for the listing.\n */\n@RestController\n@RequestMapping(\"/orders\")\npublic class OrderController {\n    @GetMapping(\"/list\")\n    public String list() { return \"\"; }\n}\n";
        let jp = patch_endpoint_path(javadoc, "list", "/orders/list", "/orders/all").unwrap();
        assert!(jp.contains("@RequestMapping(\"/orders\")"), "{jp}");
        assert!(jp.contains("@GetMapping(\"/all\")"), "comments must not hide the class base path: {jp}");
        assert!(patch_endpoint_path(javadoc, "list", "/orders/list", "/other/all").is_none());
        let call_before = "import jakarta.ws.rs.*;\n@Path(\"/items\")\npublic class ItemResource {\n    /*\n       wrap(list(\"z\")) is only docs\n    */\n    @GET\n    @Path(\"/helper\")\n    public String helper() {\n        return wrap(list(\"x\"));\n    }\n    @GET\n    @Path(\"/list\")\n    public String list(String q) { return q; }\n}\n";
        let cb = patch_endpoint_path(call_before, "list", "/items/list", "/items/all").unwrap();
        assert!(cb.contains("@Path(\"/helper\")"), "{cb}");
        assert!(cb.contains("@Path(\"/all\")\n    public String list(String q)"), "{cb}");
        assert!(cb.contains("return wrap(list(\"x\"));"), "call sites must stay untouched: {cb}");
        assert!(cb.contains("       wrap(list(\"z\")) is only docs"), "comment text preserved: {cb}");
    }

    #[test]
    fn sql_column_patch_precise_across_statements_and_refs() {
        let multi = "CREATE TABLE item (id BIGINT, name VARCHAR(20)); CREATE TABLE other (id BIGINT, name VARCHAR(20));\nCREATE INDEX idx ON item(name, id);\n";
        let pm = patch_sql_column(multi, "item", "id", "item_id");
        assert!(
            pm.contains(
                "CREATE TABLE item (item_id BIGINT, name VARCHAR(20)); CREATE TABLE other (id BIGINT, name VARCHAR(20));"
            ),
            "{pm}"
        );
        assert!(pm.contains("CREATE INDEX idx ON item(name, item_id);"), "{pm}");

        let comments = "CREATE TABLE item (\n  id BIGINT, /* id */\n  note VARCHAR(20) DEFAULT 'id'\n); -- id\n";
        let pc = patch_sql_column(comments, "item", "id", "pk");
        assert!(pc.contains("  pk BIGINT, /* id */"), "{pc}");
        assert!(pc.contains("note VARCHAR(20) DEFAULT 'id'"), "{pc}");
        assert!(pc.contains("-- id"), "{pc}");

        let upper = "CREATE TABLE ITEM (ID BIGINT, NAME VARCHAR(20));\n";
        let pu = patch_sql_column(upper, "item", "id", "item_id");
        assert!(pu.contains("CREATE TABLE ITEM (ITEM_ID BIGINT, NAME VARCHAR(20))"), "{pu}");

        let quoted = "CREATE TABLE public.\"item\" (\"id\" BIGINT PRIMARY KEY);\nCREATE TABLE line (item_id BIGINT REFERENCES public.\"item\"(\"id\"));\n";
        let pq = patch_sql_column(quoted, "item", "id", "item_id");
        assert!(pq.contains("CREATE TABLE public.\"item\" (\"item_id\" BIGINT PRIMARY KEY)"), "{pq}");
        assert!(pq.contains("REFERENCES public.\"item\"(\"item_id\")"), "{pq}");

        let fk = "CREATE TABLE account (id BIGINT PRIMARY KEY);\nCREATE TABLE entry (id BIGINT PRIMARY KEY, account_id BIGINT REFERENCES account(id));\nALTER TABLE entry ADD CONSTRAINT fk FOREIGN KEY (account_id) REFERENCES public.account(id);\n";
        let pf = patch_sql_column(fk, "account", "id", "account_id");
        assert!(pf.contains("CREATE TABLE account (account_id BIGINT PRIMARY KEY)"), "{pf}");
        assert!(pf.contains("account_id BIGINT REFERENCES account(account_id)"), "{pf}");
        assert!(pf.contains("REFERENCES public.account(account_id)"), "{pf}");
        assert!(pf.contains("CREATE TABLE entry (id BIGINT PRIMARY KEY, account_id BIGINT REFERENCES"), "{pf}");
    }

    #[test]
    fn parse_run_pid_and_health_status_update() {
        assert_eq!(parse_run_pid("running · pid 4242 · log /tmp/x"), Some(4242));
        assert_eq!(parse_run_pid("running · pid 17 · healthy on :8080"), Some(17));
        assert_eq!(parse_run_pid("stopped · pid 4242"), None);
        assert_eq!(parse_run_pid(""), None);
        let (_t, h) = seeded();
        let pid = h.state().active.clone();
        h.run_started(pid.clone(), "running · pid 4242 · log /tmp/x".into()).unwrap();
        h.health_checked(pid.clone(), "unreachable · nothing listening on localhost:8089 yet".into()).unwrap();
        assert!(h.state().run_status.starts_with("running · pid 4242 · unreachable"));
        assert!(h.state().notice.starts_with("Health:"));
        // A health result for another project must not rewrite this run's status.
        let other = h.state().projects[1].id.clone();
        h.health_checked(other, "healthy · localhost:9000 accepting connections".into()).unwrap();
        assert!(h.state().run_status.starts_with("running · pid 4242 · unreachable"));
    }

    #[test]
    fn update_config_syncs_suffixed_datasource_url_keys() {
        let dir = std::env::temp_dir().join(format!("javis-quarkus-config-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("quarkus-shop");
        std::fs::create_dir_all(root.join("src/main/resources")).unwrap();
        std::fs::write(
            root.join("pom.xml"),
            r#"<project><artifactId>quarkus-shop</artifactId><dependencies><dependency><groupId>io.quarkus</groupId><artifactId>quarkus-rest</artifactId></dependency></dependencies></project>"#,
        )
        .unwrap();
        std::fs::write(
            root.join("src/main/resources/application.properties"),
            "quarkus.datasource.jdbc.url=jdbc:postgresql://localhost/original\nquarkus.http.port=8085\n",
        )
        .unwrap();
        let mut t = TestCells::new();
        let h = t.cell::<Javis>();
        h.boot().unwrap();
        h.scan_path(root.to_string_lossy().into_owned()).unwrap();
        t.settle();
        let p = h.state().projects.iter().find(|x| x.source == "disk").unwrap().clone();
        assert_eq!(p.db_url, "jdbc:postgresql://localhost/original");
        let cfg = p.configs.iter().find(|c| c.key == "quarkus.datasource.jdbc.url").unwrap().clone();
        h.update_config(p.id.clone(), cfg.id.clone(), "jdbc:postgresql://localhost/renamed".into()).unwrap();
        t.settle();
        let p2 = h.state().projects.iter().find(|x| x.id == p.id).unwrap().clone();
        assert_eq!(p2.db_url, "jdbc:postgresql://localhost/renamed");
        let props = std::fs::read_to_string(root.join("src/main/resources/application.properties")).unwrap();
        assert!(
            props.contains("quarkus.datasource.jdbc.url=jdbc:postgresql://localhost/renamed")
                || props.contains("quarkus.datasource.jdbc.url= jdbc:postgresql://localhost/renamed"),
            "{props}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_patch_targets_exact_yaml_paths_and_properties() {
        let yaml = "server:\n  port: 8081\nspring:\n  datasource:\n    url: jdbc:postgresql://localhost/db\n  other:\n    url: keep\n  jpa:\n    properties:\n      hibernate.dialect: org.hibernate.dialect.PostgreSQLDialect\n  kafka:\n    consumer:\n      group-id: ledger-fraud\n";
        let p1 = patch_config_value(yaml, "spring.datasource.url", "jdbc:postgresql://localhost/v2");
        assert!(p1.contains("    url: jdbc:postgresql://localhost/v2"), "{p1}");
        assert!(p1.contains("  other:\n    url: keep"), "decoy url untouched: {p1}");
        let p2 =
            patch_config_value(yaml, "spring.jpa.properties.hibernate.dialect", "org.hibernate.dialect.OracleDialect");
        assert!(p2.contains("      hibernate.dialect: org.hibernate.dialect.OracleDialect"), "{p2}");
        let p3 = patch_config_value(yaml, "spring.kafka.consumer.group-id", "ledger-v2");
        assert!(p3.contains("      group-id: ledger-v2"), "{p3}");
        let p4 = patch_config_value(yaml, "server.port", "9090");
        assert!(p4.contains("server:\n  port: 9090"), "{p4}");
        let dotted = "spring.datasource.url: jdbc:old\nspring.datasource.username: u\n";
        let pd = patch_config_value(dotted, "spring.datasource.url", "jdbc:new");
        assert!(pd.contains("spring.datasource.url: jdbc:new"), "{pd}");
        assert!(pd.contains("spring.datasource.username: u"), "{pd}");
        let props = "server.port=8089\nspring.datasource.url = jdbc:old\n";
        let pp = patch_config_value(props, "server.port", "9091");
        assert!(pp.contains("server.port=9091") || pp.contains("server.port= 9091"), "{pp}");
        let pu = patch_config_value(props, "spring.datasource.url", "jdbc:new");
        assert!(pu.contains("spring.datasource.url = jdbc:new"), "{pu}");
        let crlf = "server.port=8080\r\nspring.datasource.url=jdbc:old\r\n";
        let pcrlf = patch_config_value(crlf, "server.port", "9091");
        assert_eq!(pcrlf, "server.port=9091\r\nspring.datasource.url=jdbc:old\r\n");
        let colon_props = "server.port:9095\nfoo.bar:baz\n";
        assert!(patch_config_value(colon_props, "server.port", "9096").contains("server.port: 9096"));
        assert!(patch_config_value(colon_props, "foo.bar", "qux").contains("foo.bar: qux"));
        let xml = "<properties><property name=\"hibernate.dialect\" value=\"old\"/></properties>";
        assert!(patch_config_value(xml, "hibernate.dialect", "new").contains("value=\"new\""));
        let persistence = "<persistence-unit><jta-data-source>java:/OldDS</jta-data-source><properties><property name=\"hibernate.dialect\" value=\"old\"/></properties></persistence-unit>";
        let pj = patch_config_value(persistence, "jakarta.persistence.jta-data-source", "java:/NewDS");
        assert!(pj.contains("<jta-data-source>java:/NewDS</jta-data-source>"), "{pj}");
        let pp2 = patch_config_value(persistence, "hibernate.dialect", "new");
        assert!(pp2.contains("<jta-data-source>java:/OldDS</jta-data-source>"), "{pp2}");
        assert!(pp2.contains("value=\"new\""), "{pp2}");
        let flexible = "<persistence-unit><properties><property value='old' name = \"hibernate.dialect\"/></properties></persistence-unit>";
        let pf = patch_config_value(flexible, "hibernate.dialect", "org.hibernate.dialect.MySQLDialect");
        assert!(pf.contains("value='org.hibernate.dialect.MySQLDialect'"), "{pf}");
        assert!(pf.contains("name = \"hibernate.dialect\""), "{pf}");
        let escaped =
            patch_config_value("<properties><property name=\"x\" value=\"old\"/></properties>", "x", "a&b<c>\"d\"");
        assert!(escaped.contains("value=\"a&amp;b&lt;c&gt;&quot;d&quot;\""), "{escaped}");
        let untouched = patch_config_value(flexible, "other.key", "v");
        assert_eq!(untouched, flexible);
    }

    #[test]
    fn field_and_table_patches_skip_comments_locals_and_constant_names() {
        let tricky = "@Entity\n@Table(name = \"item\")\npublic class Item {\n    void log() {\n        int id = 1;\n        String label = \"id;\";\n    }\n    /*\n       @Column(name = \"fake\")\n       hidden comment id;\n    */\n    @Column(name = \"real\")\n    private String id;\n    private String name;\n}\n";
        let patched = patch_column_attr(tricky, "id", "nullable", "false");
        assert!(patched.contains("@Column(name = \"real\", nullable = false)\n    private String id;"), "{patched}");
        assert!(patched.contains("        int id = 1;"), "local untouched: {patched}");
        assert!(patched.contains("String label = \"id;\";"), "literal untouched: {patched}");
        assert!(patched.contains("       @Column(name = \"fake\")"), "comment untouched: {patched}");
        let missing = patch_column_attr(tricky, "name", "nullable", "false");
        assert!(missing.contains("    @Column(nullable = false)\n    private String name;"), "{missing}");
        assert!(missing.contains("@Column(name = \"real\")"), "other field annotation untouched: {missing}");

        let table_const =
            "@Entity\n/*\n@Table(name = \"decoy\")\n*/\n@Table(name = TABLE_NAME)\npublic class Item {}\n";
        let tp = patch_table_name(table_const, "catalog_item");
        assert_eq!(tp.matches("name = \"catalog_item\"").count(), 1, "{tp}");
        assert!(tp.contains("@Table(name = \"catalog_item\")"), "{tp}");
        assert!(tp.contains("@Table(name = \"decoy\")"), "comment decoy untouched: {tp}");
        assert!(!tp.contains("TABLE_NAME"), "{tp}");
        assert!(table_annotation_has_name(table_const), "constant name is still a name");
        let comment_only =
            "/*\n@Table(name = \"decoy\")\n*/\n@Entity\n@Table(schema = \"bank\")\npublic class Item {}\n";
        assert!(!table_annotation_has_name(comment_only));
    }

    #[test]
    fn entity_accessor_rename_ignores_containers_and_nested_constructors() {
        let svc = "class S {\n    List<Item> items;\n    void a() {\n        items.getCode();\n        var dto = mapper.toDto(new Item());\n        dto.getCode();\n        var cast = (Item) load();\n        cast.getCode();\n        var fresh = new Item<>();\n        fresh.getCode();\n    }\n    void b(Item item) { item.getCode(); }\n}\n";
        let renamed = replace_entity_accessors(svc, "Item", "code", "sku");
        assert!(renamed.contains("items.getCode()"), "container receiver kept: {renamed}");
        assert!(renamed.contains("dto.getCode()"), "non-entity var result kept: {renamed}");
        assert!(renamed.contains("cast.getSku()"), "cast var renamed: {renamed}");
        assert!(renamed.contains("fresh.getSku()"), "new Entity var renamed: {renamed}");
        assert!(renamed.contains("item.getSku()"), "parameter renamed: {renamed}");
    }

    #[test]
    fn config_patch_handles_comments_property_forms_and_xml_comment_decoys() {
        let yaml = "server:\n  port: 8081 # keep note\n";
        let py = patch_config_value(yaml, "server.port", "9090");
        assert!(py.contains("  port: 9090 # keep note"), "{py}");
        let yaml_quoted = "server:\n  port: 8081 # keep # hash\n";
        assert!(patch_config_value(yaml_quoted, "server.port", "9090").contains("  port: 9090 # keep # hash"));
        let props = "server.port 8080\nfeature.flag\nmy\\ key = old\n";
        assert!(patch_config_value(props, "server.port", "9091").contains("server.port 9091"));
        assert!(patch_config_value(props, "feature.flag", "true").contains("feature.flag=true"));
        assert!(patch_config_value(props, "my\\ key", "new").contains("my\\ key = new"));
        let props_comment = "# <property name=\"x\" value=\"old\"/>\nserver.port=8080\n";
        let pc = patch_config_value(props_comment, "server.port", "9091");
        assert!(pc.contains("server.port=9091"), "{pc}");
        let xml = "<!-- <property name=\"x\" value=\"old\"/> -->\n<persistence><properties><property name=\"x\" value=\"old\"/></properties></persistence>";
        let px = patch_config_value(xml, "x", "new");
        assert!(px.contains("<!-- <property name=\"x\" value=\"old\"/> -->"), "commented property stays: {px}");
        assert_eq!(px.matches("value=\"new\"").count(), 1, "{px}");
        assert_eq!(px.matches("value=\"old\"").count(), 1, "{px}");
    }

    #[test]
    fn table_patch_handles_missing_and_varied_annotations() {
        let plain = "package d;\n@Entity\npublic class Item {\n    @Id private Long id;\n}\n";
        let p = patch_table_name(plain, "catalog_item");
        assert!(p.contains("@Table(name = \"catalog_item\")\n@Entity\npublic class Item"), "{p}");
        let no_parens = "@Entity\n@Table\npublic class Item {}\n";
        let p = patch_table_name(no_parens, "catalog_item");
        assert!(p.contains("@Table(name = \"catalog_item\")"), "{p}");
        let schema = "@Entity\n@Table(schema = \"bank\", name = \"item\")\npublic class Item {}\n";
        let p = patch_table_name(schema, "catalog_item");
        assert!(p.contains("@Table(schema = \"bank\", name = \"catalog_item\")"), "{p}");
        let schema_same = "@Entity\n@Table(name = \"item\", schema = \"item\")\npublic class Item {}\n";
        let p = patch_table_name(schema_same, "catalog_item");
        assert!(p.contains("@Table(name = \"catalog_item\", schema = \"item\")"), "{p}");
        let indexed = "@Entity\n@Table(indexes = @Index(name = \"idx\", columnList = \"item\"), name = \"item\")\npublic class Item {}\n";
        let p = patch_table_name(indexed, "catalog_item");
        assert!(p.contains("columnList = \"item\""), "{p}");
        assert!(p.contains("name = \"catalog_item\")"), "{p}");
        assert!(p.contains("@Index(name = \"idx\""), "{p}");
        let commented = "/** Docs mention @Table(name = \"doc\") in prose. */\n@Entity\n@Table(schema = \"bank\")\npublic class Item {}\n";
        let p = patch_table_name(commented, "catalog_item");
        assert!(p.contains("@Table(name = \"catalog_item\", schema = \"bank\")"), "{p}");
        assert!(p.contains("@Table(name = \"doc\") in prose"), "comment untouched: {p}");
        let schema_only = "@Entity\n@Table(schema = \"bank\")\npublic class Item {}\n";
        let p = patch_table_name(schema_only, "catalog_item");
        assert!(p.contains("@Table(name = \"catalog_item\", schema = \"bank\")"), "{p}");
        let inline = "@Entity public class Item {}\n";
        let p = patch_table_name(inline, "catalog_item");
        assert!(p.contains("@Table(name = \"catalog_item\")\n@Entity public class Item"), "{p}");
    }

    #[test]
    fn field_patch_adds_removes_generated_and_renames_accessors() {
        let src = "@Entity\npublic class Item {\n    @Id\n    @GeneratedValue(strategy = GenerationType.IDENTITY)\n    private Long id;\n    @Column(name = \"code\", unique = true)\n    private String code;\n}\n";
        let removed = patch_generated_attr(src, "id", false);
        assert!(!removed.contains("GeneratedValue"), "{removed}");
        assert!(removed.contains("    @Id\n    private Long id;"), "{removed}");
        let added = patch_generated_attr(src, "code", true);
        assert!(added.contains("    @GeneratedValue\n    private String code;"), "{added}");
        assert_eq!(patch_generated_attr(&added, "code", true), added);
        let removed_code = patch_generated_attr(&added, "code", false);
        assert!(
            removed_code.contains("    @Id\n    @GeneratedValue(strategy = GenerationType.IDENTITY)"),
            "{removed_code}"
        );
        assert_eq!(removed_code.matches("@GeneratedValue").count(), 1, "{removed_code}");
        let inline = "public class Item {\n    @Id @GeneratedValue private Long id;\n}\n";
        let inline_removed = patch_generated_attr(inline, "id", false);
        assert!(inline_removed.contains("    @Id private Long id;"), "{inline_removed}");
        let two = "class A {\n    @Column(name = \"a\") private String a;\n    private String b;\n}\n";
        let patched = patch_column_attr(two, "b", "unique", "true");
        assert!(patched.contains("@Column(name = \"a\") private String a;"), "{patched}");
        assert!(patched.contains("    @Column(unique = true)\n    private String b;"), "{patched}");
        let numeric = "class A {\n    @Column(columnDefinition = \"NUMERIC(10, 2)\", unique=false)\n    private BigDecimal amount;\n}\n";
        let pn = patch_column_attr(numeric, "amount", "unique", "true");
        assert!(pn.contains("columnDefinition = \"NUMERIC(10, 2)\""), "{pn}");
        assert!(pn.contains("unique = true"), "{pn}");
        assert_eq!(pn.matches("unique").count(), 1, "{pn}");
        let bare = "class A {\n    @Column private String code;\n}\n";
        let pb = patch_column_attr(bare, "code", "nullable", "false");
        assert!(pb.contains("    @Column(nullable = false) private String code;"), "{pb}");
        assert_eq!(pb.matches("@Column").count(), 1, "{pb}");
        let spaced = "class A {\n    @Column(name  =  \"x\",\n        nullable = true)\n    private String x;\n}\n";
        let ps = patch_column_attr(spaced, "x", "name", "\"y\"");
        assert!(ps.contains("name = \"y\""), "{ps}");
        assert_eq!(ps.matches("name").count(), 1, "only one name arg in {ps}");
        let sql =
            "CREATE TABLE item (\n  name VARCHAR(20)\n); -- table end\nCREATE TABLE other (\n  name VARCHAR(20)\n);\n";
        let psql = patch_sql_column(sql, "item", "name", "title");
        assert!(psql.contains("CREATE TABLE item (\n  title VARCHAR(20)\n); -- table end"), "{psql}");
        assert!(psql.contains("CREATE TABLE other (\n  name VARCHAR(20)\n);"), "next table untouched: {psql}");
        let sql_join = "CREATE TABLE account (\n  id BIGINT PRIMARY KEY,\n  customer_id BIGINT NOT NULL REFERENCES customer(id),\n  CONSTRAINT pk_account PRIMARY KEY (id),\n  FOREIGN KEY (customer_id) REFERENCES customer(id)\n);\nCREATE INDEX idx_account ON account(id, customer_id);\nCREATE TABLE customer (\n  id BIGINT PRIMARY KEY\n);\n";
        let pj = patch_sql_column(sql_join, "account", "id", "account_id");
        assert!(pj.contains("  account_id BIGINT PRIMARY KEY"), "{pj}");
        assert!(pj.contains("  customer_id BIGINT NOT NULL REFERENCES customer(id)"), "fk target untouched: {pj}");
        assert!(pj.contains("CONSTRAINT pk_account PRIMARY KEY (account_id)"), "{pj}");
        assert!(pj.contains("FOREIGN KEY (customer_id) REFERENCES customer(id)"), "{pj}");
        assert!(pj.contains("CREATE INDEX idx_account ON account(account_id, customer_id)"), "{pj}");
        assert!(pj.contains("CREATE TABLE customer (\n  id BIGINT PRIMARY KEY"), "other table untouched: {pj}");
        let sql_one = "CREATE TABLE account (id BIGINT, \"id_ref\" VARCHAR(8), note VARCHAR(16) DEFAULT 'id');\n";
        let po = patch_sql_column(sql_one, "account", "id", "pk");
        assert!(
            po.contains("CREATE TABLE account (pk BIGINT, \"id_ref\" VARCHAR(8), note VARCHAR(16) DEFAULT 'id')"),
            "{po}"
        );
        let accessor = "class A { String getEndToEndId() { return x; } void setEndToEndId(String v) {} }";
        let renamed = replace_field_accessors(accessor, "A", "endToEndId", "paymentRef");
        assert!(renamed.contains("getPaymentRef()"), "{renamed}");
        assert!(renamed.contains("setPaymentRef(String v)"), "{renamed}");
        let bool_renamed = replace_field_accessors("boolean isReady() { return ready; }", "A", "ready", "active");
        assert!(bool_renamed.contains("isActive()"), "{bool_renamed}");
        let comment_kept =
            replace_field_accessors("// getOld()\nString getOld() { return \"getOld\"; }", "A", "old", "new");
        assert!(comment_kept.contains("// getOld()"), "{comment_kept}");
        assert!(comment_kept.contains("String getNew() { return \"getOld\"; }"), "{comment_kept}");
        let self_calls = "class A {\n    String getCode() { return this.code; }\n    String other(Other other) { return other.getCode() + this.getCode() + getCode(); }\n    Object ref = A::getCode;\n    Object foreign = Other::getCode;\n}\n";
        let self_renamed = replace_field_accessors(self_calls, "A", "code", "sku");
        assert!(self_renamed.contains("String getSku()"), "{self_renamed}");
        assert!(self_renamed.contains("other.getCode()"), "{self_renamed}");
        assert!(self_renamed.contains("this.getSku()"), "{self_renamed}");
        assert!(self_renamed.contains("+ getSku()"), "{self_renamed}");
        assert!(self_renamed.contains("A::getSku"), "{self_renamed}");
        assert!(self_renamed.contains("Other::getCode"), "{self_renamed}");
        let sql_tbl = "-- rename accounts table\nCREATE TABLE IF NOT EXISTS public.accounts (id BIGINT PRIMARY KEY, accounts VARCHAR(20) DEFAULT 'accounts');\nCREATE TABLE other (id BIGINT, accounts_id BIGINT REFERENCES accounts(id));\nCREATE INDEX idx ON accounts(accounts);\nINSERT INTO accounts (id) VALUES (1);\n";
        let renamed_sql = patch_sql_table(sql_tbl, "accounts", "ledger");
        assert!(renamed_sql.contains("-- rename accounts table"), "comment untouched: {renamed_sql}");
        assert!(renamed_sql.contains("CREATE TABLE IF NOT EXISTS public.ledger"), "{renamed_sql}");
        assert!(
            renamed_sql.contains("accounts VARCHAR(20) DEFAULT 'accounts'"),
            "column/string untouched: {renamed_sql}"
        );
        assert!(renamed_sql.contains("REFERENCES ledger(id)"), "{renamed_sql}");
        assert!(renamed_sql.contains("CREATE INDEX idx ON ledger(accounts)"), "{renamed_sql}");
        assert!(renamed_sql.contains("INSERT INTO ledger (id)"), "{renamed_sql}");
        let quoted_sql = "CREATE TABLE \"accounts\" (id BIGINT);\nALTER TABLE \"accounts\" ADD CONSTRAINT fk FOREIGN KEY (id) REFERENCES `accounts`(id);\n";
        let quoted_renamed = patch_sql_table(quoted_sql, "accounts", "ledger");
        assert!(quoted_renamed.contains("CREATE TABLE \"ledger\""), "{quoted_renamed}");
        assert!(quoted_renamed.contains("ALTER TABLE \"ledger\""), "{quoted_renamed}");
        assert!(quoted_renamed.contains("REFERENCES `ledger`(id)"), "{quoted_renamed}");
        let doc = "class A {\n    /* @Column(name = \"decoy\") */\n    private String x;\n}\n";
        let pd = patch_column_attr(doc, "x", "nullable", "false");
        assert!(pd.contains("/* @Column(name = \"decoy\") */"), "{pd}");
        assert!(pd.contains("@Column(nullable = false)\n    private String x;"), "{pd}");
        let rel_src = "class Item {\n    @ManyToOne\n    private Owner owner;\n}\n";
        let r1 = patch_annotation_attr(rel_src, "owner", "JoinColumn", "name", "\"owner_id\"");
        assert!(r1.contains("@JoinColumn(name = \"owner_id\")\n    private Owner owner;"), "{r1}");
        let has = "class Item {\n    @JoinColumn(name = \"old_id\")\n    @ManyToOne\n    private Owner owner;\n}\n";
        let r2 = patch_annotation_attr(has, "owner", "JoinColumn", "name", "\"new_id\"");
        assert!(r2.contains("@JoinColumn(name = \"new_id\")"), "{r2}");
        assert_eq!(r2.matches("@JoinColumn").count(), 1, "{r2}");
        let field_src = "// old stays\nclass A {\n    @Column(name = \"old\")\n    private String old;\n    String getOld() { return this.old; }\n    void setOld(String v) { old = other.old; /* old */ }\n}\n";
        let field_renamed = replace_field_identifiers(field_src, "old", "fresh");
        assert!(field_renamed.contains("// old stays"), "{field_renamed}");
        assert!(field_renamed.contains("@Column(name = \"old\")"), "{field_renamed}");
        assert!(field_renamed.contains("private String fresh;"), "{field_renamed}");
        assert!(field_renamed.contains("return this.fresh;"), "{field_renamed}");
        assert!(field_renamed.contains("fresh = other.old;"), "{field_renamed}");
        assert!(field_renamed.contains("/* old */"), "{field_renamed}");
        let named = "class A {\n    @Column(name = \"name\", nullable = false)\n    private String name;\n}\n";
        let key_kept = replace_field_identifiers(named, "name", "title");
        assert!(key_kept.contains("@Column(name = \"name\", nullable = false)"), "{key_kept}");
        assert!(key_kept.contains("private String title;"), "{key_kept}");
        let svc = "class S {\n    String a(Item item, Other other) { return item.getCode() + other.getCode() + helper.getCode(); }\n    void b(Item item) { item.setCode(\"x\"); }\n    Object f = Item::getCode;\n}\n";
        let svc_renamed = replace_entity_accessors(svc, "Item", "code", "sku");
        assert!(svc_renamed.contains("item.getSku()"), "{svc_renamed}");
        assert!(svc_renamed.contains("item.setSku("), "{svc_renamed}");
        assert!(svc_renamed.contains("Item::getSku"), "{svc_renamed}");
        assert!(svc_renamed.contains("other.getCode()"), "{svc_renamed}");
        assert!(svc_renamed.contains("helper.getCode()"), "{svc_renamed}");
        let var_svc = "class S {\n    void a() { var item = new Item(); item.setCode(\"x\"); }\n    void b() { com.acme.Item order = (com.acme.Item) load(); order.setCode(\"y\"); Order::getCode(); }\n    Object f(Item item) { return item::getCode; }\n}\n";
        let var_renamed = replace_entity_accessors(var_svc, "Item", "code", "sku");
        assert!(var_renamed.contains("item.setSku("), "var local: {var_renamed}");
        assert!(var_renamed.contains("order.setSku("), "qualified local: {var_renamed}");
        assert!(var_renamed.contains("Order::getCode"), "foreign type ref kept: {var_renamed}");
        assert!(var_renamed.contains("item::getSku"), "variable method ref: {var_renamed}");
        let cls = "// Customer\n@Entity @Table(name = \"Customer\") public class Customer { String s = \"Customer\"; Customer next; }";
        let cls_renamed = replace_java_identifier(cls, "Customer", "Client");
        assert!(cls_renamed.contains("// Customer"), "{cls_renamed}");
        assert!(cls_renamed.contains("@Table(name = \"Customer\")"), "{cls_renamed}");
        assert!(cls_renamed.contains("\"Customer\""), "{cls_renamed}");
        assert!(cls_renamed.contains("public class Client"), "{cls_renamed}");
        assert!(cls_renamed.contains("Client next;"), "{cls_renamed}");
    }

    #[test]
    fn rename_entity_syncs_model_type_references() {
        let (_t, h) = seeded();
        let pid =
            h.state().projects.iter().find(|p| p.id == "example-payments-hub").expect("payments example").id.clone();
        h.set_active(pid.clone()).unwrap();
        h.rename_entity(pid.clone(), "entity:Payment".into(), "Transaction".into()).unwrap();
        let st = h.state();
        let p = st.projects.iter().find(|p| p.id == pid).unwrap();
        assert!(p.entities.iter().any(|e| e.name == "Transaction"));
        let ev = p.entities.iter().find(|e| e.name == "PaymentEvent").unwrap();
        let field = ev.fields.iter().find(|f| f.name == "payment").unwrap();
        assert_eq!(field.ty, "Transaction", "{field:?}");
        assert!(p.relations.iter().any(|r| r.from == "PaymentEvent" && r.to == "Transaction"));
        let svc = p.beans.iter().find(|b| b.name == "PaymentService").unwrap();
        assert!(svc.methods.iter().any(|m| m.name == "initiate" && m.returns == "Transaction"), "{:?}", svc.methods);
        assert!(
            p.endpoints.iter().any(|e| e.path == "/api/payments/{id}" && e.returns == "Transaction"),
            "{:?}",
            p.endpoints.iter().map(|e| (&e.path, &e.returns)).collect::<Vec<_>>()
        );
    }

    #[test]
    fn scanned_uses_resolved_folder_path() {
        let mut t = TestCells::new();
        let h = t.cell::<Javis>();
        h.boot().unwrap();
        let outcome = |path: &str| ScanOutcome {
            path: path.into(),
            files: vec![
                RawFile { path: "pom.xml".into(), content: "<project><artifactId>shop</artifactId></project>".into() },
                RawFile {
                    path: "src/main/java/demo/Shop.java".into(),
                    content: "package demo; import jakarta.persistence.*; @Entity public class Shop { @Id Long id; }"
                        .into(),
                },
            ],
            error: String::new(),
        };
        h.scanned("tilde-shop".into(), "~/sample/shop".into(), outcome("/tmp/sample/shop")).unwrap();
        t.settle();
        let canonical = analyzer::id_for_path("/tmp/sample/shop");
        let st = h.state();
        let p = st.projects.iter().find(|p| p.id == canonical).expect("resolved-path id");
        assert_eq!(p.path, "/tmp/sample/shop");
        assert_eq!(st.active, canonical);
        assert!(p.entities.iter().any(|e| e.id == "entity:Shop"));

        // Refreshing the open project keeps its aspect view and a selection that still resolves;
        // scanning the same folder under another raw path reuses the same workspace entry.
        h.focus("entities".into(), "entity".into(), "entity:Shop".into()).unwrap();
        h.scanned("other-id".into(), "~/sample/shop".into(), outcome("/tmp/sample/shop")).unwrap();
        t.settle();
        let st = h.state();
        assert_eq!(st.projects.iter().filter(|p| p.source == "disk").count(), 1, "one entry per resolved folder");
        assert_eq!(st.active, canonical);
        assert_eq!(st.view, "entities");
        assert_eq!(st.selection.kind, "entity");
        assert_eq!(st.selection.id, "entity:Shop");
        assert!(st.notice.starts_with("Refreshed shop"), "notice {}", st.notice);
    }

    #[test]
    fn refresh_clears_selection_that_no_longer_exists() {
        let mut t = TestCells::new();
        let h = t.cell::<Javis>();
        h.boot().unwrap();
        let outcome = |entity: &str| ScanOutcome {
            path: "/tmp/refresh-shop".into(),
            files: vec![
                RawFile { path: "pom.xml".into(), content: "<project><artifactId>shop</artifactId></project>".into() },
                RawFile {
                    path: format!("src/main/java/demo/{entity}.java"),
                    content: format!(
                        "package demo; import jakarta.persistence.*; @Entity public class {entity} {{ @Id Long id; }}"
                    ),
                },
            ],
            error: String::new(),
        };
        h.scanned("refresh-shop".into(), "/tmp/refresh-shop".into(), outcome("OldName")).unwrap();
        t.settle();
        h.focus("entities".into(), "entity".into(), "entity:OldName".into()).unwrap();
        h.scanned("refresh-shop".into(), "/tmp/refresh-shop".into(), outcome("NewName")).unwrap();
        t.settle();
        let st = h.state();
        assert_eq!(st.view, "entities");
        assert_eq!(st.selection.kind, "", "stale selection clears: {:?}", st.selection);
    }

    #[test]
    fn rename_bean_updates_selected_message_id() {
        let (_t, h) = seeded();
        let pid = h.state().active.clone();
        let p = h.state().projects.iter().find(|p| p.id == pid).unwrap().clone();
        let Some(msg) = p.messages.iter().find(|m| p.beans.iter().any(|b| b.name == m.bean)).cloned() else {
            return;
        };
        let bean = p.beans.iter().find(|b| b.name == msg.bean).unwrap().clone();
        let new_name = format!("Next{}", bean.name);
        h.select("message".into(), msg.id.clone()).unwrap();
        h.rename_bean(pid.clone(), bean.id.clone(), new_name.clone()).unwrap();
        let st = h.state();
        let p2 = st.projects.iter().find(|p| p.id == pid).unwrap();
        assert_eq!(st.selection.kind, "message");
        assert!(p2.messages.iter().any(|m| m.id == st.selection.id), "selection {} not found", st.selection.id);
        assert_eq!(st.selection.id, replace_word(&msg.id, &bean.name, &new_name));
    }

    #[test]
    fn rename_entity_syncs_implicit_table_and_sql() {
        let dir = std::env::temp_dir().join(format!("javis-implicit-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("implicit-shop");
        std::fs::create_dir_all(root.join("src/main/java/demo")).unwrap();
        std::fs::create_dir_all(root.join("src/main/resources/db")).unwrap();
        std::fs::write(
            root.join("pom.xml"),
            r#"<project><artifactId>implicit-shop</artifactId><dependencies><dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-data-jpa</artifactId></dependency></dependencies></project>"#,
        )
        .unwrap();
        std::fs::write(
            root.join("src/main/java/demo/Item.java"),
            "package demo;\nimport jakarta.persistence.*;\n@Entity\npublic class Item {\n    @Id @GeneratedValue private Long id;\n    @Column(nullable = false) private String sku;\n}\n",
        )
        .unwrap();
        std::fs::write(
            root.join("src/main/resources/db/schema.sql"),
            "CREATE TABLE item (id BIGINT PRIMARY KEY, sku VARCHAR(40) NOT NULL);\nCREATE TABLE order_line (id BIGINT PRIMARY KEY, item_id BIGINT REFERENCES item(id));\n",
        )
        .unwrap();
        let mut t = TestCells::new();
        let h = t.cell::<Javis>();
        h.boot().unwrap();
        h.scan_path(root.to_string_lossy().into_owned()).unwrap();
        t.settle();
        let p0 = h.state().projects.iter().find(|x| x.source == "disk").unwrap().clone();
        assert!(p0.entities.iter().any(|e| e.name == "Item" && e.table == "item"), "entities: {:?}", p0.entities);
        h.rename_entity(p0.id.clone(), "entity:Item".into(), "CatalogItem".into()).unwrap();
        t.settle();
        let p = h.state().projects.iter().find(|x| x.id == p0.id).unwrap().clone();
        let ent = p.entities.iter().find(|e| e.name == "CatalogItem").expect("renamed entity");
        assert_eq!(ent.table, "catalog_item");
        assert!(!root.join("src/main/java/demo/Item.java").exists(), "old entity file should move");
        let java = std::fs::read_to_string(root.join("src/main/java/demo/CatalogItem.java")).unwrap();
        assert!(java.contains("public class CatalogItem"), "{java}");
        assert!(!p.tables.iter().any(|tb| tb.name == "item"), "tables: {:?}", p.tables);
        let catalog = p.tables.iter().find(|tb| tb.name == "catalog_item").expect("renamed table");
        assert!(catalog.columns.iter().any(|c| c.name == "sku"), "columns: {:?}", catalog.columns);
        let order = p.tables.iter().find(|tb| tb.name == "order_line").expect("order_line table");
        assert!(
            order.columns.iter().any(|c| c.name == "item_id" && c.fk == "catalog_item"),
            "fk should follow implicit table rename: {:?}",
            order.columns
        );
        let sql = std::fs::read_to_string(root.join("src/main/resources/db/schema.sql")).unwrap();
        assert!(sql.contains("CREATE TABLE catalog_item"), "{sql}");
        assert!(sql.contains("REFERENCES catalog_item(id)"), "{sql}");
        assert!(sql.contains("CREATE TABLE order_line"), "{sql}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rename_endpoint_resolves_duplicate_issue_on_disk() {
        let dir = std::env::temp_dir().join(format!("javis-dup-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("dup-app");
        std::fs::create_dir_all(root.join("src/main/java/demo")).unwrap();
        std::fs::write(
            root.join("pom.xml"),
            r#"<project><artifactId>dup-app</artifactId><dependencies><dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-web</artifactId></dependency></dependencies></project>"#,
        )
        .unwrap();
        for ctrl in ["A", "B"] {
            std::fs::write(
                root.join(format!("src/main/java/demo/{ctrl}.java")),
                format!(
                    "package demo;\nimport org.springframework.web.bind.annotation.*;\n@RestController\n@RequestMapping(\"/api\")\npublic class {ctrl} {{\n    @GetMapping(\"/x\")\n    public String one() {{ return \"{ctrl}\"; }}\n}}\n"
                ),
            )
            .unwrap();
        }
        let mut t = TestCells::new();
        let h = t.cell::<Javis>();
        h.boot().unwrap();
        h.scan_path(root.to_string_lossy().into_owned()).unwrap();
        t.settle();
        let p = h.state().projects.iter().find(|x| x.source == "disk").unwrap().clone();
        let issue = p.issues.iter().find(|i| i.title == "Duplicate endpoint path").expect("duplicate finding");
        assert!(p.endpoints.iter().any(|e| e.id == issue.target_id));
        let ep_a = p.endpoints.iter().find(|e| e.controller == "A").unwrap().clone();
        h.rename_endpoint(p.id.clone(), ep_a.id.clone(), "/api/y".into()).unwrap();
        t.settle();
        let p2 = h.state().projects.iter().find(|x| x.id == p.id).unwrap().clone();
        assert!(!p2.issues.iter().any(|i| i.title == "Duplicate endpoint path"), "findings: {:?}", p2.issues);
        assert!(
            p2.issues
                .iter()
                .all(|i| p2.endpoints.iter().any(|e| e.id == i.target_id)
                    || p2.beans.iter().any(|b| b.id == i.target_id))
        );
        assert!(p2.endpoints.iter().any(|e| e.controller == "A" && e.path == "/api/y"));
        let a_java = std::fs::read_to_string(root.join("src/main/java/demo/A.java")).unwrap();
        assert!(a_java.contains("@GetMapping(\"/y\")"), "{a_java}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn field_rename_updates_relations_without_touching_other_classes() {
        let dir = std::env::temp_dir().join(format!("javis-field-rel-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("rel-shop");
        std::fs::create_dir_all(root.join("src/main/java/demo")).unwrap();
        std::fs::create_dir_all(root.join("src/main/resources/db")).unwrap();
        std::fs::write(
            root.join("pom.xml"),
            r#"<project><artifactId>rel-shop</artifactId><dependencies><dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-data-jpa</artifactId></dependency></dependencies></project>"#,
        )
        .unwrap();
        std::fs::write(
            root.join("src/main/java/demo/Item.java"),
            "package demo;\nimport jakarta.persistence.*;\n@Entity\n@Table(name = \"item\")\npublic class Item {\n    @Id @GeneratedValue private Long id;\n    @Column(name = \"name\", nullable = false) private String name;\n    @ManyToOne\n    private Owner owner;\n    String getName() { return this.name; }\n    void setName(String name) { this.name = name; }\n    String label(Owner other) { return other.getName() + this.getName(); }\n}\n",
        )
        .unwrap();
        std::fs::write(
            root.join("src/main/java/demo/Owner.java"),
            "package demo;\nimport jakarta.persistence.*;\n@Entity\n@Table(name = \"owner\")\npublic class Owner {\n    @Id private Long id;\n    private String name;\n    @OneToMany(mappedBy = \"owner\") private List<Item> items;\n    @OneToMany(mappedBy = \"owner\") private List<Order> orders;\n    String getName() { return name; }\n}\n",
        )
        .unwrap();
        std::fs::write(
            root.join("src/main/java/demo/Order.java"),
            "package demo;\nimport jakarta.persistence.*;\n@Entity\n@Table(name = \"purchase_order\")\npublic class Order {\n    @Id private Long id;\n    @ManyToOne private Owner owner;\n}\n",
        )
        .unwrap();
        std::fs::write(
            root.join("src/main/java/demo/ItemService.java"),
            "package demo;\npublic class ItemService {\n    String itemName(Item item, Owner other) { return item.getName() + other.getName(); }\n    void rename(Item item) { item.setName(\"x\"); }\n    String ref(Owner o) { return o.getName(); }\n    java.util.function.Function<Item, String> f = Item::getName;\n}\n",
        )
        .unwrap();
        std::fs::write(
            root.join("src/main/resources/db/schema.sql"),
            "CREATE TABLE owner (id BIGINT PRIMARY KEY, name VARCHAR(40));\nCREATE TABLE item (id BIGINT PRIMARY KEY, name VARCHAR(40) NOT NULL, owner_id BIGINT REFERENCES owner(id));\n",
        )
        .unwrap();
        let mut t = TestCells::new();
        let h = t.cell::<Javis>();
        h.boot().unwrap();
        h.scan_path(root.to_string_lossy().into_owned()).unwrap();
        t.settle();
        let p = h.state().projects.iter().find(|x| x.source == "disk").unwrap().clone();
        let item_file = root.join("src/main/java/demo/Item.java");
        let owner_file = root.join("src/main/java/demo/Owner.java");
        let service_file = root.join("src/main/java/demo/ItemService.java");
        let schema_file = root.join("src/main/resources/db/schema.sql");
        let owner_before = std::fs::read_to_string(&owner_file).unwrap();

        // Field rename: entity file keeps annotation keys/other qualifiers intact, typed callers follow,
        // other entities with the same field/getter name stay untouched.
        h.rename_field(p.id.clone(), "entity:Item".into(), "name".into(), "title".into()).unwrap();
        t.settle();
        let item_java = std::fs::read_to_string(&item_file).unwrap();
        assert!(item_java.contains("private String title;"), "{item_java}");
        assert!(item_java.contains("@Column(name = \"title\", nullable = false)"), "{item_java}");
        assert!(item_java.contains("@Table(name = \"item\")"), "{item_java}");
        assert!(item_java.contains("String getTitle() { return this.title; }"), "{item_java}");
        assert!(item_java.contains("void setTitle(String title) { this.title = title; }"), "{item_java}");
        assert!(item_java.contains("other.getName() + this.getTitle()"), "foreign accessor stays: {item_java}");
        assert_eq!(std::fs::read_to_string(&owner_file).unwrap(), owner_before, "other entity untouched");
        let svc = std::fs::read_to_string(&service_file).unwrap();
        assert!(svc.contains("item.getTitle()") && svc.contains("item.setTitle("), "{svc}");
        assert!(svc.contains("other.getName()") && svc.contains("o.getName()"), "{svc}");
        assert!(svc.contains("Item::getTitle"), "{svc}");
        let sql = std::fs::read_to_string(&schema_file).unwrap();
        assert!(sql.contains("CREATE TABLE owner (id BIGINT PRIMARY KEY, name VARCHAR(40));"), "{sql}");
        assert!(sql.contains("title VARCHAR(40) NOT NULL"), "{sql}");
        assert!(!sql.contains("name VARCHAR(40) NOT NULL"), "{sql}");

        // Owning relation rename: implicit join column follows, mappedBy follows, no @Column is added.
        let ent = h
            .state()
            .projects
            .iter()
            .find(|x| x.id == p.id)
            .unwrap()
            .entities
            .iter()
            .find(|e| e.id == "entity:Item")
            .unwrap()
            .clone();
        assert!(ent.fields.iter().any(|f| f.name == "owner" && f.column == "owner_id"), "{:?}", ent.fields);
        h.rename_field(p.id.clone(), "entity:Item".into(), "owner".into(), "buyer".into()).unwrap();
        t.settle();
        let p2 = h.state().projects.iter().find(|x| x.id == p.id).unwrap().clone();
        let ent2 = p2.entities.iter().find(|e| e.id == "entity:Item").unwrap();
        assert!(ent2.fields.iter().any(|f| f.name == "buyer" && f.column == "buyer_id"), "{:?}", ent2.fields);
        let rel = p2.relations.iter().find(|r| r.from == "Item" && r.field == "buyer").expect("renamed relation");
        assert_eq!(rel.id, "rel:Item:buyer:Owner");
        let inverse = p2.relations.iter().find(|r| r.from == "Owner" && r.field == "items").expect("inverse relation");
        assert_eq!(inverse.mapped_by, "buyer", "mappedBy follows renamed field");
        let owner_java = std::fs::read_to_string(&owner_file).unwrap();
        assert!(owner_java.contains("mappedBy = \"buyer\""), "inverse annotation follows: {owner_java}");
        assert_eq!(owner_java.matches("mappedBy = \"buyer\"").count(), 1, "only Item inverse changes: {owner_java}");
        assert_eq!(owner_java.matches("mappedBy = \"owner\"").count(), 1, "Order inverse stays: {owner_java}");
        assert!(owner_java.contains("@OneToMany(mappedBy = \"owner\") private List<Order> orders;"), "{owner_java}");
        let orders_inv = p2.relations.iter().find(|r| r.from == "Owner" && r.field == "orders").unwrap();
        assert_eq!(orders_inv.mapped_by, "owner");
        let table = p2.tables.iter().find(|t| t.name == "item").expect("item table");
        assert!(table.columns.iter().any(|c| c.name == "buyer_id" && c.fk == "owner"), "{:?}", table.columns);
        assert!(!table.columns.iter().any(|c| c.name == "owner_id"), "{:?}", table.columns);
        let item_java = std::fs::read_to_string(&item_file).unwrap();
        assert!(item_java.contains("private Owner buyer;"), "{item_java}");
        assert!(!item_java.contains("@Column(name = \"buyer_id\""), "relation field must not get @Column: {item_java}");
        let sql = std::fs::read_to_string(&schema_file).unwrap();
        assert!(sql.contains("buyer_id BIGINT REFERENCES owner(id)"), "{sql}");
        assert!(!sql.contains("owner_id"), "{sql}");

        // Owning relation column edit patches @JoinColumn and the schema.
        h.set_column_name(p.id.clone(), "entity:Item".into(), "buyer".into(), "purchaser_id".into()).unwrap();
        t.settle();
        let item_java = std::fs::read_to_string(&item_file).unwrap();
        assert!(item_java.contains("@JoinColumn(name = \"purchaser_id\")\n    private Owner buyer;"), "{item_java}");
        let p3 = h.state().projects.iter().find(|x| x.id == p.id).unwrap().clone();
        let rel = p3.relations.iter().find(|r| r.from == "Item" && r.field == "buyer").unwrap();
        assert_eq!(rel.join_column, "purchaser_id");
        assert!(p3.tables.iter().find(|t| t.name == "item").unwrap().columns.iter().any(|c| c.name == "purchaser_id"));
        let sql = std::fs::read_to_string(&schema_file).unwrap();
        assert!(sql.contains("purchaser_id BIGINT REFERENCES owner(id)"), "{sql}");
        assert!(!sql.contains("buyer_id"), "{sql}");

        // Relation constraints live on @JoinColumn; inverse sides and generated relations are refused.
        h.set_field_prop(p.id.clone(), "entity:Item".into(), "buyer".into(), "nullable".into(), "false".into())
            .unwrap();
        t.settle();
        let item_java = std::fs::read_to_string(&item_file).unwrap();
        assert!(
            item_java.contains("@JoinColumn(name = \"purchaser_id\", nullable = false)\n    private Owner buyer;"),
            "{item_java}"
        );
        assert!(!item_java.contains("@Column(name = \"purchaser_id\""), "{item_java}");
        let p3 = h.state().projects.iter().find(|x| x.id == p.id).unwrap().clone();
        let buyer_field = p3
            .entities
            .iter()
            .find(|e| e.id == "entity:Item")
            .unwrap()
            .fields
            .iter()
            .find(|f| f.name == "buyer")
            .unwrap();
        assert!(!buyer_field.nullable, "{buyer_field:?}");
        let purchaser_col = p3
            .tables
            .iter()
            .find(|t| t.name == "item")
            .unwrap()
            .columns
            .iter()
            .find(|c| c.name == "purchaser_id")
            .unwrap();
        assert!(!purchaser_col.nullable, "{purchaser_col:?}");
        assert!(
            h.set_field_prop(p.id.clone(), "entity:Item".into(), "buyer".into(), "generated".into(), "true".into())
                .is_err()
        );
        assert!(
            h.set_field_prop(p.id.clone(), "entity:Owner".into(), "items".into(), "unique".into(), "true".into())
                .is_err()
        );
        assert_eq!(std::fs::read_to_string(&item_file).unwrap(), item_java);

        // Column collisions are refused for both field and column renames.
        assert!(
            h.set_column_name(p.id.clone(), "entity:Item".into(), "buyer".into(), "title".into()).is_err(),
            "renaming a column onto an existing column must fail"
        );
        assert!(
            h.rename_field(p.id.clone(), "entity:Item".into(), "title".into(), "purchaserId".into()).is_err(),
            "renaming a field onto an existing column must fail"
        );
        assert_eq!(std::fs::read_to_string(&item_file).unwrap(), item_java);
        assert_eq!(std::fs::read_to_string(&schema_file).unwrap(), sql);

        // Non-owning relation rename: no table column or @Column is invented,
        // and naming a column on the inverse side is refused.
        h.rename_field(p.id.clone(), "entity:Owner".into(), "items".into(), "entries".into()).unwrap();
        t.settle();
        let owner_after = std::fs::read_to_string(&owner_file).unwrap();
        assert!(owner_after.contains("private List<Item> entries;"), "{owner_after}");
        assert!(owner_after.contains("@Table(name = \"owner\")"), "{owner_after}");
        assert!(!owner_after.contains("@Column(name = \"entries\""), "{owner_after}");
        let p4 = h.state().projects.iter().find(|x| x.id == p.id).unwrap().clone();
        assert!(p4.relations.iter().any(|r| r.from == "Owner" && r.field == "entries"));
        assert!(p4.tables.iter().find(|t| t.name == "owner").unwrap().columns.iter().all(|c| c.name != "entries"));
        assert!(h.set_column_name(p.id.clone(), "entity:Owner".into(), "entries".into(), "item_list".into()).is_err());
        assert_eq!(std::fs::read_to_string(&schema_file).unwrap(), sql);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn edits_sync_database_tags_file_meta_and_main_class() {
        let dir = std::env::temp_dir().join(format!("javis-meta-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("meta-shop");
        std::fs::create_dir_all(root.join("src/main/java/demo")).unwrap();
        std::fs::create_dir_all(root.join("src/main/resources")).unwrap();
        std::fs::write(
            root.join("pom.xml"),
            r#"<project><parent><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-parent</artifactId><version>3.5.0</version></parent><artifactId>meta-shop</artifactId><dependencies><dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-data-jpa</artifactId></dependency></dependencies></project>"#,
        )
        .unwrap();
        std::fs::write(
            root.join("src/main/java/demo/DemoApplication.java"),
            "package demo;\nimport org.springframework.boot.autoconfigure.SpringBootApplication;\n@SpringBootApplication\npublic class DemoApplication {\n    public static void main(String[] args) {}\n}\n",
        )
        .unwrap();
        std::fs::write(
            root.join("src/main/java/demo/Item.java"),
            "package demo;\nimport jakarta.persistence.*;\n@Entity\npublic class Item {\n    @Id private Long id;\n    private String name;\n}\n",
        )
        .unwrap();
        std::fs::write(
            root.join("src/main/resources/application.properties"),
            "server.port=8081\nspring.datasource.url=jdbc:postgresql://localhost/shop\n",
        )
        .unwrap();
        let mut t = TestCells::new();
        let h = t.cell::<Javis>();
        h.boot().unwrap();
        h.scan_path(root.to_string_lossy().into_owned()).unwrap();
        t.settle();
        let p = h.state().projects.iter().find(|x| x.source == "disk").unwrap().clone();
        assert_eq!(p.main_class, "demo.DemoApplication");
        assert_eq!(p.database, "PostgreSQL");
        assert!(p.tags.iter().any(|tag| tag == "PostgreSQL"), "{:?}", p.tags);

        h.rename_bean(p.id.clone(), "bean:DemoApplication".into(), "ShopApplication".into()).unwrap();
        t.settle();
        assert_eq!(h.state().projects.iter().find(|x| x.id == p.id).unwrap().main_class, "demo.ShopApplication");
        assert!(root.join("src/main/java/demo/ShopApplication.java").exists());
        assert!(!root.join("src/main/java/demo/DemoApplication.java").exists());

        let cfg = p.configs.iter().find(|c| c.key == "spring.datasource.url").unwrap().clone();
        h.update_config(p.id.clone(), cfg.id.clone(), "jdbc:mysql://localhost/shop".into()).unwrap();
        t.settle();
        let st = h.state();
        let p2 = st.projects.iter().find(|x| x.id == p.id).unwrap().clone();
        assert_eq!(p2.database, "MySQL");
        assert_eq!(p2.db_url, "jdbc:mysql://localhost/shop");
        assert!(p2.tags.iter().any(|tag| tag == "MySQL"), "{:?}", p2.tags);
        assert!(!p2.tags.iter().any(|tag| tag == "PostgreSQL"), "stale db tag: {:?}", p2.tags);

        h.set_table_name(p.id.clone(), "entity:Item".into(), "catalog_item".into()).unwrap();
        t.settle();
        let st = h.state();
        let p3 = st.projects.iter().find(|x| x.id == p.id).unwrap().clone();
        let f = p3.files.iter().find(|f| f.path == "src/main/java/demo/Item.java").expect("Item.java");
        assert!(f.content.contains("@Table(name = \"catalog_item\")"), "{}", f.content);
        assert_eq!(f.lines, f.content.lines().count() as u32, "line metadata refreshed");
        assert_eq!(f.size, f.content.len() as u32, "size metadata refreshed");
        assert_eq!(p3.stats.loc, p3.files.iter().map(|f| f.lines).sum::<u32>(), "LOC refreshed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn endpoint_route_edit_refreshes_source_metadata() {
        let dir = std::env::temp_dir().join(format!("javis-endpoint-meta-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("claims-api");
        std::fs::create_dir_all(root.join("src/main/java/demo")).unwrap();
        std::fs::write(root.join("pom.xml"), r#"<project><artifactId>claims-api</artifactId><dependencies><dependency><groupId>jakarta.platform</groupId><artifactId>jakarta.jakartaee-api</artifactId><version>11.0.0</version></dependency></dependencies></project>"#).unwrap();
        std::fs::write(
            root.join("src/main/java/demo/ClaimResource.java"),
            "package demo;\nimport jakarta.ws.rs.*;\n@Path(\"/claims\")\npublic class ClaimResource {\n    @GET\n    public String list() { return \"ok\"; }\n}\n",
        )
        .unwrap();
        let mut t = TestCells::new();
        let h = t.cell::<Javis>();
        h.boot().unwrap();
        h.scan_path(root.to_string_lossy().into_owned()).unwrap();
        t.settle();
        let p = h.state().projects.iter().find(|x| x.source == "disk").unwrap().clone();
        let ep = p.endpoints.iter().find(|e| e.controller == "ClaimResource").expect("endpoint").clone();
        h.rename_endpoint(p.id.clone(), ep.id.clone(), "/claims/all".into()).unwrap();
        t.settle();
        let p2 = h.state().projects.iter().find(|x| x.id == p.id).unwrap().clone();
        let f = p2.files.iter().find(|f| f.path == "src/main/java/demo/ClaimResource.java").expect("resource file");
        assert!(f.content.contains("@Path(\"/all\")"), "{}", f.content);
        assert_eq!(f.lines, f.content.lines().count() as u32, "lines refreshed after inserting @Path");
        assert_eq!(f.size, f.content.len() as u32, "size refreshed after inserting @Path");
        assert_eq!(p2.stats.loc, p2.files.iter().map(|f| f.lines).sum::<u32>());
        let disk = std::fs::read_to_string(root.join("src/main/java/demo/ClaimResource.java")).unwrap();
        assert!(disk.contains("@Path(\"/all\")"), "{disk}");

        let ep2 = p2.endpoints.iter().find(|e| e.controller == "ClaimResource").expect("endpoint 2").clone();
        assert_eq!(ep2.path, "/claims/all");
        h.rename_endpoint(p.id.clone(), ep2.id.clone(), "/claims".into()).unwrap();
        t.settle();
        let p3 = h.state().projects.iter().find(|x| x.id == p.id).unwrap().clone();
        let f3 = p3.files.iter().find(|f| f.path == "src/main/java/demo/ClaimResource.java").expect("resource file 3");
        assert!(!f3.content.contains("@Path(\"/all\")"), "{}", f3.content);
        assert_eq!(f3.lines, f3.content.lines().count() as u32, "lines refreshed after removing @Path");
        assert_eq!(f3.size, f3.content.len() as u32, "size refreshed after removing @Path");
        assert_eq!(p3.stats.loc, p3.files.iter().map(|f| f.lines).sum::<u32>());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A small project on disk, scanned; the folder is removed when the guard drops.
    struct OnDisk(std::path::PathBuf);
    impl Drop for OnDisk {
        fn drop(&mut self) {
            _ = std::fs::remove_dir_all(&self.0);
        }
    }
    impl OnDisk {
        fn new(name: &str, files: &[(&str, &str)]) -> Self {
            let root = std::env::temp_dir().join(format!("javis-{name}-{}", std::process::id()));
            _ = std::fs::remove_dir_all(&root);
            for (path, content) in files {
                let file = root.join(path);
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, content).unwrap();
            }
            Self(root)
        }
        fn read(&self, path: &str) -> String {
            std::fs::read_to_string(self.0.join(path)).unwrap()
        }
        fn scan(&self) -> (TestCells, Handle<Javis>, String) {
            let mut t = TestCells::new();
            let h = t.cell::<Javis>();
            h.scan_path(self.0.to_string_lossy().into_owned()).unwrap();
            t.settle();
            let id = h.state().active.clone();
            (t, h, id)
        }
    }

    #[test]
    fn an_edit_never_overwrites_a_file_changed_since_the_scan() {
        let item = "src/main/java/demo/Item.java";
        let source = "package demo;\n@Entity\npublic class Item {\n    @Id Long id;\n    String title;\n}\n";
        let user = "package demo;\npublic class Use { Item item; }\n";
        let dir = OnDisk::new("stale", &[(item, source), ("src/main/java/demo/Use.java", user)]);
        let (mut t, h, id) = dir.scan();
        let edited = source.replace("String title;", "String title;\n    int added;");
        std::fs::write(dir.0.join(item), &edited).unwrap();
        h.rename_entity(id.clone(), "entity:Item".into(), "Product".into()).unwrap();
        t.settle();
        assert_eq!(dir.read(item), edited, "the person's change is kept");
        assert_eq!(dir.read("src/main/java/demo/Use.java"), user, "all files or none");
        assert!(h.state().notice.starts_with("Nothing was written"), "{}", h.state().notice);
        // the model went back to what is on disk, so the same edit now works
        let entity = h.state().project(&id).unwrap().entities[0].clone();
        assert!(entity.name == "Item" && entity.fields.iter().any(|f| f.name == "added"));
        h.rename_entity(id, "entity:Item".into(), "Product".into()).unwrap();
        t.settle();
        assert!(h.state().notice.starts_with("Saved 2 file(s)"), "{}", h.state().notice);
        assert!(dir.read("src/main/java/demo/Product.java").contains("int added;"));
        assert!(!dir.0.join(item).exists());
    }

    #[test]
    fn a_restart_reads_local_projects_again() {
        let dir = OnDisk::new("restart", &[("src/main/resources/application.properties", "server.port=1\n")]);
        let (mut t, h, id) = dir.scan();
        h.set_active(id.clone()).unwrap();
        std::fs::write(dir.0.join("src/main/resources/application.properties"), "server.port=2\n").unwrap();
        h.resume().unwrap();
        t.settle();
        assert_eq!(h.state().project(&id).unwrap().server_port, "2");
        assert!(h.state().active == id && !h.state().busy);
        // a folder that is gone keeps what was read last
        std::fs::remove_dir_all(&dir.0).unwrap();
        h.resume().unwrap();
        t.settle();
        assert_eq!(h.state().project(&id).unwrap().server_port, "2");
    }

    #[test]
    fn a_background_rescan_keeps_the_selection_of_the_open_project() {
        let dir = OnDisk::new("background", &[("src/main/java/a/A.java", "package a; @Service public class A {}")]);
        let (mut t, h, _) = dir.scan();
        h.boot().unwrap();
        let open = h.state().projects[0].clone();
        h.set_active(open.id.clone()).unwrap();
        h.focus("entities".into(), "entity".into(), open.entities[0].id.clone()).unwrap();
        h.resume().unwrap();
        t.settle();
        assert_eq!(h.state().active, open.id);
        assert_eq!(h.state().selection.id, open.entities[0].id);
    }

    #[test]
    fn a_large_file_is_edited_whole() {
        let path = "src/main/java/demo/Big.java";
        let filler = "    // padding padding padding padding padding\n".repeat(4000);
        let source = format!(
            "package demo;\n@Entity\n@Table(name = \"big\")\npublic class Big {{\n    @Id Long id;\n{filler}}}\n"
        );
        assert!(source.len() > 150_000);
        let dir = OnDisk::new("large", &[(path, &source)]);
        let (mut t, h, id) = dir.scan();
        h.set_table_name(id, "entity:Big".into(), "huge".into()).unwrap();
        t.settle();
        assert_eq!(dir.read(path), source.replace("\"big\"", "\"huge\""));
    }

    #[test]
    fn a_failed_write_puts_every_file_back() {
        let dir = OnDisk::new("rollback", &[("a.txt", "a"), ("b.txt", "b")]);
        let edit = |path: &str, from: &str, before: &str| SourceEdit {
            path: path.into(),
            from: from.into(),
            before: before.into(),
            after: "new".into(),
        };
        // the second target's folder does not exist, so its write fails after the first succeeded
        let r = write_edits(&dir.0, &[edit("a.txt", "a.txt", "a"), edit("missing/b.txt", "b.txt", "b")]);
        assert!(r.is_err());
        assert_eq!((dir.read("a.txt"), dir.read("b.txt")), ("a".into(), "b".into()));
        assert!(write_edits(&dir.0, &[edit("b.txt", "a.txt", "a")]).is_err(), "a rename never replaces a file");
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 2, "no temporary files stay");
    }

    #[test]
    fn a_class_rename_leaves_other_classes_of_that_name_alone() {
        let order = "package shop;\n@Entity\npublic class Order {\n    @Id Long id;\n}\n";
        let config =
            "package shop;\nimport org.springframework.core.annotation.Order;\n@Order(1)\npublic class Setup {}\n";
        let dir = OnDisk::new(
            "names",
            &[("src/main/java/shop/Order.java", order), ("src/main/java/shop/Setup.java", config)],
        );
        let (mut t, h, id) = dir.scan();
        h.rename_entity(id.clone(), "entity:Order".into(), "Purchase".into()).unwrap();
        t.settle();
        assert_eq!(dir.read("src/main/java/shop/Setup.java"), config, "Spring's @Order is not ours");
        assert!(dir.read("src/main/java/shop/Purchase.java").contains("class Purchase"));

        let twin =
            OnDisk::new("twins", &[("a/src/main/java/a/Order.java", order), ("b/src/main/java/b/Order.java", order)]);
        let (_t, h, id) = twin.scan();
        assert!(h.rename_entity(id, "entity:Order".into(), "Purchase".into()).is_err(), "ambiguous names are refused");
    }

    #[test]
    fn repeated_yaml_keys_are_not_edited_blindly() {
        let yml = "server:\n  port: 1\n---\nserver:\n  port: 2\n";
        let dir = OnDisk::new("yaml", &[("src/main/resources/application.yml", yml)]);
        let (_t, h, id) = dir.scan();
        let second = h.state().project(&id).unwrap().configs[1].id.clone();
        assert!(h.update_config(id, second, "3".into()).is_err());
        assert_eq!(dir.read("src/main/resources/application.yml"), yml);
    }

    #[test]
    fn a_custom_run_command_starts_logs_exits_and_survives_a_rescan() {
        let dir = OnDisk::new("run", &[("Main.java", "class Main { public static void main(String[] a) {} }")]);
        let (mut t, h, id) = dir.scan();
        assert!(h.run_project(id.clone()).is_err(), "nothing to run without a build file");
        h.set_run_command(id.clone(), "echo hello-run; exec sleep 30".into()).unwrap();
        h.refresh_project(id.clone()).unwrap();
        t.settle();
        assert_eq!(h.state().project(&id).unwrap().run_command, "echo hello-run; exec sleep 30");
        h.run_project(id.clone()).unwrap();
        t.settle();
        let status = h.state().run_status.clone();
        assert!(status.starts_with("running · pid"), "{status}");
        let watch = || {
            let run = watch_run(id.clone(), dir.0.to_string_lossy().into_owned(), status.clone());
            aio::rt().block_on(run)
        };
        let until = |want: &dyn Fn(&(bool, String)) -> bool| {
            (0..100).any(|_| {
                std::thread::sleep(Duration::from_millis(50));
                want(&watch())
            })
        };
        assert!(until(&|(alive, log)| *alive && log.contains("hello-run")), "{:?}", watch());
        h.stop_project(id.clone()).unwrap();
        t.settle();
        assert!(h.state().run_status.starts_with("stopped"), "{}", h.state().run_status);
        assert!(until(&|(alive, _)| !alive));
        _ = std::fs::remove_file(run_log_path(&id));
    }

    #[test]
    fn the_saved_shape_is_as_kept() {
        aio::testing::saved_shape("saved-shape.json").cell::<Javis>().check();
    }
}
