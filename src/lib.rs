//! Javis — the visual Java / Jakarta EE / Spring Boot guru.
//! A local-first aio-rs desktop app: scans Java projects into a rich model and
//! renders entities, ER schema, beans, endpoints, flows, messaging, config and source.

pub mod analyzer;
pub mod examples;
pub mod model;
pub mod ui;

use aio::ui::prelude::*;
use aio::{Cx, Effect, Handle, ensure, reject};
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

#[aio::cell(persist, coalesce, id = "javis")]
pub struct Javis {
    pub booted: bool,
    pub projects: Vec<Project>,
    pub active: String,
    pub view: String,
    pub selection: Selection,
    pub search: String,
    pub busy: bool,
    pub notice: String,
    pub run_project: String,
    pub run_status: String,
    pub run_log: String,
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

fn snake_case(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_uppercase() {
            if i > 0 && !out.ends_with('_') {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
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
            let (k, v) = part.split_once('=')?;
            let vt = v.trim();
            if vt.len() >= 2
                && ((vt.starts_with('"') && vt.ends_with('"')) || (vt.starts_with('\'') && vt.ends_with('\'')))
            {
                out.push(format!("{} = \"{new}\"", k.trim()));
                changed = true;
                continue;
            }
        }
        out.push(part);
    }
    if changed { Some(out.join(", ")) } else { None }
}

fn patch_table_name(content: &str, new: &str) -> String {
    let starts = line_spans(content);
    let nlines = line_count(content, &starts);
    let mut table_pos = None;
    for i in 0..nlines {
        let line = line_at(content, &starts, i);
        let t = line.trim();
        if t.starts_with("//") || t.starts_with('*') || t.starts_with("/*") {
            continue;
        }
        if let Some(p) = find_annotation_at(line, "Table") {
            table_pos = Some(starts[i] + p);
            break;
        }
    }
    if let Some(pos) = table_pos {
        let token_end = pos + "@Table".len();
        let after = &content[token_end..];
        let ws: usize = after.chars().take_while(|c| c.is_whitespace()).map(|c| c.len_utf8()).sum();
        if after[ws..].starts_with('(') {
            let open = token_end + ws;
            let Some(close) = find_close_paren(content, open) else { return content.to_string() };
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
        let line = line_at(content, &starts, i);
        let t = line.trim();
        if t.starts_with("//") || t.starts_with('*') || t.starts_with("/*") {
            continue;
        }
        if find_annotation_at(line, "Entity").is_some() {
            let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            return format!("{}{indent}@Table(name = \"{new}\")\n{}", &content[..starts[i]], &content[starts[i]..]);
        }
    }
    for i in 0..nlines {
        let line = line_at(content, &starts, i);
        if line.contains("class ") {
            let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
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

fn patch_config_value(content: &str, key: &str, new_value: &str) -> String {
    if content.contains("<property") || content.contains("<jta-data-source>") {
        if key == "jakarta.persistence.jta-data-source"
            && let Some(open) = content.find("<jta-data-source>")
        {
            let from = open + "<jta-data-source>".len();
            if let Some(e) = content[from..].find("</jta-data-source>") {
                return format!("{}{}{}", &content[..from], new_value, &content[from + e..]);
            }
        }
        // persistence.xml: name="key" value="old"
        if let Some(kpos) = content.find(&format!("name=\"{key}\""))
            && let Some(vrel) = content[kpos..].find("value=\"")
        {
            let vs = kpos + vrel + 7;
            if let Some(ve) = content[vs..].find('"') {
                return format!("{}{}{}", &content[..vs], new_value, &content[vs + ve..]);
            }
        }
        return content.to_string();
    }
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
        if let Some(eq) = trimmed.find('=')
            && yaml_colon.is_none_or(|colon| eq < colon)
        {
            let lhs = &trimmed[..eq];
            if lhs.trim() == key {
                let after = &trimmed[eq + 1..];
                let spaces = &after[..after.len() - after.trim_start().len()];
                let gap = if spaces.is_empty() { " " } else { spaces };
                lines.push(format!("{indent}{lhs}={gap}{new_value}"));
            } else {
                lines.push(line.to_string());
            }
            continue;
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
            lines.push(format!("{indent}{raw_key}:{gap}{new_value}"));
            continue;
        }
        if value_part.is_empty() || value_part.starts_with('#') {
            stack.push((indent_len, local.to_string()));
        }
        lines.push(line.to_string());
    }
    let mut out = lines.join("\n");
    if content.ends_with('\n') {
        out.push('\n');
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

fn line_has_field_decl(line: &str, field_name: &str) -> bool {
    let t = line.trim();
    if t.starts_with("//") || t.starts_with('*') || t.starts_with("/*") {
        return false;
    }
    let b = t.as_bytes();
    let needle = field_name.as_bytes();
    let mut i = 0usize;
    while i + needle.len() <= b.len() {
        if &b[i..i + needle.len()] == needle {
            let before_ok = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_' || b[i - 1] == b'$');
            let mut j = i + needle.len();
            let after_ok = j >= b.len() || !(b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'$');
            if before_ok && after_ok {
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j >= b.len() || matches!(b[j], b';' | b'=' | b',') {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

/// Set `key = value` on the field's `@Column` annotation, adding one if the field has none.
/// Handles annotations on preceding lines or inline with the field declaration.
fn patch_column_attr(content: &str, field_name: &str, key: &str, value: &str) -> String {
    let starts = line_spans(content);
    let nlines = line_count(content, &starts);
    let Some(fi) = (0..nlines).find(|&i| line_has_field_decl(line_at(content, &starts, i), field_name)) else {
        return content.to_string();
    };
    if let Some((start, end)) = find_field_annotation_span(content, &starts, fi, "Column") {
        let ann = &content[start..end];
        let after_name = 1 + "Column".len();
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
        return format!("{}@Column({key} = {value}){}", &content[..start], &content[end..]);
    }
    let line_start = starts[fi];
    let indent: String = content[line_start..].chars().take_while(|c| c.is_whitespace()).collect();
    format!("{}{indent}@Column({key} = {value})\n{}", &content[..line_start], &content[line_start..])
}

/// Find an annotation token (plus its argument list if present) on a field declaration or its preceding lines.
fn find_field_annotation_span(content: &str, starts: &[usize], fi: usize, name: &str) -> Option<(usize, usize)> {
    let nlines = line_count(content, starts);
    let mut order = vec![fi];
    let mut i = fi;
    let mut scanned = 0usize;
    while i > 0 && scanned < 12 {
        i -= 1;
        scanned += 1;
        if i >= nlines {
            break;
        }
        let t = line_at(content, starts, i).trim();
        if t.ends_with(';') || t.ends_with('}') || t.ends_with('{') {
            break;
        }
        order.push(i);
    }
    for idx in order {
        if idx >= nlines {
            continue;
        }
        let line = line_at(content, starts, idx);
        if let Some(p) = find_annotation_at(line, name) {
            let abs = starts[idx] + p;
            let token_end = abs + 1 + name.len();
            let after = &content[token_end..];
            let ws: usize = after.chars().take_while(|c| *c == ' ' || *c == '\t').map(|c| c.len_utf8()).sum();
            let end = if after[ws..].starts_with('(') {
                find_close_paren(content, token_end + ws).map(|c| c + 1).unwrap_or(token_end)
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
    let nlines = line_count(content, &starts);
    let Some(fi) = (0..nlines).find(|&i| line_has_field_decl(line_at(content, &starts, i), field_name)) else {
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

/// Rename JavaBean getter/setter/is-accessors for a field across a source file.
fn replace_field_accessors(content: &str, old: &str, new: &str) -> String {
    if old == new {
        return content.to_string();
    }
    let old_cap = capitalize_first(old);
    let new_cap = capitalize_first(new);
    let mut out = content.to_string();
    for prefix in ["get", "set", "is"] {
        let from = format!("{prefix}{old_cap}");
        if out.contains(&from) {
            out = replace_word(&out, &from, &format!("{prefix}{new_cap}"));
        }
    }
    out
}

/// Whether an entity source declares an explicit table name via `@Table(name = ...)`.
fn table_annotation_has_name(content: &str) -> bool {
    let starts = line_spans(content);
    let nlines = line_count(content, &starts);
    for i in 0..nlines {
        let line = line_at(content, &starts, i);
        let t = line.trim();
        if t.starts_with("//") || t.starts_with('*') || t.starts_with("/*") {
            continue;
        }
        if let Some(p) = find_annotation_at(line, "Table") {
            let abs = starts[i] + p;
            let token_end = abs + 1 + "Table".len();
            let after = &content[token_end..];
            let ws: usize = after.chars().take_while(|c| *c == ' ' || *c == '\t').map(|c| c.len_utf8()).sum();
            if after[ws..].starts_with('(') {
                let open = token_end + ws;
                if let Some(close) = find_close_paren(content, open) {
                    let inner = &content[open + 1..close];
                    return split_annotation_args(inner).iter().any(|p| annotation_arg_key(p) == Some("name"));
                }
            }
            return false;
        }
    }
    false
}

/// Keep flow step labels/details and insight text in sync with a table rename.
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

/// Replace local column references in one SQL line, leaving `REFERENCES table(col)` targets untouched.
fn replace_sql_column_refs(line: &str, old: &str, new: &str) -> String {
    if old.is_empty() || old == new {
        return line.to_string();
    }
    let b = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'-' && i + 1 < b.len() && b[i + 1] == b'-' {
            out.push_str(&line[i..]);
            break;
        }
        if b[i] == b'\'' {
            let start = i;
            i += 1;
            while i < b.len() {
                if b[i] == b'\\' {
                    i = (i + 2).min(b.len());
                    continue;
                }
                let ch = b[i];
                i += 1;
                if ch == b'\'' {
                    break;
                }
            }
            out.push_str(&line[start..i]);
            continue;
        }
        if b[i] == b'"' || b[i] == b'`' {
            let q = b[i];
            let start = i;
            i += 1;
            while i < b.len() && b[i] != q {
                i += 1;
            }
            let closed = i < b.len();
            if closed {
                i += 1;
            }
            let inner = if closed { &line[start + 1..i - 1] } else { &line[start + 1..i] };
            let prev_dot = line[..start].trim_end().ends_with('.');
            if !prev_dot && inner == old {
                out.push(q as char);
                out.push_str(new);
                if closed {
                    out.push(q as char);
                }
            } else {
                out.push_str(&line[start..i]);
            }
            continue;
        }
        if b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$') {
                i += 1;
            }
            let word = &line[start..i];
            let prev_dot = line[..start].trim_end().ends_with('.');
            if !prev_dot && word.eq_ignore_ascii_case("references") {
                out.push_str(word);
                let ws0 = i;
                while i < b.len() && b[i].is_ascii_whitespace() {
                    i += 1;
                }
                out.push_str(&line[ws0..i]);
                let table_start = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'$' | b'.' | b'"' | b'`'))
                {
                    i += 1;
                }
                out.push_str(&line[table_start..i]);
                let ws1 = i;
                while i < b.len() && b[i].is_ascii_whitespace() {
                    i += 1;
                }
                if i < b.len() && b[i] == b'(' {
                    out.push_str(&line[ws1..i]);
                    if let Some(close) = find_close_paren(line, i) {
                        out.push_str(&line[i..=close]);
                        i = close + 1;
                    } else {
                        out.push_str(&line[i..]);
                        i = b.len();
                    }
                } else {
                    i = ws1;
                }
                continue;
            }
            if !prev_dot && word == old {
                out.push_str(new);
            } else {
                out.push_str(word);
            }
            continue;
        }
        let ch = line[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn sql_table_matches(raw: &str, table: &str) -> bool {
    let t = raw.trim().trim_matches('"').trim_matches('`');
    let base = t.rsplit('.').next().unwrap_or(t).trim_matches('"').trim_matches('`');
    base.eq_ignore_ascii_case(table)
}

/// Replace a column name inside one `CREATE TABLE <table> (...)` block of a SQL schema and
/// in `CREATE INDEX ... ON <table>(...)` statements.
fn patch_sql_column(content: &str, table: &str, old_col: &str, new_col: &str) -> String {
    let mut out_lines: Vec<String> = Vec::new();
    let mut in_table = false;
    let mut depth = 0i32;
    let mut opened = false;
    for line in content.lines() {
        let t = line.trim_start();
        let lower = t.to_ascii_lowercase();
        let mut just_opened = false;
        if !in_table && lower.starts_with("create table") {
            let mut rest = t[12..].trim_start();
            if rest.len() >= 13 && rest[..13].eq_ignore_ascii_case("if not exists") {
                rest = rest[13..].trim_start();
            }
            let raw: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '"' || *c == '`' || *c == '.')
                .collect();
            if sql_table_matches(&raw, table) {
                in_table = true;
                depth = 0;
                opened = false;
                just_opened = true;
            }
        } else if !in_table
            && (lower.starts_with("create index") || lower.starts_with("create unique index"))
            && let Some(on_pos) = lower.find(" on ")
        {
            let after_on = on_pos + 4;
            let rest = &line[after_on..];
            let ws: usize = rest.chars().take_while(|c| c.is_whitespace()).map(|c| c.len_utf8()).sum();
            let ident: String = rest[ws..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '"' | '`' | '$'))
                .collect();
            if sql_table_matches(&ident, table) {
                let cut = after_on + ws + ident.len();
                out_lines.push(format!("{}{}", &line[..cut], replace_sql_column_refs(&line[cut..], old_col, new_col)));
                continue;
            }
        }
        if in_table {
            let replaced = if just_opened {
                if let Some(open) = line.find('(') {
                    format!("{}{}", &line[..=open], replace_sql_column_refs(&line[open + 1..], old_col, new_col))
                } else {
                    line.to_string()
                }
            } else {
                replace_sql_column_refs(line, old_col, new_col)
            };
            out_lines.push(replaced);
            let (opens, closes) = paren_counts(line);
            if opens > 0 {
                opened = true;
            }
            depth += opens - closes;
            if opened && depth <= 0 {
                in_table = false;
            }
        } else {
            out_lines.push(line.to_string());
        }
    }
    let mut out = out_lines.join("\n");
    if content.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn find_annotation_at(line: &str, name: &str) -> Option<usize> {
    let b = line.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'"' || b[i] == b'\'' {
            let q = b[i];
            i += 1;
            while i < b.len() {
                if b[i] == b'\\' {
                    i = (i + 2).min(b.len());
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
        if b[i] == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            break;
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

/// Class-level `@RequestMapping` / `@Path` value in a controller source file, and whether it is JAX-RS.
fn controller_class_mapping(lines: &[&str]) -> (Option<usize>, String, bool) {
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim();
        if t.starts_with("//") || t.starts_with('*') || t.starts_with("/*") {
            continue;
        }
        let declaration =
            t.contains(" class ") || t.contains(" interface ") || t.contains(" record ") || t.contains(" enum ");
        if declaration {
            break;
        }
        if t.starts_with('@') {
            if let Some(at) = find_annotation_at(t, "Path")
                && let Some((a, b)) = first_quoted(&t[at..])
            {
                return (Some(i), t[at + a..at + b].to_string(), true);
            }
            if let Some(at) = find_annotation_at(t, "RequestMapping")
                && let Some((a, b)) = first_quoted(&t[at..])
            {
                return (Some(i), t[at + a..at + b].to_string(), false);
            }
        }
    }
    (None, String::new(), false)
}

fn line_defines_method(line: &str, handler: &str) -> bool {
    let t = line.trim();
    if t.starts_with("//") || t.starts_with('*') || t.starts_with("/*") {
        return false;
    }
    let b = t.as_bytes();
    let h = handler.as_bytes();
    let mut i = 0usize;
    while i + h.len() <= b.len() {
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
                if j < b.len()
                    && b[j] == b'('
                    && b[i - 1] != b'.'
                    && !pre.is_empty()
                    && !pre.ends_with('.')
                    && pre != "return"
                    && pre != "new"
                    && pre != "throw"
                {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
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
    let method_line = lines.iter().position(|l| line_defines_method(l, handler))?;
    let (_, prefix, class_jaxrs) = controller_class_mapping(&lines);
    let is_jaxrs = class_jaxrs || content.contains("jakarta.ws.rs") || content.contains("javax.ws.rs");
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
        let t = lines[j].trim();
        if t.is_empty() || t.starts_with("//") || t.starts_with('*') || t.starts_with("/*") || t.starts_with("*/") {
            continue;
        }
        let (opens, closes) = paren_counts(lines[j]);
        let new_need = need + closes - opens;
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
    let mut path_span: Option<(usize, usize)> = None;
    let mut mapping_span: Option<(usize, usize, &'static str)> = None;
    if region_start < method_line {
        let region = lines[region_start..method_line].join("\n");
        let mut off = 0usize;
        for line in &lines[region_start..method_line] {
            let t = line.trim();
            if t.starts_with('@') {
                if path_span.is_none()
                    && let Some(p) = find_annotation_at(line, "Path")
                    && let Some(span) = annotation_span_in_region(&region, off + p, "Path")
                {
                    path_span = Some(span);
                }
                if mapping_span.is_none() {
                    for name in spring_names {
                        if let Some(p) = find_annotation_at(line, name)
                            && let Some((s, e)) = annotation_span_in_region(&region, off + p, name)
                        {
                            mapping_span = Some((s, e, name));
                            break;
                        }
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
            out.extend(lines[method_line..].iter().map(|s| s.to_string()));
            let mut result = out.join("\n");
            if had_nl {
                result.push('\n');
            }
            return Some(result);
        }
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

#[cfg(not(target_arch = "wasm32"))]
async fn blocking_write(
    root: String,
    changes: Vec<(String, String)>,
    moves: Vec<(String, String)>,
) -> Result<usize, String> {
    let task = move || {
        let base = std::path::Path::new(&root);
        let mut n = 0usize;
        for (from, to) in &moves {
            let src = base.join(from);
            let dst = base.join(to);
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("{to}: {e}"))?;
            }
            std::fs::rename(&src, &dst).map_err(|e| format!("{from} → {to}: {e}"))?;
            n += 1;
        }
        for (rel, content) in &changes {
            let target = base.join(rel);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("{rel}: {e}"))?;
            }
            std::fs::write(&target, content).map_err(|e| format!("{rel}: {e}"))?;
            n += 1;
        }
        Ok::<usize, String>(n)
    };
    match aio::rt().spawn_blocking(task).await {
        Ok(r) => r,
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(not(target_arch = "wasm32"))]
async fn blocking_run(cwd: String, command: String, log_path: String) -> Result<String, String> {
    let task = move || {
        let _ = std::fs::remove_file(&log_path);
        let log_q = log_path.replace('\'', "'\\''");
        // setsid puts the command in its own process group so stop can signal the whole tree safely.
        let script =
            format!("setsid bash -lc '{}' > '{}' 2>&1 < /dev/null & echo $!", command.replace('\'', "'\\''"), log_q);
        let out = std::process::Command::new("bash")
            .arg("-lc")
            .arg(&script)
            .current_dir(&cwd)
            .output()
            .map_err(|e| format!("Could not start command: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        let pid = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Ok(format!("running · pid {pid} · log {}", log_path))
    };
    match aio::rt().spawn_blocking(task).await {
        Ok(r) => r,
        Err(e) => Err(e.to_string()),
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
    fn owns_cwd(cwd: &str, pid: i32) -> bool {
        match (std::fs::canonicalize(cwd), std::fs::read_link(format!("/proc/{pid}/cwd"))) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
    }
    let task = move || {
        if pid <= 0 || !std::path::Path::new(&format!("/proc/{pid}")).exists() {
            return Ok(format!("not running · pid {pid} already exited"));
        }
        if !owns_cwd(&cwd, pid) {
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
        if owns_cwd(&cwd, pid) {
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

#[cfg(not(target_arch = "wasm32"))]
async fn blocking_read_tail(log_path: String) -> Result<String, String> {
    let task = move || {
        let data = std::fs::read_to_string(&log_path).map_err(|e| format!("No log yet at {log_path}: {e}"))?;
        let max = 12_000usize;
        if data.len() > max {
            let mut start = data.len() - max;
            while !data.is_char_boundary(start) {
                start -= 1;
            }
            Ok(format!("…\n{}", &data[start..]))
        } else {
            Ok(data)
        }
    };
    match aio::rt().spawn_blocking(task).await {
        Ok(r) => r,
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(target_arch = "wasm32")]
async fn blocking_scan(_path: String) -> ScanOutcome {
    ScanOutcome { error: "Local folder scanning is available in the desktop app".into(), ..Default::default() }
}

#[cfg(target_arch = "wasm32")]
async fn blocking_write(
    _root: String,
    _changes: Vec<(String, String)>,
    _moves: Vec<(String, String)>,
) -> Result<usize, String> {
    Err("Source patching is available in the desktop app".into())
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
async fn blocking_read_tail(_log_path: String) -> Result<String, String> {
    Err("Run logs are available in the desktop app".into())
}

#[aio::methods]
impl Javis {
    /// First-run seeding: load the seven enterprise examples.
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
        self.projects = merged;
        if self.view.is_empty() {
            self.view = "overview".into();
        }
        if self.active.is_empty()
            && let Some(first) = self.projects.first()
        {
            self.active = first.id.clone();
        }
        self.booted = true;
        self.busy = false;
        self.notice = format!("Loaded {} enterprise examples — pick a project to explore", self.projects.len());
    }

    /// Fresh mount over restored state: drop transient scan/run status and show a ready notice.
    pub fn resume(&mut self) {
        self.busy = false;
        self.run_project = String::new();
        self.run_status = String::new();
        self.run_log = String::new();
        self.notice = match self.projects.iter().find(|p| p.id == self.active) {
            Some(p) => format!("Reopened {} — {} projects ready", p.name, self.projects.len()),
            None => format!("{} projects ready — pick a project to explore", self.projects.len()),
        };
    }

    /// Restore the built-in examples while keeping scanned local projects.
    pub fn restore_examples(&mut self) {
        let active = self.active.clone();
        let mut disk: Vec<Project> = self.projects.iter().filter(|p| p.source != "builtin").cloned().collect();
        let mut all = analyzer::all_examples();
        all.append(&mut disk);
        self.projects = all;
        if !self.projects.iter().any(|p| p.id == active)
            && let Some(first) = self.projects.first()
        {
            self.active = first.id.clone();
        }
        self.notice = "Restored the seven built-in examples".into();
    }

    pub fn set_view(&mut self, view: String) {
        if !VIEWS.iter().any(|(id, _, _)| *id == view) {
            return;
        }
        self.view = view;
        self.selection = Selection::default();
    }

    pub fn select(&mut self, kind: String, id: String) {
        self.selection = Selection { kind, id };
    }

    /// Jump to a view with a specific item selected (used by overview cards & cross-links).
    pub fn focus(&mut self, view: String, kind: String, id: String) {
        if VIEWS.iter().any(|(v, _, _)| *v == view) {
            self.view = view;
            self.selection = Selection { kind, id };
        }
    }

    pub fn clear_selection(&mut self) {
        self.selection = Selection::default();
    }

    pub fn set_search(&mut self, query: String) {
        self.search = query;
    }

    pub fn set_active(&mut self, id: String) {
        if self.projects.iter().any(|p| p.id == id) {
            self.active = id;
            self.selection = Selection::default();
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
    pub fn scanned(&mut self, id: String, path: String, outcome: ScanOutcome) {
        self.busy = false;
        if !outcome.error.is_empty() {
            self.notice = outcome.error;
            return;
        }
        let name = folder_name(&path);
        let mut project = analyzer::analyze_project(id.clone(), name.clone(), path, "disk".into(), outcome.files);
        if project.description.contains("application ·") || project.description.is_empty() {
            project.description = format!(
                "Local project · {} · {} · {} entities, {} endpoints",
                project.framework, project.database, project.stats.entities, project.stats.endpoints
            );
        }
        if let Some(pos) = self.projects.iter().position(|p| p.id == id) {
            self.projects[pos] = project;
        } else {
            self.projects.push(project);
        }
        self.active = id;
        self.view = "overview".into();
        self.selection = Selection::default();
        self.search = String::new();
        let p = self.project(&self.active).cloned().unwrap_or_default();
        self.notice = format!(
            "Loaded {name} — {} entities, {} beans, {} endpoints",
            p.stats.entities, p.stats.beans, p.stats.endpoints
        );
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
        if self.run_project == project_id {
            self.run_project = String::new();
            self.run_status = String::new();
            self.run_log = String::new();
        }
        if self.active == project_id {
            self.active = self.projects.first().map(|p| p.id.clone()).unwrap_or_default();
            self.selection = Selection::default();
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
            ensure!(!proj.entities.iter().any(|e| e.name == new_name), "Another entity is already named {new_name}");
            let is_disk = proj.source == "disk";
            let old_file = proj.entities[eidx].file.clone();
            let new_file = if is_disk && old_file.ends_with(&format!("/{old}.java")) {
                format!("{}/{new_name}.java", old_file.rsplit_once('/').map(|(d, _)| d).unwrap_or(""))
            } else {
                old_file.clone()
            };
            let moving = new_file != old_file;
            // JPA derives an implicit table name from the entity class when @Table has no name.
            let entity_src = proj.files.iter().find(|f| f.path == old_file).map(|f| f.content.clone());
            let old_table = proj.entities[eidx].table.clone();
            let implicit_table_rename = entity_src
                .as_deref()
                .filter(|src| !table_annotation_has_name(src))
                .map(|_| (old_table.clone(), snake_case(&new_name)))
                .filter(|(old_t, new_t)| old_t != new_t);
            let mut moves: Vec<(String, String)> = Vec::new();
            if moving {
                moves.push((old_file.clone(), new_file.clone()));
            }
            let mut changes: Vec<(String, String)> = Vec::new();
            if is_disk {
                for f in &mut proj.files {
                    if f.path.ends_with(".java") || f.path.ends_with(".sql") || f.path.ends_with(".xml") {
                        let mut replaced = f.content.clone();
                        if f.path.ends_with(".sql")
                            && let Some((old_t, new_t)) = &implicit_table_rename
                        {
                            replaced = replace_word(&replaced, old_t, new_t);
                        }
                        replaced = replace_word(&replaced, &old, &new_name);
                        let renamed = moving && f.path == old_file;
                        if renamed {
                            f.path = new_file.clone();
                        }
                        if replaced != f.content {
                            f.content = replaced.clone();
                            changes.push((f.path.clone(), replaced));
                        } else if renamed {
                            changes.push((f.path.clone(), f.content.clone()));
                        }
                    }
                }
            }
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
                let root = proj.path.clone();
                let old_c = old.clone();
                let new_c = new_name.clone();
                cx.run(
                    Effect::new("write_sources", move |h: Handle<Javis>| async move {
                        let result = blocking_write(root, changes, moves).await;
                        let (ok, msg) = match result {
                            Ok(n) => (true, format!("Saved {n} file(s) for rename {old_c} → {new_c}")),
                            Err(e) => (false, format!("Rename applied in workspace, but writing source failed: {e}")),
                        };
                        _ = h.patched(ok, msg);
                    })
                    .timeout(Duration::from_secs(30)),
                );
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
            let new_col = if old_col == snake_case(&old) { snake_case(&new_name) } else { old_col.clone() };
            let is_disk = proj.source == "disk";
            let mut changes = Vec::new();
            if is_disk {
                for f in &mut proj.files {
                    let replaced = if f.path == efile {
                        let with_accessors = replace_field_accessors(&f.content, &old, &new_name);
                        let mut replaced = replace_word(&with_accessors, &old, &new_name);
                        if old_col == snake_case(&old) && new_col != old_col {
                            let quoted_col = format!("\"{new_col}\"");
                            replaced = patch_column_attr(&replaced, &new_name, "name", &quoted_col);
                        }
                        replaced
                    } else if f.path.ends_with(".java") {
                        replace_field_accessors(&f.content, &old, &new_name)
                    } else if f.path.ends_with(".sql") && old_col != new_col {
                        patch_sql_column(&f.content, &table_name, &old_col, &new_col)
                    } else {
                        f.content.clone()
                    };
                    if replaced != f.content {
                        f.content = replaced.clone();
                        changes.push((f.path.clone(), replaced));
                    }
                }
            }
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
            for t in &mut proj.tables {
                if t.name == table_name
                    && let Some(c) = t.columns.iter_mut().find(|c| c.name == old_col)
                {
                    c.name = new_col.clone();
                }
            }
            if sel.kind == "field" && sel.id == format!("{entity_id}#{old}") {
                sel.id = format!("{entity_id}#{new_name}");
            }
            if sel.kind == "column" && sel.id == format!("table:{table_name}#{old_col}") {
                sel.id = format!("table:{table_name}#{new_col}");
            }
            if !changes.is_empty() {
                let root = proj.path.clone();
                let new_c = new_name.clone();
                cx.run(
                    Effect::new("write_sources", move |h: Handle<Javis>| async move {
                        let result = blocking_write(root, changes, Vec::new()).await;
                        let (ok, msg) = match result {
                            Ok(n) => (true, format!("Saved {n} file(s) — field renamed to {new_c}")),
                            Err(e) => (false, format!("Field rename applied in workspace; source write failed: {e}")),
                        };
                        _ = h.patched(ok, msg);
                    })
                    .timeout(Duration::from_secs(30)),
                );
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
            ensure!(old_table != new_table, "Table is already named {old_table}");
            ensure!(
                !proj.tables.iter().any(|t| t.name == new_table && t.entity != ename),
                "Another table is already named {new_table}"
            );
            let is_disk = proj.source == "disk";
            let mut changes = Vec::new();
            if is_disk {
                for f in &mut proj.files {
                    let replaced = if f.path == efile {
                        patch_table_name(&f.content, &new_table)
                    } else if f.path.ends_with(".sql") {
                        replace_word(&f.content, &old_table, &new_table)
                    } else {
                        f.content.clone()
                    };
                    if replaced != f.content {
                        f.content = replaced.clone();
                        changes.push((f.path.clone(), replaced));
                    }
                }
            }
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
                let root = proj.path.clone();
                let new_c = new_table.clone();
                cx.run(
                    Effect::new("write_sources", move |h: Handle<Javis>| async move {
                        let result = blocking_write(root, changes, Vec::new()).await;
                        let (ok, msg) = match result {
                            Ok(n) => (true, format!("Saved {n} file(s) — table renamed to {new_c}")),
                            Err(e) => (false, format!("Table rename applied in workspace; source write failed: {e}")),
                        };
                        _ = h.patched(ok, msg);
                    })
                    .timeout(Duration::from_secs(30)),
                );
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
            let efile = proj.entities[eidx].file.clone();
            let table_name = proj.entities[eidx].table.clone();
            let Some(fidx) = proj.entities[eidx].fields.iter().position(|f| f.name == field_name) else {
                reject!("field not found")
            };
            let old_col = proj.entities[eidx].fields[fidx].column.clone();
            ensure!(old_col != new_column, "Column is already named {old_col}");
            let is_disk = proj.source == "disk";
            let mut changes = Vec::new();
            let quoted_new = format!("\"{new_column}\"");
            if is_disk {
                for f in &mut proj.files {
                    let replaced = if f.path == efile {
                        patch_column_attr(&f.content, &field_name, "name", &quoted_new)
                    } else if f.path.ends_with(".sql") {
                        patch_sql_column(&f.content, &table_name, &old_col, &new_column)
                    } else {
                        f.content.clone()
                    };
                    if replaced != f.content {
                        f.content = replaced.clone();
                        changes.push((f.path.clone(), replaced));
                    }
                }
            }
            proj.entities[eidx].fields[fidx].column = new_column.clone();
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
                let root = proj.path.clone();
                let new_c = new_column.clone();
                cx.run(
                    Effect::new("write_sources", move |h: Handle<Javis>| async move {
                        let result = blocking_write(root, changes, Vec::new()).await;
                        let (ok, msg) = match result {
                            Ok(n) => (true, format!("Saved {n} file(s) — column renamed to {new_c}")),
                            Err(e) => (false, format!("Column rename applied in workspace; source write failed: {e}")),
                        };
                        _ = h.patched(ok, msg);
                    })
                    .timeout(Duration::from_secs(30)),
                );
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
            let mut changes = Vec::new();
            if proj.source == "disk" {
                let val = if flag { "true" } else { "false" };
                for f in &mut proj.files {
                    if f.path != efile {
                        continue;
                    }
                    let replaced = match prop.as_str() {
                        "nullable" | "unique" => patch_column_attr(&f.content, &field_name, &prop, val),
                        "generated" => patch_generated_attr(&f.content, &field_name, flag),
                        _ => f.content.clone(),
                    };
                    if replaced != f.content {
                        f.content = replaced.clone();
                        changes.push((f.path.clone(), replaced));
                    }
                }
            }
            if changes.is_empty() {
                msg = format!("{field_name}.{prop} = {value} in workspace");
            } else {
                let root = proj.path.clone();
                let fname = field_name.clone();
                let prop_c = prop.clone();
                cx.run(
                    Effect::new("write_sources", move |h: Handle<Javis>| async move {
                        match blocking_write(root, changes, Vec::new()).await {
                            Ok(n) => _ = h.patched(true, format!("Saved {n} file(s) — {fname}.{prop_c} updated")),
                            Err(e) => _ = h.patched(false, format!("Updated in workspace; source write failed: {e}")),
                        }
                    })
                    .timeout(Duration::from_secs(30)),
                );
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
            let mut changes = Vec::new();
            if proj.source == "disk" {
                let mut patched_file = false;
                for f in &mut proj.files {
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
                        changes.push((f.path.clone(), replaced));
                        patched_file = true;
                    }
                }
                ensure!(patched_file, "Endpoint source file {} was not found", ep.file);
            }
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
                let root = proj.path.clone();
                let new_c = new_path.clone();
                cx.run(
                    Effect::new("write_sources", move |h: Handle<Javis>| async move {
                        let result = blocking_write(root, changes, Vec::new()).await;
                        let (ok, msg) = match result {
                            Ok(n) => (true, format!("Saved {n} file(s) — endpoint path set to {new_c}")),
                            Err(e) => (false, format!("Endpoint updated in workspace; source write failed: {e}")),
                        };
                        _ = h.patched(ok, msg);
                    })
                    .timeout(Duration::from_secs(30)),
                );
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
            ensure!(!proj.beans.iter().any(|b| b.name == new_name), "Another bean is already named {new_name}");
            let is_disk = proj.source == "disk";
            let old_file = proj.beans[bidx].file.clone();
            let new_file = if is_disk && old_file.ends_with(&format!("/{old}.java")) {
                format!("{}/{new_name}.java", old_file.rsplit_once('/').map(|(d, _)| d).unwrap_or(""))
            } else {
                old_file.clone()
            };
            let moving = new_file != old_file;
            let mut moves: Vec<(String, String)> = Vec::new();
            if moving {
                moves.push((old_file.clone(), new_file.clone()));
            }
            let mut changes = Vec::new();
            if is_disk {
                for f in &mut proj.files {
                    if f.path.ends_with(".java") || f.path.ends_with(".xml") {
                        let replaced = replace_word(&f.content, &old, &new_name);
                        let renamed = moving && f.path == old_file;
                        if renamed {
                            f.path = new_file.clone();
                        }
                        if replaced != f.content {
                            f.content = replaced.clone();
                            changes.push((f.path.clone(), replaced));
                        } else if renamed {
                            changes.push((f.path.clone(), f.content.clone()));
                        }
                    }
                }
            }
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
            if sel.kind == "bean" && sel.id == bean_id {
                sel.id = format!("bean:{new_name}");
            }
            if matches!(sel.kind.as_str(), "flow" | "step" | "endpoint" | "message") {
                sel.id = replace_word(&sel.id, &old, &new_name);
            }
            if !changes.is_empty() || !moves.is_empty() {
                let root = proj.path.clone();
                let new_c = new_name.clone();
                cx.run(
                    Effect::new("write_sources", move |h: Handle<Javis>| async move {
                        let result = blocking_write(root, changes, moves).await;
                        let (ok, msg) = match result {
                            Ok(n) => (true, format!("Saved {n} file(s) — renamed bean to {new_c}")),
                            Err(e) => (false, format!("Bean rename applied in workspace; source write failed: {e}")),
                        };
                        _ = h.patched(ok, msg);
                    })
                    .timeout(Duration::from_secs(30)),
                );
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
            proj.configs[cidx].value = new_value.clone();
            if key.to_lowercase().contains("datasource.url") {
                proj.db_url = new_value.clone();
            }
            if key.eq_ignore_ascii_case("server.port") {
                proj.server_port = new_value.clone();
            }
            let is_disk = proj.source == "disk";
            let mut changes = Vec::new();
            if is_disk {
                for f in &mut proj.files {
                    if f.path == file {
                        let replaced = patch_config_value(&f.content, &key, &new_value);
                        if replaced != f.content {
                            f.content = replaced.clone();
                            changes.push((f.path.clone(), replaced));
                        }
                    }
                }
            }
            if !changes.is_empty() {
                let root = proj.path.clone();
                let key_c = key.clone();
                cx.run(
                    Effect::new("write_sources", move |h: Handle<Javis>| async move {
                        let result = blocking_write(root, changes, Vec::new()).await;
                        let (ok, msg) = match result {
                            Ok(n) => (true, format!("Saved {n} file(s) — config {key_c} updated")),
                            Err(e) => (false, format!("Config updated in workspace; source write failed: {e}")),
                        };
                        _ = h.patched(ok, msg);
                    })
                    .timeout(Duration::from_secs(30)),
                );
                msg = format!("Updated {key} · writing source…");
            } else {
                msg = format!("Updated {key} in workspace");
            }
        }
        self.notice = msg;
        Ok(())
    }

    pub fn patched(&mut self, _ok: bool, msg: String) {
        self.notice = msg;
    }

    pub fn open_endpoint_flow(&mut self, endpoint_id: String) -> aio::Result {
        let want = format!("flow:{endpoint_id}");
        let found = self.project(&self.active).and_then(|proj| {
            proj.flows.iter().find(|f| f.id == want || f.id.ends_with(&endpoint_id)).map(|f| f.id.clone())
        });
        let Some(id) = found else { reject!("No flow found for this endpoint") };
        self.view = "flows".into();
        self.selection = Selection { kind: "flow".into(), id };
        Ok(())
    }

    pub fn open_source(&mut self, path: String) {
        self.view = "source".into();
        self.selection = Selection { kind: "file".into(), id: path };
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
        self.view = view.into();
        self.selection = Selection { kind, id };
    }

    // ------------------------------------------------------------------ run + monitor (local projects only)

    pub fn run_project(&mut self, cx: &Cx, project_id: String) -> aio::Result {
        let Some(project) = self.project(&project_id) else { reject!("project not found") };
        ensure!(
            project.source == "disk",
            "Built-in examples are embedded snapshots — scan a local project folder to run it"
        );
        ensure!(
            !self.has_active_run(),
            "A command is already running for this session — stop it, read the log or wait"
        );
        let cwd = project.path.clone();
        let command = project.run_command.clone();
        let log_path =
            std::env::temp_dir().join(format!("javis-run-{}.log", project.id)).to_string_lossy().into_owned();
        self.run_project = project_id.clone();
        self.run_status = format!("starting · {command}");
        self.run_log = String::new();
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

    pub fn read_run_log(&mut self, cx: &Cx, project_id: String) -> aio::Result {
        let Some(project) = self.project(&project_id) else { reject!("project not found") };
        ensure!(project.source == "disk", "Only local projects have a run log");
        ensure!(
            !self.has_active_run() || self.run_project == project_id,
            "Another project is running — open it to read its log"
        );
        let log_path =
            std::env::temp_dir().join(format!("javis-run-{}.log", project.id)).to_string_lossy().into_owned();
        let pid = project_id.clone();
        cx.run(
            Effect::new("read_log", move |h: Handle<Javis>| async move {
                let text = blocking_read_tail(log_path).await.unwrap_or_else(|e| e);
                _ = h.run_log_loaded(pid, text);
            })
            .timeout(Duration::from_secs(15)),
        );
        Ok(())
    }

    pub fn run_log_loaded(&mut self, project_id: String, text: String) {
        self.run_project = project_id;
        self.run_log = text;
        self.notice = "Run log refreshed".into();
    }

    pub fn clear_run(&mut self) {
        self.run_project = String::new();
        self.run_status = String::new();
        self.run_log = String::new();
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
    fn boot_loads_seven_examples() {
        let (_t, h) = seeded();
        assert_eq!(h.state().projects.len(), 7);
        assert_eq!(h.state().projects.iter().filter(|p| p.source == "builtin").count(), 7);
        assert!(!h.state().active.is_empty());
        assert_eq!(h.state().view, "overview");
        for p in &h.state().projects {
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
        assert!(h.state().run_log.is_empty());
        assert_eq!(h.state().notice, "Reopened Core Banking Ledger — 7 projects ready");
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
        assert_eq!(f2.column, snake_case("renamedField"));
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

        let active_id = HANDLE.read_untracked().state().active.clone();
        let run_id = active_id.clone();
        ui.run(move || {
            let _ = act!(run_started(run_id, "running · pid 4242 · log /tmp/x".into()));
        });
        assert!(ui.disabled("run-project"), "Run must lock while a command is running");
        assert!(!ui.disabled("stop-project"), "Stop must unlock when a run is running");

        let stop_id = active_id.clone();
        ui.run(move || {
            let _ = act!(run_stopped(stop_id, "stopped · pid 4242".into()));
        });
        assert!(!ui.disabled("run-project"), "Run must unlock after stop");
        assert!(ui.disabled("stop-project"), "Stop must lock after stop");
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
        let xml = "<properties><property name=\"hibernate.dialect\" value=\"old\"/></properties>";
        assert!(patch_config_value(xml, "hibernate.dialect", "new").contains("value=\"new\""));
        let persistence = "<persistence-unit><jta-data-source>java:/OldDS</jta-data-source><properties><property name=\"hibernate.dialect\" value=\"old\"/></properties></persistence-unit>";
        let pj = patch_config_value(persistence, "jakarta.persistence.jta-data-source", "java:/NewDS");
        assert!(pj.contains("<jta-data-source>java:/NewDS</jta-data-source>"), "{pj}");
        let pp2 = patch_config_value(persistence, "hibernate.dialect", "new");
        assert!(pp2.contains("<jta-data-source>java:/OldDS</jta-data-source>"), "{pp2}");
        assert!(pp2.contains("value=\"new\""), "{pp2}");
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
        let renamed = replace_field_accessors(accessor, "endToEndId", "paymentRef");
        assert!(renamed.contains("getPaymentRef()"), "{renamed}");
        assert!(renamed.contains("setPaymentRef(String v)"), "{renamed}");
        let bool_renamed = replace_field_accessors("boolean isReady() { return ready; }", "ready", "active");
        assert!(bool_renamed.contains("isActive()"), "{bool_renamed}");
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
    fn the_saved_shape_is_as_kept() {
        aio::testing::saved_shape("saved-shape.json").cell::<Javis>().check();
    }
}
