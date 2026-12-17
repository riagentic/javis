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
    if q == b'"' && i + 2 < b.len() && b[i + 1] == b'"' && b[i + 2] == b'"' {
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
    let varargs = t.ends_with("...");
    let t = t.trim_end_matches("...").trim();
    let t = t.split('<').next().unwrap_or(t).trim();
    let t = t.trim_end_matches("[]").trim();
    let t = t.rsplit('.').next().unwrap_or(t);
    if varargs { format!("{t}...") } else { t.to_string() }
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
        let v = v.trim();
        if v.starts_with('{') {
            quoted_strings(v)
        } else if v.is_empty() {
            Vec::new()
        } else {
            vec![unquote(v)]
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

/// Whether `b[i] == b'@'` starts an annotation type declaration (`@interface Foo`).
fn at_annotation_type_decl(b: &[u8], i: usize) -> bool {
    if i >= b.len() || b[i] != b'@' {
        return false;
    }
    let j = skip_ws(b, i + 1);
    let (word, _) = read_ident(b, j);
    word == "interface"
}

fn parse_annotations(b: &[u8], mut i: usize) -> (Vec<Ann>, usize) {
    let mut out = Vec::new();
    loop {
        i = skip_ws(b, i);
        if i >= b.len() || b[i] != b'@' || at_annotation_type_decl(b, i) {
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
    line: u32,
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
        let ch = raw[i..].chars().next()?;
        cleaned.push(ch);
        i += ch.len_utf8();
    }
    let cleaned = strip_leading_modifiers(cleaned.trim()).trim().to_string();
    if cleaned.is_empty() {
        return None;
    }
    if let Some(dots) = cleaned.rfind("...") {
        let before = cleaned[..dots].trim();
        let after = cleaned[dots + 3..].trim();
        if before.is_empty() || after.is_empty() {
            return None;
        }
        return Some((format!("{before}..."), after.trim_end_matches("[]").to_string()));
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
    // drop leading generic method type parameters `<T extends Comparable<T>>`
    let before = if before.starts_with('<') {
        if let Some(gt) = find_matching(before.as_bytes(), 0, b'<', b'>') {
            before[gt + 1..].trim().to_string()
        } else {
            before
        }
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

fn parse_fields(decl: &[u8], anns: &[Ann], static_field: bool, transient_field: bool, line: u32) -> Vec<PField> {
    let text = String::from_utf8_lossy(decl).into_owned();
    let text = strip_leading_modifiers(text.trim()).trim().to_string();
    if text.is_empty() || text.contains(" class ") || text.starts_with("class ") {
        return Vec::new();
    }
    // Split declarators first so `String a = "x", b = "y";` keeps every field.
    let parts = split_top(&text, ',');
    let mut out = Vec::new();
    let Some(first) = parts.first() else { return out };
    let first = first.trim();
    let ft = match find_top_eq_str(first) {
        Some(eq) => first[..eq].trim(),
        None => first,
    };
    let Some(last_space) = ft.rfind(|c: char| c.is_whitespace()) else { return out };
    let name = ft[last_space + 1..].trim().trim_end_matches("[]").to_string();
    let ty = ft[..last_space].trim().to_string();
    if name.is_empty() || ty.is_empty() || name.contains('(') {
        return out;
    }
    out.push(PField { name, ty: ty.clone(), line, anns: anns.to_vec(), static_field, transient_field });
    for extra in parts.iter().skip(1) {
        let extra = extra.trim();
        let head = match find_top_eq_str(extra) {
            Some(eq) => extra[..eq].trim(),
            None => extra,
        };
        let n = head.trim_end_matches("[]").trim();
        if !n.is_empty() && !n.contains('(') && !n.chars().any(char::is_whitespace) {
            out.push(PField {
                name: n.to_string(),
                ty: ty.clone(),
                line,
                anns: anns.to_vec(),
                static_field,
                transient_field,
            });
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
                if let Some(m) = parse_method(decl, &anns, &inner_body, base_offset + start, src) {
                    methods.push(m);
                }
            }
            i = close + 1;
        } else {
            if find_top_char(decl, b'(').is_some() && find_top_eq_str(&String::from_utf8_lossy(decl)).is_none() {
                if let Some(m) = parse_method(decl, &anns, "", base_offset + start, src) {
                    methods.push(m);
                }
            } else {
                fields.extend(parse_fields(
                    decl,
                    &anns,
                    static_field,
                    transient_field,
                    line_of(src, base_offset + start),
                ));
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
            if at_annotation_type_decl(b, i) {
                // Skip the annotation type declaration (header and body) so its members are not
                // parsed as top-level tokens and later classes in the file stay reachable.
                let kw_end = skip_ws(b, i + 1);
                let (_, kwi) = read_ident(b, kw_end);
                let after_kw = skip_ws(b, kwi);
                let (name, ni) = read_ident(b, after_kw);
                let mut h = ni;
                let mut open = None;
                while h < b.len() {
                    if b[h] == b'{' {
                        open = Some(h);
                        break;
                    }
                    if b[h] == b';' {
                        break;
                    }
                    h += 1;
                }
                pending.clear();
                if let Some(o) = open
                    && let Some(close) = find_matching(b, o, b'{', b'}')
                {
                    i = close + 1;
                } else if name.is_empty() {
                    i = (i + 1).min(b.len());
                } else {
                    i = ni;
                }
                continue;
            }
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
        || a.contains("javaee")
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

fn strip_xml_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 4..];
        if let Some(end) = after.find("-->") {
            rest = &after[end + 3..];
        } else {
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

fn strip_xml_block(content: &str, tag: &str) -> String {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut out = String::with_capacity(content.len());
    let mut rest = content;
    while let Some(start) = rest.find(&open) {
        out.push_str(&rest[..start]);
        let after = &rest[start + open.len()..];
        if let Some(end) = after.find(&close) {
            rest = &after[end + close.len()..];
        } else {
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

fn parse_pom(content: &str) -> BuildInfo {
    let cleaned = strip_xml_comments(content);
    let content = cleaned.as_str();
    let mut info = BuildInfo { build_tool: "Maven".into(), ..Default::default() };
    let parent_block =
        content.find("<parent>").and_then(|s| content[s..].find("</parent>").map(|e| &content[s..s + e]));
    let parent_group = parent_block.map(|p| xml_tag(p, "groupId")).unwrap_or_default();
    let mut own = strip_xml_block(content, "parent");
    for nested in [
        "dependencies",
        "dependencyManagement",
        "build",
        "profiles",
        "reporting",
        "distributionManagement",
        "properties",
        "repositories",
        "pluginRepositories",
        "scm",
        "licenses",
        "developers",
        "contributors",
        "organization",
        "modules",
    ] {
        own = strip_xml_block(&own, nested);
    }
    let own_group = xml_tag(&own, "groupId");
    info.group_id = if own_group.is_empty() { parent_group } else { own_group };
    info.artifact_id = xml_tag(&own, "artifactId");
    let pkg = xml_tag(&own, "packaging");
    info.packaging = if pkg.is_empty() { "jar".into() } else { pkg };
    info.java_version = {
        let mut v = xml_tag(content, "java.version");
        for key in ["maven.compiler.release", "maven.compiler.source", "maven.compiler.target"] {
            if v.is_empty() {
                v = xml_tag(content, key);
            }
        }
        v
    };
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
        if (info.framework.is_empty() || info.framework_version.is_empty())
            && (g.contains("springframework.boot") || g.contains("spring-boot"))
            && !v.is_empty()
        {
            info.framework = "Spring Boot".into();
            info.framework_version = v.clone();
        }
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

fn normalize_java_version(raw: &str) -> String {
    let t = raw.trim().trim_start_matches(['\'', '"']).trim();
    for prefix in ["1.", "1_"] {
        if let Some(rest) = t.strip_prefix(prefix) {
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !digits.is_empty() {
                return digits;
            }
        }
    }
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    digits.trim_end_matches('.').to_string()
}

/// Quoted value after a Groovy/Kotlin map key like `group: 'com.acme'` or `group = "com.acme"`.
fn gradle_quoted_after(line: &str, key: &str) -> String {
    let b = line.as_bytes();
    let kb = key.as_bytes();
    let mut i = 0usize;
    while i + kb.len() <= b.len() {
        if &b[i..i + kb.len()] == kb
            && (i == 0 || !is_ident(b[i - 1]))
            && (i + kb.len() >= b.len() || !is_ident(b[i + kb.len()]))
        {
            let mut j = i + kb.len();
            while j < b.len() && (b[j] as char).is_ascii_whitespace() {
                j += 1;
            }
            if j < b.len() && (b[j] == b':' || b[j] == b'=') {
                j += 1;
                while j < b.len() && (b[j] as char).is_ascii_whitespace() {
                    j += 1;
                }
                if j < b.len() && (b[j] == b'"' || b[j] == b'\'') {
                    let q = b[j] as char;
                    let start = j + 1;
                    if let Some(end) = line[start..].find(q) {
                        return line[start..start + end].to_string();
                    }
                }
            }
        }
        i += 1;
    }
    String::new()
}

fn parse_gradle(content: &str) -> BuildInfo {
    let cleaned = strip_comments(content);
    let mut info = BuildInfo { build_tool: "Gradle".into(), packaging: "jar".into(), ..Default::default() };
    for line in cleaned.lines() {
        let t = line.trim();
        if t.contains("org.springframework.boot") && t.contains("version") {
            info.framework = "Spring Boot".into();
            if let Some(vpos) = t.find("version") {
                let after = &t[vpos + "version".len()..];
                if let Some(qpos) = after.find(['\'', '"']) {
                    let q = after.as_bytes()[qpos] as char;
                    if let Some(end) = after[qpos + 1..].find(q) {
                        info.framework_version = after[qpos + 1..qpos + 1 + end].to_string();
                    }
                }
            }
        }
        if t.contains("languageVersion") || t.contains("sourceCompatibility") || t.contains("targetCompatibility") {
            let rhs = if let Some(pos) = t.find("of(") {
                &t[pos + 3..]
            } else if let Some(pos) = t.find("VERSION_") {
                &t[pos + "VERSION_".len()..]
            } else if let Some(pos) = t.find('=') {
                &t[pos + 1..]
            } else {
                ""
            };
            let digits = normalize_java_version(rhs);
            if !digits.is_empty() {
                info.java_version = digits;
            }
        }
        if t.contains("group") && t.contains("name") {
            let g = gradle_quoted_after(t, "group");
            let a = gradle_quoted_after(t, "name");
            if !g.is_empty() && !a.is_empty() {
                let v = gradle_quoted_after(t, "version");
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
                continue;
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
    if k.contains("datasource")
        || k.contains("jdbc")
        || k.contains("jta-data-source")
        || k.contains("jndi")
        || k.contains("connection.url")
    {
        "datasource".into()
    } else if k.contains("kafka") || k.contains("rabbit") || k.contains("amqp") || k.contains("jms") {
        "messaging".into()
    } else if k.contains("jpa") || k.contains("hibernate") || k.contains("persistence") || k.contains("ddl-auto") {
        "jpa".into()
    } else if k.contains("server.") || k.contains("http.port") || k.contains("management") {
        "server".into()
    } else if k.contains("security") || k.contains("password") || k.contains("secret") {
        "security".into()
    } else {
        "other".into()
    }
}

fn push_config(out: &mut Vec<ConfigItem>, file: &str, key: &str, value: &str, line: u32) {
    if key.is_empty() {
        return;
    }
    let val = value.trim().trim_matches('"').trim_matches('\'').to_string();
    out.push(ConfigItem {
        id: format!("{file}:{key}"),
        key: key.to_string(),
        value: val,
        file: file.to_string(),
        line,
        category: config_category(key),
    });
}

/// Byte spans `(key_end, value_start)` of a `.properties` line (no leading whitespace):
/// the key ends at the first unescaped `=`, `:` or whitespace; an optional separator and
/// surrounding whitespace are skipped to find the value. A key-only line yields `(len, len)`.
pub(crate) fn properties_split(line: &str) -> Option<(usize, usize)> {
    let b = line.as_bytes();
    let mut i = 0usize;
    let mut key_end = None;
    while i < b.len() {
        let c = b[i];
        if c == b'\\' {
            i = (i + 2).min(b.len());
            continue;
        }
        if c == b'=' || c == b':' || c.is_ascii_whitespace() {
            key_end = Some(i);
            break;
        }
        i += 1;
    }
    let key_end = key_end.unwrap_or(b.len());
    if line[..key_end].trim().is_empty() {
        return None;
    }
    let mut j = key_end;
    while j < b.len() && b[j].is_ascii_whitespace() {
        j += 1;
    }
    if j < b.len() && (b[j] == b'=' || b[j] == b':') {
        j += 1;
    }
    while j < b.len() && b[j].is_ascii_whitespace() {
        j += 1;
    }
    Some((key_end, j))
}

fn parse_properties(file: &str, content: &str, out: &mut Vec<ConfigItem>) {
    for (i, line) in content.lines().enumerate() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with('!') {
            continue;
        }
        if let Some((ke, vs)) = properties_split(t) {
            let k = t[..ke].trim();
            let v = t[vs..].trim();
            push_config(out, file, k, v, i as u32 + 1);
        }
    }
}

/// Byte offset of a YAML mapping colon (end of line or followed by whitespace), outside quotes.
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

/// Trim a trailing YAML `# comment` that is outside quotes.
fn strip_yaml_comment(s: &str) -> &str {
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
            return s[..i].trim_end();
        }
        i += 1;
    }
    s.trim_end()
}

fn parse_yaml(file: &str, content: &str, out: &mut Vec<ConfigItem>) {
    let mut stack: Vec<(usize, String)> = Vec::new();
    for (line_idx, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "---" || trimmed.starts_with('-') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let Some(colon) = yaml_mapping_colon(trimmed) else { continue };
        let key = trimmed[..colon].trim().trim_matches('"').trim_matches('\'');
        let value = strip_yaml_comment(trimmed[colon + 1..].trim());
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
            push_config(out, file, &full, value, line_idx as u32 + 1);
        }
    }
}

fn xml_attr_value(tag: &str, attr: &str) -> Option<String> {
    let b = tag.as_bytes();
    let ab = attr.as_bytes();
    let name_char = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b':' | b'.');
    let mut i = 0usize;
    while i + ab.len() <= b.len() {
        let after = i + ab.len();
        if &b[i..after] == ab && (i == 0 || !name_char(b[i - 1])) && (after == b.len() || !name_char(b[after])) {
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
                        return Some(tag[start..start + end].to_string());
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// Replace XML comments with spaces preserving byte offsets and newlines.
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

/// Offset of the `>` closing the XML tag starting at `start`, skipping quoted values.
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

fn parse_persistence_xml(file: &str, content: &str, out: &mut Vec<ConfigItem>) {
    let cleaned = xml_comments_spaced(content);
    let raw = content;
    let content = cleaned.as_str();
    // <property name="..." value="..."/> (attributes may be in either order, spaced or single-quoted)
    let mut search = 0usize;
    while let Some(rel) = content[search..].find("<property") {
        let start = search + rel;
        let Some(gt_rel) = xml_tag_end(content, start) else { break };
        let tag = &content[start + 9..start + gt_rel];
        search = start + gt_rel + 1;
        let name = xml_attr_value(tag, "name").unwrap_or_default();
        let value = xml_attr_value(tag, "value").unwrap_or_default();
        if !name.is_empty() {
            push_config(out, file, &name, &value, line_of(raw, start));
        }
    }
    if let Some(s) = content.find("<jta-data-source>") {
        let from = s + "<jta-data-source>".len();
        if let Some(e) = content[from..].find("</jta-data-source>") {
            push_config(out, file, "jakarta.persistence.jta-data-source", &content[from..from + e], line_of(raw, s));
        }
    }
}

pub(crate) fn detect_database(configs: &[ConfigItem]) -> (String, String) {
    let mut url = String::new();
    let mut jndi = String::new();
    let mut dialect = String::new();
    let mut url_label: Option<String> = None;
    let mut jndi_label: Option<String> = None;
    let mut dialect_label: Option<String> = None;
    let mut other_label: Option<String> = None;
    let mut other_value = String::new();
    for c in configs {
        let k = c.key.to_ascii_lowercase();
        let v = c.value.to_ascii_lowercase();
        let label = db_label(&v);
        if c.category == "datasource" && k.contains("url") {
            if url.is_empty() {
                url = c.value.clone();
            }
            if url_label.is_none() {
                url_label = label.clone();
            }
        } else if c.category == "datasource" && k.contains("jndi") {
            if jndi.is_empty() {
                jndi = c.value.clone();
            }
            if jndi_label.is_none() {
                jndi_label = label.clone();
            }
        } else if (c.category == "datasource" && (k.contains("dialect") || k.contains("database-platform")))
            || k.contains("hibernate.dialect")
        {
            if dialect.is_empty() {
                dialect = c.value.clone();
            }
            if dialect_label.is_none() {
                dialect_label = label.clone();
            }
        }
        if label.is_some() && other_label.is_none() {
            other_label = label;
            other_value = c.value.clone();
        }
    }
    let label = url_label.or(jndi_label).or(dialect_label).or(other_label).unwrap_or_default();
    let chosen = if !url.is_empty() {
        url
    } else if !jndi.is_empty() {
        jndi
    } else if !dialect.is_empty() {
        dialect
    } else {
        other_value
    };
    (label, chosen)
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

/// Replace SQL comments with spaces, preserving byte positions and newlines so keyword offsets stay valid.
fn strip_sql_comments(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'\'' {
            i = skip_literal(b, i);
            continue;
        }
        if b[i] == b'"' || b[i] == b'`' || b[i] == b'[' {
            let close = if b[i] == b'[' { b']' } else { b[i] };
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
            continue;
        }
        if b[i] == b'-' && i + 1 < b.len() && b[i + 1] == b'-' {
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

/// End offset of the `table` keyword of `CREATE [GLOBAL|LOCAL] [TEMPORARY|TEMP] TABLE`,
/// with arbitrary whitespace between keywords and outside SQL string literals.
fn find_sql_create_table(lower: &str, mut i: usize) -> Option<usize> {
    let b = lower.as_bytes();
    let word_at = |pos: usize, w: &str| -> bool {
        let wb = w.as_bytes();
        pos + wb.len() <= b.len()
            && &b[pos..pos + wb.len()] == wb
            && (pos == 0 || !is_ident(b[pos - 1]))
            && (pos + wb.len() >= b.len() || !is_ident(b[pos + wb.len()]))
    };
    while i < b.len() {
        if b[i] == b'\'' {
            i = skip_literal(b, i);
            continue;
        }
        if b[i] == b'"' || b[i] == b'`' || b[i] == b'[' {
            let close = if b[i] == b'[' { b']' } else { b[i] };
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
            continue;
        }
        if word_at(i, "create") {
            let mut j = i + "create".len();
            loop {
                while j < b.len() && (b[j] as char).is_ascii_whitespace() {
                    j += 1;
                }
                let mut matched = false;
                for kw in ["global", "local", "temporary", "temp"] {
                    if word_at(j, kw) {
                        j += kw.len();
                        matched = true;
                        break;
                    }
                }
                if !matched {
                    break;
                }
            }
            if word_at(j, "table") {
                return Some(j + "table".len());
            }
        }
        let ch = lower[i..].chars().next()?;
        i += ch.len_utf8();
    }
    None
}

/// ASCII-lowercase SQL text with comments already stripped and string literal bytes replaced
/// by spaces, preserving byte offsets so slices can be taken from the original text.
fn sql_code_lower(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'\'' {
            out[i] = b' ';
            i += 1;
            while i < b.len() {
                if b[i] == b'\\' {
                    out[i] = b' ';
                    if i + 1 < b.len() {
                        out[i + 1] = b' ';
                    }
                    i += 2;
                    continue;
                }
                let ch = b[i];
                out[i] = b' ';
                i += 1;
                if ch == b'\'' {
                    if i < b.len() && b[i] == b'\'' {
                        out[i] = b' ';
                        i += 1;
                        continue;
                    }
                    break;
                }
            }
            continue;
        }
        if b[i] == b'"' || b[i] == b'`' || b[i] == b'[' {
            let close = if b[i] == b'[' { b']' } else { b[i] };
            out[i] = b' ';
            i += 1;
            while i < b.len() {
                let ch = b[i];
                if ch != b'\n' {
                    out[i] = b' ';
                }
                i += 1;
                if ch == close {
                    if close != b']' && i < b.len() && b[i] == close {
                        if b[i] != b'\n' {
                            out[i] = b' ';
                        }
                        i += 1;
                        continue;
                    }
                    break;
                }
            }
            continue;
        }
        if b[i].is_ascii_uppercase() {
            out[i] = b[i].to_ascii_lowercase();
        }
        i += 1;
    }
    String::from_utf8(out).unwrap_or_default()
}

/// Leaf identifier of a possibly schema-qualified / quoted SQL name.
fn sql_ident_leaf(raw: &str) -> String {
    let t = raw.trim().trim_end_matches(';').trim();
    let leaf = t.rsplit('.').next().unwrap_or(t).trim();
    leaf.trim_matches(|c| c == '"' || c == '`' || c == '[' || c == ']').to_string()
}

/// First SQL name token at the start of `s` (ignoring leading whitespace), quote-aware.
fn sql_lead_name(s: &str) -> &str {
    let t = s.trim_start();
    let b = t.as_bytes();
    if b.is_empty() {
        return "";
    }
    if b[0] == b'"' || b[0] == b'`' || b[0] == b'[' {
        let close = if b[0] == b'[' { b']' } else { b[0] };
        let mut j = 1usize;
        while j < b.len() {
            if b[j] == close {
                if close != b']' && j + 1 < b.len() && b[j + 1] == close {
                    j += 2;
                    continue;
                }
                return &t[..j + 1];
            }
            j += 1;
        }
        return t;
    }
    let end = b.iter().position(|c| c.is_ascii_whitespace() || *c == b'(').unwrap_or(b.len());
    &t[..end]
}

fn sql_keyword_spans(s: &str) -> Vec<(usize, usize, String)> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        if is_ident(b[i]) {
            let start = i;
            while i < b.len() && is_ident(b[i]) {
                i += 1;
            }
            out.push((start, i, s[start..i].to_ascii_lowercase()));
        } else {
            i += 1;
        }
    }
    out
}

fn find_sql_phrase(s: &str, phrase: &str) -> Option<usize> {
    let words: Vec<String> = phrase.split_whitespace().map(|w| w.to_ascii_lowercase()).collect();
    if words.is_empty() {
        return None;
    }
    let spans = sql_keyword_spans(s);
    if spans.len() < words.len() {
        return None;
    }
    for w in spans.windows(words.len()) {
        if w.iter().zip(words.iter()).all(|((_, _, got), want)| got == want) {
            return Some(w[0].0);
        }
    }
    None
}

/// Whether `next` continues a multi-word SQL type that starts with `words`.
fn sql_type_word_continues(words: &[String], next: &str) -> bool {
    if words.is_empty() {
        return true;
    }
    let first = words[0].as_str();
    match (words.len(), first) {
        (1, "double") => next == "precision",
        (2, "double") if words[1] == "precision" => matches!(next, "unsigned" | "signed"),
        (1, "character") => matches!(next, "varying" | "large"),
        (2, "character") if words[1] == "large" => next == "object",
        (1, "char") | (1, "bit") | (1, "binary") => next == "varying" || (first == "binary" && next == "large"),
        (2, "binary") if words[1] == "large" => next == "object",
        (1, "national") => matches!(next, "character" | "char" | "varchar"),
        (2, "national") if matches!(words[1].as_str(), "character" | "char") => {
            matches!(next, "varying" | "large")
        }
        (3, "national") if words[2] == "large" => next == "object",
        (1, "long") => matches!(next, "varchar" | "varbinary"),
        (1, "timestamp") | (1, "time") => matches!(next, "with" | "without"),
        (2, "timestamp") | (2, "time") if matches!(words[1].as_str(), "with" | "without") => next == "time",
        (3, "timestamp") | (3, "time") if words[2] == "time" => next == "zone",
        (1, "interval") => matches!(next, "year" | "month" | "day" | "hour" | "minute" | "second"),
        (_, "interval") if words.len() < 4 => {
            matches!(next, "year" | "month" | "day" | "hour" | "minute" | "second" | "to")
        }
        (
            1,
            "int" | "integer" | "bigint" | "smallint" | "tinyint" | "mediumint" | "decimal" | "numeric" | "float"
            | "real",
        ) => matches!(next, "unsigned" | "signed" | "zerofill"),
        _ => false,
    }
}

fn sql_column_type_after(rest: &str) -> String {
    let b = rest.as_bytes();
    let mut i = 0usize;
    let mut end = 0usize;
    let mut words: Vec<String> = Vec::new();
    while i < b.len() {
        let ch = b[i];
        if ch.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if ch == b'(' {
            let mut depth = 0i32;
            while i < b.len() {
                if b[i] == b'(' {
                    depth += 1;
                } else if b[i] == b')' {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                i += 1;
            }
            end = i;
            continue;
        }
        if !(ch.is_ascii_alphanumeric() || ch == b'_') {
            break;
        }
        let start = i;
        while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
            i += 1;
        }
        let word = rest[start..i].to_ascii_lowercase();
        if !sql_type_word_continues(&words, &word) {
            break;
        }
        words.push(word);
        end = i;
    }
    rest[..end].trim().to_string()
}

fn parse_sql_schema(content: &str) -> Vec<Table> {
    let src = strip_sql_comments(content);
    let lower = src.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut search_from = 0usize;
    while let Some(after) = find_sql_create_table(&lower, search_from) {
        let rest = &src[after..];
        let close = match rest.find('(') {
            Some(c) => c,
            None => break,
        };
        let name = sql_ident_leaf(rest[..close].split_whitespace().last().unwrap_or(""));
        let Some(close_paren_rel) = find_matching(rest.as_bytes(), close, b'(', b')') else { break };
        let body = &rest[close + 1..close_paren_rel];
        let mut cols: Vec<TableColumn> = Vec::new();
        let mut table_pk: Vec<String> = Vec::new();
        let mut table_unique: Vec<String> = Vec::new();
        let mut fks: Vec<(String, String)> = Vec::new();
        for part in split_top(body, ',') {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            let pl = sql_code_lower(p);
            let mut body_p = p;
            let mut constraint_owned: Option<String> = None;
            // Named table constraints (`CONSTRAINT name ...`) behave like their bare forms.
            if let Some(after) = pl.strip_prefix("constraint")
                && after.chars().next().is_some_and(char::is_whitespace)
                && let Some(raw_after) = body_p.trim_start().get("constraint".len()..)
            {
                let name_rest = raw_after.trim_start();
                let rb = name_rest.as_bytes();
                let name_end = if !rb.is_empty() && (rb[0] == b'"' || rb[0] == b'`' || rb[0] == b'[') {
                    let close = if rb[0] == b'[' { b']' } else { rb[0] };
                    let mut j = 1usize;
                    while j < rb.len() {
                        if rb[j] == close {
                            if close != b']' && j + 1 < rb.len() && rb[j + 1] == close {
                                j += 2;
                                continue;
                            }
                            j += 1;
                            break;
                        }
                        j += 1;
                    }
                    j
                } else {
                    name_rest.find(char::is_whitespace).unwrap_or(name_rest.len())
                };
                body_p = name_rest[name_end..].trim_start();
                constraint_owned = Some(sql_code_lower(body_p));
            }
            let code = constraint_owned.as_deref().unwrap_or(pl.as_str());
            let first_word = code.split_whitespace().next().unwrap_or("");
            if first_word == "primary" && find_sql_phrase(code, "primary key").is_some() {
                if let Some(o) = body_p.find('(')
                    && let Some(c) = find_matching(body_p.as_bytes(), o, b'(', b')')
                {
                    for col in split_top(&body_p[o + 1..c], ',') {
                        table_pk.push(sql_ident_leaf(&col));
                    }
                }
                continue;
            }
            if first_word == "foreign" && find_sql_phrase(code, "foreign key").is_some() {
                if let (Some(o), Some(r)) = (body_p.find('('), find_sql_phrase(code, "references"))
                    && let Some(c) = find_matching(body_p.as_bytes(), o, b'(', b')')
                {
                    let col =
                        sql_ident_leaf(split_top(&body_p[o + 1..c], ',').first().map(String::as_str).unwrap_or(""));
                    let target = sql_lead_name(&body_p[r + "references".len()..]);
                    fks.push((col, sql_ident_leaf(target)));
                }
                continue;
            }
            if first_word == "unique" {
                if let Some(o) = body_p.find('(')
                    && let Some(c) = find_matching(body_p.as_bytes(), o, b'(', b')')
                {
                    for col in split_top(&body_p[o + 1..c], ',') {
                        table_unique.push(sql_ident_leaf(&col));
                    }
                }
                continue;
            }
            if matches!(first_word, "key" | "index" | "check") {
                continue;
            }
            let lead = body_p.len() - body_p.trim_start().len();
            let after_lead = &body_p[lead..];
            let ab = after_lead.as_bytes();
            let col_end_rel = if !ab.is_empty() && (ab[0] == b'"' || ab[0] == b'`' || ab[0] == b'[') {
                let close = if ab[0] == b'[' { b']' } else { ab[0] };
                let mut j = 1usize;
                while j < ab.len() {
                    if ab[j] == close {
                        if close != b']' && j + 1 < ab.len() && ab[j + 1] == close {
                            j += 2;
                            continue;
                        }
                        j += 1;
                        break;
                    }
                    j += 1;
                }
                j
            } else {
                after_lead.find(char::is_whitespace).unwrap_or(after_lead.len())
            };
            if col_end_rel >= after_lead.len() {
                let col_name = sql_ident_leaf(after_lead);
                if !col_name.is_empty() {
                    cols.push(TableColumn {
                        name: col_name,
                        ty: String::new(),
                        pk: false,
                        fk: String::new(),
                        nullable: true,
                        unique: false,
                    });
                }
                continue;
            }
            let col_name = sql_ident_leaf(&after_lead[..col_end_rel]);
            let ty = sql_column_type_after(after_lead[col_end_rel..].trim_start());
            let pk = find_sql_phrase(code, "primary key").is_some();
            let unique = find_sql_phrase(code, "unique").is_some();
            let nullable = find_sql_phrase(code, "not null").is_none() && !pk;
            let mut fk = String::new();
            if let Some(rpos) = find_sql_phrase(code, "references") {
                let target = sql_lead_name(&body_p[rpos + "references".len()..]);
                fk = sql_ident_leaf(target);
            }
            cols.push(TableColumn { name: col_name, ty, pk, fk, nullable, unique });
        }
        for col in &mut cols {
            if table_pk.iter().any(|k| k.eq_ignore_ascii_case(&col.name)) {
                col.pk = true;
                col.nullable = false;
            }
            if table_unique.iter().any(|k| k.eq_ignore_ascii_case(&col.name)) {
                col.unique = true;
            }
            for (fc, target) in &fks {
                if fc.eq_ignore_ascii_case(&col.name) {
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
        search_from = (after + close_paren_rel + 1).min(src.len());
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
        if b[i].is_ascii_alphabetic() || b[i] == b'_' || b[i] == b'$' {
            if i > 0 && (is_ident(b[i - 1]) || b[i - 1] == b'.') {
                i += 1;
                continue;
            }
            let (recv, after_recv) = read_ident(b, i);
            let dot = skip_ws(b, after_recv);
            if dot < b.len() && b[dot] == b'.' {
                let after_dot = skip_ws(b, dot + 1);
                let (first, after_first) = read_ident(b, after_dot);
                let next = skip_ws(b, after_first);
                if !first.is_empty() {
                    if next < b.len() && b[next] == b'(' {
                        // this.helper(...) has no field receiver; plain receiver.method(...)
                        if recv != "this" {
                            out.push((recv, first, i));
                        }
                    } else if recv == "this" && next < b.len() && b[next] == b'.' {
                        // this.field.method(...)
                        let after2 = skip_ws(b, next + 1);
                        let (method, after_method) = read_ident(b, after2);
                        let paren = skip_ws(b, after_method);
                        if !method.is_empty() && paren < b.len() && b[paren] == b'(' {
                            out.push((first, method, i));
                        }
                    }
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

/// Replace string/char literal bytes with spaces, preserving length and newlines, so call
/// scanning never matches `.send(` text inside a literal.
fn mask_java_literals(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'"' || b[i] == b'\'' {
            let end = skip_literal(b, i);
            for byte in out.iter_mut().take(end).skip(i) {
                if *byte != b'\n' {
                    *byte = b' ';
                }
            }
            i = end;
        } else {
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DetectedSend {
    pos: usize,
    kind: &'static str,
    channel: String,
    routing: String,
}

/// Start of the receiver chain expression ending at `before.len()`, used to recognise
/// chained sends like `context.createProducer().send(...)`.
fn receiver_chain_start(before: &str) -> usize {
    let b = before.as_bytes();
    let mut i = b.len();
    let mut depth = 0i32;
    while i > 0 {
        let c = b[i - 1];
        match c {
            b')' => {
                depth += 1;
                i -= 1;
            }
            b'(' => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
                i -= 1;
            }
            _ if depth > 0 => i -= 1,
            b';' | b'{' | b'}' | b'=' | b',' | b':' | b'?' | b'&' | b'|' | b'+' | b'-' | b'*' | b'/' | b'!' | b'<'
            | b'>' | b'\n' => break,
            _ => i -= 1,
        }
    }
    i
}

/// Message-producing calls in a method body, in source order. Recognises Kafka `send`,
/// RabbitMQ `convertAndSend` and JMS `send`/`convertAndSend` on JMS-typed or producer
/// receivers (including chained `context.createProducer().send(...)`), skipping Kafka
/// and RabbitMQ receivers in the JMS pass and arbitrary fluent `.send(...)` chains.
fn detect_message_sends(body: &str, field_type: &dyn Fn(&str) -> String, jms_queue: &str) -> Vec<DetectedSend> {
    let mut out = Vec::new();
    for (recv, method, pos) in find_calls(body) {
        let recv_lower = recv.to_ascii_lowercase();
        let recv_ty = field_type(&recv).to_ascii_lowercase();
        let is_kafka = recv_lower.contains("kafka") || recv_ty.contains("kafka");
        let is_rabbit = recv_lower.contains("rabbit") || recv_ty.contains("rabbit");
        if method == "send" && is_kafka {
            let args = call_args(body, pos);
            if let Some(ch) = quoted_strings(&args).first() {
                out.push(DetectedSend { pos, kind: "Kafka", channel: ch.clone(), routing: String::new() });
            }
        } else if method == "convertAndSend" && is_rabbit {
            let args = call_args(body, pos);
            let ss = quoted_strings(&args);
            if let Some(ch) = ss.first() {
                out.push(DetectedSend {
                    pos,
                    kind: "RabbitMQ",
                    channel: ch.clone(),
                    routing: ss.get(1).cloned().unwrap_or_default(),
                });
            }
        }
    }
    let scan = mask_java_literals(body);
    for needle in [".send(", ".convertAndSend("] {
        let mut search = 0usize;
        while let Some(rel) = scan[search..].find(needle) {
            let pos = search + rel;
            search = pos + needle.len();
            let before = scan[..pos].trim_end();
            let recv_start = before
                .char_indices()
                .rev()
                .find(|(_, c)| !(c.is_alphanumeric() || matches!(c, '_' | '$')))
                .map(|(i, c)| i + c.len_utf8())
                .unwrap_or(0);
            let recv = &before[recv_start..];
            let recv_lower = recv.to_ascii_lowercase();
            let recv_ty = field_type(recv).to_ascii_lowercase();
            if recv_lower.contains("kafka")
                || recv_ty.contains("kafka")
                || recv_lower.contains("rabbit")
                || recv_ty.contains("rabbit")
            {
                continue;
            }
            let chained = recv.is_empty() || before.ends_with(')');
            if chained {
                let start = receiver_chain_start(before);
                let chain = before[start..].to_ascii_lowercase();
                if !(chain.contains("jms") || chain.contains("producer")) {
                    continue;
                }
            } else {
                let jms_recv = recv_lower.contains("jms")
                    || recv_lower.contains("producer")
                    || recv_ty.contains("jms")
                    || recv_ty.contains("messagesender")
                    || recv_ty.contains("queuesender")
                    || recv_ty.contains("topicsender");
                if !jms_recv {
                    continue;
                }
            }
            let paren = pos + needle.len() - 1;
            let args = if let Some(close) = find_matching(body.as_bytes(), paren, b'(', b')') {
                body[paren + 1..close].to_string()
            } else {
                String::new()
            };
            let ss = quoted_strings(&args);
            let ch = if !jms_queue.is_empty() {
                jms_queue.to_string()
            } else if let Some(first) = ss.first() {
                first.clone()
            } else {
                String::new()
            };
            if !ch.is_empty() {
                out.push(DetectedSend { pos, kind: "JMS", channel: ch, routing: String::new() });
            }
        }
    }
    out.sort_by_key(|s| s.pos);
    out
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

fn flow_push_message(steps: &mut Vec<FlowStep>, counter: &mut usize, send: &DetectedSend, file: &str, line: u32) {
    match send.kind {
        "Kafka" => {
            flow_push_step(
                steps,
                counter,
                "message",
                &format!("Kafka → {}", send.channel),
                "publish event",
                file,
                line,
            );
        }
        "RabbitMQ" => {
            let detail = if send.routing.is_empty() {
                "publish exchange".to_string()
            } else {
                format!("exchange · routing key {}", send.routing)
            };
            flow_push_step(steps, counter, "message", &format!("RabbitMQ → {}", send.channel), &detail, file, line);
        }
        _ => {
            flow_push_step(steps, counter, "message", &format!("JMS → {}", send.channel), "send message", file, line);
        }
    }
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
    let jms_queue = t
        .fields
        .iter()
        .find_map(|f| {
            f.ann("Resource").and_then(|r| r.arg("lookup")).filter(|v| v.contains("queue") || v.contains("topic"))
        })
        .unwrap_or_default();
    let ftype = |recv: &str| -> String {
        ft.and_then(|m| m.get(recv)).map(|s| simple_type(s).to_ascii_lowercase()).unwrap_or_default()
    };
    let detected = detect_message_sends(body, &ftype, &jms_queue);
    let mut next_msg = 0usize;
    for (recv, called, pos) in find_calls(body) {
        while next_msg < detected.len() && detected[next_msg].pos <= pos {
            flow_push_message(steps, step_counter, &detected[next_msg], &t.file, m.line);
            next_msg += 1;
        }
        let recv_lower = recv.to_ascii_lowercase();
        let type_lower = ftype(&recv);
        if matches!(called.as_str(), "send" | "convertAndSend")
            && (recv_lower.contains("kafka")
                || type_lower.contains("kafka")
                || recv_lower.contains("rabbit")
                || type_lower.contains("rabbit")
                || recv_lower.contains("jms")
                || type_lower.contains("jms")
                || recv_lower.contains("producer")
                || type_lower.contains("messagesender")
                || type_lower.contains("queuesender")
                || type_lower.contains("topicsender"))
        {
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
    while next_msg < detected.len() {
        flow_push_message(steps, step_counter, &detected[next_msg], &t.file, m.line);
        next_msg += 1;
    }
}

/// Value of a named `@ActivationConfigProperty` entry in a `@MessageDriven(activationConfig = ...)`.
fn activation_property(args: &str, wanted: &str) -> Option<String> {
    let mut search = 0usize;
    while let Some(rel) = args[search..].find("ActivationConfigProperty") {
        let after_kw = search + rel + "ActivationConfigProperty".len();
        let mut p = after_kw;
        let b = args.as_bytes();
        while p < b.len() && (b[p] as char).is_ascii_whitespace() {
            p += 1;
        }
        if p < b.len()
            && b[p] == b'('
            && let Some(close) = find_matching(b, p, b'(', b')')
        {
            let inner = &args[p + 1..close];
            let ann = Ann { name: String::new(), args: inner.to_string() };
            if ann.arg("propertyName").as_deref() == Some(wanted)
                && let Some(value) = ann.arg("propertyValue")
                && !value.is_empty()
            {
                return Some(value);
            }
            search = close + 1;
            continue;
        }
        search = after_kw;
    }
    None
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
    let server_port = configs
        .iter()
        .find(|c| {
            let k = c.key.to_ascii_lowercase();
            k == "server.port" || k == "quarkus.http.port"
        })
        .map(|c| c.value.clone())
        .unwrap_or_default();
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
        } else if build.dependencies.iter().any(|d| {
            d.group.contains("jakarta.platform")
                || d.artifact.contains("jakartaee")
                || d.artifact.contains("javaee")
                || d.artifact.contains("j2ee")
        }) || has_import("jakarta.ws.rs")
            || has_import("jakarta.jms")
            || has_import("javax.ws.rs")
            || has_import("javax.jms")
            || has_import("javax.ejb")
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
        if let Some(d) = build.dependencies.iter().find(|d| {
            d.artifact.contains("jakartaee-api")
                || d.artifact.contains("javaee-api")
                || d.group.contains("jakarta.platform")
        }) {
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
        if !t.anns.iter().any(|a| is_entity_ann(&a.name)) {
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
            let mut column =
                col.and_then(|a| a.arg("name")).filter(|s| !s.is_empty()).unwrap_or_else(|| snake_case(&f.name));
            let mut rel_owns_column = false;
            if let Some((a, kind)) = f.anns.iter().find_map(|a| relation_kind(&a.name).map(|k| (a, k))) {
                let mapped_by = a.arg("mappedBy").unwrap_or_default();
                if kind == "ManyToOne" || (kind == "OneToOne" && mapped_by.is_empty()) {
                    rel_owns_column = true;
                    let join_column = f.ann("JoinColumn").and_then(|j| j.arg("name")).unwrap_or_default();
                    column = if !join_column.is_empty() { join_column } else { format!("{}_id", snake_case(&f.name)) };
                }
            }
            let is_id = f.anns.iter().any(|a| a.name == "Id" || a.name == "EmbeddedId");
            let generated = f.anns.iter().any(|a| a.name == "GeneratedValue");
            // Join-column constraints on owning relations override @Column.
            let constraint = if rel_owns_column { f.ann("JoinColumn").or(col) } else { col };
            let nullable = constraint.and_then(|a| a.arg("nullable")).map(|v| v != "false").unwrap_or(!is_id);
            let unique = constraint.and_then(|a| a.arg("unique")).map(|v| v == "true").unwrap_or(false);
            let length = col.and_then(|a| a.arg("length")).unwrap_or_default();
            fields.push(Field {
                name: f.name.clone(),
                ty: f.ty.clone(),
                line: f.line,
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
                    let owning = mapped_by.is_empty();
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
            'methods: for m in &t.methods {
                for e in &entities {
                    if m.body.contains(&format!("{}.class", e.name)) || m.body.contains(&format!("from {} ", e.name)) {
                        repo_entity = e.name.clone();
                        break 'methods;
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
                line: m.line,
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
        let prefix = class_mapping
            .and_then(|a| a.values("value").into_iter().next().or_else(|| a.values("path").into_iter().next()))
            .unwrap_or_default();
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
                    let mut path = a
                        .values("value")
                        .into_iter()
                        .next()
                        .or_else(|| a.values("path").into_iter().next())
                        .unwrap_or_default();
                    if path.is_empty()
                        && let Some(p) =
                            m.anns.iter().find(|x| x.name == "Path").and_then(|x| x.values("value").into_iter().next())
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
            let mut channel = activation_property(&md.args, "destinationLookup")
                .or_else(|| activation_property(&md.args, "destination"))
                .unwrap_or_default();
            if channel.is_empty() && md.args.contains("destinationLookup") {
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
                line: t.line,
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
                        line: m.line,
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
        let field_type = |recv: &str| -> String {
            t.fields
                .iter()
                .find(|f| f.name == recv)
                .map(|f| simple_type(&f.ty).to_ascii_lowercase())
                .unwrap_or_default()
        };
        for m in &t.methods {
            if m.body.is_empty() {
                continue;
            }
            let detects = detect_message_sends(m.body.as_str(), &field_type, &jms_queue);
            for s in detects {
                let detail = match s.kind {
                    "Kafka" => "publish event".to_string(),
                    "RabbitMQ" => {
                        if s.routing.is_empty() {
                            "publish".to_string()
                        } else {
                            format!("routing key: {}", s.routing)
                        }
                    }
                    _ => "send message".to_string(),
                };
                messages.push(Message {
                    id: format!("msg:produce:{}:{}:{}.{}:{}", s.kind, s.channel, t.name, m.name, s.pos),
                    kind: s.kind.to_string(),
                    channel: s.channel.clone(),
                    direction: "produce".into(),
                    handler: m.name.clone(),
                    bean: bean_name.clone(),
                    detail,
                    file: t.file.clone(),
                    line: m.line,
                });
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
    let mut ep_groups: Vec<((String, String), Vec<String>, String)> = Vec::new();
    for ep in &endpoints {
        let key = (ep.method.clone(), ep.path.clone());
        if let Some(g) = ep_groups.iter_mut().find(|(k, _, _)| *k == key) {
            g.1.push(format!("{}.{}", ep.controller, ep.handler));
        } else {
            ep_groups.push((key, vec![format!("{}.{}", ep.controller, ep.handler)], ep.id.clone()));
        }
    }
    for ((method, path), handlers, target) in &ep_groups {
        if handlers.len() > 1 {
            add_issue(
                "error",
                "Duplicate endpoint path",
                &format!("{} {} is mapped by {} handlers: {}", method, path, handlers.len(), handlers.join(", ")),
                "endpoint",
                target,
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
    fn all_ten_examples_analyze_richly() {
        let projects = all_examples();
        assert_eq!(projects.len(), 10, "ten enterprise examples");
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
        assert_eq!(spring, 8);
        assert_eq!(jakarta, 2);
        let oms = projects.iter().find(|p| p.name.contains("Retail")).unwrap();
        assert!(oms.messages.iter().any(|m| m.kind == "RabbitMQ"));
        assert!(oms.build_tool == "Gradle");
        let insurance = projects.iter().find(|p| p.name.contains("Insurance")).unwrap();
        assert!(insurance.messages.iter().any(|m| m.kind == "JMS"));
        let trading = projects.iter().find(|p| p.name.contains("Trading")).unwrap();
        assert_eq!(trading.database, "Oracle");
        let portal = projects.iter().find(|p| p.name.contains("Real Estate")).unwrap();
        assert_eq!(portal.database, "PostgreSQL");
        assert!(portal.messages.iter().any(|m| m.kind == "Kafka"));
        let eshop = projects.iter().find(|p| p.name.contains("eShop")).unwrap();
        assert!(eshop.framework.starts_with("Jakarta EE 11"), "{}", eshop.framework);
        assert_eq!(eshop.database, "MySQL");
        assert!(eshop.messages.iter().any(|m| m.kind == "JMS"));
        let orbital = projects.iter().find(|p| p.name.contains("Orbital")).unwrap();
        assert_eq!(orbital.database, "PostgreSQL");
        assert!(orbital.messages.iter().any(|m| m.kind == "Kafka"));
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

    #[test]
    fn parses_config_variants_and_keyword_like_table_names() {
        let mut configs = Vec::new();
        parse_yaml(
            "application.yml",
            "spring: # app\n  datasource:\n    url: jdbc:postgresql://db/shop # primary\n  kafka:\n    bootstrap-servers: localhost:9092\n",
            &mut configs,
        );
        assert!(
            configs.iter().any(|c| c.key == "spring.datasource.url" && c.value == "jdbc:postgresql://db/shop"),
            "{:?}",
            configs.iter().map(|c| (&c.key, &c.value)).collect::<Vec<_>>()
        );
        assert!(configs.iter().any(|c| c.key == "spring.kafka.bootstrap-servers" && c.value == "localhost:9092"));
        let mut props = Vec::new();
        parse_properties("application.properties", "server.port:9095\nfoo.bar:baz\nqux = a=b\n", &mut props);
        assert!(props.iter().any(|c| c.key == "server.port" && c.value == "9095"));
        assert!(props.iter().any(|c| c.key == "foo.bar" && c.value == "baz"));
        assert!(props.iter().any(|c| c.key == "qux" && c.value == "a=b"));
        let tables = parse_sql_schema(
            "CREATE TABLE orders (id BIGINT PRIMARY KEY, total NUMERIC(10,2));\nCREATE TABLE items (id BIGINT, order_id BIGINT REFERENCES orders(id));\nCREATE TABLE if not exists events (id BIGINT);\n",
        );
        let names: Vec<&str> = tables.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, vec!["orders", "items", "events"], "{names:?}");
        let commented = parse_sql_schema(
            "-- résumé: create table ghost (id BIGINT);\n/* create table phantom (id BIGINT); */\nCREATE TABLE audit_note (id BIGINT, note VARCHAR(80) DEFAULT 'create table nope (x INT)');\nCREATE TABLE IF NOT EXISTS public.orders (id BIGINT PRIMARY KEY);\n",
        );
        let names: Vec<&str> = commented.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, vec!["audit_note", "orders"], "comments/strings skipped: {names:?}");
    }

    #[test]
    fn parses_named_sql_constraints_and_unicode_params() {
        let tables = parse_sql_schema(
            "CREATE TABLE public.\"account\" (\n  id BIGINT,\n  code VARCHAR(20) DEFAULT 'primary key unique',\n  owner_id BIGINT,\n  CONSTRAINT pk_account PRIMARY KEY (id),\n  CONSTRAINT uq_account_code UNIQUE (code),\n  CONSTRAINT fk_owner FOREIGN KEY (owner_id) REFERENCES public.\"owner\"(id)\n);\n",
        );
        assert_eq!(tables.len(), 1);
        let table = &tables[0];
        assert_eq!(table.name, "account", "{:?}", table.name);
        let col = |name: &str| table.columns.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("{name}"));
        assert!(col("id").pk && !col("id").nullable, "{:?}", col("id"));
        assert!(col("code").unique && col("code").nullable, "{:?}", col("code"));
        assert_eq!(col("owner_id").fk, "owner");
        assert!(!col("owner_id").pk, "literal words must not mark constraints: {:?}", col("owner_id"));

        let files = vec![
            file(
                "src/main/java/demo/Endpoint.java",
                "package demo; import jakarta.ws.rs.*; @Path(\"/x\") public class Endpoint { @GET public String get(@QueryParam(\"q\") String 名前) { return 名前; } }",
            ),
            file(
                "pom.xml",
                r#"<project><artifactId>p</artifactId><dependencies><dependency><groupId>jakarta.platform</groupId><artifactId>jakarta.jakartaee-api</artifactId><version>11.0.0</version></dependency></dependencies></project>"#,
            ),
        ];
        let p = analyze_project("u".into(), "Unicode".into(), "/tmp/unicode".into(), "disk".into(), files);
        let ep = p.endpoints.iter().find(|e| e.handler == "get").expect("endpoint");
        assert_eq!(ep.params, vec!["String 名前"]);
    }

    #[test]
    fn owning_relation_fields_expose_join_columns() {
        let files = vec![
            file(
                "pom.xml",
                r#"<project><artifactId>rel</artifactId><dependencies><dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-data-jpa</artifactId></dependency></dependencies></project>"#,
            ),
            file(
                "src/main/java/demo/Node.java",
                r#"
package demo;
import jakarta.persistence.*;
@Entity
public class Node {
    @Id private Long id;
    @ManyToOne @JoinColumn(name = "parent_id", nullable = false, unique = true) private Node parent;
    @OneToOne private Node owner;
    @OneToOne(mappedBy = "owner") private Node detail;
    @OneToMany(mappedBy = "parent") private List<Node> children;
}
"#,
            ),
        ];
        let p = analyze_project("r".into(), "Rel".into(), "/tmp/rel".into(), "disk".into(), files);
        let node = p.entities.iter().find(|e| e.name == "Node").expect("entity");
        let field = |name: &str| node.fields.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(field("parent").column, "parent_id");
        assert!(!field("parent").nullable && field("parent").unique, "join column constraints: {:?}", field("parent"));
        assert_eq!(field("owner").column, "owner_id");
        let rel = |name: &str| {
            p.relations.iter().find(|r| r.from == "Node" && r.field == name).unwrap_or_else(|| panic!("{name}"))
        };
        assert!(rel("parent").owning && rel("owner").owning);
        assert!(!rel("detail").owning && !rel("children").owning);
        let table = p.tables.iter().find(|t| t.name == "node").expect("table");
        let cols: Vec<&str> = table.columns.iter().map(|c| c.name.as_str()).collect();
        assert!(cols.contains(&"parent_id") && cols.contains(&"owner_id"), "{cols:?}");
        assert!(!cols.contains(&"detail") && !cols.contains(&"children"), "{cols:?}");
        let parent_col = table.columns.iter().find(|c| c.name == "parent_id").unwrap();
        assert!(!parent_col.nullable && parent_col.unique, "{parent_col:?}");
    }

    #[test]
    fn parses_build_variants_multi_fields_variadics_and_temp_tables() {
        let pom = r#"<project>
  <!-- <groupId>commented</groupId> <dependency><artifactId>ghost</artifactId></dependency> -->
  <parent><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-parent</artifactId><version>3.5.0</version></parent>
  <groupId>com.example</groupId><artifactId>ledger</artifactId>
  <dependencies><dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-web</artifactId></dependency></dependencies>
</project>"#;
        let java = r#"
package demo;
import jakarta.persistence.*;
@Entity
public class Ledger {
    @Id private Long id;
    private String first = "a", second = "b";
    private int count = 1, total = 2;
}
"#;
        let ctrl = r#"
package demo;
import org.springframework.web.bind.annotation.*;
@RestController @RequestMapping("/api/ledger")
public class LedgerController {
    @GetMapping("/search") public String search(@RequestParam String... tags) { return ""; }
}
"#;
        let sql = "CREATE TEMPORARY TABLE\n  scratch (id BIGINT PRIMARY KEY, note VARCHAR(10));\nCREATE GLOBAL TEMPORARY TABLE IF NOT EXISTS audit_log (id BIGINT);\n";
        let files = vec![
            file("pom.xml", pom),
            file("src/main/java/demo/Ledger.java", java),
            file("src/main/java/demo/LedgerController.java", ctrl),
            file("src/main/resources/db/schema.sql", sql),
            file(
                "src/main/resources/application.properties",
                "server.port=8080\nspring.datasource.url=jdbc:postgresql://db/ledger\n",
            ),
        ];
        let p = analyze_project("b".into(), "Build".into(), "/tmp/build".into(), "disk".into(), files);
        assert_eq!(p.group_id, "com.example");
        assert_eq!(p.artifact_id, "ledger");
        assert_eq!(p.framework, "Spring Boot 3.5");
        let ent = p.entities.iter().find(|e| e.name == "Ledger").unwrap();
        let names: Vec<&str> = ent.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["id", "first", "second", "count", "total"], "{names:?}");
        assert_eq!(ent.fields.iter().find(|f| f.name == "second").unwrap().ty, "String");
        assert_eq!(p.endpoints[0].params, vec!["String... tags"], "{:?}", p.endpoints[0].params);
        let table_names: Vec<&str> = p.tables.iter().map(|t| t.name.as_str()).collect();
        assert!(table_names.contains(&"scratch") && table_names.contains(&"audit_log"), "{table_names:?}");

        let gradle = r#"
plugins {
    id 'org.springframework.boot' version '3.3.4'
    id("io.spring.dependency-management") version "1.1.6"
}
java {
    sourceCompatibility = JavaVersion.VERSION_17
}
dependencies {
    implementation 'org.springframework.boot:spring-boot-starter-web'
}
"#;
        let gfiles = vec![
            file("build.gradle", gradle),
            file(
                "src/main/resources/application.properties",
                "quarkus.http.port=8087\nhibernate.connection.url=jdbc:mysql://db/app\n",
            ),
            file("src/main/java/demo/Demo.java", "package demo; public class Demo {}"),
        ];
        let g = analyze_project("g".into(), "Gradle".into(), "/tmp/gradle".into(), "disk".into(), gfiles);
        assert_eq!(g.framework, "Spring Boot 3.3");
        assert_eq!(g.java_version, "17");
        assert_eq!(g.server_port, "8087");
        assert_eq!(g.database, "MySQL");
        assert_eq!(g.db_url, "jdbc:mysql://db/app");
        assert!(g.configs.iter().any(|c| c.key == "hibernate.connection.url" && c.category == "datasource"));

        let legacy =
            "plugins { id 'org.springframework.boot' version '3.2.0' }\njava { sourceCompatibility = '1.8' }\n";
        let lp = analyze_project(
            "l".into(),
            "Legacy".into(),
            "/x".into(),
            "disk".into(),
            vec![file("build.gradle", legacy), file("src/main/java/A.java", "class A {}")],
        );
        assert_eq!(lp.framework, "Spring Boot 3.2");
        assert_eq!(lp.java_version, "8");
    }

    #[test]
    fn parses_commented_gradle_direct_maven_and_sql_tokens() {
        let gradle = r#"
plugins {
    // id 'org.springframework.boot' version '3.0.0'
    /* id 'org.springframework.boot' version '3.1.0' */
    id 'org.springframework.boot' version '3.4.1'
}
dependencies {
    // implementation 'com.example:ghost:1.0'
    implementation 'org.springframework.boot:spring-boot-starter-web'
}
"#;
        let g = analyze_project(
            "g2".into(),
            "G2".into(),
            "/tmp/g2".into(),
            "disk".into(),
            vec![file("build.gradle", gradle), file("src/main/java/demo/App.java", "package demo; class App {}")],
        );
        assert_eq!(g.framework, "Spring Boot 3.4");
        assert_eq!(g.dependencies.len(), 1, "{:?}", g.dependencies);
        assert!(g.dependencies.iter().all(|d| d.artifact == "spring-boot-starter-web"), "{:?}", g.dependencies);

        let pom = r#"<project>
  <parent><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-parent</artifactId><version>3.5.1</version></parent>
  <artifactId>orders</artifactId>
  <properties><maven.compiler.source>17</maven.compiler.source></properties>
  <dependencies><dependency><groupId>com.acme</groupId><artifactId>lib</artifactId></dependency></dependencies>
</project>"#;
        let m = analyze_project(
            "m2".into(),
            "M2".into(),
            "/tmp/m2".into(),
            "disk".into(),
            vec![file("pom.xml", pom), file("src/main/java/demo/App.java", "package demo; class App {}")],
        );
        assert_eq!(m.group_id, "org.springframework.boot", "fallback to parent groupId");
        assert_eq!(m.artifact_id, "orders");
        assert_eq!(m.java_version, "17");
        assert_eq!(m.framework, "Spring Boot 3.5");

        let tables = parse_sql_schema(
            "CREATE TABLE sample (\n  id BIGINT,\n  unique_code VARCHAR(20),\n  primary_code VARCHAR(8),\n  amount DECIMAL(10, 2) NOT NULL,\n  ref_id BIGINT REFERENCES sample(id)\n);\n",
        );
        let table = &tables[0];
        let col = |name: &str| table.columns.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("{name}"));
        assert!(!col("unique_code").unique, "column name must not imply UNIQUE: {:?}", col("unique_code"));
        assert!(!col("primary_code").pk, "column name must not imply PK: {:?}", col("primary_code"));
        assert_eq!(col("amount").ty, "DECIMAL(10, 2)", "spaced type args preserved: {:?}", col("amount"));
        assert!(!col("amount").nullable);
        assert_eq!(col("ref_id").fk, "sample");

        let mut cfgs = Vec::new();
        parse_persistence_xml(
            "META-INF/persistence.xml",
            "<persistence><persistence-unit><properties><!-- <property name=\"ghost\" value=\"x\"/> --><property value='jdbc:mysql://db/app' name = 'hibernate.connection.url'/></properties></persistence-unit></persistence>",
            &mut cfgs,
        );
        assert!(
            cfgs.iter().any(|c| c.key == "hibernate.connection.url" && c.value == "jdbc:mysql://db/app"),
            "{:?}",
            cfgs.iter().map(|c| (&c.key, &c.value)).collect::<Vec<_>>()
        );
        assert!(!cfgs.iter().any(|c| c.key == "ghost"));
    }

    #[test]
    fn parses_this_calls_message_destination_and_database_preference() {
        let files = vec![
            file(
                "pom.xml",
                r#"<project><parent><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-parent</artifactId><version>3.5.0</version></parent><artifactId>ledger</artifactId><dependencies><dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-data-jpa</artifactId></dependency></dependencies></project>"#,
            ),
            file(
                "src/main/java/demo/Account.java",
                "package demo; import jakarta.persistence.*; @Entity public class Account { @Id private Long id; private String name; }",
            ),
            file("src/main/java/demo/Entity.java", "package demo; public class Entity { private String name; }"),
            file(
                "src/main/java/demo/AccountRepository.java",
                "package demo; import org.springframework.data.jpa.repository.JpaRepository; public interface AccountRepository extends JpaRepository<Account, Long> {}",
            ),
            file(
                "src/main/java/demo/AccountService.java",
                r#"
package demo;
import org.springframework.kafka.core.KafkaTemplate;
import org.springframework.stereotype.Service;
@Service
public class AccountService {
    private final AccountRepository repo;
    private final KafkaTemplate<String, String> kafkaTemplate;
    public AccountService(AccountRepository repo, KafkaTemplate<String, String> kafkaTemplate) { this.repo = repo; this.kafkaTemplate = kafkaTemplate; }
    public Account load(Long id) { return this.repo.findById(id).orElseThrow(); }
    public void emit() { this.kafkaTemplate.send("ledger.posted", "ok"); }
}
"#,
            ),
            file(
                "src/main/java/demo/AccountController.java",
                r#"
package demo;
import org.springframework.web.bind.annotation.*;
@RestController
@RequestMapping("/api/accounts")
public class AccountController {
    private final AccountService accountService;
    public AccountController(AccountService accountService) { this.accountService = accountService; }
    @GetMapping("/{id}")
    public Account get(@PathVariable Long id) { return this.accountService.load(id); }
}
"#,
            ),
            file(
                "src/main/java/demo/ClaimListener.java",
                r#"
package demo;
import jakarta.ejb.*;
import jakarta.jms.*;
@MessageDriven(activationConfig = {
    @ActivationConfigProperty(propertyName = "destinationLookup", propertyValue = "java:/jms/queue/claims"),
    @ActivationConfigProperty(propertyName = "subscriptionDurability", propertyValue = "Durable")
})
public class ClaimListener implements MessageListener {
    public void onMessage(Message m) {}
}
"#,
            ),
            file(
                "src/main/resources/application.properties",
                "hibernate.dialect=org.hibernate.dialect.PostgreSQLDialect\nspring.datasource.jndi=java:/jdbc/ledger\nspring.datasource.url=jdbc:mysql://db/ledger\n",
            ),
        ];
        let p = analyze_project("this".into(), "This".into(), "/tmp/this".into(), "disk".into(), files);
        assert!(
            !p.entities.iter().any(|e| e.name == "Entity"),
            "unannotated class named Entity is not JPA: {:?}",
            p.entities.iter().map(|e| &e.name).collect::<Vec<_>>()
        );
        let flow = p.flows.iter().find(|f| f.id.contains("AccountController")).expect("controller flow");
        let labels: Vec<&str> = flow.steps.iter().map(|s| s.label.as_str()).collect();
        assert!(labels.contains(&"AccountService.load()"), "this.field call traced: {labels:?}");
        assert!(labels.iter().any(|l| l.starts_with("DB · account")), "repository reached via this.field: {labels:?}");
        assert!(
            p.messages.iter().any(|m| m.kind == "Kafka" && m.direction == "produce" && m.channel == "ledger.posted"),
            "this.kafkaTemplate producer detected: {:?}",
            p.messages.iter().map(|m| (&m.kind, &m.channel)).collect::<Vec<_>>()
        );
        assert!(
            p.messages
                .iter()
                .any(|m| m.kind == "JMS" && m.direction == "consume" && m.channel == "java:/jms/queue/claims"),
            "destinationLookup channel: {:?}",
            p.messages.iter().map(|m| (&m.kind, &m.channel)).collect::<Vec<_>>()
        );
        assert_eq!(p.database, "MySQL", "URL label wins over preceding dialect");
        assert_eq!(p.db_url, "jdbc:mysql://db/ledger", "URL preferred over JNDI");
    }

    #[test]
    fn parses_text_blocks_gradle_maps_javax_and_multiword_sql_types() {
        let files = vec![
            file(
                "src/main/java/demo/Doc.java",
                "package demo;\nimport jakarta.persistence.*;\n@Entity\npublic class Doc {\n    @Id private Long id;\n    private String body = \"\"\"\n        // not a comment\n        { @Entity }\n        \"\"\";\n}\n",
            ),
            file(
                "src/main/java/demo/ClaimResource.java",
                "package demo;\nimport javax.ws.rs.*;\n@Path(\"/claims\")\npublic class ClaimResource {\n    @GET\n    public String list() { return \"ok\"; }\n}\n",
            ),
            file(
                "pom.xml",
                r#"<project><artifactId>legacy</artifactId><dependencies><dependency><groupId>javax</groupId><artifactId>javaee-api</artifactId><version>8.0</version></dependency></dependencies></project>"#,
            ),
        ];
        let p = analyze_project("legacy".into(), "Legacy".into(), "/tmp/legacy".into(), "disk".into(), files);
        assert_eq!(p.framework, "Jakarta EE 8.0");
        assert!(p.endpoints.iter().any(|e| e.method == "GET" && e.path == "/claims"));
        let doc = p.entities.iter().find(|e| e.name == "Doc").expect("Doc entity");
        assert!(doc.fields.iter().any(|f| f.name == "id" && f.is_id));
        assert!(doc.fields.iter().any(|f| f.name == "body" && f.ty == "String"), "{:?}", doc.fields);

        let gradle = r#"
plugins { id 'org.springframework.boot' version '3.4.2' }
dependencies {
    implementation group: 'org.springframework.boot', name: 'spring-boot-starter-web', version: '3.4.2'
    testImplementation group: 'org.junit.jupiter', name: 'junit-jupiter', version: '5.11.0'
}
targetCompatibility = JavaVersion.VERSION_21
"#;
        let g = analyze_project(
            "gmap".into(),
            "GMap".into(),
            "/tmp/gmap".into(),
            "disk".into(),
            vec![file("build.gradle", gradle), file("src/main/java/demo/App.java", "package demo; class App {}")],
        );
        assert_eq!(g.framework, "Spring Boot 3.4");
        assert_eq!(g.java_version, "21");
        assert_eq!(g.dependencies.len(), 2, "{:?}", g.dependencies);
        let web = g.dependencies.iter().find(|d| d.artifact == "spring-boot-starter-web").expect("map dependency");
        assert_eq!(web.group, "org.springframework.boot");
        assert_eq!(web.version, "3.4.2");
        assert_eq!(web.category, "web");
        assert!(
            g.dependencies.iter().any(|d| d.artifact == "junit-jupiter" && d.scope == "test"),
            "{:?}",
            g.dependencies
        );

        let tables = parse_sql_schema(
            "CREATE TABLE measure (id BIGINT, amount DOUBLE PRECISION NOT NULL, label CHARACTER VARYING(40), ts TIMESTAMP(6) WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP, span INTERVAL DAY TO SECOND, qty INT UNSIGNED NOT NULL);",
        );
        let t = &tables[0];
        let col =
            |name: &str| t.columns.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("{name}: {:?}", t.columns));
        assert_eq!(col("amount").ty, "DOUBLE PRECISION");
        assert!(!col("amount").nullable);
        assert_eq!(col("label").ty, "CHARACTER VARYING(40)");
        assert_eq!(col("ts").ty, "TIMESTAMP(6) WITH TIME ZONE");
        assert_eq!(col("span").ty, "INTERVAL DAY TO SECOND");
        assert_eq!(col("qty").ty, "INT UNSIGNED");
        assert!(!col("qty").nullable);
        let unicode_tables = parse_sql_schema("SELECT * FROM éaé中;\nCREATE TABLE t (id INT);\n");
        assert!(unicode_tables.iter().any(|t| t.name == "t"), "unicode SQL must not panic: {:?}", unicode_tables);
    }

    #[test]
    fn detects_field_typed_messaging_producers_and_flows() {
        let files = vec![
            file(
                "src/main/java/demo/EventPublisher.java",
                r#"
package demo;
import org.springframework.stereotype.Service;
import org.springframework.kafka.core.KafkaTemplate;
import org.springframework.amqp.rabbit.core.RabbitTemplate;
import org.springframework.jms.core.JmsTemplate;
import jakarta.jms.JMSContext;
@Service
public class EventPublisher {
    private final KafkaTemplate<String, String> template;
    private final RabbitTemplate amqp;
    private final JmsTemplate mail;
    private final JMSContext context;
    public EventPublisher(KafkaTemplate<String, String> template, RabbitTemplate amqp, JmsTemplate mail, JMSContext context) {
        this.template = template; this.amqp = amqp; this.mail = mail; this.context = context;
    }
    public void publish(String v) {
        template.send("orders.created", v);
        amqp.convertAndSend("orders.exchange", "orders.routed", v);
        mail.convertAndSend("orders.mail", v);
        context.createProducer().send("orders.chained", v);
    }
}
"#,
            ),
            file(
                "src/main/java/demo/PubController.java",
                r#"
package demo;
import org.springframework.web.bind.annotation.*;
@RestController
@RequestMapping("/pub")
public class PubController {
    private final EventPublisher publisher;
    public PubController(EventPublisher publisher) { this.publisher = publisher; }
    @PostMapping("/go")
    public void go() { publisher.publish("x"); }
}
"#,
            ),
        ];
        let p = analyze_project("msgs".into(), "Msgs".into(), "/tmp/msgs".into(), "disk".into(), files);
        let producers: Vec<(&str, &str)> = p
            .messages
            .iter()
            .filter(|m| m.direction == "produce")
            .map(|m| (m.kind.as_str(), m.channel.as_str()))
            .collect();
        for want in [
            ("Kafka", "orders.created"),
            ("RabbitMQ", "orders.exchange"),
            ("JMS", "orders.mail"),
            ("JMS", "orders.chained"),
        ] {
            assert!(producers.contains(&want), "missing {want:?} in {producers:?}");
        }
        let flow = p.flows.iter().find(|f| f.id.contains("PubController")).expect("controller flow");
        let labels: Vec<&str> = flow.steps.iter().map(|s| s.label.as_str()).collect();
        assert!(labels.contains(&"Kafka → orders.created"), "{labels:?}");
        assert!(labels.contains(&"RabbitMQ → orders.exchange"), "{labels:?}");
        assert!(labels.contains(&"JMS → orders.mail"), "{labels:?}");
        assert!(labels.contains(&"JMS → orders.chained"), "chained JMS send in flow: {labels:?}");
    }

    #[test]
    fn skips_annotation_type_declarations_and_ignores_non_jms_chained_sends() {
        let files = vec![
            file(
                "src/main/java/demo/Widget.java",
                r#"
package demo;
import jakarta.persistence.*;
@Retention(RetentionPolicy.RUNTIME)
public @interface Marker {
    String value() default "x";
}
@Entity
public class Widget {
    @Id private Long id;
    @Column(name = "display_name") private String name;
}
"#,
            ),
            file(
                "src/main/java/demo/MessagingService.java",
                r#"
package demo;
import jakarta.jms.JMSContext;
import org.springframework.stereotype.Service;
@Service
public class MessagingService {
    private final JMSContext jmsContext;
    private final MailClient mailClient;
    public MessagingService(JMSContext jmsContext, MailClient mailClient) {
        this.jmsContext = jmsContext; this.mailClient = mailClient;
    }
    public void publish(String body) {
        jmsContext.createProducer().send("orders.chained", body);
        mailClient.fluent().send("not-jms");
        String literal = "producer.send(not-a-call)";
        log(literal);
    }
}
"#,
            ),
            file(
                "src/main/java/demo/PublishController.java",
                r#"
package demo;
import org.springframework.web.bind.annotation.*;
@RestController
@RequestMapping("/pub")
public class PublishController {
    private final MessagingService service;
    public PublishController(MessagingService service) { this.service = service; }
    @PostMapping("/go")
    public void go() { service.publish("x"); }
}
"#,
            ),
        ];
        let p = analyze_project("anno-msg".into(), "AnnoMsg".into(), "/tmp/anno-msg".into(), "disk".into(), files);
        let widget = p.entities.iter().find(|e| e.name == "Widget").expect("entity after @interface declaration");
        assert!(widget.fields.iter().any(|f| f.name == "name" && f.column == "display_name"), "{:?}", widget.fields);
        let produced: Vec<&str> =
            p.messages.iter().filter(|m| m.direction == "produce").map(|m| m.channel.as_str()).collect();
        assert_eq!(
            produced,
            vec!["orders.chained"],
            "non-JMS chains and literals must not become messages: {produced:?}"
        );
        let flow = p.flows.iter().find(|f| f.id.contains("PublishController")).expect("publish flow");
        let labels: Vec<&str> = flow.steps.iter().map(|s| s.label.as_str()).collect();
        assert!(labels.contains(&"JMS → orders.chained"), "chained JMS send belongs to the flow: {labels:?}");
    }

    #[test]
    fn parses_annotation_arrays_generic_methods_quoted_sql_and_property_forms() {
        let files = vec![
            file(
                "src/main/java/demo/ItemController.java",
                r#"
package demo;
import org.springframework.web.bind.annotation.*;
@RestController
@RequestMapping({"/api", "/v2"})
public class ItemController {
    @GetMapping(value = {"/items", "/all"})
    public String list() { return "ok"; }
    @PostMapping(path = "/items")
    public String create() { return "ok"; }
}
"#,
            ),
            file(
                "src/main/java/demo/GenericService.java",
                r#"
package demo;
import org.springframework.stereotype.Service;
import java.util.List;
@Service
public class GenericService {
    public <T extends Comparable<T>> T pick(List<T> xs) { return xs.get(0); }
}
"#,
            ),
            file(
                "src/main/java/demo/OrderConsumer.java",
                r#"
package demo;
import org.springframework.kafka.annotation.KafkaListener;
import org.springframework.stereotype.Component;
@Component
public class OrderConsumer {
    @KafkaListener(topics = {"orders.created", "orders.paid"})
    public void on(String body) {}
}
"#,
            ),
            file(
                "src/main/resources/application.properties",
                "server.port 9090\nfeature.enabled\nspring.datasource.url   jdbc:postgresql://db/shop\n",
            ),
            file(
                "src/main/resources/schema.sql",
                r#"
CREATE TABLE "orders" (
  "id" BIGINT PRIMARY KEY,
  "unique" VARCHAR(10),
  "references" VARCHAR(10),
  "first name" VARCHAR(20),
  CONSTRAINT "pk orders" PRIMARY KEY ("id"),
  CONSTRAINT "fk orders" FOREIGN KEY ("id") REFERENCES public."customer"("id")
);
"#,
            ),
        ];
        let p =
            analyze_project("parse-more".into(), "ParseMore".into(), "/tmp/parse-more".into(), "disk".into(), files);
        let list = p.endpoints.iter().find(|e| e.handler == "list").expect("array-path endpoint");
        assert_eq!(list.path, "/api/items", "{:?}", p.endpoints);
        let create = p.endpoints.iter().find(|e| e.handler == "create").expect("path= endpoint");
        assert_eq!(create.path, "/api/items", "{:?}", p.endpoints);
        let svc = p.beans.iter().find(|b| b.name == "GenericService").expect("generic service bean");
        let pick = svc.methods.iter().find(|m| m.name == "pick").expect("pick method");
        assert_eq!(pick.returns, "T", "nested generic method type parameter: {pick:?}");
        assert!(pick.signature.contains("pick("), "{pick:?}");
        let topics: Vec<&str> = p.messages.iter().filter(|m| m.kind == "Kafka").map(|m| m.channel.as_str()).collect();
        assert!(topics.contains(&"orders.created") && topics.contains(&"orders.paid"), "{topics:?}");
        assert_eq!(p.server_port, "9090");
        assert_eq!(p.db_url, "jdbc:postgresql://db/shop");
        assert!(p.configs.iter().any(|c| c.key == "feature.enabled" && c.value.is_empty()), "{:?}", p.configs);
        let orders = p.tables.iter().find(|t| t.name == "orders").expect("quoted orders table");
        let col = |name: &str| {
            orders
                .columns
                .iter()
                .find(|c| c.name == name)
                .unwrap_or_else(|| panic!("missing column {name}: {:?}", orders.columns))
        };
        assert!(col("id").pk && col("id").fk == "customer", "{:?}", orders.columns);
        assert!(!col("unique").unique, "quoted keyword column must not be unique: {:?}", col("unique"));
        assert!(col("references").fk.is_empty(), "quoted keyword column must not be a FK: {:?}", col("references"));
        assert_eq!(col("first name").ty, "VARCHAR(20)");
    }

    #[test]
    fn tracks_field_method_and_message_source_lines() {
        let entity_src = r#"
package demo;
import jakarta.persistence.*;
@Entity
public class LineEntity {
    @Id
    private Long id;
    @Column(name = "label")
    private String label;
}
"#;
        let controller_src = r#"
package demo;
import org.springframework.web.bind.annotation.*;
@RestController
@RequestMapping("/lines")
public class LineController {
    @GetMapping("/list")
    public String
        list() { return "ok"; }
}
"#;
        let consumer_src = r#"
package demo;
import org.springframework.kafka.annotation.KafkaListener;
import org.springframework.stereotype.Component;
@Component
public class LineConsumer {
    @KafkaListener(topics = "lines.topic")
    public void on(String body) {}
}
"#;
        let files = vec![
            file("src/main/java/demo/LineEntity.java", entity_src),
            file("src/main/java/demo/LineController.java", controller_src),
            file("src/main/java/demo/LineConsumer.java", consumer_src),
        ];
        let p = analyze_project("lines".into(), "Lines".into(), "/tmp/lines".into(), "disk".into(), files);
        let line_of =
            |src: &str, needle: &str| -> u32 { src.lines().position(|l| l.contains(needle)).expect(needle) as u32 + 1 };
        let e = p.entities.iter().find(|e| e.name == "LineEntity").expect("entity");
        let id = e.fields.iter().find(|f| f.name == "id").expect("id field");
        assert_eq!(id.line, line_of(entity_src, "private Long id"), "{id:?}");
        let label = e.fields.iter().find(|f| f.name == "label").expect("label field");
        assert_eq!(label.line, line_of(entity_src, "private String label"), "{label:?}");
        let ep = p.endpoints.iter().find(|e| e.handler == "list").expect("endpoint");
        assert_eq!(ep.line, line_of(controller_src, "public String"), "{ep:?}");
        let msg = p.messages.iter().find(|m| m.channel == "lines.topic").expect("listener message");
        assert_eq!(msg.line, line_of(consumer_src, "public void on"), "{msg:?}");
        let service_src = r#"
package demo;
import org.springframework.stereotype.Service;
@Service
public class LineService {
    public String hello(String name) {
        return name;
    }
}
"#;
        let props_src = "# comment\nserver.port=9090\nspring.datasource.url=jdbc:postgresql://db/lines\n";
        let yaml_src = "spring:\n  application:\n    name: lines-app\n";
        let xml_src = "<persistence>\n  <!-- <property name=\"ignored\" value=\"x\"/> -->\n  <persistence-unit>\n    <properties>\n      <property name=\"hibernate.dialect\" value=\"org.hibernate.dialect.PostgreSQLDialect\"/>\n    </properties>\n  </persistence-unit>\n</persistence>\n";
        let files = vec![
            file("src/main/java/demo/LineService.java", service_src),
            file("src/main/resources/application.properties", props_src),
            file("src/main/resources/application.yml", yaml_src),
            file("src/main/resources/META-INF/persistence.xml", xml_src),
        ];
        let p2 = analyze_project("lines2".into(), "Lines2".into(), "/tmp/lines2".into(), "disk".into(), files);
        let svc = p2.beans.iter().find(|b| b.name == "LineService").expect("service bean");
        let hello = svc.methods.iter().find(|m| m.name == "hello").expect("hello method");
        assert_eq!(hello.line, line_of(service_src, "public String hello"), "{hello:?}");
        let port = p2.configs.iter().find(|c| c.key == "server.port").expect("port config");
        assert_eq!(port.line, line_of(props_src, "server.port=9090"), "{port:?}");
        let app_name = p2.configs.iter().find(|c| c.key == "spring.application.name").expect("yaml config");
        assert_eq!(app_name.line, line_of(yaml_src, "name: lines-app"), "{app_name:?}");
        let dialect = p2.configs.iter().find(|c| c.key == "hibernate.dialect").expect("xml config");
        assert_eq!(dialect.line, line_of(xml_src, "<property name=\"hibernate.dialect\""), "{dialect:?}");
        assert!(p2.configs.iter().all(|c| c.key != "ignored"), "commented property must be ignored: {:?}", p2.configs);
    }
}
