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

/// Spring's physical naming (Hibernate's `CamelCaseToUnderscoresNamingStrategy`): `itemName` →
/// `item_name`, while acronyms stay whole (`itemID` → `itemid`).
pub(crate) fn snake_case(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::with_capacity(name.len() + 4);
    for (i, c) in chars.iter().enumerate() {
        let boundary = i > 0
            && c.is_uppercase()
            && chars[i - 1].is_lowercase()
            && chars.get(i + 1).is_some_and(|next| next.is_lowercase());
        if boundary {
            out.push('_');
        }
        out.extend(c.to_lowercase());
    }
    out
}

/// The table or column name JPA derives when no annotation names it: Spring Boot converts to
/// snake_case, other JPA runtimes keep the Java name.
pub(crate) fn implicit_name(framework: &str, name: &str) -> String {
    if framework.starts_with("Spring") { snake_case(name) } else { name.to_string() }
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
    /// Initializer source text (`"orders"` in `String TOPIC = "orders"`), empty when there is none.
    init: String,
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
    /// Annotated parameters: name and annotations.
    param_anns: Vec<(String, Vec<Ann>)>,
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
    /// Extended and implemented types: simple name and simple type arguments.
    supers: Vec<(String, Vec<String>)>,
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
    /// The class it extends, if any.
    fn superclass(&self) -> Option<&str> {
        let h = self.header.trim_start();
        let after = if h.starts_with('<') { &h[find_matching(h.as_bytes(), 0, b'<', b'>')? + 1..] } else { h };
        (self.kind == "class" && after.trim_start().starts_with("extends"))
            .then(|| self.supers.first().map(|(n, _)| n.as_str()))
            .flatten()
    }
}

/// Direct supertypes in a type header (`<T> extends Base<T> implements A, B<C>`).
fn parse_supers(header: &str) -> Vec<(String, Vec<String>)> {
    let b = header.as_bytes();
    let mut depth = 0i32;
    let mut i = 0usize;
    let mut start: Option<usize> = None;
    let mut spans: Vec<(usize, usize)> = Vec::new();
    while i < b.len() {
        match b[i] {
            b'<' | b'(' => depth += 1,
            b'>' | b')' => depth -= 1,
            _ if depth == 0 && is_ident(b[i]) => {
                let (word, ni) = read_ident(b, i);
                if word.is_empty() {
                    i += 1;
                    continue;
                }
                if matches!(word.as_str(), "extends" | "implements" | "permits") {
                    if let Some(s) = start.take() {
                        spans.push((s, i));
                    }
                    if word != "permits" {
                        start = Some(ni);
                    }
                }
                i = ni;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    if let Some(s) = start {
        spans.push((s, header.len()));
    }
    spans
        .iter()
        .flat_map(|(s, e)| split_top(&header[*s..*e], ','))
        .filter_map(|raw| {
            let name = simple_type(&raw);
            let args = match (raw.find('<'), raw.rfind('>')) {
                (Some(lt), Some(gt)) if gt > lt => {
                    split_top(&raw[lt + 1..gt], ',').iter().map(|a| simple_type(a)).collect()
                }
                _ => Vec::new(),
            };
            (!name.is_empty()).then_some((name, args))
        })
        .collect()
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
    let mut param_anns = Vec::new();
    for p in split_top(&params_raw, ',') {
        if let Some(parsed) = parse_param(&p) {
            let (anns, _) = parse_annotations(p.trim().as_bytes(), 0);
            if !anns.is_empty() {
                param_anns.push((parsed.1.clone(), anns));
            }
            params.push(parsed);
        }
    }
    Some(PMethod {
        name,
        returns: if returns.is_empty() { "void".into() } else { returns },
        params,
        param_anns,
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
    let init_of = |decl: &str| find_top_eq_str(decl).map(|eq| decl[eq + 1..].trim().to_string()).unwrap_or_default();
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
    out.push(PField {
        name,
        ty: ty.clone(),
        line,
        anns: anns.to_vec(),
        static_field,
        transient_field,
        init: init_of(first),
    });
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
                init: init_of(extra),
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

/// Parse a `class`/`interface`/`enum`/`record` declaration whose keyword starts at `i`.
/// Returns the type, the types nested in it, and the offset after its body.
fn parse_type_decl(
    b: &[u8],
    i: usize,
    anns: Vec<Ann>,
    base_offset: usize,
    src: &str,
) -> Option<(PType, Vec<PType>, usize)> {
    let (kind, ki) = read_ident(b, i);
    if !matches!(kind.as_str(), "class" | "interface" | "enum" | "record") {
        return None;
    }
    let (name, ni) = read_ident(b, skip_ws(b, ki));
    if name.is_empty() {
        return None;
    }
    // header end `{` before `;`
    let mut h = ni;
    while h < b.len() && b[h] != b'{' {
        if b[h] == b'"' || b[h] == b'\'' {
            h = skip_literal(b, h);
            continue;
        }
        // annotation arguments in a record header may hold braces
        if b[h] == b'(' {
            h = find_matching(b, h, b'(', b')')? + 1;
            continue;
        }
        if b[h] == b';' {
            return None;
        }
        h += 1;
    }
    if h >= b.len() {
        return None;
    }
    let close = find_matching(b, h, b'{', b'}')?;
    let header = String::from_utf8_lossy(&b[ni..h]).trim().to_string();
    let line = line_of(src, base_offset + i);
    let (mut fields, methods, nested) = parse_members(&b[h + 1..close], base_offset + h + 1, src);
    if kind == "record"
        && let Some(open) = header.find('(')
        && let Some(end) = find_matching(header.as_bytes(), open, b'(', b')')
    {
        let components = split_top(&header[open + 1..end], ',').into_iter().filter_map(|raw| {
            let raw = raw.trim().to_string();
            let (anns, _) = parse_annotations(raw.as_bytes(), 0);
            parse_param(&raw).map(|(ty, name)| PField { name, ty, line, anns, ..Default::default() })
        });
        fields.splice(0..0, components);
    }
    let supers = parse_supers(&header);
    let ty =
        PType { name, kind, anns, header, supers, fields, methods, line, file: String::new(), package: String::new() };
    Some((ty, nested, close + 1))
}

type Members = (Vec<PField>, Vec<PMethod>, Vec<PType>);

fn parse_members(body: &[u8], base_offset: usize, src: &str) -> Members {
    let mut fields = Vec::new();
    let mut methods = Vec::new();
    let mut nested = Vec::new();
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
        if let Some((ty, inner, next)) = parse_type_decl(body, i, anns.clone(), base_offset, src) {
            nested.push(ty);
            nested.extend(inner);
            i = next;
            continue;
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
    (fields, methods, nested)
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
        if matches!(word.as_str(), "class" | "interface" | "enum" | "record") {
            let Some((ty, nested, next)) = parse_type_decl(b, i, std::mem::take(&mut pending), 0, &src) else {
                i = wi;
                continue;
            };
            for mut t in std::iter::once(ty).chain(nested) {
                t.file = path.to_string();
                t.package = package.clone();
                types.push(t);
            }
            i = next;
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
    /// Versions named in `<dependencyManagement>`: (group, artifact, version).
    managed: Vec<(String, String, String)>,
    properties: HashMap<String, String>,
}

/// Replace `${name}` with its property, following nested properties; unknown ones stay as written.
fn resolve_props(value: &str, props: &HashMap<String, String>) -> String {
    let mut out = value.to_string();
    for _ in 0..5 {
        let Some(start) = out.find("${") else { break };
        let Some(end) = out[start..].find('}').map(|e| start + e) else { break };
        let Some(v) = props.get(&out[start + 2..end]) else { break };
        out = format!("{}{v}{}", &out[..start], &out[end + 1..]);
    }
    out
}

/// One project's build out of all its Maven / Gradle files: the root build names the project,
/// every module adds its dependencies, and property versions are resolved.
fn merge_builds(files: &[RawFile]) -> BuildInfo {
    let mut found: Vec<(usize, &str, &RawFile)> = files
        .iter()
        .filter(|f| !is_test_path(&f.path))
        .filter_map(|f| {
            let name = f.path.rsplit('/').next().unwrap_or(&f.path);
            matches!(name, "pom.xml" | "build.gradle" | "build.gradle.kts").then_some((
                f.path.matches('/').count(),
                name,
                f,
            ))
        })
        .collect();
    // The build nearest the root leads; a Maven and a Gradle build side by side describe the same project.
    found.sort_by_key(|(depth, name, _)| (*depth, *name == "pom.xml"));
    let maven = found.first().is_some_and(|(_, name, _)| *name == "pom.xml");
    let mut root = BuildInfo::default();
    for (i, (_, _, f)) in found.iter().filter(|(_, name, _)| (*name == "pom.xml") == maven).enumerate() {
        let info = if maven { parse_pom(&f.content) } else { parse_gradle(&f.content) };
        if i == 0 {
            root = info;
            continue;
        }
        if root.framework.is_empty() {
            root.framework = info.framework;
        }
        if root.framework_version.is_empty() {
            root.framework_version = info.framework_version;
        }
        if root.java_version.is_empty() {
            root.java_version = info.java_version;
        }
        root.dependencies.extend(info.dependencies);
        root.managed.extend(info.managed);
        for (k, v) in info.properties {
            root.properties.entry(k).or_insert(v);
        }
    }
    for f in files.iter().filter(|f| f.path.ends_with("gradle.properties")) {
        for line in f.content.lines().filter(|l| !l.trim_start().starts_with('#')) {
            if let Some((k, v)) = line.split_once('=') {
                root.properties.entry(k.trim().to_string()).or_insert_with(|| v.trim().to_string());
            }
        }
    }
    let props = std::mem::take(&mut root.properties);
    let managed: HashMap<(String, String), String> = root
        .managed
        .iter()
        .map(|(g, a, v)| ((resolve_props(g, &props), resolve_props(a, &props)), resolve_props(v, &props)))
        .collect();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut deps = Vec::new();
    for mut d in std::mem::take(&mut root.dependencies) {
        d.group = resolve_props(&d.group, &props);
        d.artifact = resolve_props(&d.artifact, &props);
        d.version = resolve_props(&d.version, &props);
        if d.version.is_empty()
            && let Some(v) = managed.get(&(d.group.clone(), d.artifact.clone()))
        {
            d.version = v.clone();
        }
        if seen.insert((d.group.clone(), d.artifact.clone())) {
            deps.push(d);
        }
    }
    root.dependencies = deps;
    root.framework_version = resolve_props(&root.framework_version, &props);
    root.java_version = normalize_java_version(&resolve_props(&root.java_version, &props));
    root.group_id = resolve_props(&root.group_id, &props);
    root.artifact_id = resolve_props(&root.artifact_id, &props);
    root
}

/// The module folder a file belongs to, empty for the root one.
fn module_of(path: &str) -> &str {
    path.find("src/").map(|at| path[..at].trim_end_matches('/')).unwrap_or("")
}

/// Operations of the OpenAPI files in a project: (module, operationId, method, path).
fn openapi_operations(files: &[RawFile]) -> Vec<(String, String, String, String)> {
    let mut out = Vec::new();
    for f in files.iter().filter(|f| f.path.ends_with(".yml") || f.path.ends_with(".yaml")) {
        if is_test_path(&f.path) || !f.content.lines().take(5).any(|l| l.starts_with("openapi:")) {
            continue;
        }
        let mut items = Vec::new();
        parse_yaml(&f.path, &f.content, &mut items);
        for c in items {
            // paths./owners/{id}.get.operationId
            let Some(op) = c.key.strip_prefix("paths.").and_then(|k| k.strip_suffix(".operationId")) else { continue };
            let Some((path, verb)) = op.rsplit_once('.') else { continue };
            out.push((module_of(&f.path).to_string(), c.value, verb.to_uppercase(), path.to_string()));
        }
    }
    out
}

/// Test sources (`src/test`, `src/integrationTest`, `src/it`): listed in Source, kept out of the model.
pub(crate) fn is_test_path(path: &str) -> bool {
    let segs: Vec<&str> = path.split('/').collect();
    segs.windows(2).any(|w| w[0] == "src" && (w[1] == "it" || w[1].to_ascii_lowercase().contains("test")))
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
    if let Some(start) = content.find("<properties>")
        && let Some(end) = content[start..].find("</properties>")
    {
        for chunk in content[start + "<properties>".len()..start + end].split("</") {
            if let Some((name, value)) = chunk.rsplit_once('<').and_then(|(_, open)| open.split_once('>')) {
                info.properties.insert(name.trim().to_string(), value.trim().to_string());
            }
        }
    }
    let version = xml_tag(&own, "version");
    if !version.is_empty() {
        info.properties.insert("project.version".into(), version);
    }
    // Managed entries only name versions; they are no dependencies of the project.
    let direct = strip_xml_block(&strip_xml_block(content, "dependencyManagement"), "plugins");
    let mut rest = content;
    while let Some(s) = rest.find("<dependency>") {
        rest = &rest[s + "<dependency>".len()..];
        let Some(e) = rest.find("</dependency>") else { break };
        let block = &rest[..e];
        let (g, a, v) = (xml_tag(block, "groupId"), xml_tag(block, "artifactId"), xml_tag(block, "version"));
        if v.is_empty() {
            continue;
        }
        if info.framework.is_empty() && g.contains("springframework.boot") {
            info.framework = "Spring Boot".into();
            info.framework_version = v.clone();
        }
        info.managed.push((g, a, v));
    }
    let mut rest = direct.as_str();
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

/// Whether a file holds application settings: translations and tool settings are not configuration.
fn is_settings_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let Some((stem, ext)) = name.rsplit_once('.') else { return false };
    if is_test_path(path) {
        return false;
    }
    let lower = stem.to_ascii_lowercase();
    match ext {
        "properties" => {
            let translated = stem
                .rsplit_once('_')
                .is_some_and(|(_, tag)| tag.len() == 2 && tag.chars().all(|c| c.is_ascii_alphabetic()));
            !translated
                && !["messages", "validationmessages", "labels", "i18n"].iter().any(|p| lower.starts_with(p))
                && !lower.contains("maven")
                && !lower.contains("gradle")
        }
        "yml" | "yaml" => {
            lower == "application"
                || lower.starts_with("application-")
                || lower == "bootstrap"
                || lower.starts_with("bootstrap-")
        }
        _ => false,
    }
}

/// Replace `${key}` / `${key:default}` with the configured value or the default.
fn resolve_placeholders(value: &str, configs: &[ConfigItem]) -> String {
    let mut out = value.to_string();
    for _ in 0..5 {
        let Some(start) = out.find("${") else { break };
        let Some(end) = find_matching(out.as_bytes(), start + 1, b'{', b'}') else { break };
        let inner = out[start + 2..end].to_string();
        let (key, default) = inner.split_once(':').map(|(k, d)| (k, Some(d))).unwrap_or((&inner, None));
        let found = configs.iter().find(|c| c.key == key).map(|c| c.value.as_str()).or(default);
        let Some(v) = found else { break };
        out = format!("{}{v}{}", &out[..start], &out[end + 1..]);
    }
    out
}

fn push_config(out: &mut Vec<ConfigItem>, file: &str, key: &str, value: &str, line: u32) {
    if key.is_empty() {
        return;
    }
    let val = value.trim().trim_matches('"').trim_matches('\'').to_string();
    // YAML documents and lists may repeat a key: every row keeps its own id.
    let mut id = format!("{file}:{key}");
    if out.iter().rev().take_while(|c| c.file == file).any(|c| c.id == id) {
        id = format!("{id}@{line}");
    }
    out.push(ConfigItem {
        id,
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
    // (indent, key or `[index]`)
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut counters: HashMap<String, usize> = HashMap::new();
    let mut block_scalar: Option<usize> = None;
    let join = |stack: &[(usize, String)], key: &str| -> String {
        let mut full = String::new();
        for part in stack.iter().map(|(_, p)| p.as_str()).chain(std::iter::once(key)) {
            if !full.is_empty() && !part.is_empty() && !part.starts_with('[') {
                full.push('.');
            }
            full.push_str(part);
        }
        full
    };
    for (line_idx, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut indent = line.len() - line.trim_start().len();
        // the text of a `key: |` block is a value, not more keys
        if let Some(owner) = block_scalar {
            if indent > owner {
                continue;
            }
            block_scalar = None;
        }
        if trimmed == "---" {
            stack.clear();
            counters.clear();
            continue;
        }
        let line_no = line_idx as u32 + 1;
        let mut rest = trimmed;
        while rest == "-" || rest.starts_with("- ") {
            stack.retain(|(ind, seg)| *ind < indent || (*ind == indent && !seg.starts_with('[')));
            let list = join(&stack, "");
            let n = counters.entry(list).or_insert(0);
            stack.push((indent, format!("[{n}]")));
            *n += 1;
            let after = rest[1..].trim_start();
            indent += rest.len() - after.len();
            rest = after;
        }
        if rest.is_empty() {
            continue;
        }
        let Some(colon) = yaml_mapping_colon(rest) else {
            if rest.len() != trimmed.len() {
                push_config(out, file, &join(&stack, ""), strip_yaml_comment(rest), line_no);
            }
            continue;
        };
        let key = rest[..colon].trim().trim_matches('"').trim_matches('\'');
        let value = strip_yaml_comment(rest[colon + 1..].trim());
        while stack.last().is_some_and(|(ind, _)| *ind >= indent) {
            stack.pop();
        }
        if value.starts_with(['|', '>']) {
            block_scalar = Some(indent);
        } else if value.is_empty() {
            stack.push((indent, key.to_string()));
        } else {
            push_config(out, file, &join(&stack, key), value, line_no);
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
        }
    }
    let label = url_label.or(jndi_label).or(dialect_label).or(other_label).unwrap_or_default();
    let chosen = [url, jndi, dialect].into_iter().find(|v| !v.is_empty()).unwrap_or_default();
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
            if first_word.starts_with("index(")
                || first_word.starts_with("key(")
                || matches!(first_word, "key" | "index" | "check" | "fulltext" | "spatial" | "exclude")
            {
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
    matches!(name, "Entity" | "MappedSuperclass" | "Embeddable" | "Document" | "Table")
}

/// Whether the entity has a table (or collection) of its own; mapped superclasses and embeddables do not.
pub(crate) fn is_persistent(e: &Entity) -> bool {
    !e.annotations.iter().any(|a| a == "@MappedSuperclass" || a == "@Embeddable")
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
        "HEAD" => Some("HEAD"),
        "OPTIONS" => Some("OPTIONS"),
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

/// Calls in a body as `(receiver, method, position)`, in source order: `receiver.method(..)`,
/// `this.field.method(..)` and `receiver::method`. A call on the class itself (`helper(..)`,
/// `this.helper(..)`, `this::helper`) has an empty receiver.
fn find_calls(body: &str) -> Vec<(String, String, usize)> {
    let b = body.as_bytes();
    // `.name` / `::name` after `at`: (name, offset after it, whether it is called or referenced)
    let member = |at: usize| -> Option<(String, usize, bool)> {
        let p = skip_ws(b, at);
        let reference = b[p.min(b.len())..].starts_with(b"::");
        if !reference && b.get(p) != Some(&b'.') {
            return None;
        }
        let mut at = skip_ws(b, p + if reference { 2 } else { 1 });
        // explicit type arguments: Entity.<Entity>listAll()
        if b.get(at) == Some(&b'<')
            && let Some(close) = find_matching(b, at, b'<', b'>')
        {
            at = skip_ws(b, close + 1);
        }
        let (name, after) = read_ident(b, at);
        let called = reference || b.get(skip_ws(b, after)) == Some(&b'(');
        (!name.is_empty()).then_some((name, after, called))
    };
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'"' || b[i] == b'\'' {
            i = skip_literal(b, i);
            continue;
        }
        if !(b[i].is_ascii_alphabetic() || b[i] == b'_' || b[i] == b'$') {
            i += 1;
            continue;
        }
        if i > 0 && (is_ident(b[i - 1]) || b[i - 1] == b'.' || b[i - 1] == b':' && i > 1 && b[i - 2] == b':') {
            i += 1;
            continue;
        }
        let (recv, after_recv) = read_ident(b, i);
        match member(after_recv) {
            Some((first, _, true)) if recv == "this" => out.push((String::new(), first, i)),
            Some((first, _, true)) => out.push((recv, first, i)),
            Some((first, after, false)) if recv == "this" => {
                if let Some((method, _, true)) = member(after) {
                    out.push((first, method, i));
                }
            }
            Some(_) => {}
            None if b.get(skip_ws(b, after_recv)) == Some(&b'(') => out.push((String::new(), recv, i)),
            None => {}
        }
        i = after_recv.max(i + 1);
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

/// Whether a `@Resource` lookup names a JMS destination rather than a connection factory or datasource.
fn is_destination(lookup: &str) -> bool {
    let l = lookup.to_ascii_lowercase();
    !l.contains("factory") && (l.contains("queue") || l.contains("topic") || l.contains("/jms/"))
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
            | b'>' => break,
            _ => i -= 1,
        }
    }
    i
}

/// Message-producing calls in a method body, in source order. Recognises Kafka `send`,
/// RabbitMQ `convertAndSend` and JMS `send`/`convertAndSend` on JMS-typed or producer
/// receivers (including chained `context.createProducer().send(...)`), skipping Kafka
/// and RabbitMQ receivers in the JMS pass and arbitrary fluent `.send(...)` chains.
///
/// `value` reads a constant or configured field; a destination only known at run time is shown as `{name}`.
fn detect_message_sends(
    body: &str,
    field_type: &dyn Fn(&str) -> String,
    jms_queue: &str,
    value: &dyn Fn(&str) -> Option<String>,
) -> Vec<DetectedSend> {
    let mut out = Vec::new();
    let destination = |expr: &str| -> Option<String> {
        let mut expr = expr.trim().to_string();
        // new ProducerRecord<>(TOPIC, key, event)
        if expr.starts_with("new ")
            && let Some(open) = expr.find('(')
        {
            expr = split_top(expr[open + 1..].trim_end_matches(')'), ',').first()?.trim().to_string();
        }
        if let Some(v) = value(&expr) {
            return Some(v);
        }
        if let Some(q) = quoted_strings(&expr).into_iter().next() {
            return Some(q);
        }
        let name = expr.strip_prefix("this.").unwrap_or(&expr);
        (!name.is_empty() && name.bytes().all(|b| is_ident(b) || b == b'.')).then(|| format!("{{{name}}}"))
    };
    for (recv, method, pos) in find_calls(body) {
        let recv_lower = recv.to_ascii_lowercase();
        let recv_ty = field_type(&recv).to_ascii_lowercase();
        let is_kafka = recv_lower.contains("kafka") || recv_ty.contains("kafka");
        let is_rabbit = recv_lower.contains("rabbit") || recv_ty.contains("rabbit");
        if method == "send" && is_kafka {
            let args = call_args(body, pos);
            if let Some(channel) = split_top(&args, ',').first().and_then(|a| destination(a)) {
                out.push(DetectedSend { pos, kind: "Kafka", channel, routing: String::new() });
            }
        } else if method == "convertAndSend" && is_rabbit {
            let args = call_args(body, pos);
            let args = split_top(&args, ',');
            // convertAndSend(queue, message) or (exchange, routingKey, message, ..)
            if args.len() > 1
                && let Some(channel) = destination(&args[0])
            {
                let routing = if args.len() > 2 { destination(&args[1]).unwrap_or_default() } else { String::new() };
                out.push(DetectedSend { pos, kind: "RabbitMQ", channel, routing });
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
            // send(queue, message) names its queue; send(message) goes to the injected one
            let first = split_top(&args, ',').into_iter().next().unwrap_or_default();
            let ch = value(&first)
                .or_else(|| (!jms_queue.is_empty()).then(|| jms_queue.to_string()))
                .or_else(|| destination(&first))
                .unwrap_or_default();
            if !ch.is_empty() {
                out.push(DetectedSend { pos, kind: "JMS", channel: ch, routing: String::new() });
            }
        }
    }
    out.sort_by_key(|s| s.pos);
    out
}

/// Broker and destination of a MicroProfile Reactive Messaging channel; `None` for an in-memory one.
fn reactive_channel(name: &str, incoming: bool, configs: &[ConfigItem]) -> Option<(&'static str, String)> {
    let prefix = format!("mp.messaging.{}.{name}.", if incoming { "incoming" } else { "outgoing" });
    let read = |key: &str| {
        configs.iter().find(|c| c.key == format!("{prefix}{key}")).map(|c| resolve_placeholders(&c.value, configs))
    };
    let connector = read("connector")?;
    let kind = if connector.contains("rabbit") || connector.contains("amqp") {
        "RabbitMQ"
    } else if connector.contains("jms") {
        "JMS"
    } else {
        "Kafka"
    };
    let target = ["topic", "queue.name", "exchange.name", "address", "destination"].iter().find_map(|k| read(k));
    Some((kind, target.unwrap_or_else(|| name.to_string())))
}

/// `emitter.send(..)` on an injected `@Channel("name") Emitter`, by field or constructor parameter.
fn emitter_sends(t: &PType, m: &PMethod, configs: &[ConfigItem]) -> Vec<DetectedSend> {
    let channel_of = |recv: &str| -> Option<String> {
        let field = t.fields.iter().find(|f| f.name == recv && f.ty.contains("Emitter"))?;
        field.ann("Channel").and_then(|a| a.arg("value")).or_else(|| {
            let ctor = t.methods.iter().filter(|c| c.name == t.name);
            ctor.flat_map(|c| c.param_anns.iter())
                .find(|(n, _)| n == recv)
                .and_then(|(_, anns)| anns.iter().find(|a| a.name == "Channel").and_then(|a| a.arg("value")))
        })
    };
    find_calls(&m.body)
        .into_iter()
        .filter(|(_, method, _)| method.starts_with("send"))
        .filter_map(|(recv, _, pos)| {
            let (kind, channel) = reactive_channel(&channel_of(&recv)?, false, configs)?;
            Some(DetectedSend { pos, kind, channel, routing: String::new() })
        })
        .collect()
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

/// Follows calls from one method through the injected beans, writing the steps of a flow.
struct FlowTracer<'a> {
    index: &'a TypeIndex<'a>,
    beans: &'a HashMap<String, &'a Bean>,
    field_types: &'a HashMap<String, HashMap<String, String>>,
    entities: &'a [Entity],
    configs: &'a [ConfigItem],
    visited: HashSet<(String, String)>,
    steps: Vec<FlowStep>,
    counter: usize,
}

const MAX_FLOW_STEPS: usize = 40;

impl FlowTracer<'_> {
    fn step(&mut self, kind: &str, label: &str, detail: &str, file: &str, line: u32) {
        flow_push_step(&mut self.steps, &mut self.counter, kind, label, detail, file, line);
    }

    fn table_of(&self, entity: &str) -> Option<String> {
        self.entities.iter().find(|e| e.name == entity).map(|e| e.table.clone())
    }

    fn trace(&mut self, bean: &str, method: &str, depth: usize) {
        if depth > 6 || self.steps.len() >= MAX_FLOW_STEPS || !self.visited.insert((bean.into(), method.into())) {
            return;
        }
        let index = self.index;
        let Some((t, m)) = index.get(bean).and_then(|t| index.method(t, method)) else { return };
        let types = self.field_types.get(bean);
        let jms_queue = t
            .fields
            .iter()
            .find_map(|f| f.ann("Resource").and_then(|r| r.arg("lookup")).filter(|v| is_destination(v)))
            .unwrap_or_default();
        let ftype = |recv: &str| -> String {
            types.and_then(|m| m.get(recv)).map(|s| simple_type(s).to_ascii_lowercase()).unwrap_or_default()
        };
        let value = |expr: &str| index.string_value(expr, t, 0).map(|v| resolve_placeholders(&v, self.configs));
        let mut sends = detect_message_sends(&m.body, &ftype, &jms_queue, &value);
        sends.extend(emitter_sends(t, m, self.configs));
        sends.sort_by_key(|s| s.pos);
        let mut sends = sends.into_iter().peekable();
        let mut local: HashSet<(String, String)> = HashSet::new();
        for (recv, called, pos) in find_calls(&m.body) {
            while let Some(send) = sends.next_if(|s| s.pos <= pos) {
                flow_push_message(&mut self.steps, &mut self.counter, &send, &t.file, m.line);
            }
            if self.steps.len() >= MAX_FLOW_STEPS {
                return;
            }
            if recv.is_empty() {
                // a helper of the class itself: its calls belong to this step
                if called != t.name && called != m.name {
                    self.trace(bean, &called, depth + 1);
                }
                continue;
            }
            let lower = ftype(&recv);
            if called.starts_with("send") || called == "convertAndSend" {
                let sender = format!("{} {lower}", recv.to_ascii_lowercase());
                let brokers =
                    ["kafka", "rabbit", "jms", "producer", "messagesender", "queuesender", "topicsender", "emitter"];
                if brokers.iter().any(|b| sender.contains(b)) {
                    continue;
                }
            }
            let Some(target) = types.and_then(|m| m.get(&recv)).cloned() else {
                // Panache active records call the database on the entity itself
                let record = index.get(&recv).and_then(|e| e.superclass()).is_some_and(|p| p.starts_with("Panache"));
                if record
                    && let Some(table) = self.table_of(&recv)
                    && local.insert((recv.clone(), called.clone()))
                {
                    self.step("db", &format!("DB · {table}"), &format!("{recv}.{called}()"), &t.file, m.line);
                }
                continue;
            };
            let Some(next) = self.beans.get(&target).copied() else {
                let store = match lower.as_str() {
                    "entitymanager" | "session" => "EntityManager",
                    "jdbctemplate" | "namedparameterjdbctemplate" | "jdbcclient" | "jdbcoperations" => "JDBC",
                    "mongotemplate" | "reactivemongotemplate" => "MongoDB",
                    _ => continue,
                };
                let in_repository = self.beans.get(bean).is_some_and(|b| b.layer == "data");
                if !in_repository && local.insert((target, called.clone())) {
                    self.step("db", &format!("DB · {store}"), &format!("{recv}.{called}()"), &t.file, m.line);
                }
                continue;
            };
            if target == bean || !local.insert((target.clone(), called.clone())) {
                continue;
            }
            let (file, line) = index
                .get(&target)
                .and_then(|ct| index.method(ct, &called))
                .map(|(ct, cm)| (ct.file.clone(), cm.line))
                .unwrap_or_else(|| (next.file.clone(), next.line));
            self.step(
                flow_layer_kind(&next.layer),
                &format!("{target}.{called}()"),
                &format!("{} · {}", next.stereotype, next.description),
                &file,
                line,
            );
            if next.layer == "data" {
                let entity = if next.entity.is_empty() { "database" } else { &next.entity };
                let table = self.table_of(entity).unwrap_or_else(|| snake_case(entity));
                self.step("db", &format!("DB · {table}"), &format!("JPA / SQL query on {entity}"), &file, line);
            } else if next.stereotype != "Configuration" {
                self.trace(&target, &called, depth + 1);
            }
        }
        for send in sends {
            flow_push_message(&mut self.steps, &mut self.counter, &send, &t.file, m.line);
        }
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

/// Project types by simple name, with their inheritance.
struct TypeIndex<'a> {
    by_name: HashMap<&'a str, &'a PType>,
}

impl<'a> TypeIndex<'a> {
    fn new(types: &'a [PType]) -> Self {
        let mut by_name: HashMap<&str, &PType> = HashMap::new();
        // Of one name, an entity wins, then an annotated class, then a plain one (a DTO, a nested builder).
        let entities = types.iter().filter(|t| t.anns.iter().any(|a| is_entity_ann(&a.name)));
        for t in entities.chain(types.iter().filter(|t| !t.anns.is_empty())).chain(types.iter()) {
            by_name.entry(t.name.as_str()).or_insert(t);
        }
        Self { by_name }
    }
    fn get(&self, name: &str) -> Option<&'a PType> {
        self.by_name.get(name).copied()
    }
    /// Superclasses found in the project, nearest first, and the first one that is not in it.
    fn superclasses(&self, t: &'a PType) -> (Vec<&'a PType>, Option<&'a str>) {
        let mut chain: Vec<&PType> = Vec::new();
        let mut cur = t;
        while let Some(parent) = cur.superclass() {
            match self.get(parent) {
                Some(p) if p.name != t.name && !chain.iter().any(|c| c.name == p.name) => {
                    chain.push(p);
                    cur = p;
                }
                Some(_) => break,
                None => return (chain, Some(parent)),
            }
        }
        (chain, None)
    }
    /// Every supertype found in the project, nearest first.
    fn ancestors(&self, t: &'a PType) -> Vec<&'a PType> {
        let mut out: Vec<&PType> = Vec::new();
        let mut queue: Vec<&PType> = vec![t];
        while let Some(cur) = queue.pop() {
            for (name, _) in &cur.supers {
                if let Some(p) = self.get(name)
                    && p.name != t.name
                    && !out.iter().any(|o| o.name == p.name)
                {
                    out.push(p);
                    queue.insert(0, p);
                }
            }
        }
        out
    }
    /// A method of the type or, when it only inherits it, of the nearest supertype that has a body for it.
    fn method(&self, t: &'a PType, name: &str) -> Option<(&'a PType, &'a PMethod)> {
        let own = |t: &'a PType| t.methods.iter().find(|m| m.name == name).map(|m| (t, m));
        let inherited = || self.ancestors(t).into_iter().filter_map(own).find(|(_, m)| !m.body.is_empty());
        own(t).filter(|(_, m)| !m.body.is_empty()).or_else(inherited).or_else(|| own(t))
    }
    /// String constants and `@Value` fields: a literal, `CONST`, `Type.CONST` or a `+` of them.
    fn string_value(&self, expr: &str, scope: &PType, depth: usize) -> Option<String> {
        let expr = expr.trim();
        if depth > 6 || expr.is_empty() {
            return None;
        }
        let parts = split_top(expr, '+');
        if parts.len() > 1 {
            return parts.iter().map(|p| self.string_value(p, scope, depth + 1)).collect();
        }
        if expr.starts_with('"') {
            return Some(unquote(expr));
        }
        if !expr.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '.')) {
            return None;
        }
        let expr = expr.strip_prefix("this.").unwrap_or(expr);
        let segs: Vec<&str> = expr.split('.').collect();
        let (owner, name) = match segs.as_slice() {
            [name] => (Some(scope), *name),
            [.., ty, name] => (self.get(ty), *name),
            [] => return None,
        };
        let in_type = |t: &PType| -> Option<String> {
            let f = t.fields.iter().find(|f| f.name == name)?;
            if let Some(v) = f.ann("Value").and_then(|a| a.arg("value")) {
                return Some(v);
            }
            if let Some(key) = f.ann("ConfigProperty").and_then(|a| a.arg("name")) {
                return Some(format!("${{{key}}}"));
            }
            // an injected JMS destination
            if let Some(name) = f.ann("Resource").and_then(|a| a.arg("lookup").or_else(|| a.arg("mappedName"))) {
                return Some(name);
            }
            self.string_value(&f.init, t, depth + 1)
        };
        if let Some(v) = owner.and_then(in_type) {
            return Some(v);
        }
        // `import static`: the name alone, when only one type declares it
        if segs.len() == 1 && name.chars().all(|c| c.is_ascii_uppercase() || c == '_' || c.is_ascii_digit()) {
            let mut found = self.by_name.values().filter_map(|t| in_type(t));
            return found.next().filter(|_| found.next().is_none());
        }
        None
    }
    /// Annotation arguments with string constants replaced by their literals.
    fn inline_constants(&self, args: &str, scope: &PType) -> String {
        let literal = |v: &str| -> String {
            let v = v.trim();
            if v.starts_with('"') && split_top(v, '+').len() == 1 {
                return v.to_string();
            }
            self.string_value(v, scope, 0).map(|s| format!("\"{s}\"")).unwrap_or_else(|| v.to_string())
        };
        split_top(args, ',')
            .iter()
            .map(|part| {
                let (key, value) = match top_level_eq(part) {
                    Some(eq) => (format!("{} = ", part[..eq].trim()), part[eq + 1..].trim()),
                    None => (String::new(), part.trim()),
                };
                let list = value.strip_prefix('{').and_then(|v| v.strip_suffix('}'));
                let value = match list {
                    Some(inner) => {
                        format!(
                            "{{{}}}",
                            split_top(inner, ',').iter().map(|v| literal(v)).collect::<Vec<_>>().join(", ")
                        )
                    }
                    None => literal(value),
                };
                format!("{key}{value}")
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Generic repository supertypes (Spring Data, Panache, Jakarta Data): the first type argument is the entity.
fn is_repository_base(name: &str) -> bool {
    name == "Repository"
        || name == "JpaSpecificationExecutor"
        || name.starts_with("PanacheRepository")
        || name.starts_with("PanacheMongoRepository")
        || (name.ends_with("Repository")
            && [
                "Crud",
                "Jpa",
                "Paging",
                "Mongo",
                "R2dbc",
                "Reactive",
                "Elasticsearch",
                "Cassandra",
                "Neo4j",
                "Redis",
                "Basic",
                "Revision",
            ]
            .iter()
            .any(|p| name.contains(p)))
}

/// The bean type behind `Optional<X>`, `Provider<X>`, `List<X>`…, else the type itself.
fn injected_type(ty: &str) -> String {
    let base = simple_type(ty);
    let wraps = matches!(
        base.as_str(),
        "List" | "Set" | "Collection" | "Instance" | "Provider" | "ObjectProvider" | "Optional" | "Lazy"
    );
    if wraps { generic_arg(ty) } else { base }
}

fn is_mapping_ann(name: &str) -> bool {
    relation_kind(name).is_some()
        || matches!(
            name,
            "Id" | "EmbeddedId"
                | "Embedded"
                | "Column"
                | "JoinColumn"
                | "GeneratedValue"
                | "Transient"
                | "JoinTable"
                | "Enumerated"
                | "ElementCollection"
        )
}

/// Fields with their mapping annotations; the flag says they sit on the getter (JPA property access).
fn mapped_fields(t: &PType) -> Vec<(PField, bool)> {
    t.fields
        .iter()
        .map(|f| {
            let mut f = f.clone();
            if f.anns.iter().any(|a| is_mapping_ann(&a.name)) {
                return (f, false);
            }
            let getter = t.methods.iter().find(|m| {
                m.params.is_empty()
                    && m.name
                        .strip_prefix("get")
                        .or_else(|| m.name.strip_prefix("is"))
                        .is_some_and(|p| p.eq_ignore_ascii_case(&f.name))
            });
            let anns: Vec<Ann> = getter
                .map(|g| g.anns.iter().filter(|a| is_mapping_ann(&a.name)).cloned().collect())
                .unwrap_or_default();
            let on_getter = !anns.is_empty();
            f.anns.extend(anns);
            (f, on_getter)
        })
        .collect()
}

/// `@AttributeOverride(name = "x", column = @Column(name = "y"))` pairs of an embedded field.
fn attribute_overrides(f: &PField) -> Vec<(String, String)> {
    let single = |a: &Ann| -> Option<(String, String)> {
        let column = a.arg("column")?;
        let (cols, _) = parse_annotations(column.as_bytes(), 0);
        Some((a.arg("name")?, cols.first()?.arg("name")?))
    };
    let mut out: Vec<(String, String)> = Vec::new();
    for a in &f.anns {
        if a.name == "AttributeOverride" {
            out.extend(single(a));
        } else if a.name == "AttributeOverrides" {
            let list = a.arg("value").unwrap_or_default();
            for part in split_top(list.trim_start_matches('{').trim_end_matches('}'), ',') {
                out.extend(parse_annotations(part.trim().as_bytes(), 0).0.first().and_then(single));
            }
        }
    }
    out
}

/// The columns an entity maps, inherited ones first and embedded ones expanded.
fn entity_columns(
    name: &str,
    entities: &[Entity],
    relations: &[Relation],
    index: &TypeIndex,
    framework: &str,
    depth: usize,
) -> Vec<TableColumn> {
    let Some(e) = entities.iter().find(|e| e.name == name) else { return Vec::new() };
    let mut columns: Vec<TableColumn> = Vec::new();
    if depth > 6 {
        return columns;
    }
    if !e.parent.is_empty() && entities.iter().any(|p| p.name == e.parent) {
        columns.extend(entity_columns(&e.parent, entities, relations, index, framework, depth + 1));
    }
    columns.extend(e.inherited.iter().filter(|f| f.line == 0).map(scalar_column));
    for f in &e.fields {
        if let Some(r) = relations.iter().find(|r| r.from == e.name && r.field == f.name) {
            // Relation fields are mapped as join columns, not as plain columns.
            if r.kind == "ManyToOne" || (r.kind == "OneToOne" && r.owning) {
                let target = entities.iter().find(|x| x.name == r.to);
                let ty = target
                    .and_then(|x| x.inherited.iter().chain(x.fields.iter()).find(|f| f.is_id))
                    .map(|f| simple_type(&f.ty))
                    .unwrap_or_else(|| "BIGINT".into());
                columns.push(TableColumn {
                    name: f.column.clone(),
                    ty,
                    pk: f.is_id,
                    fk: target.map(|x| x.table.clone()).unwrap_or_else(|| implicit_name(framework, &r.to)),
                    nullable: f.nullable,
                    unique: f.unique,
                });
            }
            continue;
        }
        if f.annotations.iter().any(|a| a == "@ElementCollection") {
            continue;
        }
        let embedded =
            entities.iter().find(|x| x.name == simple_type(&f.ty) && x.annotations.iter().any(|a| a == "@Embeddable"));
        if let Some(part) = embedded {
            let overrides = index
                .get(&e.name)
                .and_then(|t| t.fields.iter().find(|p| p.name == f.name))
                .map(attribute_overrides)
                .unwrap_or_default();
            for mut c in entity_columns(&part.name, entities, relations, index, framework, depth + 1) {
                let field = part.fields.iter().find(|pf| pf.column == c.name).map(|pf| pf.name.as_str());
                if let Some((_, col)) = overrides.iter().find(|(attr, _)| Some(attr.as_str()) == field) {
                    c.name = col.clone();
                }
                c.pk |= f.is_id;
                columns.push(c);
            }
            continue;
        }
        columns.push(scalar_column(f));
    }
    let mut seen: HashSet<String> = HashSet::new();
    columns.retain(|c| seen.insert(c.name.to_ascii_lowercase()));
    columns
}

fn scalar_column(f: &Field) -> TableColumn {
    TableColumn {
        name: f.column.clone(),
        ty: simple_type(&f.ty),
        pk: f.is_id,
        fk: String::new(),
        nullable: f.nullable,
        unique: f.unique,
    }
}

/// First sentence-like paragraph of a README, its wrapped lines joined: no headings, badges, images,
/// quotes or HTML; links keep their text.
fn readme_summary(readme: &str) -> String {
    let mut fenced = false;
    let mut paragraphs: Vec<String> = vec![String::new()];
    for line in readme.lines() {
        let l = line.trim();
        if l.starts_with("```") {
            fenced = !fenced;
        }
        let markup = l.starts_with(['#', '-', '*', '>', '<', '|', '=', '!', '`']) && !l.starts_with("**");
        if fenced || l.is_empty() || markup || l.starts_with("[!") {
            paragraphs.push(String::new());
            continue;
        }
        let mut rest = l;
        let mut out = String::new();
        while let Some(open) = rest.find('[') {
            let Some(mid) = rest[open..].find("](").map(|m| open + m) else { break };
            let Some(close) = rest[mid..].find(')').map(|c| mid + c) else { break };
            out.push_str(&rest[..open]);
            out.push_str(&rest[open + 1..mid]);
            rest = &rest[close + 1..];
        }
        out.push_str(rest);
        if let Some(p) = paragraphs.last_mut() {
            if !p.is_empty() {
                p.push(' ');
            }
            p.push_str(&out.replace("**", "").replace('`', ""));
        }
    }
    let prose = |p: &&String| p.split_whitespace().count() > 3 && !p.ends_with(':');
    let best = paragraphs.iter().filter(prose).find(|p| p.ends_with('.')).or_else(|| paragraphs.iter().find(prose));
    let text = best.cloned().unwrap_or_default();
    // a long introduction ends at a sentence
    match text.char_indices().nth(320) {
        Some((cut, _)) => {
            text[..cut].rfind(". ").map(|end| text[..=end].to_string()).unwrap_or(format!("{}…", &text[..cut]))
        }
        None => text,
    }
}

/// The command that starts a project in development, from its build and wrapper scripts.
fn default_run_command(framework: &str, build: &BuildInfo, packaging: &str, main_file: &str, wrapper: bool) -> String {
    let module = main_file.split_once("/src/main/").map(|(m, _)| m).unwrap_or("");
    let has = |needle: &str| build.dependencies.iter().any(|d| d.artifact.contains(needle));
    match build.build_tool.as_str() {
        "Gradle" => {
            let tool = if wrapper { "./gradlew" } else { "gradle" };
            let task = match framework {
                "Spring Boot" => "bootRun",
                "Quarkus" => "quarkusDev",
                _ => "run",
            };
            if module.is_empty() {
                format!("{tool} {task}")
            } else {
                format!("{tool} :{}:{task}", module.replace('/', ":"))
            }
        }
        "Maven" => {
            let tool = if wrapper { "./mvnw" } else { "mvn" };
            let tool = if module.is_empty() { tool.to_string() } else { format!("{tool} -pl {module}") };
            match framework {
                "Quarkus" => format!("{tool} quarkus:dev"),
                "Spring Boot" => format!("{tool} spring-boot:run"),
                _ if has("payara-micro") => format!("{tool} package payara-micro:start"),
                "Jakarta EE" => {
                    format!("{tool} package && cp target/*.{packaging} ~/opt/wildfly/standalone/deployments/")
                }
                _ => format!("{tool} compile exec:java"),
            }
        }
        _ => String::new(),
    }
}

pub fn analyze_project(id: String, name: String, path: String, source: String, raw_files: Vec<RawFile>) -> Project {
    let mut files = raw_files;
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let has_file = |files: &[RawFile], name: &str| files.iter().any(|f| f.path == name);
    let (mvnw, gradlew) = (has_file(&files, "mvnw"), has_file(&files, "gradlew"));
    // Wrapper scripts only say how the project is started.
    files.retain(|f| f.path != "mvnw" && f.path != "gradlew");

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
        source_files.push(SourceFile {
            path: f.path.clone(),
            kind: kind.to_string(),
            lines,
            size: f.content.len() as u32,
            content: f.content.clone(),
        });
    }

    // ---------- build metadata
    let build = merge_builds(&files);

    // ---------- configs
    let mut configs: Vec<ConfigItem> = Vec::new();
    let mut sql_schema = String::new();
    let readme = files
        .iter()
        .filter(|f| f.path.rsplit('/').next().is_some_and(|n| n.eq_ignore_ascii_case("readme.md")))
        .min_by_key(|f| f.path.matches('/').count())
        .map(|f| f.content.as_str())
        .unwrap_or_default();
    for f in files.iter().filter(|f| !is_test_path(&f.path)) {
        let file_name = f.path.rsplit('/').next().unwrap_or(&f.path);
        if is_settings_file(&f.path) {
            if file_name.ends_with(".properties") {
                parse_properties(&f.path, &f.content, &mut configs);
            } else {
                parse_yaml(&f.path, &f.content, &mut configs);
            }
        } else if file_name == "persistence.xml" {
            parse_persistence_xml(&f.path, &f.content, &mut configs);
        } else if file_name.ends_with(".sql") {
            if !sql_schema.is_empty() {
                sql_schema.push('\n');
            }
            sql_schema.push_str(&f.content);
        }
    }
    let (mut database, db_url) = detect_database(&configs);
    if database.is_empty() {
        // No datasource configured: the driver says it, a real server before an in-memory one.
        let drivers: Vec<String> = build
            .dependencies
            .iter()
            .filter(|d| d.scope != "test")
            .filter_map(|d| db_label(&d.artifact.to_ascii_lowercase()))
            .collect();
        database = drivers.iter().find(|d| *d != "H2").or(drivers.first()).cloned().unwrap_or_default();
    }
    let mut server_port = configs
        .iter()
        .find(|c| {
            let k = c.key.to_ascii_lowercase();
            k == "server.port" || k == "quarkus.http.port"
        })
        .map(|c| resolve_placeholders(&c.value, &configs))
        .unwrap_or_default();
    let mut framework = build.framework.clone();
    if framework.is_empty() {
        framework = "Java".into();
    }

    // ---------- java sources
    let mut parsed: Vec<ParsedFile> = Vec::new();
    let mut all_imports: Vec<String> = Vec::new();
    for f in &files {
        if f.path.ends_with(".java") && !is_test_path(&f.path) {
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

    // Routes, topics and tables are often named by constants: read them as their literals.
    let inlined: Vec<PType> = {
        let index = TypeIndex::new(&all_types);
        let inline = |anns: &mut Vec<Ann>, scope: &PType| {
            for a in anns.iter_mut().filter(|a| !a.args.is_empty()) {
                a.args = index.inline_constants(&a.args, scope);
            }
        };
        all_types
            .iter()
            .map(|t| {
                let mut out = t.clone();
                inline(&mut out.anns, t);
                out.fields.iter_mut().for_each(|f| inline(&mut f.anns, t));
                out.methods.iter_mut().for_each(|m| inline(&mut m.anns, t));
                out
            })
            .collect()
    };
    let all_types = inlined;
    let index = TypeIndex::new(&all_types);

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
    let mut main_file = String::new();
    for t in &all_types {
        let boots = t.has_ann("SpringBootApplication") || t.has_ann("QuarkusMain");
        if boots || t.methods.iter().any(|m| m.name == "main") {
            main_class = if t.package.is_empty() { t.name.clone() } else { format!("{}.{}", t.package, t.name) };
            main_file = t.file.clone();
            if boots {
                break;
            }
        }
    }
    let packaging = if build.packaging.is_empty() { "jar".into() } else { build.packaging.clone() };
    let wrapper = if build.build_tool == "Gradle" { gradlew } else { mvnw };
    let run_command = default_run_command(&framework, &build, &packaging, &main_file, wrapper);
    let serves_http = |names: &[&str]| build.dependencies.iter().any(|d| names.iter().any(|n| d.artifact.contains(n)));
    if server_port.is_empty()
        && ((framework == "Spring Boot" && serves_http(&["starter-web", "starter-jersey"]))
            || (framework == "Quarkus" && serves_http(&["quarkus-rest", "resteasy", "quarkus-undertow", "vertx-http"])))
    {
        server_port = "8080".into();
    }
    // Every route sits under this: the servlet context, the Quarkus root or the JAX-RS application.
    let base_path = configs
        .iter()
        .find(|c| {
            matches!(
                c.key.as_str(),
                "server.servlet.context-path"
                    | "spring.webflux.base-path"
                    | "quarkus.http.root-path"
                    | "quarkus.rest.path"
            )
        })
        .map(|c| resolve_placeholders(&c.value, &configs))
        .or_else(|| all_types.iter().find_map(|t| t.ann("ApplicationPath").and_then(|a| a.arg("value"))))
        .map(|p| join_path(&p, ""))
        .filter(|p| p != "/")
        .unwrap_or_default();

    // ---------- entities + relations
    let mut entities: Vec<Entity> = Vec::new();
    let mut relations: Vec<Relation> = Vec::new();
    for t in &all_types {
        if !t.anns.iter().any(|a| is_entity_ann(&a.name)) {
            continue;
        }
        let named = |t: &PType| {
            t.ann("Table")
                .and_then(|a| a.arg("name").or_else(|| a.arg("value")))
                .or_else(|| t.ann("Document").and_then(|a| a.arg("collection").or_else(|| a.arg("value"))))
                .filter(|s| !s.is_empty())
        };
        let default_table = |t: &PType| {
            let logical = t.ann("Entity").and_then(|a| a.arg("name")).filter(|s| !s.is_empty());
            implicit_name(&framework, logical.as_deref().unwrap_or(&t.name))
        };
        let (chain, external_base) = index.superclasses(t);
        // Single-table inheritance (the JPA default) keeps subclasses in the root entity's table.
        let root = chain.iter().rfind(|p| p.has_ann("Entity")).filter(|root| {
            !root.ann("Inheritance").is_some_and(|a| a.args.contains("JOINED") || a.args.contains("TABLE_PER_CLASS"))
        });
        let table = named(t)
            .or_else(|| root.map(|r| named(r).unwrap_or_else(|| default_table(r))))
            .unwrap_or_else(|| default_table(t));
        let mut fields: Vec<Field> = Vec::new();
        for (f, on_getter) in &mapped_fields(t) {
            if f.anns.iter().any(|a| a.name == "Transient") {
                continue;
            }
            if f.static_field || f.transient_field {
                continue;
            }
            let col = f.ann("Column");
            let mut column = col
                .and_then(|a| a.arg("name"))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| implicit_name(&framework, &f.name));
            let mut rel_owns_column = false;
            if let Some((a, kind)) = f.anns.iter().find_map(|a| relation_kind(&a.name).map(|k| (a, k))) {
                let mapped_by = a.arg("mappedBy").unwrap_or_default();
                if kind == "ManyToOne" || (kind == "OneToOne" && mapped_by.is_empty()) {
                    rel_owns_column = true;
                    let join_column = f.ann("JoinColumn").and_then(|j| j.arg("name")).unwrap_or_default();
                    column = if !join_column.is_empty() {
                        join_column
                    } else {
                        format!("{}_id", implicit_name(&framework, &f.name))
                    };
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
                on_getter: *on_getter,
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
            parent: t.superclass().unwrap_or_default().to_string(),
            inherited: match external_base {
                // Panache and Spring Data base classes bring their own generated id.
                Some("PanacheEntity" | "PanacheMongoEntity" | "AbstractPersistable" | "AbstractAuditable") => {
                    vec![Field {
                        name: "id".into(),
                        ty: "Long".into(),
                        column: "id".into(),
                        is_id: true,
                        generated: true,
                        ..Default::default()
                    }]
                }
                _ => Vec::new(),
            },
            fields,
            annotations: t.anns.iter().map(|a| a.label()).collect(),
        });
    }
    // Inherited fields, root class first: each class adds what it declares itself.
    let own: HashMap<String, (Vec<Field>, Vec<Field>)> =
        entities.iter().map(|e| (e.name.clone(), (e.inherited.clone(), e.fields.clone()))).collect();
    for e in &mut entities {
        let Some(t) = index.get(&e.name) else { continue };
        let mut inherited: Vec<Field> = Vec::new();
        for p in index.superclasses(t).0.iter().rev() {
            if let Some((external, declared)) = own.get(&p.name) {
                inherited.extend(external.iter().chain(declared).cloned());
            }
        }
        inherited.append(&mut e.inherited);
        e.inherited = inherited;
    }
    unique_ids(entities.iter_mut().map(|e| (&mut e.id, e.package.as_str())));
    let entity_names: HashSet<String> = entities.iter().map(|e| e.name.clone()).collect();
    relations.retain(|r| entity_names.contains(&r.to) || !r.to.is_empty());

    // ---------- tables: entities + SQL schema
    let mut tables: Vec<Table> = Vec::new();
    for e in entities.iter().filter(|e| is_persistent(e)) {
        let columns = entity_columns(&e.name, &entities, &relations, &index, &framework, 0);
        if let Some(shared) = tables.iter_mut().find(|t| t.name.eq_ignore_ascii_case(&e.table)) {
            for c in columns {
                if !shared.columns.iter().any(|x| x.name.eq_ignore_ascii_case(&c.name)) {
                    shared.columns.push(c);
                }
            }
            if e.parent.is_empty() || !entities.iter().any(|p| p.name == e.parent && is_persistent(p)) {
                shared.entity = e.name.clone();
            }
            continue;
        }
        tables.push(Table {
            id: format!("table:{}", e.table),
            name: e.table.clone(),
            entity: e.name.clone(),
            columns,
            source: "JPA".into(),
        });
    }
    // Join tables have no entity of their own.
    for r in relations.iter().filter(|r| r.owning && (r.kind == "ManyToMany" || r.kind == "OneToMany")) {
        let (Some(from), Some(to)) =
            (entities.iter().find(|e| e.name == r.from), entities.iter().find(|e| e.name == r.to))
        else {
            continue;
        };
        let field = index.get(&r.from).and_then(|t| mapped_fields(t).into_iter().find(|(f, _)| f.name == r.field));
        let join = field.as_ref().and_then(|(f, _)| f.ann("JoinTable")).cloned();
        if (r.kind == "OneToMany" && join.is_none()) || !is_persistent(from) {
            continue;
        }
        let arg = |key: &str| join.as_ref().and_then(|j| j.arg(key)).unwrap_or_default();
        let name =
            Some(arg("name")).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("{}_{}", from.table, to.table));
        if tables.iter().any(|t| t.name.eq_ignore_ascii_case(&name)) {
            continue;
        }
        let column = |key: &str, target: &Entity, fallback: &str| TableColumn {
            name: quoted_strings(&arg(key)).into_iter().next().unwrap_or_else(|| format!("{fallback}_id")),
            ty: target
                .inherited
                .iter()
                .chain(&target.fields)
                .find(|f| f.is_id)
                .map(|f| simple_type(&f.ty))
                .unwrap_or_else(|| "BIGINT".into()),
            pk: true,
            fk: target.table.clone(),
            nullable: false,
            unique: false,
        };
        tables.push(Table {
            id: format!("table:{name}"),
            columns: vec![
                column("joinColumns", from, &from.table),
                column("inverseJoinColumns", to, &implicit_name(&framework, &r.field)),
            ],
            name,
            entity: String::new(),
            source: "JPA".into(),
        });
    }
    for mut sql_table in parse_sql_schema(&sql_schema) {
        if let Some(existing) = tables.iter_mut().find(|t| t.name.eq_ignore_ascii_case(&sql_table.name)) {
            if existing.source == "JPA" {
                existing.source = "JPA + SQL".into();
            }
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
    let operations = openapi_operations(&files);
    let mut beans: Vec<Bean> = Vec::new();
    let mut bean_field_types: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for t in &all_types {
        if t.kind != "class" && t.kind != "interface" && t.kind != "record" {
            continue;
        }
        if t.anns.iter().any(|a| is_entity_ann(&a.name)) {
            continue;
        }
        let ancestors = index.ancestors(t);
        let repo_base = std::iter::once(t)
            .chain(ancestors.iter().copied())
            .flat_map(|x| x.supers.iter())
            .find(|(n, args)| is_repository_base(n) && !args.is_empty() && index.get(n).is_none());
        let extends_repo = repo_base.is_some() && !t.has_ann("NoRepositoryBean");
        let in_ancestor = |name: &str| ancestors.iter().any(|a| a.has_ann(name));
        // An interface that only declares routes is documentation of the class behind it.
        if t.kind == "interface"
            && (t.has_ann("Path") || t.has_ann("RequestMapping"))
            && all_types.iter().any(|c| c.kind == "class" && index.ancestors(c).iter().any(|a| a.name == t.name))
        {
            continue;
        }
        // API-first: the routes live in an OpenAPI file and the class implements the interface generated from it.
        let generated_api = t.kind == "class"
            && t.supers.iter().any(|(n, _)| index.get(n).is_none())
            && operations.iter().any(|(module, id, _, _)| {
                module == module_of(&t.file)
                    && t.methods.iter().any(|m| m.name == *id && m.anns.iter().any(|a| a.name == "Override"))
            });
        let http_client = ["FeignClient", "RegisterRestClient", "HttpExchange"].iter().any(|a| t.has_ann(a));
        let has_listener_method = t.methods.iter().any(|m| {
            m.anns.iter().any(|a| {
                matches!(
                    a.name.as_str(),
                    "KafkaListener" | "RabbitListener" | "JmsListener" | "StreamListener" | "Incoming"
                )
            })
        });
        let class_ann_names: Vec<&str> = t.anns.iter().map(|a| a.name.as_str()).collect();
        let (stereotype, layer) = if http_client {
            ("HTTP Client", "client")
        } else if class_ann_names.contains(&"RestController") || class_ann_names.contains(&"Controller") {
            ("Controller", "web")
        } else if class_ann_names.contains(&"Path")
            || class_ann_names.contains(&"GraphQLApi")
            || (t.kind == "class" && in_ancestor("Path"))
            || (generated_api && t.anns.is_empty())
        {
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
        } else if class_ann_names.iter().any(|a| {
            matches!(
                *a,
                "ApplicationScoped"
                    | "RequestScoped"
                    | "SessionScoped"
                    | "ViewScoped"
                    | "ConversationScoped"
                    | "Dependent"
            )
        }) {
            // CDI scopes say nothing about the layer: the name does.
            if ["Repository", "Dao", "DAO"].iter().any(|s| t.name.ends_with(s)) {
                ("Repository", "data")
            } else if t.name.ends_with("Service") || t.name.ends_with("ServiceImpl") {
                ("Service", "service")
            } else {
                ("Component", "component")
            }
        } else if [
            "Component",
            "Named",
            "ControllerAdvice",
            "RestControllerAdvice",
            "Mapper",
            "Provider",
            "ServerEndpoint",
        ]
        .iter()
        .any(|a| class_ann_names.contains(a))
        {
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
        // fields of the class and of the base classes it extends, then constructor parameters
        let (bases, _) = index.superclasses(t);
        let fields = std::iter::once(t).chain(bases).flat_map(|x| x.fields.iter()).map(|f| (&f.name, &f.ty));
        let params = t.methods.iter().filter(|m| m.name == t.name).flat_map(|m| m.params.iter().map(|(ty, n)| (n, ty)));
        for (name, ty) in fields.chain(params) {
            let base = injected_type(ty);
            if !ftypes.iter().any(|(n, _)| n == name) {
                ftypes.push((name.clone(), base.clone()));
            }
            if !deps.contains(&base) {
                deps.push(base);
            }
        }
        // repository generic entity
        let mut repo_entity = String::new();
        if extends_repo && let Some((_, args)) = repo_base {
            repo_entity = args[0].clone();
        }
        // Jakarta repositories using EntityManager: find `<Entity>.class` or `from Entity`
        if repo_entity.is_empty() && layer == "data" {
            // JdbcPetTypeRepository → PetType: the longest entity the class is named after
            repo_entity = entities
                .iter()
                .filter(|e| is_persistent(e) && t.name.contains(&e.name))
                .max_by_key(|e| e.name.len())
                .map(|e| e.name.clone())
                .unwrap_or_default();
        }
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
            "HTTP Client" => "Calls another HTTP service",
            _ => "Application component",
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
    unique_ids(beans.iter_mut().map(|b| (&mut b.id, b.package.as_str())));
    let bean_names: HashSet<String> = beans.iter().map(|b| b.name.clone()).collect();
    // Injected types that resolve to beans: the bean itself, else the beans implementing the interface.
    let mut implementers: HashMap<&str, Vec<&str>> = HashMap::new();
    for t in all_types.iter().filter(|t| bean_names.contains(&t.name)) {
        for a in index.ancestors(t) {
            let known = implementers.entry(a.name.as_str()).or_default();
            if t.has_ann("Primary") { known.insert(0, &t.name) } else { known.push(&t.name) }
        }
    }
    let resolve_bean = |ty: &str| -> Vec<String> {
        if bean_names.contains(ty) {
            return vec![ty.to_string()];
        }
        implementers.get(ty).map(|v| v.iter().map(|n| n.to_string()).collect()).unwrap_or_default()
    };
    for b in &mut beans {
        let mut resolved: Vec<String> = Vec::new();
        for d in b.dependencies.iter().flat_map(|d| resolve_bean(d)) {
            if d != b.name && !resolved.contains(&d) {
                resolved.push(d);
            }
        }
        b.dependencies = resolved;
    }
    let field_types: HashMap<String, HashMap<String, String>> = bean_field_types
        .iter()
        .map(|(bean, fields)| {
            let typed = fields.iter().map(|(n, ty)| {
                // a flow follows one implementation: the primary or first one
                let bean = resolve_bean(ty).into_iter().find(|b| b != bean);
                (n.clone(), bean.unwrap_or_else(|| ty.clone()))
            });
            (bean.clone(), typed.collect())
        })
        .collect();

    // ---------- endpoints
    let mut endpoints: Vec<Endpoint> = Vec::new();
    let http_clients: HashSet<&str> = beans.iter().filter(|b| b.layer == "client").map(|b| b.name.as_str()).collect();
    let web_beans: HashSet<&str> = beans.iter().filter(|b| b.layer == "web").map(|b| b.name.as_str()).collect();
    let endpoint = |t: &PType, m: &PMethod, http: &str, path: &str, params: Vec<String>, secured: bool| Endpoint {
        id: format!("endpoint:{http}:{path}:{}#{}", t.name, m.name),
        method: http.to_string(),
        path: path.to_string(),
        controller: t.name.clone(),
        handler: m.name.clone(),
        file: t.file.clone(),
        line: m.line,
        params,
        returns: simple_type(&m.returns),
        secured,
        description: format!("{} — handles {http} {path}", m.name),
    };
    let locks =
        |a: &Ann| matches!(a.name.as_str(), "PreAuthorize" | "Secured" | "RolesAllowed" | "DenyAll" | "Authenticated");
    for t in all_types.iter().filter(|t| bean_names.contains(&t.name) && !http_clients.contains(t.name.as_str())) {
        let ancestors = index.ancestors(t);
        let class_mapping = std::iter::once(t)
            .chain(ancestors.iter().copied())
            .find_map(|x| x.ann("RequestMapping").or_else(|| x.ann("Path")));
        let paths_of = |a: &Ann| -> Vec<String> {
            let mut v = a.values("value");
            if v.is_empty() {
                v = a.values("path");
            }
            if v.is_empty() { vec![String::new()] } else { v }
        };
        let prefixes = class_mapping.map(paths_of).unwrap_or_else(|| vec![String::new()]);
        let class_secured = t.anns.iter().any(locks);
        for m in &t.methods {
            // An overriding method may leave its mapping on the interface it implements.
            let declared = ancestors.iter().flat_map(|a| a.methods.iter()).find(|d| {
                d.name == m.name
                    && d.params.len() == m.params.len()
                    && d.anns.iter().any(|a| endpoint_ann(&a.name).is_some())
            });
            let maps = |anns: &[Ann]| anns.iter().any(|a| endpoint_ann(&a.name).is_some());
            let anns: &[Ann] = if maps(&m.anns) { &m.anns } else { declared.map(|d| d.anns.as_slice()).unwrap_or(&[]) };
            let Some(mapping) = anns.iter().find(|a| endpoint_ann(&a.name).is_some()) else {
                let web = web_beans.contains(t.name.as_str()) && m.anns.iter().any(|a| a.name == "Override");
                let operation =
                    operations.iter().find(|(module, id, _, _)| *id == m.name && module == module_of(&t.file));
                if let Some((_, _, http, path)) = operation.filter(|_| web) {
                    let secured = m.anns.iter().any(locks) || class_secured;
                    let params = m.params.iter().map(|(ty, n)| format!("{} {}", simple_type(ty), n)).collect();
                    endpoints.push(endpoint(t, m, http, &join_path(&prefixes[0], path), params, secured));
                }
                continue;
            };
            let verbs: Vec<String> = match endpoint_ann(&mapping.name) {
                Some("REQUEST") => {
                    let arg = mapping.arg("method").unwrap_or_default();
                    let verbs: Vec<String> = arg
                        .trim_matches(['{', '}'])
                        .split(',')
                        .map(|v| v.trim().rsplit('.').next().unwrap_or("").to_uppercase())
                        .filter(|v| !v.is_empty())
                        .collect();
                    if verbs.is_empty() { vec!["GET".into()] } else { verbs }
                }
                Some(http) => vec![http.to_string()],
                None => continue,
            };
            let mut subs = paths_of(mapping);
            if subs == [""]
                && let Some(p) = anns.iter().find(|x| x.name == "Path")
            {
                subs = paths_of(p);
            }
            let open = m.anns.iter().any(|a| a.name == "PermitAll");
            let secured = m.anns.iter().any(locks) || (class_secured && !open);
            let params: Vec<String> = m.params.iter().map(|(ty, n)| format!("{} {}", simple_type(ty), n)).collect();
            for (prefix, sub, http) in prefixes
                .iter()
                .flat_map(|p| subs.iter().map(move |s| (p, s)))
                .flat_map(|(p, s)| verbs.iter().map(move |v| (p, s, v)))
            {
                let full = resolve_placeholders(&join_path(prefix, sub), &configs);
                endpoints.push(endpoint(t, m, http, &full, params.clone(), secured));
            }
        }
    }

    let mut endpoint_ids: HashMap<String, usize> = HashMap::new();
    for e in &mut endpoints {
        // overloads and same-named controllers of other modules
        let n = endpoint_ids.entry(e.id.clone()).or_insert(0);
        *n += 1;
        if *n > 1 {
            e.id = format!("{}~{n}", e.id);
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
                if a.name == "Incoming" || a.name == "Outgoing" {
                    let incoming = a.name == "Incoming";
                    let Some(name) = a.arg("value").filter(|n| !n.is_empty()) else { continue };
                    let Some((kind, channel)) = reactive_channel(&name, incoming, &configs) else { continue };
                    messages.push(Message {
                        id: format!(
                            "msg:{}:{kind}:{channel}:{}.{}",
                            if incoming { "consume" } else { "produce" },
                            t.name,
                            m.name
                        ),
                        kind: kind.into(),
                        detail: if channel == name {
                            "Reactive channel".into()
                        } else {
                            format!("Reactive channel {name}")
                        },
                        channel,
                        direction: if incoming { "consume" } else { "produce" }.into(),
                        handler: m.name.clone(),
                        bean: bean_name.clone(),
                        file: t.file.clone(),
                        line: m.line,
                    });
                    continue;
                }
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
                    let ch = resolve_placeholders(&ch, &configs);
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
                && is_destination(&v)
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
            let value = |expr: &str| index.string_value(expr, t, 0).map(|v| resolve_placeholders(&v, &configs));
            let mut detects = detect_message_sends(m.body.as_str(), &field_type, &jms_queue, &value);
            detects.extend(emitter_sends(t, m, &configs));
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
    let tracer = || FlowTracer {
        index: &index,
        beans: &bean_by_name,
        field_types: &field_types,
        entities: &entities,
        configs: &configs,
        visited: HashSet::new(),
        steps: Vec::new(),
        counter: 0,
    };

    // endpoint flows
    for ep in &endpoints {
        let mut f = tracer();
        f.step("client", &format!("{} {}", ep.method, ep.path), "HTTP request from client", &ep.file, ep.line);
        f.step(
            "controller",
            &format!("{}.{}()", ep.controller, ep.handler),
            &format!("{} endpoint{}", ep.method, if ep.secured { " · secured" } else { "" }),
            &ep.file,
            ep.line,
        );
        f.trace(&ep.controller, &ep.handler, 0);
        if f.steps.len() == 2 {
            // no downstream bean calls found; still note the handler
            f.step("component", &format!("{} completes", ep.handler), &ep.description, &ep.file, ep.line);
        }
        flows.push(Flow {
            id: format!("flow:{}", ep.id),
            name: format!("{} {}", ep.method, ep.path),
            trigger: format!("Endpoint · {}.{}", ep.controller, ep.handler),
            trigger_kind: "endpoint".into(),
            description: ep.description.clone(),
            steps: f.steps,
        });
    }
    // message listener flows
    let mut seen_listener_flow: HashSet<String> = HashSet::new();
    for msg in messages.iter().filter(|m| m.direction == "consume") {
        let Some(t) = index.get(&msg.bean) else { continue };
        if !seen_listener_flow.insert(format!("{}:{}:{}", msg.bean, msg.handler, msg.channel)) {
            continue;
        }
        let mut f = tracer();
        f.step("client", &format!("{} message · {}", msg.kind, msg.channel), "Broker delivers message", &msg.file, 0);
        let line = t.methods.iter().find(|m| m.name == msg.handler).map(|m| m.line).unwrap_or(t.line);
        f.step(
            "messaging",
            &format!("{}.{}()", msg.bean, msg.handler),
            &format!("{} listener", msg.kind),
            &msg.file,
            line,
        );
        f.trace(&msg.bean, &msg.handler, 0);
        flows.push(Flow {
            id: format!("flow:{}", msg.id),
            name: format!("Consume {} · {}", msg.kind, msg.channel),
            trigger: format!("{} listener · {}.{}", msg.kind, msg.bean, msg.handler),
            trigger_kind: "message".into(),
            description: format!("Asynchronous {} consumer {}", msg.kind, msg.channel),
            steps: f.steps,
        });
    }
    // scheduled jobs
    for (t, m, a) in all_types
        .iter()
        .filter(|t| bean_names.contains(&t.name))
        .flat_map(|t| t.methods.iter().map(move |m| (t, m)))
        .filter_map(|(t, m)| m.anns.iter().find(|a| a.name == "Scheduled" || a.name == "Schedule").map(|a| (t, m, a)))
    {
        let when = resolve_placeholders(&a.args.replace('"', ""), &configs);
        let when = if when.is_empty() { "on a timer".to_string() } else { when };
        let mut f = tracer();
        f.step("client", &format!("Timer · {when}"), "Scheduler starts the job", &t.file, m.line);
        f.step("component", &format!("{}.{}()", t.name, m.name), "Scheduled job", &t.file, m.line);
        f.trace(&t.name, &m.name, 0);
        flows.push(Flow {
            id: format!("flow:job:{}.{}", t.name, m.name),
            name: format!("Job {}.{}", t.name, m.name),
            trigger: format!("Schedule · {when}"),
            trigger_kind: "schedule".into(),
            description: format!("Scheduled job, {when}"),
            steps: f.steps,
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
    for e in entities.iter().filter(|e| is_persistent(e)) {
        // a base class outside the project may declare the id
        let unknown_base =
            index.get(&e.name).is_some_and(|t| index.superclasses(t).1.is_some_and(|base| base != "PanacheEntityBase"));
        if !unknown_base && !e.inherited.iter().chain(&e.fields).any(|f| f.is_id) {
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
        if (r.kind == "OneToMany" || r.kind == "ManyToMany") && r.fetch == "EAGER" {
            add_issue(
                "warn",
                "EAGER collection fetch (N+1 risk)",
                &format!("{}#{} is a {} fetched EAGER; prefer LAZY with fetch joins", r.from, r.field, r.kind),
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
    // Services in one repository may share routes; only one module's handlers can clash.
    // (method, path, module) → handlers and the first endpoint's id
    type Route = (String, String, String);
    let mut ep_groups: Vec<(Route, Vec<String>, String)> = Vec::new();
    for ep in &endpoints {
        let key = (ep.method.clone(), ep.path.clone(), module_of(&ep.file).to_string());
        if let Some(g) = ep_groups.iter_mut().find(|(k, _, _)| *k == key) {
            g.1.push(format!("{}.{}", ep.controller, ep.handler));
        } else {
            ep_groups.push((key, vec![format!("{}.{}", ep.controller, ep.handler)], ep.id.clone()));
        }
    }
    for ((method, path, _), handlers, target) in &ep_groups {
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

    let enums: HashSet<&str> = all_types.iter().filter(|t| t.kind == "enum").map(|t| t.name.as_str()).collect();
    for e in &entities {
        for f in e.fields.iter().filter(|f| enums.contains(f.ty.as_str())) {
            if !f
                .annotations
                .iter()
                .any(|a| matches!(a.as_str(), "@Enumerated" | "@Convert" | "@Type" | "@JdbcTypeCode"))
            {
                add_issue(
                    "warn",
                    "Enum stored by position",
                    &format!(
                        "{}#{} has no @Enumerated(EnumType.STRING): reordering {} changes the meaning of saved rows",
                        e.name, f.name, f.ty
                    ),
                    "entity",
                    &e.id,
                );
            }
        }
    }
    for cycle in bean_cycles(&beans) {
        add_issue(
            "warn",
            "Circular dependency",
            &format!("{} inject each other; Spring Boot refuses to start on constructor cycles", cycle.join(" → ")),
            "bean",
            &format!("bean:{}", cycle[0]),
        );
    }
    for c in &configs {
        let key = c.key.to_ascii_lowercase();
        let leaf = key.rsplit('.').next().unwrap_or(&key).replace(['-', '_'], "");
        // Spring profile files and Quarkus `%profile.` keys that never reach production
        let local = ["dev", "local", "test"].iter().any(|p| c.file.contains(&format!("-{p}.")))
            || (key.starts_with('%') && !key.starts_with("%prod"));
        if ["password", "secret", "apikey", "privatekey", "accesstoken", "clientsecret"]
            .iter()
            .any(|s| leaf.ends_with(s))
            && !local
            && !["${", "{cipher}", "ENC(", "{vault"].iter().any(|p| c.value.starts_with(p))
            && !c.value.is_empty()
        {
            add_issue(
                "warn",
                "Secret in a config file",
                &format!(
                    "{} holds {} in plain text; read it from the environment, for example ${{DB_PASSWORD}}",
                    c.file, c.key
                ),
                "config",
                &c.id,
            );
        }
        let schema =
            key.ends_with("ddl-auto") || key.ends_with("hbm2ddl.auto") || key.ends_with("schema-management.strategy");
        if schema && !local && matches!(c.value.as_str(), "create" | "create-drop" | "update" | "drop-and-create") {
            add_issue(
                "warn",
                "Database schema changed at startup",
                &format!(
                    "{} = {} lets Hibernate alter or drop tables; use validate with Flyway or Liquibase",
                    c.key, c.value
                ),
                "config",
                &c.id,
            );
        }
    }
    for m in messages.iter().filter(|m| m.direction == "consume" && !m.channel.contains(['{', '$'])) {
        if !messages.iter().any(|p| p.direction == "produce" && p.kind == m.kind && p.channel == m.channel) {
            add_issue(
                "info",
                "Nothing here publishes to this channel",
                &format!(
                    "{}.{} consumes {} {}, sent by another system or by code not recognized",
                    m.bean, m.handler, m.kind, m.channel
                ),
                "message",
                &m.id,
            );
        }
    }

    // ---------- description / tags / stats
    let mut description = readme_summary(readme);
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
        java_version: build.java_version,
        packaging,
        group_id: build.group_id,
        artifact_id: build.artifact_id,
        database,
        db_url,
        server_port,
        base_path,
        main_class,
        run_command,
        run_custom: false,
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
        files: source_files.into(),
    }
}

/// Modules may hold classes of one name: every id after the first carries its package.
fn unique_ids<'a>(ids: impl Iterator<Item = (&'a mut String, &'a str)>) {
    let mut seen: HashSet<String> = HashSet::new();
    for (id, package) in ids {
        let base = id.clone();
        let mut n = 1;
        while !seen.insert(id.clone()) {
            *id = if n == 1 { format!("{base}@{package}") } else { format!("{base}@{package}~{n}") };
            n += 1;
        }
    }
}

/// Groups of beans that inject each other, each once, starting at its first bean.
fn bean_cycles(beans: &[Bean]) -> Vec<Vec<String>> {
    fn walk<'a>(
        at: &'a Bean,
        start: &str,
        beans: &'a [Bean],
        path: &mut Vec<&'a str>,
        seen: &mut HashSet<&'a str>,
    ) -> bool {
        path.push(&at.name);
        for dep in &at.dependencies {
            if dep == start {
                return true;
            }
            if let Some(next) = beans.iter().find(|b| b.name == *dep)
                && seen.insert(&next.name)
                && walk(next, start, beans, path, seen)
            {
                return true;
            }
        }
        path.pop();
        false
    }
    let mut reported: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for b in beans {
        let mut path = Vec::new();
        if !reported.contains(&b.name) && walk(b, &b.name, beans, &mut path, &mut HashSet::new()) {
            let mut cycle: Vec<String> = path.iter().map(|n| n.to_string()).collect();
            reported.extend(cycle.iter().cloned());
            cycle.push(b.name.clone());
            out.push(cycle);
        }
    }
    out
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
pub(crate) const MAX_FILES: usize = 6000;
const MAX_FILE_BYTES: u64 = 400_000;

fn walk_dir(dir: &std::path::Path, prefix: &str, out: &mut Vec<RawFile>, depth: usize) {
    if depth > 24 || out.len() >= MAX_FILES {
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
            // build output, unless the name is a Java package
            let in_sources = rel.contains("src/");
            if name.starts_with('.') || (!in_sources && SKIP_DIRS.contains(&name.as_str())) {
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
            || name == "settings.gradle.kts"
            || (depth == 0 && (name == "mvnw" || name == "gradlew"));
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

    fn project(files: &[(&str, &str)]) -> Project {
        let files = files.iter().map(|(p, c)| file(p, c)).collect();
        analyze_project("t".into(), "t".into(), "/t".into(), "disk".into(), files)
    }

    fn labels(p: &Project, flow: &str) -> Vec<String> {
        let f = p.flows.iter().find(|f| f.name == flow).unwrap_or_else(|| panic!("no flow {flow}"));
        f.steps.iter().map(|s| s.label.clone()).collect()
    }

    const BOOT_POM: &str = "<project><parent><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-parent</artifactId><version>3.4.1</version></parent><artifactId>app</artifactId><dependencies><dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-web</artifactId></dependency></dependencies></project>";

    #[test]
    fn mapped_superclasses_give_ids_and_columns_to_their_entities() {
        let p = project(&[
            ("pom.xml", BOOT_POM),
            (
                "src/main/java/a/Base.java",
                "package a; @MappedSuperclass public class Base { @Id @GeneratedValue private Integer id; }",
            ),
            (
                "src/main/java/a/Named.java",
                "package a; @MappedSuperclass public class Named extends Base { private String fullName; }",
            ),
            (
                "src/main/java/a/Owner.java",
                "package a; @Entity @Table(name=\"owners\") public class Owner extends Named { private String city; @ManyToMany private Set<Tag> tags; }",
            ),
            ("src/main/java/a/Tag.java", "package a; @Entity public class Tag extends Base { }"),
            ("src/main/java/a/Orphan.java", "package a; @Entity public class Orphan { private String x; }"),
        ]);
        let missing: Vec<&str> =
            p.issues.iter().filter(|i| i.title == "Entity has no @Id").map(|i| i.target_id.as_str()).collect();
        assert_eq!(missing, ["entity:Orphan"]);
        let names = |t: &str| -> Vec<String> {
            p.tables.iter().find(|x| x.name == t).unwrap().columns.iter().map(|c| c.name.clone()).collect()
        };
        assert_eq!(names("owners"), ["id", "full_name", "city"]);
        assert_eq!(names("owners_tag"), ["owners_id", "tags_id"]);
        assert!(!p.tables.iter().any(|t| t.name == "base" || t.name == "named"));
    }

    #[test]
    fn embedded_inherited_and_getter_mappings_become_columns() {
        let p = project(&[
            (
                "pom.xml",
                "<project><artifactId>x</artifactId><dependencies><dependency><groupId>jakarta.platform</groupId><artifactId>jakarta.jakartaee-api</artifactId><version>11.0.0</version></dependency></dependencies></project>",
            ),
            (
                "src/main/java/a/Money.java",
                "package a; @Embeddable public class Money { private String currencyCode; private long amount; }",
            ),
            (
                "src/main/java/a/Pay.java",
                "package a; @Entity public class Pay { @Id Long id; @Embedded @AttributeOverride(name=\"amount\", column=@Column(name=\"paid\")) Money money; @Embeddable public static class Note { String text; } Note note; }",
            ),
            ("src/main/java/a/Card.java", "package a; @Entity public class Card extends Pay { String panHash; }"),
            (
                "src/main/java/a/Old.java",
                "package a; @Entity public class Old { private Long key; @Id @Column(name=\"OLD_KEY\") public Long getKey() { return key; } }",
            ),
        ]);
        // JPA outside Spring keeps Java names, and a subclass shares its root's table
        let pay: Vec<&str> =
            p.tables.iter().find(|t| t.name == "Pay").unwrap().columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(pay, ["id", "currencyCode", "paid", "text", "panHash"]);
        let old = p.tables.iter().find(|t| t.name == "Old").unwrap();
        assert!(old.columns[0].name == "OLD_KEY" && old.columns[0].pk);
        assert!(!p.issues.iter().any(|i| i.title == "Entity has no @Id"), "{:?}", p.issues);
    }

    #[test]
    fn interfaces_resolve_to_their_beans_and_flows_follow_helpers() {
        let p = project(&[
            ("pom.xml", BOOT_POM),
            ("src/main/java/a/Order.java", "package a; @Entity public class Order { @Id Long id; }"),
            (
                "src/main/java/a/Orders.java",
                "package a; public interface Orders extends Repository<Order, Long> { Order findById(Long id); }",
            ),
            ("src/main/java/a/OrderService.java", "package a; public interface OrderService { Order get(Long id); }"),
            (
                "src/main/java/a/OrderServiceImpl.java",
                "package a; @Service public class OrderServiceImpl extends BaseService implements OrderService { public Order get(Long id) { return load(id); } }",
            ),
            (
                "src/main/java/a/BaseService.java",
                "package a; public abstract class BaseService { protected Orders orders; protected Order load(Long id) { return Optional.of(id).map(orders::findById).get(); } }",
            ),
            (
                "src/main/java/a/OrderController.java",
                "package a; @RestController public class OrderController { private final OrderService service; OrderController(OrderService service) { this.service = service; } @GetMapping(\"/orders/{id}\") Order one(@PathVariable Long id) { return service.get(id); } }",
            ),
        ]);
        let bean = |n: &str| p.beans.iter().find(|b| b.name == n).unwrap();
        assert_eq!(bean("Orders").entity, "Order");
        assert_eq!(bean("OrderController").dependencies, ["OrderServiceImpl"]);
        assert_eq!(bean("OrderServiceImpl").dependencies, ["Orders"]);
        assert_eq!(
            labels(&p, "GET /orders/{id}"),
            ["GET /orders/{id}", "OrderController.one()", "OrderServiceImpl.get()", "Orders.findById()", "DB · order"]
        );
        assert_eq!(p.server_port, "8080");
    }

    #[test]
    fn mappings_read_arrays_constants_and_interfaces() {
        let p = project(&[
            ("pom.xml", BOOT_POM),
            (
                "src/main/java/a/Routes.java",
                "package a; public final class Routes { public static final String API = \"/api\"; static final String V1 = API + \"/v1\"; }",
            ),
            (
                "src/main/java/a/ItemApi.java",
                "package a; @RequestMapping(Routes.V1) public interface ItemApi { @GetMapping({\"/items\", \"/things\"}) String list(); }",
            ),
            (
                "src/main/java/a/ItemController.java",
                "package a; @RestController public class ItemController implements ItemApi { public String list() { return \"\"; } @RequestMapping(value=\"/any\", method={RequestMethod.GET, RequestMethod.POST}) @PermitAll public void any() {} }",
            ),
            (
                "src/main/java/a/Remote.java",
                "package a; @FeignClient(\"stock\") public interface Remote { @GetMapping(\"/stock\") String stock(); }",
            ),
            (
                "src/test/java/a/FakeController.java",
                "package a; @RestController class FakeController { @GetMapping(\"/fake\") String x() { return \"\"; } }",
            ),
        ]);
        let routes: Vec<String> = p.endpoints.iter().map(|e| format!("{} {}", e.method, e.path)).collect();
        assert_eq!(routes, ["GET /api/v1/items", "GET /api/v1/things", "GET /api/v1/any", "POST /api/v1/any"]);
        assert!(p.endpoints.iter().all(|e| !e.secured), "@PermitAll is open");
        assert_eq!(p.beans.iter().find(|b| b.name == "Remote").unwrap().layer, "client");
        assert!(!p.beans.iter().any(|b| b.name == "FakeController"), "tests stay out of the model");
        assert!(p.files.iter().any(|f| f.path.ends_with("FakeController.java")), "but can be read");
    }

    #[test]
    fn openapi_first_controllers_get_their_routes() {
        let p = project(&[
            ("pom.xml", BOOT_POM),
            (
                "src/main/resources/openapi.yml",
                "openapi: 3.0.1\npaths:\n  /owners/{id}:\n    get:\n      operationId: getOwner\n      description: |\n        Reads one: by id\n    delete:\n      operationId: deleteOwner\n",
            ),
            (
                "src/main/java/a/OwnerController.java",
                "package a; @RestController @RequestMapping(\"/api\") public class OwnerController implements OwnersApi { @Override public Owner getOwner(Integer id) { return null; } @Override public void deleteOwner(Integer id) { } }",
            ),
        ]);
        let routes: Vec<String> = p.endpoints.iter().map(|e| format!("{} {}", e.method, e.path)).collect();
        assert_eq!(routes, ["GET /api/owners/{id}", "DELETE /api/owners/{id}"]);
    }

    #[test]
    fn topics_from_constants_properties_and_channels_connect() {
        let p = project(&[
            ("pom.xml", BOOT_POM),
            (
                "src/main/resources/application.properties",
                "topics.orders=orders.v1\nmp.messaging.outgoing.audit.connector=smallrye-kafka\nmp.messaging.outgoing.audit.topic=audit.v1\n",
            ),
            (
                "src/main/java/a/Pub.java",
                "package a; @Service public class Pub { static final String PAID = \"paid.v1\"; @Value(\"${topics.orders}\") String topic; KafkaTemplate<String,String> kafkaTemplate; @Channel(\"audit\") Emitter<String> audit; void go(String t) { kafkaTemplate.send(topic, \"x\"); kafkaTemplate.send(PAID, \"x\"); kafkaTemplate.send(t, \"x\"); audit.send(\"x\"); } }",
            ),
            (
                "src/main/java/a/Sub.java",
                "package a; @Component public class Sub { @KafkaListener(topics = \"${topics.orders}\") void on(String m) {} }",
            ),
        ]);
        let mut sent: Vec<&str> =
            p.messages.iter().filter(|m| m.direction == "produce").map(|m| m.channel.as_str()).collect();
        sent.sort();
        assert_eq!(sent, ["audit.v1", "orders.v1", "paid.v1", "{t}"]);
        assert!(p.messages.iter().any(|m| m.direction == "consume" && m.channel == "orders.v1"));
        assert!(!p.issues.iter().any(|i| i.title.starts_with("Nothing here publishes")));
    }

    #[test]
    fn modules_merge_and_quarkus_starts_as_quarkus() {
        let p = project(&[
            ("mvnw", "#!/bin/sh"),
            (
                "a-svc/pom.xml",
                "<project><artifactId>a-svc</artifactId><dependencies><dependency><groupId>io.quarkus</groupId><artifactId>quarkus-rest</artifactId></dependency><dependency><groupId>org.mapstruct</groupId><artifactId>mapstruct</artifactId></dependency></dependencies></project>",
            ),
            (
                "pom.xml",
                "<project><artifactId>root</artifactId><packaging>pom</packaging><properties><ms>1.6.3</ms><maven.compiler.release>21</maven.compiler.release></properties><dependencyManagement><dependencies><dependency><groupId>org.mapstruct</groupId><artifactId>mapstruct</artifactId><version>${ms}</version></dependency></dependencies></dependencyManagement></project>",
            ),
            (
                "a-svc/src/main/java/a/Main.java",
                "package a; @QuarkusMain public class Main { public static void main(String[] a) {} }",
            ),
            (
                "a-svc/src/main/java/a/Hi.java",
                "package a; @Path(\"/\") public class Hi { @GET public String get() { return \"\"; } }",
            ),
            (
                "b-svc/src/main/java/b/Hi.java",
                "package b; @Path(\"/\") public class Hi { @GET public String get() { return \"\"; } }",
            ),
        ]);
        assert_eq!((p.framework.as_str(), p.artifact_id.as_str(), p.java_version.as_str()), ("Quarkus", "root", "21"));
        assert_eq!(p.run_command, "./mvnw -pl a-svc quarkus:dev");
        let versions: Vec<String> = p.dependencies.iter().map(|d| format!("{}:{}", d.artifact, d.version)).collect();
        assert_eq!(versions, ["quarkus-rest:", "mapstruct:1.6.3"]);
        assert!(!p.issues.iter().any(|i| i.title == "Duplicate endpoint path"), "two services may both serve /");
        let mut ids: Vec<&str> =
            p.beans.iter().map(|b| b.id.as_str()).chain(p.endpoints.iter().map(|e| e.id.as_str())).collect();
        ids.sort();
        let all = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), all, "every id is unique");
    }

    #[test]
    fn settings_leave_out_translations_and_index_lists() {
        let p = project(&[
            ("pom.xml", BOOT_POM),
            ("src/main/resources/messages/messages_de.properties", "welcome=Hallo\n"),
            (
                "src/main/resources/application.yml",
                "routes:\n  - id: a\n    uri: http://a\n  - id: b\nroles:\n- admin\ntext: |\n  not: a key\nserver:\n  port: ${PORT:9000}\n---\nserver:\n  port: 9001\n",
            ),
        ]);
        let keys: Vec<&str> = p.configs.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(keys, ["routes[0].id", "routes[0].uri", "routes[1].id", "roles[0]", "server.port", "server.port"]);
        assert_ne!(p.configs[4].id, p.configs[5].id);
        assert_eq!(p.server_port, "9000");
    }

    #[test]
    fn insights_find_secrets_cycles_schema_updates_and_ordinal_enums() {
        let p = project(&[
            ("pom.xml", BOOT_POM),
            (
                "src/main/resources/application.properties",
                "spring.datasource.password=hunter22\napp.token.secret=${SECRET}\nspring.jpa.hibernate.ddl-auto=update\n",
            ),
            ("src/main/resources/application-dev.properties", "spring.datasource.password=dev\n"),
            ("src/main/java/a/A.java", "package a; @Service public class A { private B b; }"),
            ("src/main/java/a/B.java", "package a; @Service public class B { private C c; }"),
            ("src/main/java/a/C.java", "package a; @Service public class C { private A a; }"),
            ("src/main/java/a/State.java", "package a; public enum State { ON, OFF }"),
            (
                "src/main/java/a/Job.java",
                "package a; @Entity public class Job { @Id Long id; State bad; @Enumerated(EnumType.STRING) State good; }",
            ),
            (
                "src/main/java/a/Nightly.java",
                "package a; @Component public class Nightly { @Scheduled(cron = \"0 0 3 * * *\") void run() {} }",
            ),
        ]);
        let count = |title: &str| p.issues.iter().filter(|i| i.title == title).count();
        assert_eq!(count("Secret in a config file"), 1);
        assert_eq!(count("Database schema changed at startup"), 1);
        assert_eq!(count("Circular dependency"), 1);
        assert_eq!(count("Enum stored by position"), 1);
        assert_eq!(labels(&p, "Job Nightly.run")[0], "Timer · cron = 0 0 3 * * *");
        assert!(p.issues.iter().all(|i| !i.detail.contains("hunter22")), "an insight never repeats the secret");
    }

    #[test]
    fn a_readme_paragraph_becomes_the_description() {
        let md = "# App\n[![Build](https://x/b.svg)](https://x)\n\nSee the slides here:\n\n**Shop** is a [Spring Boot](https://spring.io)\napplication for orders.\n\nMore text.";
        assert_eq!(readme_summary(md), "Shop is a Spring Boot application for orders.");
        assert_eq!(readme_summary("# Only a title\n"), "");
        assert!(readme_summary(&"Ünï words that go on. ".repeat(60)).chars().count() < 330);
    }

    #[test]
    fn scan_reads_deep_packages_named_like_build_folders() {
        let dir = std::env::temp_dir().join(format!("javis-deep-scan-{}", std::process::id()));
        let deep = dir.join("services/shop/src/main/java/com/acme/shop/build/out/target/a/b/c/d");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::create_dir_all(dir.join("target/classes")).unwrap();
        std::fs::write(deep.join("Deep.java"), "class Deep {}").unwrap();
        std::fs::write(dir.join("target/classes/Gen.java"), "class Gen {}").unwrap();
        let found: Vec<String> = scan_directory(&dir.to_string_lossy()).files.into_iter().map(|f| f.path).collect();
        _ = std::fs::remove_dir_all(&dir);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].ends_with("/d/Deep.java"));
    }
}
