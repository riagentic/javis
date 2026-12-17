//! Pure static analyzer for Java / Jakarta EE / Spring Boot / JPA / messaging projects.
//! No I/O here: callers hand in `RawFile`s and get a typed `Project` back (native + WASM safe).

use crate::model::*;
use std::collections::{HashMap, HashSet};

// ------------------------------------------------------------------ small text helpers

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && (b[i] as char).is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn skip_ws_semis(b: &[u8], mut i: usize) -> usize {
    loop {
        i = skip_ws(b, i);
        if i < b.len() && b[i] == b';' {
            i += 1;
        } else {
            return i;
        }
    }
}

fn skip_literal(b: &[u8], i: usize) -> usize {
    let q = b[i];
    let mut j = i + 1;
    while j < b.len() {
        if b[j] == b'\\' {
            j += 2;
            continue;
        }
        if b[j] == q {
            return j + 1;
        }
        j += 1;
    }
    b.len()
}

/// Index of the matching close char for the opener at `open`.
fn find_matching(b: &[u8], open: usize, o: u8, c: u8) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = open;
    while i < b.len() {
        let ch = b[i];
        if ch == b'"' || ch == b'\'' {
            i = skip_literal(b, i);
            continue;
        }
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn read_ident(b: &[u8], i: usize) -> (String, usize) {
    let mut j = i;
    while j < b.len() && is_ident(b[j]) {
        j += 1;
    }
    (String::from_utf8_lossy(&b[i..j]).into_owned(), j)
}

fn line_of(src: &str, offset: usize) -> u32 {
    let end = offset.min(src.len());
    1 + src.as_bytes()[..end].iter().filter(|&&c| c == b'\n').count() as u32
}

/// Replace comments with spaces, preserving byte positions and newlines.
fn strip_comments(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'"' || b[i] == b'\'' {
            i = skip_literal(b, i);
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

fn unquote(v: &str) -> String {
    let t = v.trim();
    let t = t.trim_end_matches(";").trim();
    let quoted =
        t.len() >= 2 && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')));
    if quoted { t[1..t.len() - 1].to_string() } else { t.to_string() }
}

/// Split a comma-separated argument list at top level.
fn split_top(input: &str, sep: char) -> Vec<String> {
    let b = input.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < b.len() {
        let ch = b[i];
        if ch == b'"' || ch == b'\'' {
            i = skip_literal(b, i);
            continue;
        }
        match ch {
            b'(' | b'{' | b'[' | b'<' => depth += 1,
            b')' | b'}' | b']' | b'>' => depth -= 1,
            _ => {
                if depth <= 0 && ch == sep as u8 {
                    out.push(input[start..i].to_string());
                    start = i + 1;
                }
            }
        }
        i += 1;
    }
    if start <= input.len() {
        out.push(input[start..].to_string());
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

fn simple_type(ty: &str) -> String {
    let t = ty.trim();
    let t = t.split('<').next().unwrap_or(t).trim();
    let t = t.trim_end_matches("[]").trim();
    let t = t.rsplit('.').next().unwrap_or(t);
    t.to_string()
}

fn generic_arg(ty: &str) -> String {
    if let Some(start) = ty.find('<')
        && let Some(end) = ty.rfind('>')
    {
        let inner = &ty[start + 1..end];
        let first = split_top(inner, ',').into_iter().next().unwrap_or_default();
        return simple_type(first.trim());
    }
    simple_type(ty)
}

fn strip_leading_modifiers(mut t: &str) -> &str {
    loop {
        t = t.trim_start();
        let mut matched = false;
        for m in [
            "public",
            "private",
            "protected",
            "static",
            "final",
            "abstract",
            "synchronized",
            "native",
            "default",
            "strictfp",
            "transient",
            "volatile",
            "sealed",
            "non-sealed",
        ] {
            if let Some(rest) = t.strip_prefix(m)
                && (rest.is_empty() || !rest.as_bytes()[0].is_ascii_alphanumeric() && rest.as_bytes()[0] != b'_')
            {
                t = rest;
                matched = true;
                break;
            }
        }
        if !matched {
            break;
        }
    }
    t
}

// ------------------------------------------------------------------ annotations

#[derive(Clone, Debug, Default)]
struct Ann {
    name: String,
    args: String,
}

impl Ann {
    fn label(&self) -> String {
        format!("@{}", self.name)
    }
    fn arg(&self, key: &str) -> Option<String> {
        for part in split_top(&self.args, ',') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            if let Some(eq) = top_level_eq(part) {
                let k = part[..eq].trim();
                let v = part[eq + 1..].trim();
                if k == key {
                    return Some(unquote(v));
                }
            } else if key == "value" {
                return Some(unquote(part));
            }
        }
        None
    }
    fn values(&self, key: &str) -> Vec<String> {
        let Some(v) = self.arg(key) else { return Vec::new() };
        if v.contains('{') {
            let mut out = Vec::new();
            let mut in_str = false;
            let mut cur = String::new();
            for ch in v.chars() {
                if ch == '"' {
                    if in_str {
                        out.push(std::mem::take(&mut cur));
                    }
                    in_str = !in_str;
                } else if in_str {
                    cur.push(ch);
                }
            }
            out
        } else if v.is_empty() {
            Vec::new()
        } else {
            vec![unquote(&v)]
        }
    }
}

fn top_level_eq(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut depth = 0i32;
    let mut i = 0;
    while i < b.len() {
        let ch = b[i];
        if ch == b'"' || ch == b'\'' {
            i = skip_literal(b, i);
            continue;
        }
        match ch {
            b'(' | b'{' | b'[' | b'<' => depth += 1,
            b')' | b'}' | b']' | b'>' => depth -= 1,
            b'=' if depth == 0 => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

fn parse_annotations(b: &[u8], mut i: usize) -> (Vec<Ann>, usize) {
    let mut out = Vec::new();
    loop {
        i = skip_ws(b, i);
        if i >= b.len() || b[i] != b'@' {
            break;
        }
        i += 1;
        let mut full = String::new();
        while i < b.len() && (is_ident(b[i]) || b[i] == b'.') {
            full.push(b[i] as char);
            i += 1;
        }
        let next = skip_ws(b, i);
        let mut args = String::new();
        if next < b.len() && b[next] == b'(' {
            if let Some(close) = find_matching(b, next, b'(', b')') {
                args = String::from_utf8_lossy(&b[next + 1..close]).trim().to_string();
                i = close + 1;
            } else {
                i = next + 1;
            }
        } else {
            i = next;
        }
        let name = full.rsplit('.').next().unwrap_or(&full).to_string();
        out.push(Ann { name, args });
    }
    (out, i)
}

// ------------------------------------------------------------------ Java parsing

#[derive(Clone, Debug, Default)]
struct PField {
    name: String,
    ty: String,
    anns: Vec<Ann>,
    static_field: bool,
    transient_field: bool,
}

impl PField {
    fn ann(&self, name: &str) -> Option<&Ann> {
        self.anns.iter().find(|a| a.name == name)
    }
}

#[derive(Clone, Debug, Default)]
struct PMethod {
    name: String,
    returns: String,
    params: Vec<(String, String)>,
    anns: Vec<Ann>,
    body: String,
    line: u32,
}

#[derive(Clone, Debug, Default)]
struct PType {
    name: String,
    kind: String,
    anns: Vec<Ann>,
    header: String,
    fields: Vec<PField>,
    methods: Vec<PMethod>,
    line: u32,
    file: String,
    package: String,
}

impl PType {
    fn has_ann(&self, name: &str) -> bool {
        self.anns.iter().any(|a| a.name == name)
    }
    fn ann(&self, name: &str) -> Option<&Ann> {
        self.anns.iter().find(|a| a.name == name)
    }
}

fn parse_param(raw: &str) -> Option<(String, String)> {
    let mut cleaned = String::new();
    let b = raw.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'@' {
            let (_, ni) = parse_annotations(b, i);
            i = ni;
            continue;
        }
        cleaned.push(b[i] as char);
        i += 1;
    }
    let cleaned = strip_leading_modifiers(cleaned.trim()).trim().to_string();
    if cleaned.is_empty() {
        return None;
    }
    if let Some(dots) = cleaned.rfind("...") {
        let before = cleaned[..dots].trim();
        let name_start = before.rfind(|c: char| c.is_whitespace()).map(|p| p + 1).unwrap_or(0);
        let ty = format!("{}...", before[..name_start].trim());
        let name = before[name_start..].trim().to_string();
        return Some((ty, name));
    }
    let name_start = cleaned.rfind(|c: char| c.is_whitespace()).map(|p| p + 1).unwrap_or(0);
    let name = cleaned[name_start..].trim().to_string();
    let ty = cleaned[..name_start].trim().to_string();
    if name.is_empty() || ty.is_empty() {
        return None;
    }
    Some((ty, name))
}

fn parse_method(decl: &[u8], anns: &[Ann], body: &str, base_offset: usize, src: &str) -> Option<PMethod> {
    let paren = find_top_char(decl, b'(')?;
    let before = String::from_utf8_lossy(&decl[..paren]).into_owned();
    let before = strip_leading_modifiers(before.trim()).trim().to_string();
    // drop leading generic method type parameters `<T>`
    let before = if before.starts_with('<') {
        if let Some(gt) = before.find('>') { before[gt + 1..].trim().to_string() } else { before }
    } else {
        before
    };
    let name_start = before.rfind(|c: char| c.is_whitespace()).map(|p| p + 1).unwrap_or(0);
    let name = before[name_start..].trim().to_string();
    let returns = before[..name_start].trim().to_string();
    if name.is_empty() || name.contains('=') {
        return None;
    }
    let close = find_matching(decl, paren, b'(', b')')?;
    let params_raw = String::from_utf8_lossy(&decl[paren + 1..close]).into_owned();
    let mut params = Vec::new();
    for p in split_top(&params_raw, ',') {
        if let Some(parsed) = parse_param(&p) {
            params.push(parsed);
        }
    }
    Some(PMethod {
        name,
        returns: if returns.is_empty() { "void".into() } else { returns },
        params,
        anns: anns.to_vec(),
        body: body.to_string(),
        line: line_of(src, base_offset),
    })
}

fn find_top_char(b: &[u8], target: u8) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = 0;
    while i < b.len() {
        let ch = b[i];
        if ch == b'"' || ch == b'\'' {
            i = skip_literal(b, i);
            continue;
        }
        match ch {
            b'<' => depth += 1,
            b'>' => depth -= 1,
            _ => {
                if depth <= 0 && ch == target {
                    return Some(i);
                }
            }
        }
        i += 1;
    }
    None
}

fn parse_fields(decl: &[u8], anns: &[Ann], static_field: bool, transient_field: bool) -> Vec<PField> {
    let text = String::from_utf8_lossy(decl).into_owned();
    let text = strip_leading_modifiers(text.trim()).trim().to_string();
    if text.is_empty() || text.contains(" class ") || text.starts_with("class ") {
        return Vec::new();
    }
    // strip initializer at top-level '='
    let head = if let Some(eq) = find_top_eq_str(&text) { text[..eq].trim().to_string() } else { text };
    let parts = split_top(&head, ',');
    let mut out = Vec::new();
    let Some(first) = parts.first() else { return out };
    let ft = first.trim();
    let Some(last_space) = ft.rfind(|c: char| c.is_whitespace()) else { return out };
    let name = ft[last_space + 1..].trim().trim_end_matches("[]").to_string();
    let ty = ft[..last_space].trim().to_string();
    if name.is_empty() || ty.is_empty() || name.contains('(') {
        return out;
    }
    out.push(PField { name, ty: ty.clone(), anns: anns.to_vec(), static_field, transient_field });
    for extra in parts.iter().skip(1) {
        let n = extra.trim().trim_end_matches("[]").to_string();
        if !n.is_empty() && !n.contains('(') {
            out.push(PField { name: n, ty: ty.clone(), anns: anns.to_vec(), static_field, transient_field });
        }
    }
    out
}

fn find_top_eq_str(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut depth = 0i32;
    let mut i = 0;
    while i < b.len() {
        let ch = b[i];
        if ch == b'"' || ch == b'\'' {
            i = skip_literal(b, i);
            continue;
        }
        match ch {
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b')' | b']' | b'}' | b'>' => depth -= 1,
            b'=' if depth == 0 => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

fn is_modifier_word(w: &str) -> bool {
    matches!(
        w,
        "public"
            | "private"
            | "protected"
            | "static"
            | "final"
            | "abstract"
            | "synchronized"
            | "native"
            | "default"
            | "strictfp"
            | "transient"
            | "volatile"
            | "sealed"
    )
}

fn parse_members(body: &[u8], base_offset: usize, src: &str) -> (Vec<PField>, Vec<PMethod>) {
    let mut fields = Vec::new();
    let mut methods = Vec::new();
    let mut i = 0usize;
    while i < body.len() {
        i = skip_ws_semis(body, i);
        if i >= body.len() {
            break;
        }
        if body[i] == b'}' {
            i += 1;
            continue;
        }
        let (anns, ni) = parse_annotations(body, i);
        i = ni;
        // modifiers
        let mut static_field = false;
        let mut transient_field = false;
        loop {
            i = skip_ws(body, i);
            if i >= body.len() {
                break;
            }
            let (w, ni2) = read_ident(body, i);
            if !w.is_empty() && is_modifier_word(&w) {
                if w == "static" {
                    static_field = true;
                } else if w == "transient" {
                    transient_field = true;
                }
                i = ni2;
            } else {
                break;
            }
        }
        i = skip_ws(body, i);
        if i >= body.len() {
            break;
        }
        if body[i] == b'<'
            && let Some(gt) = find_matching(body, i, b'<', b'>')
        {
            i = skip_ws(body, gt + 1);
        }
        if i >= body.len() {
            break;
        }
        if body[i] == b'{' {
            if let Some(c) = find_matching(body, i, b'{', b'}') {
                i = c + 1;
            } else {
                break;
            }
            continue;
        }
        let start = i;
        let mut paren = 0i32;
        let mut bracket = 0i32;
        let mut brace_init = 0i32;
        let mut eq_seen = false;
        let mut end: Option<usize> = None;
        let mut is_block = false;
        let mut j = i;
        while j < body.len() {
            let ch = body[j];
            if ch == b'"' || ch == b'\'' {
                j = skip_literal(body, j);
                continue;
            }
            match ch {
                b'(' => paren += 1,
                b')' => paren -= 1,
                b'[' => bracket += 1,
                b']' => bracket -= 1,
                b'=' if paren == 0 && bracket == 0 && brace_init == 0 => {
                    if !eq_seen && j + 1 < body.len() && body[j + 1] != b'=' {
                        eq_seen = true;
                    }
                }
                b'{' if paren == 0 && bracket == 0 && brace_init == 0 && !eq_seen => {
                    is_block = true;
                    end = Some(j);
                    break;
                }
                b'{' if eq_seen || paren > 0 || bracket > 0 => brace_init += 1,
                b'}' if brace_init > 0 => brace_init -= 1,
                b';' if paren == 0 && bracket == 0 && brace_init == 0 => {
                    end = Some(j);
                    break;
                }
                _ => {}
            }
            j += 1;
        }
        let Some(end_idx) = end else { break };
        let decl = &body[start..end_idx];
        if is_block {
            let Some(close) = find_matching(body, end_idx, b'{', b'}') else { break };
            if find_top_char(decl, b'(').is_some() {
                let inner_body = String::from_utf8_lossy(&body[end_idx + 1..close]).into_owned();
                if let Some(m) = parse_method(decl, &anns, &inner_body, base_offset + end_idx, src) {
                    methods.push(m);
                }
            }
            i = close + 1;
        } else {
            if find_top_char(decl, b'(').is_some() && find_top_eq_str(&String::from_utf8_lossy(decl)).is_none() {
                if let Some(m) = parse_method(decl, &anns, "", base_offset + end_idx, src) {
                    methods.push(m);
                }
            } else {
                fields.extend(parse_fields(decl, &anns, static_field, transient_field));
            }
            i = end_idx + 1;
        }
        if i <= start {
            i = start + 1;
        }
    }
    (fields, methods)
}

struct ParsedFile {
    imports: Vec<String>,
    types: Vec<PType>,
}

fn parse_java(path: &str, raw: &str) -> ParsedFile {
    let src = strip_comments(raw);
    let b = src.as_bytes();
    let mut package = String::new();
    let mut imports = Vec::new();
    let mut types = Vec::new();
    let mut pending: Vec<Ann> = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        i = skip_ws_semis(b, i);
        if i >= b.len() || b[i] == b'}' {
            break;
        }
        if b[i] == b'@' {
            let (anns, ni) = parse_annotations(b, i);
            if !anns.is_empty() {
                pending.extend(anns);
                i = ni;
                continue;
            }
            i += 1;
            continue;
        }
        let (word, wi) = read_ident(b, i);
        if word.is_empty() {
            i += 1;
            continue;
        }
        if word == "package" {
            let end = b[wi..].iter().position(|&c| c == b';').map(|p| wi + p).unwrap_or(b.len());
            package = String::from_utf8_lossy(&b[wi..end]).trim().trim_end_matches(';').to_string();
            i = (end + 1).min(b.len());
            pending.clear();
            continue;
        }
        if word == "import" {
            let end = b[wi..].iter().position(|&c| c == b';').map(|p| wi + p).unwrap_or(b.len());
            imports.push(String::from_utf8_lossy(&b[wi..end]).trim().to_string());
            i = (end + 1).min(b.len());
            pending.clear();
            continue;
        }
        if is_modifier_word(&word) || word == "non" {
            i = wi;
            continue;
        }
        if word == "class" || word == "interface" || word == "enum" || word == "record" {
            let after_kw = skip_ws(b, wi);
            let (name, ni) = read_ident(b, after_kw);
            if name.is_empty() {
                i = wi;
                continue;
            }
            // find header end `{` before `;`
            let mut h = ni;
            let mut header_end = None;
            while h < b.len() {
                if b[h] == b'"' || b[h] == b'\'' {
                    h = skip_literal(b, h);
                    continue;
                }
                if b[h] == b'{' {
                    header_end = Some(h);
                    break;
                }
                if b[h] == b';' {
                    break;
                }
                h += 1;
            }
            let Some(open) = header_end else {
                i = ni;
                continue;
            };
            let Some(close) = find_matching(b, open, b'{', b'}') else { break };
            let header = String::from_utf8_lossy(&b[ni..open]).trim().to_string();
            let (fields, methods) = parse_members(&b[open + 1..close], open + 1, &src);
            types.push(PType {
                name,
                kind: word,
                anns: std::mem::take(&mut pending),
                header,
                fields,
                methods,
                line: line_of(&src, i),
                file: path.to_string(),
                package: package.clone(),
            });
            i = close + 1;
            continue;
        }
        // unknown top-level token: skip statement
        if let Some(semi) = b[i..].iter().position(|&c| c == b';' || c == b'{') {
            i = i + semi + 1;
        } else {
            break;
        }
        pending.clear();
    }
    ParsedFile { imports, types }
}

// ------------------------------------------------------------------ build files

#[derive(Default)]
struct BuildInfo {
    build_tool: String,
    framework: String,
    framework_version: String,
    java_version: String,
    packaging: String,
    group_id: String,
    artifact_id: String,
    dependencies: Vec<Dependency>,
}

fn xml_tag(block: &str, tag: &str) -> String {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    if let Some(s) = block.find(&open) {
        let from = s + open.len();
        if let Some(e) = block[from..].find(&close) {
            return block[from..from + e].trim().to_string();
        }
    }
    String::new()
}

fn dep_category(group: &str, artifact: &str) -> String {
    let g = group.to_lowercase();
    let a = artifact.to_lowercase();
    let all = format!("{g}:{a}");
    if a.contains("test") || g.contains("junit") || a.contains("mockito") {
        "test".into()
    } else if a.contains("kafka")
        || a.contains("amqp")
        || a.contains("rabbit")
        || a == "jakarta.jms-api"
        || a.contains("jms")
    {
        "messaging".into()
    } else if a.contains("data-jpa")
        || a.contains("hibernate")
        || a.contains("jdbc")
        || a.contains("postgresql")
        || a.contains("ojdbc")
        || a.contains("mysql")
        || a.contains("jpa")
        || a.contains("jakarta.persistence")
    {
        "data".into()
    } else if a.contains("web")
        || a.contains("jakarta.ws.rs")
        || a.contains("jakartaee")
        || a.contains("servlet")
        || a.contains("rest")
    {
        "web".into()
    } else if a.contains("security") || a.contains("oauth") || a.contains("jwt") {
        "security".into()
    } else if a.contains("actuator") || a.contains("validation") || all.contains("micrometer") {
        "platform".into()
    } else {
        "other".into()
    }
}

fn parse_pom(content: &str) -> BuildInfo {
    let mut info = BuildInfo { build_tool: "Maven".into(), ..Default::default() };
    info.group_id = xml_tag(content, "groupId");
    info.artifact_id = xml_tag(content, "artifactId");
    let pkg = xml_tag(content, "packaging");
    info.packaging = if pkg.is_empty() { "jar".into() } else { pkg };
    info.java_version = {
        let v = xml_tag(content, "java.version");
        if v.is_empty() { xml_tag(content, "maven.compiler.release") } else { v }
    };
    let parent_block =
        content.find("<parent>").and_then(|s| content[s..].find("</parent>").map(|e| &content[s..s + e]));
    if let Some(parent) = parent_block {
        let pg = xml_tag(parent, "groupId");
        let pv = xml_tag(parent, "version");
        if pg.contains("springframework.boot") || pg.contains("spring-boot") {
            info.framework = "Spring Boot".into();
            info.framework_version = pv;
        }
    }
    let mut rest = content;
    while let Some(s) = rest.find("<dependency>") {
        rest = &rest[s + "<dependency>".len()..];
        let Some(e) = rest.find("</dependency>") else { break };
        let block = &rest[..e];
        rest = &rest[e + "</dependency>".len()..];
        let g = xml_tag(block, "groupId");
        let a = xml_tag(block, "artifactId");
        if a.is_empty() {
            continue;
        }
        let v = xml_tag(block, "version");
        let scope = xml_tag(block, "scope");
        info.dependencies.push(Dependency {
            category: dep_category(&g, &a),
            group: g.clone(),
            artifact: a.clone(),
            version: v,
            scope,
        });
    }
    info
}

fn parse_gradle(content: &str) -> BuildInfo {
    let mut info = BuildInfo { build_tool: "Gradle".into(), packaging: "jar".into(), ..Default::default() };
    for line in content.lines() {
        let t = line.trim();
        if t.contains("org.springframework.boot") && t.contains("version") {
            info.framework = "Spring Boot".into();
            if let Some(q) = t.find('\'')
                && let Some(q2) = t[q + 1..].find('\'')
            {
                info.framework_version = t[q + 1..q + 1 + q2].to_string();
            }
        }
        if t.contains("languageVersion") || t.contains("sourceCompatibility") {
            let digits: String = t.chars().filter(|c| c.is_ascii_digit()).collect();
            if digits.len() >= 2 {
                info.java_version = digits;
            }
        }
        let Some(q) = t.find(['\'', '"']) else { continue };
        let quote = t.as_bytes()[q] as char;
        let Some(q2) = t[q + 1..].find(quote) else { continue };
        let coord = &t[q + 1..q + 1 + q2];
        let parts: Vec<&str> = coord.split(':').collect();
        if parts.len() >= 2 && coord.contains('.') && !coord.contains(' ') {
            let g = parts[0].to_string();
            let a = parts[1].to_string();
            let v = parts.get(2).map(|s| s.to_string()).unwrap_or_default();
            let scope = if t.starts_with("testImplementation") {
                "test".into()
            } else if t.starts_with("runtimeOnly") {
                "runtime".into()
            } else {
                String::new()
            };
            info.dependencies.push(Dependency {
                category: dep_category(&g, &a),
                group: g,
                artifact: a,
                version: v,
                scope,
            });
        }
    }
    info
}

// ------------------------------------------------------------------ config files

fn config_category(key: &str) -> String {
    let k = key.to_lowercase();
    if k.contains("datasource") || k.contains("jdbc") || k.contains("jta-data-source") || k.contains("jndi") {
        "datasource".into()
    } else if k.contains("kafka") || k.contains("rabbit") || k.contains("amqp") || k.contains("jms") {
        "messaging".into()
    } else if k.contains("jpa") || k.contains("hibernate") || k.contains("persistence") || k.contains("ddl-auto") {
        "jpa".into()
    } else if k.contains("server.") || k.contains("management") {
        "server".into()
    } else if k.contains("security") || k.contains("password") || k.contains("secret") {
        "security".into()
    } else {
        "other".into()
    }
}

fn push_config(out: &mut Vec<ConfigItem>, file: &str, key: &str, value: &str) {
    if key.is_empty() {
        return;
    }
    let val = value.trim().trim_matches('"').trim_matches('\'').to_string();
    out.push(ConfigItem {
        id: format!("{file}:{key}"),
        key: key.to_string(),
        value: val,
        file: file.to_string(),
        category: config_category(key),
    });
}

fn parse_properties(file: &str, content: &str, out: &mut Vec<ConfigItem>) {
    for line in content.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with('!') {
            continue;
        }
        if let Some(pos) = t.find('=').or_else(|| t.find(':')) {
            let k = t[..pos].trim();
            let v = t[pos + 1..].trim();
            push_config(out, file, k, v);
        }
    }
}

fn parse_yaml(file: &str, content: &str, out: &mut Vec<ConfigItem>) {
    let mut stack: Vec<(usize, String)> = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "---" || trimmed.starts_with('-') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let Some(colon) = trimmed.find(':') else { continue };
        let key = trimmed[..colon].trim().trim_matches('"').trim_matches('\'');
        let value = trimmed[colon + 1..].trim();
        while let Some((ind, _)) = stack.last() {
            if *ind >= indent {
                stack.pop();
            } else {
                break;
            }
        }
        if value.is_empty() {
            stack.push((indent, key.to_string()));
        } else {
            let mut full = String::new();
            for (_, p) in &stack {
                full.push_str(p);
                full.push('.');
            }
            full.push_str(key);
            push_config(out, file, &full, value);
        }
    }
}

fn parse_persistence_xml(file: &str, content: &str, out: &mut Vec<ConfigItem>) {
    // <property name="..." value="..."/>
    let mut rest = content;
    while let Some(s) = rest.find("<property") {
        rest = &rest[s + 9..];
        let Some(e) = rest.find('>') else { break };
        let tag = &rest[..e];
        rest = &rest[e + 1..];
        let mut name = String::new();
        let mut value = String::new();
        let mut r2 = tag;
        while let Some(n) = r2.find("name=\"") {
            r2 = &r2[n + 6..];
            if let Some(q) = r2.find('"') {
                name = r2[..q].to_string();
                r2 = &r2[q + 1..];
            }
        }
        let mut r3 = tag;
        while let Some(n) = r3.find("value=\"") {
            r3 = &r3[n + 7..];
            if let Some(q) = r3.find('"') {
                value = r3[..q].to_string();
                r3 = &r3[q + 1..];
            }
        }
        if !name.is_empty() {
            push_config(out, file, &name, &value);
        }
    }
    if let Some(s) = content.find("<jta-data-source>") {
        let from = s + "<jta-data-source>".len();
        if let Some(e) = content[from..].find("</jta-data-source>") {
            push_config(out, file, "jakarta.persistence.jta-data-source", &content[from..from + e]);
        }
    }
}

fn detect_database(configs: &[ConfigItem]) -> (String, String) {
    let mut url = String::new();
    for c in configs {
        let k = c.key.to_lowercase();
        let v = c.value.to_lowercase();
        if (k.contains("url") || k.contains("jndi") || k.contains("datasource") || k.contains("dialect"))
            && c.category == "datasource"
        {
            if (k.contains("url") || k.contains("jndi")) && url.is_empty() {
                url = c.value.clone();
            }
            if let Some(label) = db_label(&v) {
                return (label, url);
            }
        }
        if k.contains("hibernate.dialect")
            && let Some(label) = db_label(&v)
        {
            if url.is_empty() {
                url = c.value.clone();
            }
            return (label, url);
        }
    }
    for c in configs {
        if let Some(label) = db_label(&c.value.to_lowercase()) {
            return (label, c.value.clone());
        }
    }
    (String::new(), url)
}

fn db_label(v: &str) -> Option<String> {
    if v.contains("postgres") {
        Some("PostgreSQL".into())
    } else if v.contains("oracle") || v.contains("ojdbc") {
        Some("Oracle".into())
    } else if v.contains("mysql") || v.contains("mariadb") {
        Some("MySQL".into())
    } else if v.contains("sqlserver") || v.contains("mssql") {
        Some("SQL Server".into())
    } else if v.contains("h2") {
        Some("H2".into())
    } else if v.contains("db2") {
        Some("DB2".into())
    } else {
        None
    }
}

// ------------------------------------------------------------------ SQL schema

fn parse_sql_schema(content: &str) -> Vec<Table> {
    let lower = content.to_lowercase();
    let mut out = Vec::new();
    let mut search_from = 0usize;
    while let Some(rel) = lower[search_from..].find("create table") {
        let pos = search_from + rel;
        let after = pos + "create table".len();
        let rest = &content[after..];
        let close = match rest.find('(') {
            Some(c) => c,
            None => break,
        };
        let name = rest[..close]
            .trim()
            .trim_start_matches("if not exists")
            .split_whitespace()
            .last()
            .unwrap_or("")
            .trim_matches('"')
            .trim_matches('`')
            .to_string();
        let Some(close_paren_rel) = find_matching(rest.as_bytes(), close, b'(', b')') else { break };
        let body = &rest[close + 1..close_paren_rel];
        let mut cols: Vec<TableColumn> = Vec::new();
        let mut table_pk: Vec<String> = Vec::new();
        let mut fks: Vec<(String, String)> = Vec::new();
        for part in split_top(body, ',') {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            let pl = p.to_lowercase();
            let first_word = pl.split_whitespace().next().unwrap_or("");
            if first_word == "primary" && pl.contains("key") {
                if let Some(o) = p.find('(')
                    && let Some(c) = p.find(')')
                {
                    for col in p[o + 1..c].split(',') {
                        table_pk.push(col.trim().trim_matches('"').to_string());
                    }
                }
                continue;
            }
            if first_word == "foreign" && pl.contains("key") {
                if let (Some(o), Some(r)) = (p.find('('), pl.find("references"))
                    && let Some(c) = p[o + 1..].find(')')
                {
                    let col = p[o + 1..o + 1 + c].split(',').next().unwrap_or("").trim().to_string();
                    let target = p[r + "references".len()..]
                        .trim()
                        .split(|ch: char| ch.is_whitespace() || ch == '(')
                        .next()
                        .unwrap_or("")
                        .trim_matches('"')
                        .to_string();
                    fks.push((col, target));
                }
                continue;
            }
            if first_word == "unique"
                || first_word == "constraint"
                || first_word == "key"
                || first_word == "index"
                || first_word == "check"
            {
                continue;
            }
            let mut tokens = p.split_whitespace();
            let Some(col_name) = tokens.next() else { continue };
            let col_name = col_name.trim_matches('"').trim_matches('`').to_string();
            let ty = tokens.next().unwrap_or("").to_string();
            let pk = pl.contains("primary key");
            let unique = pl.contains("unique");
            let nullable = !pl.contains("not null") && !pk;
            let mut fk = String::new();
            if let Some(rpos) = pl.find("references") {
                fk = p[rpos + "references".len()..]
                    .trim()
                    .split(|ch: char| ch.is_whitespace() || ch == '(')
                    .next()
                    .unwrap_or("")
                    .trim_matches('"')
                    .to_string();
            }
            cols.push(TableColumn { name: col_name, ty, pk, fk, nullable, unique });
        }
        for col in &mut cols {
            if table_pk.iter().any(|k| k == &col.name) {
                col.pk = true;
                col.nullable = false;
            }
            for (fc, target) in &fks {
                if fc == &col.name {
                    col.fk = target.clone();
                }
            }
        }
        out.push(Table {
            id: format!("table:{name}"),
            name: name.clone(),
            entity: String::new(),
            columns: cols,
            source: "SQL".into(),
        });
        // advance past this statement
        search_from = (after + close_paren_rel + 1).min(content.len());
        if search_from == 0 {
            break;
        }
    }
    out
}

// ------------------------------------------------------------------ annotations helpers

fn is_entity_ann(name: &str) -> bool {
    name == "Entity" || name == "MappedSuperclass" || name == "Embeddable"
}

fn relation_kind(name: &str) -> Option<&'static str> {
    match name {
        "OneToMany" => Some("OneToMany"),
        "ManyToOne" => Some("ManyToOne"),
        "OneToOne" => Some("OneToOne"),
        "ManyToMany" => Some("ManyToMany"),
        _ => None,
    }
}

fn endpoint_ann(name: &str) -> Option<&'static str> {
    match name {
        "GetMapping" => Some("GET"),
        "PostMapping" => Some("POST"),
        "PutMapping" => Some("PUT"),
        "DeleteMapping" => Some("DELETE"),
        "PatchMapping" => Some("PATCH"),
        "RequestMapping" => Some("REQUEST"),
        "GET" => Some("GET"),
        "POST" => Some("POST"),
        "PUT" => Some("PUT"),
        "DELETE" => Some("DELETE"),
        "PATCH" => Some("PATCH"),
        _ => None,
    }
}

fn join_path(prefix: &str, sub: &str) -> String {
    let a = prefix.trim().trim_end_matches('/');
    let b = sub.trim().trim_start_matches('/');
    if a.is_empty() && b.is_empty() {
        "/".into()
    } else if a.is_empty() {
        format!("/{b}")
    } else if b.is_empty() {
        if a.starts_with('/') { a.to_string() } else { format!("/{a}") }
    } else {
        if a.starts_with('/') { format!("{a}/{b}") } else { format!("/{a}/{b}") }
    }
}

/// All double-quoted string literals inside a snippet (in order).
fn quoted_strings(s: &str) -> Vec<String> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'"' {
            let start = i + 1;
            let end = skip_literal(b, i);
            if end > start {
                out.push(String::from_utf8_lossy(&b[start..end - 1]).into_owned());
            }
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

/// Find a call like `receiver.method(` after `start` and return (receiver, method, arg_text, position).
fn find_calls(body: &str) -> Vec<(String, String, usize)> {
    let b = body.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'"' || b[i] == b'\'' {
            i = skip_literal(b, i);
            continue;
        }
        if is_ident(b[i]) && (b[i] as char).is_ascii_alphabetic() || b[i] == b'_' {
            if i > 0 && (is_ident(b[i - 1]) || b[i - 1] == b'.') {
                i += 1;
                continue;
            }
            let (recv, after_recv) = read_ident(b, i);
            let dot = skip_ws(b, after_recv);
            if dot < b.len() && b[dot] == b'.' {
                let after_dot = skip_ws(b, dot + 1);
                let (method, after_method) = read_ident(b, after_dot);
                let paren = skip_ws(b, after_method);
                if !method.is_empty() && paren < b.len() && b[paren] == b'(' {
                    out.push((recv, method, i));
                }
            }
            i = after_recv.max(i + 1);
            continue;
        }
        i += 1;
    }
    out
}

fn call_args(body: &str, receiver_pos: usize) -> String {
    let b = body.as_bytes();
    let Some(paren) = body[receiver_pos..].find('(').map(|p| p + receiver_pos) else { return String::new() };
    if let Some(close) = find_matching(b, paren, b'(', b')') {
        body[paren + 1..close].to_string()
    } else {
        String::new()
    }
}

// ------------------------------------------------------------------ main analyzer

fn flow_layer_kind(layer: &str) -> &'static str {
    match layer {
        "web" => "controller",
        "service" => "service",
        "data" => "repository",
        "messaging" => "messaging",
        "config" => "config",
        _ => "component",
    }
}

fn flow_push_step(
    steps: &mut Vec<FlowStep>,
    counter: &mut usize,
    kind: &str,
    label: &str,
    detail: &str,
    file: &str,
    line: u32,
) {
    *counter += 1;
    steps.push(FlowStep {
        id: format!("step:{}", *counter),
        kind: kind.to_string(),
        label: label.to_string(),
        detail: detail.to_string(),
        file: file.to_string(),
        line,
    });
}

#[allow(clippy::too_many_arguments)]
fn expand_calls(
    bean: &str,
    method: &str,
    depth: usize,
    visited: &mut HashSet<(String, String)>,
    bean_by_name: &HashMap<String, &Bean>,
    type_by_name: &HashMap<String, &PType>,
    field_types: &HashMap<String, HashMap<String, String>>,
    entities: &[Entity],
    steps: &mut Vec<FlowStep>,
    step_counter: &mut usize,
) {
    if depth > 4 || steps.len() > 24 {
        return;
    }
    let Some(t) = type_by_name.get(bean) else { return };
    let Some(m) = t.methods.iter().find(|m| m.name == method) else { return };
    if m.body.is_empty() {
        return;
    }
    let body = m.body.as_str();
    let ft = field_types.get(bean);
    let mut local_visited: HashSet<String> = HashSet::new();
    for (recv, called, pos) in find_calls(body) {
        let recv_lower = recv.to_lowercase();
        let type_name = ft.and_then(|m| m.get(&recv)).cloned().unwrap_or_default();
        let type_lower = type_name.to_lowercase();
        if called == "send" && (recv_lower.contains("kafka") || type_lower.contains("kafkatemplate")) {
            let args = call_args(body, pos);
            if let Some(ch) = quoted_strings(&args).first() {
                flow_push_step(
                    steps,
                    step_counter,
                    "message",
                    &format!("Kafka → {ch}"),
                    "publish event",
                    &t.file,
                    m.line,
                );
            }
            continue;
        }
        if called == "convertAndSend" && (recv_lower.contains("rabbit") || type_lower.contains("rabbittemplate")) {
            let args = call_args(body, pos);
            let ss = quoted_strings(&args);
            if let Some(ch) = ss.first() {
                let routing = ss.get(1).cloned().unwrap_or_default();
                let detail = if routing.is_empty() {
                    "publish exchange".to_string()
                } else {
                    format!("exchange · routing key {routing}")
                };
                flow_push_step(steps, step_counter, "message", &format!("RabbitMQ → {ch}"), &detail, &t.file, m.line);
            }
            continue;
        }
        if called == "send" && (recv_lower.contains("producer") || recv_lower.contains("jms")) {
            let args = call_args(body, pos);
            let ss = quoted_strings(&args);
            let ch = ss.first().cloned().unwrap_or_else(|| "JMS queue".into());
            flow_push_step(steps, step_counter, "message", &format!("JMS → {ch}"), "send message", &t.file, m.line);
            continue;
        }
        let Some(call_type) = ft.and_then(|m| m.get(&recv)).cloned() else { continue };
        let Some(call_bean) = bean_by_name.get(&call_type) else { continue };
        if call_type == bean {
            continue;
        }
        let key = (call_type.clone(), called.clone());
        if !local_visited.insert(format!("{}:{}", call_type, called)) {
            continue;
        }
        let line = type_by_name
            .get(&call_type)
            .and_then(|ct| ct.methods.iter().find(|mm| mm.name == called).map(|mm| mm.line))
            .unwrap_or(call_bean.line);
        flow_push_step(
            steps,
            step_counter,
            flow_layer_kind(&call_bean.layer),
            &format!("{call_type}.{called}()"),
            &format!("{} · {}", call_bean.stereotype, call_bean.description),
            &call_bean.file,
            line,
        );
        if call_bean.layer == "data" {
            let target = if !call_bean.entity.is_empty() { call_bean.entity.clone() } else { "database".into() };
            let table = entities
                .iter()
                .find(|e| e.name == target)
                .map(|e| e.table.clone())
                .unwrap_or_else(|| snake_case(&target));
            let detail = if target == "database" {
                format!("JPA / SQL query on {table}")
            } else {
                format!("JPA / SQL query on {target}")
            };
            flow_push_step(steps, step_counter, "db", &format!("DB · {table}"), &detail, &call_bean.file, line);
            continue;
        }
        if call_bean.stereotype == "Configuration" {
            continue;
        }
        if visited.insert(key) {
            expand_calls(
                &call_type,
                &called,
                depth + 1,
                visited,
                bean_by_name,
                type_by_name,
                field_types,
                entities,
                steps,
                step_counter,
            );
        }
    }
}

pub fn analyze_project(id: String, name: String, path: String, source: String, raw_files: Vec<RawFile>) -> Project {
    let mut files = raw_files;
    files.sort_by(|a, b| a.path.cmp(&b.path));

    // ---------- source files
    let mut source_files: Vec<SourceFile> = Vec::new();
    let mut total_loc = 0u32;
    for f in &files {
        let ext = f.path.rsplit('.').next().unwrap_or("").to_lowercase();
        let file_name = f.path.rsplit('/').next().unwrap_or(&f.path);
        let kind = if ext == "java" {
            "Java"
        } else if file_name == "pom.xml" || ext == "gradle" || ext == "kts" {
            "Build"
        } else if ext == "sql" {
            "SQL"
        } else if ext == "xml" {
            "XML"
        } else if ext == "properties" || ext == "yml" || ext == "yaml" {
            "Config"
        } else if ext == "md" {
            "Doc"
        } else {
            "Other"
        };
        let lines = f.content.lines().count() as u32;
        total_loc += lines;
        let content: String = if f.content.len() > 120_000 {
            let mut end = 120_000;
            while !f.content.is_char_boundary(end) && end > 0 {
                end -= 1;
            }
            f.content[..end].to_string()
        } else {
            f.content.clone()
        };
        source_files.push(SourceFile {
            path: f.path.clone(),
            kind: kind.to_string(),
            lines,
            size: f.content.len() as u32,
            content,
        });
    }

    // ---------- build metadata
    let mut build = BuildInfo::default();
    for f in &files {
        let file_name = f.path.rsplit('/').next().unwrap_or(&f.path);
        if file_name == "pom.xml" && build.build_tool.is_empty() {
            build = parse_pom(&f.content);
        } else if (file_name == "build.gradle" || file_name == "build.gradle.kts") && build.build_tool.is_empty() {
            build = parse_gradle(&f.content);
        }
    }

    // ---------- configs
    let mut configs: Vec<ConfigItem> = Vec::new();
    let mut readme = String::new();
    let mut sql_schema = String::new();
    for f in &files {
        let file_name = f.path.rsplit('/').next().unwrap_or(&f.path);
        let ext = f.path.rsplit('.').next().unwrap_or("").to_lowercase();
        if file_name == "README.md" && readme.is_empty() {
            readme = f.content.clone();
        }
        if file_name == "application.properties"
            || (ext == "properties" && !file_name.contains("maven"))
            || file_name == "microprofile-config.properties"
        {
            parse_properties(&f.path, &f.content, &mut configs);
        } else if (file_name == "application.yml"
            || file_name == "application.yaml"
            || file_name.starts_with("application-")
            || file_name == "bootstrap.yml"
            || file_name == "bootstrap.yaml")
            && (ext == "yml" || ext == "yaml")
        {
            parse_yaml(&f.path, &f.content, &mut configs);
        } else if file_name == "persistence.xml" {
            parse_persistence_xml(&f.path, &f.content, &mut configs);
        } else if file_name.ends_with(".sql") {
            if !sql_schema.is_empty() {
                sql_schema.push('\n');
            }
            sql_schema.push_str(&f.content);
        }
    }
    let (database, db_url) = detect_database(&configs);
    let server_port = configs.iter().find(|c| c.key == "server.port").map(|c| c.value.clone()).unwrap_or_default();
    let mut framework = build.framework.clone();
    if framework.is_empty() {
        framework = "Java".into();
    }

    // ---------- java sources
    let mut parsed: Vec<ParsedFile> = Vec::new();
    let mut all_imports: Vec<String> = Vec::new();
    for f in &files {
        if f.path.ends_with(".java") {
            let pf = parse_java(&f.path, &f.content);
            for imp in &pf.imports {
                all_imports.push(imp.clone());
            }
            parsed.push(pf);
        }
    }
    let mut all_types: Vec<PType> = Vec::new();
    for pf in &parsed {
        for t in &pf.types {
            all_types.push(t.clone());
        }
    }

    let has_ann_any = |name: &str| all_types.iter().any(|t| t.has_ann(name));
    let has_import = |needle: &str| all_imports.iter().any(|i| i.contains(needle));
    if framework == "Java" {
        if build.dependencies.iter().any(|d| d.group.contains("quarkus") || d.artifact.contains("quarkus"))
            || has_import("io.quarkus")
        {
            framework = "Quarkus".into();
        } else if has_ann_any("SpringBootApplication")
            || build.dependencies.iter().any(|d| d.group.contains("springframework"))
            || has_import("org.springframework")
            || has_ann_any("RestController")
        {
            framework = "Spring Boot".into();
        } else if build
            .dependencies
            .iter()
            .any(|d| d.group.contains("jakarta.platform") || d.artifact.contains("jakartaee"))
            || has_import("jakarta.ws.rs")
            || has_import("jakarta.jms")
            || has_ann_any("Stateless")
            || has_ann_any("MessageDriven")
            || has_ann_any("ApplicationPath")
        {
            framework = "Jakarta EE".into();
        }
    }
    let framework_label = if framework == "Spring Boot" && !build.framework_version.is_empty() {
        format!("Spring Boot {}", major_minor(&build.framework_version))
    } else if framework == "Jakarta EE" {
        if let Some(d) = build
            .dependencies
            .iter()
            .find(|d| d.artifact.contains("jakartaee-api") || d.group.contains("jakarta.platform"))
        {
            if d.version.starts_with("11") {
                "Jakarta EE 11".into()
            } else if !d.version.is_empty() {
                format!("Jakarta EE {}", major_minor(&d.version))
            } else {
                "Jakarta EE".into()
            }
        } else {
            "Jakarta EE".into()
        }
    } else {
        framework.clone()
    };

    // ---------- main class / run command
    let mut main_class = String::new();
    for t in &all_types {
        let has_main = t.methods.iter().any(|m| m.name == "main");
        if t.has_ann("SpringBootApplication") || has_main {
            main_class = if t.package.is_empty() { t.name.clone() } else { format!("{}.{}", t.package, t.name) };
            if t.has_ann("SpringBootApplication") {
                break;
            }
        }
    }
    let packaging = if build.packaging.is_empty() { "jar".into() } else { build.packaging.clone() };
    let run_command = if framework == "Jakarta EE" || packaging == "war" {
        "mvn package && cp target/*.war ~/opt/wildfly/standalone/deployments/".into()
    } else if build.build_tool == "Gradle" {
        "./gradlew bootRun".into()
    } else if build.build_tool == "Maven" {
        "./mvnw spring-boot:run".into()
    } else {
        "java -jar target/app.jar".into()
    };

    // ---------- entities + relations
    let mut entities: Vec<Entity> = Vec::new();
    let mut relations: Vec<Relation> = Vec::new();
    for t in &all_types {
        if !is_entity_ann(&t.name) && !t.anns.iter().any(|a| is_entity_ann(&a.name)) {
            continue;
        }
        let table =
            t.ann("Table").and_then(|a| a.arg("name")).filter(|s| !s.is_empty()).unwrap_or_else(|| snake_case(&t.name));
        let mut fields: Vec<Field> = Vec::new();
        for f in &t.fields {
            if f.anns.iter().any(|a| a.name == "Transient") {
                continue;
            }
            if f.static_field || f.transient_field {
                continue;
            }
            let col = f.ann("Column");
            let column =
                col.and_then(|a| a.arg("name")).filter(|s| !s.is_empty()).unwrap_or_else(|| snake_case(&f.name));
            let is_id = f.anns.iter().any(|a| a.name == "Id" || a.name == "EmbeddedId");
            let generated = f.anns.iter().any(|a| a.name == "GeneratedValue");
            let nullable = col.and_then(|a| a.arg("nullable")).map(|v| v != "false").unwrap_or(!is_id);
            let unique = col.and_then(|a| a.arg("unique")).map(|v| v == "true").unwrap_or(false);
            let length = col.and_then(|a| a.arg("length")).unwrap_or_default();
            fields.push(Field {
                name: f.name.clone(),
                ty: f.ty.clone(),
                column,
                is_id,
                generated,
                nullable,
                unique,
                length,
                annotations: f.anns.iter().map(|a| a.label()).collect(),
            });
            for a in &f.anns {
                if let Some(kind) = relation_kind(&a.name) {
                    let collection =
                        kind == "OneToMany" || kind == "ManyToMany" || f.ty.contains("List<") || f.ty.contains("Set<");
                    let target = if collection { generic_arg(&f.ty) } else { simple_type(&f.ty) };
                    let mapped_by = a.arg("mappedBy").unwrap_or_default();
                    let join_column = f.ann("JoinColumn").and_then(|j| j.arg("name")).unwrap_or_default();
                    let fetch = a
                        .arg("fetch")
                        .map(|v| v.rsplit('.').next().unwrap_or(&v).to_uppercase())
                        .unwrap_or_else(|| {
                            if kind == "OneToMany" || kind == "ManyToMany" { "LAZY".into() } else { "EAGER".into() }
                        });
                    let cascade = a.arg("cascade").unwrap_or_default();
                    let owning = mapped_by.is_empty() || mapped_by.is_empty();
                    relations.push(Relation {
                        id: format!("rel:{}:{}:{}", t.name, f.name, target),
                        kind: kind.to_string(),
                        from: t.name.clone(),
                        to: target,
                        field: f.name.clone(),
                        mapped_by,
                        join_column,
                        fetch,
                        cascade,
                        owning,
                    });
                }
            }
        }
        entities.push(Entity {
            id: format!("entity:{}", t.name),
            name: t.name.clone(),
            table,
            package: t.package.clone(),
            file: t.file.clone(),
            line: t.line,
            fields,
            annotations: t.anns.iter().map(|a| a.label()).collect(),
        });
    }
    let entity_names: HashSet<String> = entities.iter().map(|e| e.name.clone()).collect();
    relations.retain(|r| entity_names.contains(&r.to) || !r.to.is_empty());

    // ---------- tables: entities + SQL schema
    let mut tables: Vec<Table> = Vec::new();
    for e in &entities {
        let mut columns = Vec::new();
        for f in &e.fields {
            let rel = relations.iter().find(|r| r.from == e.name && r.field == f.name);
            if let Some(r) = rel {
                // Relation fields are mapped as join columns, not as plain columns.
                if r.kind == "ManyToOne" || (r.kind == "OneToOne" && r.owning) {
                    let target_table = entities
                        .iter()
                        .find(|x| x.name == r.to)
                        .map(|x| x.table.clone())
                        .unwrap_or_else(|| snake_case(&r.to));
                    let col_name = if !r.join_column.is_empty() {
                        r.join_column.clone()
                    } else {
                        format!("{}_id", snake_case(&f.name))
                    };
                    let target_ty = entities
                        .iter()
                        .find(|x| x.name == r.to)
                        .and_then(|x| x.fields.iter().find(|f| f.is_id))
                        .map(|f| simple_type(&f.ty))
                        .unwrap_or_else(|| "BIGINT".into());
                    columns.push(TableColumn {
                        name: col_name,
                        ty: target_ty,
                        pk: false,
                        fk: target_table,
                        nullable: f.nullable,
                        unique: f.unique,
                    });
                }
                continue;
            }
            columns.push(TableColumn {
                name: f.column.clone(),
                ty: simple_type(&f.ty),
                pk: f.is_id,
                fk: String::new(),
                nullable: f.nullable,
                unique: f.unique,
            });
        }
        tables.push(Table {
            id: format!("table:{}", e.table),
            name: e.table.clone(),
            entity: e.name.clone(),
            columns,
            source: "JPA".into(),
        });
    }
    for mut sql_table in parse_sql_schema(&sql_schema) {
        if let Some(existing) = tables.iter_mut().find(|t| t.name.eq_ignore_ascii_case(&sql_table.name)) {
            existing.source = "JPA + SQL".into();
            for sc in sql_table.columns.drain(..) {
                if let Some(col) = existing.columns.iter_mut().find(|c| c.name.eq_ignore_ascii_case(&sc.name)) {
                    if !sc.fk.is_empty() {
                        col.fk = sc.fk;
                    }
                    if sc.pk {
                        col.pk = true;
                    }
                    if !sc.ty.is_empty() {
                        col.ty = sc.ty;
                    }
                } else {
                    existing.columns.push(sc);
                }
            }
        } else {
            tables.push(sql_table);
        }
    }

    // ---------- beans
    let mut beans: Vec<Bean> = Vec::new();
    let mut bean_field_types: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for t in &all_types {
        if t.kind != "class" && t.kind != "interface" && t.kind != "record" {
            continue;
        }
        if t.anns.iter().any(|a| is_entity_ann(&a.name)) {
            continue;
        }
        let extends_repo = t.header.contains("JpaRepository")
            || t.header.contains("CrudRepository")
            || t.header.contains("PagingAndSortingRepository")
            || t.header.contains("MongoRepository")
            || t.header.contains("JpaSpecificationExecutor");
        let has_listener_method = t.methods.iter().any(|m| {
            m.anns.iter().any(|a| {
                matches!(a.name.as_str(), "KafkaListener" | "RabbitListener" | "JmsListener" | "StreamListener")
            })
        });
        let class_ann_names: Vec<&str> = t.anns.iter().map(|a| a.name.as_str()).collect();
        let (stereotype, layer) = if class_ann_names.contains(&"RestController")
            || class_ann_names.contains(&"Controller")
        {
            ("Controller", "web")
        } else if class_ann_names.contains(&"Path") {
            ("JAX-RS Resource", "web")
        } else if class_ann_names.contains(&"Service") {
            ("Service", "service")
        } else if class_ann_names.contains(&"Repository") || extends_repo {
            ("Repository", "data")
        } else if class_ann_names.contains(&"Stateless")
            || class_ann_names.contains(&"Stateful")
            || class_ann_names.contains(&"Singleton")
        {
            if t.name.ends_with("Repository") || t.name.ends_with("Dao") || t.name.ends_with("DAO") {
                ("Repository", "data")
            } else {
                ("EJB Service", "service")
            }
        } else if class_ann_names.contains(&"MessageDriven") || has_listener_method {
            ("Messaging Consumer", "messaging")
        } else if class_ann_names.contains(&"Configuration")
            || class_ann_names.contains(&"ApplicationPath")
            || class_ann_names.contains(&"SpringBootApplication")
        {
            ("Configuration", "config")
        } else if class_ann_names.contains(&"Component") || class_ann_names.contains(&"Named") {
            if class_ann_names.contains(&"KafkaListener")
                || class_ann_names.contains(&"RabbitListener")
                || has_listener_method
            {
                ("Messaging Consumer", "messaging")
            } else {
                ("Component", "component")
            }
        } else if t.methods.iter().any(|m| {
            m.anns.iter().any(|a| a.name == "KafkaListener" || a.name == "RabbitListener" || a.name == "JmsListener")
        }) {
            ("Messaging Consumer", "messaging")
        } else {
            continue;
        };
        let mut deps: Vec<String> = Vec::new();
        let mut ftypes: Vec<(String, String)> = Vec::new();
        for f in &t.fields {
            let base = simple_type(&f.ty);
            ftypes.push((f.name.clone(), base.clone()));
            if !deps.contains(&base) {
                deps.push(base);
            }
        }
        // constructor params as potential injected types
        for m in &t.methods {
            if m.name == t.name {
                for (pty, pname) in &m.params {
                    let base = simple_type(pty);
                    if !ftypes.iter().any(|(n, _)| n == pname) {
                        ftypes.push((pname.clone(), base.clone()));
                    }
                    if !deps.contains(&base) {
                        deps.push(base);
                    }
                }
            }
        }
        // repository generic entity
        let mut repo_entity = String::new();
        if extends_repo
            && let Some(lt) = t.header.find('<')
            && let Some(gt) = find_matching(t.header.as_bytes(), lt, b'<', b'>')
        {
            repo_entity =
                simple_type(split_top(&t.header[lt + 1..gt], ',').into_iter().next().unwrap_or_default().trim());
        }
        // Jakarta repositories using EntityManager: find `<Entity>.class` or `from Entity`
        if repo_entity.is_empty() && layer == "data" {
            for m in &t.methods {
                for e in &entity_names {
                    if m.body.contains(&format!("{e}.class")) || m.body.contains(&format!("from {e} ")) {
                        repo_entity = e.clone();
                        break;
                    }
                }
            }
        }
        let methods: Vec<BeanMethod> = t
            .methods
            .iter()
            .filter(|m| m.name != t.name)
            .map(|m| BeanMethod {
                name: m.name.clone(),
                signature: format!(
                    "{}({})",
                    m.name,
                    m.params.iter().map(|(ty, n)| format!("{} {}", simple_type(ty), n)).collect::<Vec<_>>().join(", ")
                ),
                annotations: m.anns.iter().map(|a| a.label()).collect(),
                returns: simple_type(&m.returns),
            })
            .collect();
        let description = match stereotype {
            "Controller" | "JAX-RS Resource" => "HTTP endpoint layer",
            "Service" | "EJB Service" => "Business logic / transaction boundary",
            "Repository" => "Persistence access",
            "Messaging Consumer" => "Asynchronous message handler",
            "Configuration" => "Application configuration",
            _ => "Spring component",
        };
        bean_field_types.insert(t.name.clone(), ftypes.clone());
        beans.push(Bean {
            id: format!("bean:{}", t.name),
            name: t.name.clone(),
            stereotype: stereotype.to_string(),
            layer: layer.to_string(),
            package: t.package.clone(),
            file: t.file.clone(),
            line: t.line,
            annotations: t.anns.iter().map(|a| a.label()).collect(),
            dependencies: deps,
            entity: repo_entity,
            methods,
            description: description.to_string(),
        });
    }
    let bean_names: HashSet<String> = beans.iter().map(|b| b.name.clone()).collect();
    // keep only dependencies that resolve to beans (DI graph)
    for b in &mut beans {
        b.dependencies.retain(|d| bean_names.contains(d) && d != &b.name);
    }

    // internal maps: bean -> field name -> type, bean -> method -> body/line
    let mut type_by_name: HashMap<String, &PType> = HashMap::new();
    for t in &all_types {
        type_by_name.insert(t.name.clone(), t);
    }
    let field_types: HashMap<String, HashMap<String, String>> =
        bean_field_types.iter().map(|(k, v)| (k.clone(), v.iter().cloned().collect())).collect();

    // ---------- endpoints
    let mut endpoints: Vec<Endpoint> = Vec::new();
    for t in &all_types {
        if !bean_names.contains(&t.name) {
            continue;
        }
        let spring_rest = t.anns.iter().any(|a| a.name == "RestController" || a.name == "Controller");
        let class_mapping = t.ann("RequestMapping").or_else(|| t.ann("Path"));
        let prefix = class_mapping.and_then(|a| a.arg("value").or_else(|| a.arg("path"))).unwrap_or_default();
        let class_secured = t
            .anns
            .iter()
            .any(|a| matches!(a.name.as_str(), "PreAuthorize" | "Secured" | "RolesAllowed" | "PermitAll" | "DenyAll"));
        for m in &t.methods {
            let _ = spring_rest;
            let mut found: Option<(String, String)> = None;
            for a in &m.anns {
                if let Some(http) = endpoint_ann(&a.name) {
                    let http = if http == "REQUEST" {
                        a.arg("method")
                            .map(|v| v.rsplit('.').next().unwrap_or("GET").to_uppercase())
                            .unwrap_or_else(|| "GET".into())
                    } else {
                        http.to_string()
                    };
                    let mut path = a.arg("value").or_else(|| a.arg("path")).unwrap_or_default();
                    if path.is_empty()
                        && let Some(p) = m.anns.iter().find(|x| x.name == "Path").and_then(|x| x.arg("value"))
                    {
                        path = p;
                    }
                    found = Some((http, path));
                    break;
                }
            }
            let Some((http, sub)) = found else { continue };
            let full = join_path(&prefix, &sub);
            let secured = class_secured
                || m.anns.iter().any(|a| matches!(a.name.as_str(), "PreAuthorize" | "Secured" | "RolesAllowed"));
            let params: Vec<String> = m.params.iter().map(|(ty, n)| format!("{} {}", simple_type(ty), n)).collect();
            endpoints.push(Endpoint {
                id: format!("endpoint:{}:{}:{}#{}", http, full, t.name, m.name),
                method: http.clone(),
                path: full.clone(),
                controller: t.name.clone(),
                handler: m.name.clone(),
                file: t.file.clone(),
                line: m.line,
                params,
                returns: simple_type(&m.returns),
                secured,
                description: format!("{} — handles {} {}", m.name, http, full),
            });
        }
    }

    // ---------- messaging
    let mut messages: Vec<Message> = Vec::new();
    for t in &all_types {
        let bean_name = t.name.clone();
        // @MessageDriven class: destinationLookup
        if let Some(md) = t.ann("MessageDriven") {
            let mut channel = String::new();
            if md.args.contains("destinationLookup") {
                let ss = quoted_strings(&md.args);
                if let Some(last) = ss.last() {
                    channel = last.clone();
                }
            }
            if channel.is_empty() {
                channel = format!("{}.queue", snake_case(&t.name));
            }
            messages.push(Message {
                id: format!("msg:consume:JMS:{}:{}", channel, t.name),
                kind: "JMS".into(),
                channel,
                direction: "consume".into(),
                handler: "onMessage".into(),
                bean: bean_name.clone(),
                detail: "Message-driven bean".into(),
                file: t.file.clone(),
            });
        }
        // class-level @KafkaListener / @RabbitListener (rare)
        for m in &t.methods {
            for a in &m.anns {
                let (kind, key) = match a.name.as_str() {
                    "KafkaListener" => ("Kafka", "topics"),
                    "RabbitListener" => ("RabbitMQ", "queues"),
                    "JmsListener" => ("JMS", "destination"),
                    _ => continue,
                };
                let mut chans = a.values(key);
                if chans.is_empty() {
                    chans = a.values("value");
                }
                if chans.is_empty()
                    && let Some(v) = a.arg("topicPattern")
                {
                    chans.push(v);
                }
                for ch in chans {
                    if ch.is_empty() {
                        continue;
                    }
                    messages.push(Message {
                        id: format!("msg:consume:{}:{}:{}.{}", kind, ch, t.name, m.name),
                        kind: kind.to_string(),
                        channel: ch.clone(),
                        direction: "consume".into(),
                        handler: m.name.clone(),
                        bean: bean_name.clone(),
                        detail: format!("{} listener", kind),
                        file: t.file.clone(),
                    });
                }
            }
        }
        // producers in method bodies
        let mut jms_queue = String::new();
        for f in &t.fields {
            if let Some(r) = f.ann("Resource")
                && let Some(v) = r.arg("lookup")
                && (v.contains("queue") || v.contains("topic"))
            {
                jms_queue = v;
            }
        }
        for m in &t.methods {
            if m.body.is_empty() {
                continue;
            }
            let body = m.body.as_str();
            let lower = body.to_lowercase();
            // KafkaTemplate send
            if lower.contains("kafkatemplate")
                || lower.contains("kafkaproducer")
                || lower.contains("kafkatemplate.send")
            {
                for (recv, method, pos) in find_calls(body) {
                    if method == "send" && (recv.to_lowercase().contains("kafka")) {
                        let args = call_args(body, pos);
                        if let Some(ch) = quoted_strings(&args).first() {
                            messages.push(Message {
                                id: format!("msg:produce:Kafka:{}:{}.{}:{}", ch, t.name, m.name, pos),
                                kind: "Kafka".into(),
                                channel: ch.clone(),
                                direction: "produce".into(),
                                handler: m.name.clone(),
                                bean: bean_name.clone(),
                                detail: "publish event".into(),
                                file: t.file.clone(),
                            });
                        }
                    }
                }
            }
            if lower.contains("rabbittemplate") || lower.contains("rabbittemplate.convertandsend") {
                for (recv, method, pos) in find_calls(body) {
                    if method == "convertAndSend" && recv.to_lowercase().contains("rabbit") {
                        let args = call_args(body, pos);
                        let ss = quoted_strings(&args);
                        if let Some(ch) = ss.first() {
                            let routing = ss.get(1).cloned().unwrap_or_default();
                            messages.push(Message {
                                id: format!("msg:produce:RabbitMQ:{}:{}.{}:{}", ch, t.name, m.name, pos),
                                kind: "RabbitMQ".into(),
                                channel: ch.clone(),
                                direction: "produce".into(),
                                handler: m.name.clone(),
                                bean: bean_name.clone(),
                                detail: if routing.is_empty() {
                                    "publish".into()
                                } else {
                                    format!("routing key: {routing}")
                                },
                                file: t.file.clone(),
                            });
                        }
                    }
                }
            }
            if lower.contains("createproducer")
                || lower.contains("jmstemplate")
                || lower.contains("jmscontext")
                || !jms_queue.is_empty()
            {
                let mut search = 0usize;
                while let Some(rel) = body[search..].find(".send(") {
                    let pos = search + rel;
                    let paren = pos + ".send".len();
                    let args = if let Some(close) = find_matching(body.as_bytes(), paren, b'(', b')') {
                        body[paren + 1..close].to_string()
                    } else {
                        String::new()
                    };
                    let ss = quoted_strings(&args);
                    let ch = if !jms_queue.is_empty() {
                        jms_queue.clone()
                    } else if let Some(first) = ss.first() {
                        first.clone()
                    } else {
                        String::new()
                    };
                    if !ch.is_empty() {
                        messages.push(Message {
                            id: format!("msg:produce:JMS:{}:{}.{}:{}", ch, t.name, m.name, pos),
                            kind: "JMS".into(),
                            channel: ch.clone(),
                            direction: "produce".into(),
                            handler: m.name.clone(),
                            bean: bean_name.clone(),
                            detail: "send message".into(),
                            file: t.file.clone(),
                        });
                    }
                    search = pos + 6;
                }
            }
        }
    }
    // de-duplicate exact ids
    let mut seen_msg: HashSet<String> = HashSet::new();
    messages.retain(|m| seen_msg.insert(m.id.clone()));

    // ---------- flows
    let mut flows: Vec<Flow> = Vec::new();
    let bean_by_name: HashMap<String, &Bean> = beans.iter().map(|b| (b.name.clone(), b)).collect();
    let method_line = |bean: &str, method: &str| -> (u32, String) {
        if let Some(t) = type_by_name.get(bean)
            && let Some(m) = t.methods.iter().find(|m| m.name == method)
        {
            return (m.line, bean.to_string());
        }
        (bean_by_name.get(bean).map(|b| b.line).unwrap_or(0), bean.to_string())
    };

    // endpoint flows
    for ep in &endpoints {
        let mut steps = Vec::new();
        let mut counter = 0usize;
        flow_push_step(
            &mut steps,
            &mut counter,
            "client",
            &format!("{} {}", ep.method, ep.path),
            "HTTP request from client",
            &ep.file,
            ep.line,
        );
        let (line, _) = method_line(&ep.controller, &ep.handler);
        flow_push_step(
            &mut steps,
            &mut counter,
            "controller",
            &format!("{}.{}()", ep.controller, ep.handler),
            &format!("{} endpoint{}", ep.method, if ep.secured { " · secured" } else { "" }),
            &ep.file,
            line,
        );
        let mut visited = HashSet::new();
        visited.insert((ep.controller.clone(), ep.handler.clone()));
        expand_calls(
            &ep.controller,
            &ep.handler,
            0,
            &mut visited,
            &bean_by_name,
            &type_by_name,
            &field_types,
            &entities,
            &mut steps,
            &mut counter,
        );
        if steps.len() == 2 {
            // no downstream bean calls found; still note the handler
            flow_push_step(
                &mut steps,
                &mut counter,
                "component",
                &format!("{} completes", ep.handler),
                &ep.description,
                &ep.file,
                line,
            );
        }
        flows.push(Flow {
            id: format!("flow:{}", ep.id),
            name: format!("{} {}", ep.method, ep.path),
            trigger: format!("Endpoint · {}.{}", ep.controller, ep.handler),
            trigger_kind: "endpoint".into(),
            description: ep.description.clone(),
            steps,
        });
    }
    // message listener flows
    let mut seen_listener_flow: HashSet<String> = HashSet::new();
    for msg in messages.iter().filter(|m| m.direction == "consume") {
        let key = format!("{}:{}:{}", msg.bean, msg.handler, msg.channel);
        if !seen_listener_flow.insert(key) {
            continue;
        }
        if !bean_by_name.contains_key(&msg.bean) && !type_by_name.contains_key(&msg.bean) {
            continue;
        }
        let mut steps = Vec::new();
        let mut counter = 0usize;
        flow_push_step(
            &mut steps,
            &mut counter,
            "client",
            &format!("{} message · {}", msg.kind, msg.channel),
            "Broker delivers message",
            &msg.file,
            0,
        );
        if let Some(t) = type_by_name.get(&msg.bean) {
            let mline = t.methods.iter().find(|m| m.name == msg.handler).map(|m| m.line).unwrap_or(t.line);
            flow_push_step(
                &mut steps,
                &mut counter,
                "messaging",
                &format!("{}.{}()", msg.bean, msg.handler),
                &format!("{} listener", msg.kind),
                &msg.file,
                mline,
            );
            let mut visited = HashSet::new();
            visited.insert((msg.bean.clone(), msg.handler.clone()));
            // class itself must be treated as a bean to scan its handler body
            expand_calls(
                &msg.bean,
                &msg.handler,
                0,
                &mut visited,
                &bean_by_name,
                &type_by_name,
                &field_types,
                &entities,
                &mut steps,
                &mut counter,
            );
        }
        flows.push(Flow {
            id: format!("flow:{}", msg.id),
            name: format!("Consume {} · {}", msg.kind, msg.channel),
            trigger: format!("{} listener · {}.{}", msg.kind, msg.bean, msg.handler),
            trigger_kind: "message".into(),
            description: format!("Asynchronous {} consumer {}", msg.kind, msg.channel),
            steps,
        });
    }

    // ---------- issues
    let mut issues: Vec<Issue> = Vec::new();
    let mut issue_n = 0usize;
    let mut add_issue = |severity: &str, title: &str, detail: &str, target_kind: &str, target_id: &str| {
        issue_n += 1;
        issues.push(Issue {
            id: format!("issue:{issue_n}"),
            severity: severity.to_string(),
            title: title.to_string(),
            detail: detail.to_string(),
            target_kind: target_kind.to_string(),
            target_id: target_id.to_string(),
        });
    };
    for e in &entities {
        if !e.fields.iter().any(|f| f.is_id) {
            add_issue(
                "error",
                "Entity has no @Id",
                &format!("{} needs a primary key field annotated @Id", e.name),
                "entity",
                &e.id,
            );
        }
    }
    for r in &relations {
        if !entity_names.contains(&r.to) {
            add_issue(
                "warn",
                "Relation target not found",
                &format!("{}#{} points to {}, which is not a known entity", r.from, r.field, r.to),
                "entity",
                &format!("entity:{}", r.from),
            );
        }
        if r.kind == "OneToMany" && r.fetch == "EAGER" {
            add_issue(
                "warn",
                "EAGER collection fetch (N+1 risk)",
                &format!("{}#{} is a OneToMany fetched EAGER; prefer LAZY with fetch joins", r.from, r.field),
                "entity",
                &format!("entity:{}", r.from),
            );
        }
    }
    for b in &beans {
        if b.layer == "web" {
            for dep in &b.dependencies {
                if let Some(d) = bean_by_name.get(dep)
                    && d.layer == "data"
                {
                    add_issue(
                        "info",
                        "Controller bypasses service layer",
                        &format!(
                            "{} injects repository {} directly; consider a @Transactional service",
                            b.name, d.name
                        ),
                        "bean",
                        &b.id,
                    );
                }
            }
        }
    }
    let mut ep_paths: HashMap<(String, String), Vec<String>> = HashMap::new();
    let mut ep_targets: HashMap<(String, String), String> = HashMap::new();
    for ep in &endpoints {
        let key = (ep.method.clone(), ep.path.clone());
        ep_paths.entry(key.clone()).or_default().push(format!("{}.{}", ep.controller, ep.handler));
        ep_targets.entry(key).or_insert_with(|| ep.id.clone());
    }
    for ((method, path), handlers) in &ep_paths {
        if handlers.len() > 1 {
            let target = ep_targets
                .get(&(method.clone(), path.clone()))
                .cloned()
                .unwrap_or_else(|| format!("endpoint:{}:{}", method, path));
            add_issue(
                "error",
                "Duplicate endpoint path",
                &format!("{} {} is mapped by {} handlers: {}", method, path, handlers.len(), handlers.join(", ")),
                "endpoint",
                &target,
            );
        }
    }

    // ---------- description / tags / stats
    let mut description = String::new();
    for line in readme.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') || l.starts_with('-') || l.starts_with("```") {
            continue;
        }
        description = l.to_string();
        break;
    }
    if description.is_empty() {
        description = format!(
            "{framework_label} application · {database} · {}",
            std::path::Path::new(&path).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
        );
    }
    let mut tags: Vec<String> = Vec::new();
    let mut add_tag = |s: &str| {
        if !s.is_empty() && !tags.iter().any(|t| t == s) {
            tags.push(s.to_string());
        }
    };
    add_tag(&framework);
    if framework_label != framework {
        add_tag(&framework_label);
    }
    add_tag(&database);
    add_tag(&build.build_tool);
    if messages.iter().any(|m| m.kind == "Kafka") {
        add_tag("Kafka");
    }
    if messages.iter().any(|m| m.kind == "RabbitMQ") {
        add_tag("RabbitMQ");
    }
    if messages.iter().any(|m| m.kind == "JMS") {
        add_tag("JMS");
    }
    if !entities.is_empty() {
        add_tag("JPA / Hibernate");
    }
    if !endpoints.is_empty() {
        add_tag("REST API");
    }

    let stats = Stats {
        entities: entities.len() as u32,
        relations: relations.len() as u32,
        beans: beans.len() as u32,
        endpoints: endpoints.len() as u32,
        tables: tables.len() as u32,
        flows: flows.len() as u32,
        messages: messages.len() as u32,
        files: source_files.len() as u32,
        loc: total_loc,
        dependencies: build.dependencies.len() as u32,
        issues: issues.len() as u32,
        configs: configs.len() as u32,
    };

    Project {
        id,
        name,
        path,
        source,
        description,
        framework: framework_label,
        build_tool: build.build_tool,
        java_version: if build.java_version.is_empty() { "21".into() } else { build.java_version },
        packaging,
        group_id: build.group_id,
        artifact_id: build.artifact_id,
        database,
        db_url,
        server_port,
        main_class,
        run_command,
        tags,
        stats,
        entities,
        relations,
        beans,
        endpoints,
        tables,
        flows,
        messages,
        configs,
        dependencies: build.dependencies,
        issues,
        files: source_files,
    }
}

fn major_minor(v: &str) -> String {
    let parts: Vec<&str> = v.trim().split('.').collect();
    if parts.len() >= 2 { format!("{}.{}", parts[0], parts[1]) } else { v.trim().to_string() }
}

// ------------------------------------------------------------------ filesystem scanning (called from effects)

const SKIP_DIRS: &[&str] = &[
    "target",
    "build",
    "node_modules",
    ".git",
    ".idea",
    ".gradle",
    "out",
    "bin",
    "dist",
    ".mvn",
    "venv",
    "__pycache__",
];
const MAX_FILES: usize = 1200;
const MAX_FILE_BYTES: u64 = 400_000;

fn walk_dir(dir: &std::path::Path, prefix: &str, out: &mut Vec<RawFile>, depth: usize) {
    if depth > 12 || out.len() >= MAX_FILES {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        if out.len() >= MAX_FILES {
            return;
        }
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let ft = entry.file_type().ok();
        let rel = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
        if ft.map(|t| t.is_dir()).unwrap_or(false) {
            if name.starts_with('.') || SKIP_DIRS.contains(&name.as_str()) {
                continue;
            }
            walk_dir(&path, &rel, out, depth + 1);
            continue;
        }
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        let wanted = matches!(
            ext.as_str(),
            "java" | "xml" | "properties" | "yml" | "yaml" | "sql" | "gradle" | "kts" | "md" | "txt"
        ) || name == "pom.xml"
            || name == "build.gradle"
            || name == "build.gradle.kts"
            || name == "settings.gradle"
            || name == "settings.gradle.kts";
        if !wanted {
            continue;
        }
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.len() > MAX_FILE_BYTES {
            continue;
        }
        if let Ok(content) = std::fs::read_to_string(&path) {
            out.push(RawFile { path: rel, content });
        }
    }
}

/// Read a project folder into raw text files. Blocking I/O — call inside an effect's worker.
pub fn scan_directory(path: &str) -> ScanOutcome {
    let root = std::path::Path::new(path);
    let meta = match std::fs::metadata(root) {
        Ok(m) => m,
        Err(e) => {
            return ScanOutcome {
                path: path.to_string(),
                files: Vec::new(),
                error: format!("Cannot open {path}: {e}"),
            };
        }
    };
    if !meta.is_dir() {
        return ScanOutcome { path: path.to_string(), files: Vec::new(), error: format!("{path} is not a folder") };
    }
    let mut files = Vec::new();
    walk_dir(root, "", &mut files, 0);
    if files.is_empty() {
        return ScanOutcome {
            path: path.to_string(),
            files,
            error: format!("No Java, build or config files found in {path}"),
        };
    }
    ScanOutcome { path: path.to_string(), files, error: String::new() }
}

/// Deterministic project id from a folder path (FNV-1a).
pub fn id_for_path(path: &str) -> String {
    let trimmed = path.trim().trim_end_matches('/');
    let base = std::path::Path::new(trimmed)
        .file_name()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_else(|| "project".into());
    let slug: String = base.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let mut hash: u32 = 0x811c9dc5;
    for b in trimmed.as_bytes() {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(0x01000193);
    }
    format!("{}-{:06x}", slug.trim_matches('-'), hash & 0xffffff)
}

/// Build a built-in example project from its embedded files.
pub fn analyze_example(slug: &str) -> Option<Project> {
    let def = crate::examples::example(slug)?;
    let files: Vec<RawFile> =
        def.files.iter().map(|(p, c)| RawFile { path: p.to_string(), content: c.to_string() }).collect();
    let mut p = analyze_project(
        format!("example-{slug}"),
        def.title.to_string(),
        format!("examples/{slug}"),
        "builtin".into(),
        files,
    );
    if p.description.is_empty() {
        p.description = def.tagline.to_string();
    }
    Some(p)
}

pub fn all_examples() -> Vec<Project> {
    crate::examples::EXAMPLES.iter().filter_map(|e| analyze_example(e.slug)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, content: &str) -> RawFile {
        RawFile { path: path.into(), content: content.into() }
    }

    #[test]
    fn parses_spring_jpa_and_relations() {
        let files = vec![
            file(
                "pom.xml",
                r#"<project><parent><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-parent</artifactId><version>3.5.0</version></parent><artifactId>demo</artifactId><dependencies><dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-web</artifactId></dependency><dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-data-jpa</artifactId></dependency></dependencies></project>"#,
            ),
            file(
                "src/main/resources/application.properties",
                "server.port=9090\nspring.datasource.url=jdbc:postgresql://db/shop\n",
            ),
            file(
                "src/main/java/demo/Customer.java",
                r#"
package demo;
import jakarta.persistence.*;
@Entity
@Table(name = "customer")
public class Customer {
    @Id @GeneratedValue private Long id;
    @Column(name = "full_name", nullable = false, length = 80) private String fullName;
    @OneToMany(mappedBy = "customer", fetch = FetchType.LAZY) private List<Order> orders;
}
"#,
            ),
            file(
                "src/main/java/demo/Order.java",
                r#"
package demo;
import jakarta.persistence.*;
@Entity
public class Order {
    @Id private Long id;
    @ManyToOne @JoinColumn(name = "customer_id") private Customer customer;
}
"#,
            ),
            file(
                "src/main/java/demo/OrderController.java",
                r#"
package demo;
import org.springframework.web.bind.annotation.*;
@RestController
@RequestMapping("/api/orders")
public class OrderController {
    private final OrderService orderService;
    public OrderController(OrderService orderService) { this.orderService = orderService; }
    @GetMapping("/{id}")
    public Order get(@PathVariable Long id) { return orderService.find(id); }
    @PostMapping
    public Order create(@RequestBody Order o) { return orderService.create(o); }
}
"#,
            ),
            file(
                "src/main/java/demo/OrderService.java",
                r#"
package demo;
import org.springframework.stereotype.Service;
import org.springframework.kafka.core.KafkaTemplate;
@Service
public class OrderService {
    private final OrderRepository orderRepository;
    private final KafkaTemplate<String, Object> kafkaTemplate;
    public OrderService(OrderRepository r, KafkaTemplate<String, Object> k) { orderRepository = r; kafkaTemplate = k; }
    public Order create(Order o) { Order s = orderRepository.save(o); kafkaTemplate.send("orders.created", s); return s; }
}
"#,
            ),
            file(
                "src/main/java/demo/OrderRepository.java",
                r#"
package demo;
import org.springframework.data.jpa.repository.JpaRepository;
public interface OrderRepository extends JpaRepository<Order, Long> { }
"#,
            ),
            file(
                "src/main/java/demo/OrderListener.java",
                r#"
package demo;
import org.springframework.kafka.annotation.KafkaListener;
import org.springframework.stereotype.Component;
@Component
public class OrderListener {
    private final OrderService orderService;
    public OrderListener(OrderService s) { orderService = s; }
    @KafkaListener(topics = "orders.paid", groupId = "orders")
    public void onPaid(String payload) { }
}
"#,
            ),
        ];
        let p = analyze_project("t".into(), "Demo".into(), "/tmp/demo".into(), "disk".into(), files);
        assert_eq!(p.framework, "Spring Boot 3.5");
        assert_eq!(p.database, "PostgreSQL");
        assert_eq!(p.server_port, "9090");
        assert_eq!(p.entities.len(), 2);
        assert_eq!(p.relations.len(), 2);
        assert!(
            p.relations.iter().any(|r| r.kind == "ManyToOne" && r.to == "Customer" && r.join_column == "customer_id")
        );
        assert!(p.tables.iter().any(|t| t.name == "customer" && t.columns.iter().any(|c| c.name == "full_name")));
        let order_table = p.tables.iter().find(|t| t.name == "order").unwrap();
        assert!(order_table.columns.iter().any(|c| c.fk == "customer"));
        assert_eq!(p.endpoints.len(), 2);
        assert!(p.endpoints.iter().any(|e| e.method == "GET" && e.path == "/api/orders/{id}"));
        assert!(p.beans.iter().any(|b| b.name == "OrderRepository" && b.entity == "Order"));
        assert!(
            p.messages.iter().any(|m| m.kind == "Kafka" && m.direction == "produce" && m.channel == "orders.created")
        );
        assert!(p.messages.iter().any(|m| m.kind == "Kafka" && m.direction == "consume" && m.channel == "orders.paid"));
        let flow = p.flows.iter().find(|f| f.name == "POST /api/orders").expect("flow for POST endpoint");
        let labels: Vec<&str> = flow.steps.iter().map(|s| s.label.as_str()).collect();
        assert!(labels.iter().any(|l| l.contains("OrderService.create")));
        assert!(labels.iter().any(|l| l.contains("OrderRepository.save")));
        assert!(labels.iter().any(|l| l.starts_with("DB ·")));
        assert!(labels.iter().any(|l| l.contains("Kafka")));
    }

    #[test]
    fn parses_jakarta_ee_jaxrs_jms() {
        let files = vec![
            file(
                "pom.xml",
                r#"<project><artifactId>claims</artifactId><packaging>war</packaging><dependencies><dependency><groupId>jakarta.platform</groupId><artifactId>jakarta.jakartaee-api</artifactId><version>11.0.0</version><scope>provided</scope></dependency></dependencies></project>"#,
            ),
            file(
                "src/main/java/a/Claim.java",
                "package a; import jakarta.persistence.*; @Entity public class Claim { @Id private Long id; }",
            ),
            file(
                "src/main/java/a/ClaimResource.java",
                r#"
package a;
import jakarta.ws.rs.*;
@Path("/claims")
public class ClaimResource {
    @Inject private ClaimService service;
    @GET @Path("/{id}")
    public Claim get(@PathParam("id") Long id) { return service.find(id); }
}
"#,
            ),
            file(
                "src/main/java/a/ClaimService.java",
                "package a; import jakarta.ejb.Stateless; @Stateless public class ClaimService { @Inject private ClaimRepository repo; public Claim find(Long id) { return repo.findById(id); } }",
            ),
            file(
                "src/main/java/a/ClaimRepository.java",
                "package a; import jakarta.ejb.Stateless; @Stateless public class ClaimRepository { public Claim findById(Long id) { return em.find(Claim.class, id); } }",
            ),
            file(
                "src/main/java/a/ClaimListener.java",
                r#"
package a;
import jakarta.ejb.*;
import jakarta.jms.*;
@MessageDriven(activationConfig = { @ActivationConfigProperty(propertyName = "destinationLookup", propertyValue = "java:/jms/queue/claims") })
public class ClaimListener implements MessageListener { public void onMessage(Message m) { } }
"#,
            ),
        ];
        let p = analyze_project("c".into(), "Claims".into(), "/tmp/claims".into(), "disk".into(), files);
        assert_eq!(p.framework, "Jakarta EE 11");
        assert!(p.beans.iter().any(|b| b.name == "ClaimResource" && b.stereotype == "JAX-RS Resource"));
        assert!(p.endpoints.iter().any(|e| e.method == "GET" && e.path == "/claims/{id}"));
        assert!(
            p.messages
                .iter()
                .any(|m| m.kind == "JMS" && m.channel == "java:/jms/queue/claims" && m.direction == "consume")
        );
        assert!(p.beans.iter().any(|b| b.name == "ClaimRepository" && b.layer == "data" && b.entity == "Claim"));
    }

    #[test]
    fn all_seven_examples_analyze_richly() {
        let projects = all_examples();
        assert_eq!(projects.len(), 7, "seven enterprise examples");
        for p in &projects {
            assert!(p.stats.entities >= 4, "{} entities: {}", p.name, p.stats.entities);
            assert!(p.stats.relations >= 4, "{} relations: {}", p.name, p.stats.relations);
            assert!(p.stats.endpoints >= 3, "{} endpoints: {}", p.name, p.stats.endpoints);
            assert!(p.stats.beans >= 6, "{} beans: {}", p.name, p.stats.beans);
            assert!(p.stats.flows >= p.stats.endpoints, "{} flows: {}", p.name, p.stats.flows);
            assert!(p.stats.tables >= 4, "{} tables: {}", p.name, p.stats.tables);
            assert!(!p.database.is_empty(), "{} database", p.name);
            assert!(!p.tags.is_empty());
            assert!(p.stats.messages >= 2, "{} messaging: {}", p.name, p.stats.messages);
        }
        let spring = projects.iter().filter(|p| p.framework.starts_with("Spring Boot")).count();
        let jakarta = projects.iter().filter(|p| p.framework.starts_with("Jakarta EE")).count();
        assert_eq!(spring, 6);
        assert_eq!(jakarta, 1);
        let oms = projects.iter().find(|p| p.name.contains("Retail")).unwrap();
        assert!(oms.messages.iter().any(|m| m.kind == "RabbitMQ"));
        assert!(oms.build_tool == "Gradle");
        let insurance = projects.iter().find(|p| p.name.contains("Insurance")).unwrap();
        assert!(insurance.messages.iter().any(|m| m.kind == "JMS"));
        let trading = projects.iter().find(|p| p.name.contains("Trading")).unwrap();
        assert_eq!(trading.database, "Oracle");
    }

    #[test]
    fn duplicate_endpoint_issue_targets_a_real_endpoint() {
        let files = vec![
            file(
                "pom.xml",
                r#"<project><artifactId>dup</artifactId><dependencies><dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-web</artifactId></dependency></dependencies></project>"#,
            ),
            file(
                "src/main/java/demo/A.java",
                "package demo;\nimport org.springframework.web.bind.annotation.*;\n@RestController\n@RequestMapping(\"/api\")\npublic class A {\n    @GetMapping(\"/x\")\n    public String one() { return \"1\"; }\n}\n",
            ),
            file(
                "src/main/java/demo/B.java",
                "package demo;\nimport org.springframework.web.bind.annotation.*;\n@RestController\n@RequestMapping(\"/api\")\npublic class B {\n    @GetMapping(\"/x\")\n    public String two() { return \"2\"; }\n}\n",
            ),
        ];
        let p = analyze_project("d".into(), "Dup".into(), "/tmp/dup".into(), "disk".into(), files);
        assert_eq!(p.endpoints.len(), 2);
        let issue = p.issues.iter().find(|i| i.title == "Duplicate endpoint path").expect("duplicate issue");
        assert_eq!(issue.target_kind, "endpoint");
        assert!(
            p.endpoints.iter().any(|e| e.id == issue.target_id),
            "issue target {} should be a full endpoint id",
            issue.target_id
        );
    }

    #[test]
    fn skips_static_and_transient_entity_fields() {
        let files = vec![
            file(
                "pom.xml",
                r#"<project><artifactId>demo</artifactId><dependencies><dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-data-jpa</artifactId></dependency></dependencies></project>"#,
            ),
            file(
                "src/main/java/demo/Account.java",
                r#"
package demo;
import jakarta.persistence.*;
@Entity
@Table(name = "accounts")
public class Account {
    private static final long serialVersionUID = 1L;
    public static final String TABLE = "accounts";
    @Id @GeneratedValue private Long id;
    private transient String cachedLabel;
    @Transient private String ignoredToo;
    @Column(nullable = false) private String owner;
    static long instanceCount = 0;
}
"#,
            ),
        ];
        let p = analyze_project("s".into(), "Static".into(), "/tmp/static".into(), "disk".into(), files);
        let entity = p.entities.iter().find(|e| e.name == "Account").expect("entity");
        let names: Vec<&str> = entity.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["id", "owner"], "only persistent fields: {:?}", names);
        let table = p.tables.iter().find(|t| t.name == "accounts").expect("table");
        let cols: Vec<&str> = table.columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(cols, vec!["id", "owner"], "table columns: {:?}", cols);
    }

    #[test]
    fn sql_schema_merges_fk() {
        let tables = parse_sql_schema(
            "CREATE TABLE a (id BIGINT PRIMARY KEY, b_id BIGINT NOT NULL REFERENCES b(id), name VARCHAR(10));",
        );
        assert_eq!(tables.len(), 1);
        assert_eq!(tables[0].name, "a");
        assert!(tables[0].columns.iter().any(|c| c.name == "id" && c.pk));
        assert!(tables[0].columns.iter().any(|c| c.name == "b_id" && c.fk == "b"));
    }
}
