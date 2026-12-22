//! Pure UI helpers: matching, graph layout, labels and formatting.

use crate::model::*;

/// Byte offset of `needle` in `hay`, ASCII case ignored, without copying either.
pub fn find_ignore_case(hay: &str, needle: &str) -> Option<usize> {
    let (h, n) = (hay.as_bytes(), needle.trim().as_bytes());
    let first = *n.first()?;
    let last = h.len().checked_sub(n.len())?;
    (0..=last).find(|&i| h[i].eq_ignore_ascii_case(&first) && h[i..i + n.len()].eq_ignore_ascii_case(n))
}

pub fn matches(query: &str, haystack: &[&str]) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    haystack.iter().any(|h| h.to_lowercase().contains(&q))
}

/// What an entity class is to the database: its table, or its role when it has none.
pub fn entity_role(e: &Entity) -> String {
    let has = |a: &str| e.annotations.iter().any(|x| x == a);
    if has("@MappedSuperclass") {
        "@MappedSuperclass · fields for its subclasses".into()
    } else if has("@Embeddable") {
        "@Embeddable · part of its owner's table".into()
    } else {
        format!("table {}", e.table)
    }
}

pub fn method_class(method: &str) -> &'static str {
    match method {
        "GET" => "m-get",
        "POST" => "m-post",
        "PUT" => "m-put",
        "PATCH" => "m-patch",
        "DELETE" => "m-delete",
        _ => "m-other",
    }
}

pub fn kind_class(kind: &str) -> &'static str {
    match kind {
        "client" | "clients" => "k-client",
        "controller" | "web" => "k-controller",
        "service" => "k-service",
        "repository" | "data" => "k-repo",
        "db" => "k-db",
        "message" | "messaging" => "k-msg",
        "config" => "k-config",
        "component" => "k-comp",
        _ => "k-comp",
    }
}

pub fn stereotype_icon(bean: &Bean) -> &'static str {
    match bean.stereotype.as_str() {
        "Controller" => "◈",
        "JAX-RS Resource" => "◈",
        "Service" | "EJB Service" => "⚙",
        "Repository" => "▤",
        "Messaging Consumer" => "✦",
        "Configuration" => "❖",
        _ => "⬡",
    }
}

pub fn framework_short(project: &Project) -> &'static str {
    if project.framework.starts_with("Spring") {
        "SPR"
    } else if project.framework.starts_with("Jakarta") {
        "JEE"
    } else if project.framework.starts_with("Quarkus") {
        "QRK"
    } else {
        "JAV"
    }
}

pub fn framework_class(project: &Project) -> &'static str {
    if project.framework.starts_with("Spring") {
        "fw-spring"
    } else if project.framework.starts_with("Jakarta") {
        "fw-jakarta"
    } else {
        "fw-java"
    }
}

pub fn msg_class(kind: &str) -> &'static str {
    match kind {
        "Kafka" => "msg-kafka",
        "RabbitMQ" => "msg-rabbit",
        "JMS" => "msg-jms",
        _ => "msg-other",
    }
}

pub fn severity_class(sev: &str) -> &'static str {
    match sev {
        "error" => "sev-error",
        "warn" => "sev-warn",
        _ => "sev-info",
    }
}

pub fn view_count(project: Option<&Project>, view: &str) -> String {
    let Some(p) = project else { return String::new() };
    match view {
        "entities" => format!("{}", p.stats.entities),
        "er" => format!("{}", p.stats.tables),
        "beans" => format!("{}", p.stats.beans),
        "endpoints" => format!("{}", p.stats.endpoints),
        "flows" => format!("{}", p.stats.flows),
        "messaging" => format!("{}", p.stats.messages),
        "config" => format!("{}", p.stats.configs),
        "dependencies" => format!("{}", p.stats.dependencies),
        "source" => format!("{}", p.stats.files),
        "issues" => format!("{}", p.stats.issues),
        _ => String::new(),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SearchHit {
    pub kind: String,
    pub icon: String,
    pub label: String,
    pub sub: String,
    pub view: &'static str,
    pub target_kind: &'static str,
    pub target_id: String,
    pub line: u32,
}

/// Every matching item across the analyzed project, best matches first: powers the global
/// search palette and its count so search works from any aspect view (including Overview).
pub fn search_hits(p: &Project, query: &str) -> Vec<SearchHit> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<SearchHit> = Vec::new();
    let mut add = |kind: &str,
                   icon: &str,
                   label: String,
                   sub: String,
                   view: &'static str,
                   target_kind: &'static str,
                   target_id: String,
                   line: u32| {
        out.push(SearchHit {
            kind: kind.to_string(),
            icon: icon.to_string(),
            label,
            sub,
            view,
            target_kind,
            target_id,
            line,
        });
    };
    for e in &p.entities {
        if matches(q, &[&e.name, &e.table]) {
            add(
                "Entity",
                "▣",
                e.name.clone(),
                format!("table {} · {} fields", e.table, e.fields.len()),
                "entities",
                "entity",
                e.id.clone(),
                e.line,
            );
        }
        for f in &e.fields {
            if matches(q, &[&f.name, &f.column, &f.ty]) {
                add(
                    "Field",
                    "·",
                    format!("{}.{}", e.name, f.name),
                    format!("{} · column {}", f.ty, f.column),
                    "entities",
                    "field",
                    format!("{}#{}", e.id, f.name),
                    f.line,
                );
            }
        }
    }
    for b in &p.beans {
        if matches(q, &[&b.name, &b.stereotype, &b.entity]) || b.methods.iter().any(|m| matches(q, &[&m.name])) {
            add(
                "Bean",
                stereotype_icon(b),
                b.name.clone(),
                format!("{} · {}", b.stereotype, bean_layer_label(&b.layer).split(" · ").next().unwrap_or(&b.layer)),
                "beans",
                "bean",
                b.id.clone(),
                b.line,
            );
        }
    }
    for ep in &p.endpoints {
        if matches(q, &[&ep.method, &ep.path, &ep.controller, &ep.handler, &ep.description]) {
            add(
                "Endpoint",
                "⇄",
                format!("{} {}", ep.method, ep.path),
                format!("{}.{}()", ep.controller, ep.handler),
                "endpoints",
                "endpoint",
                ep.id.clone(),
                ep.line,
            );
        }
    }
    for t in &p.tables {
        if matches(q, &[&t.name, &t.entity, &t.source]) {
            add(
                "Table",
                "▤",
                t.name.clone(),
                format!("{} · {} columns", t.source, t.columns.len()),
                "er",
                "table",
                t.id.clone(),
                0,
            );
        }
        for c in &t.columns {
            if matches(q, &[&c.name, &c.ty, &c.fk]) {
                let sub = if c.fk.is_empty() {
                    format!("{} · {}", t.name, c.ty)
                } else {
                    format!("{} · FK → {}", c.ty, c.fk)
                };
                add(
                    "Column",
                    "·",
                    format!("{}.{}", t.name, c.name),
                    sub,
                    "er",
                    "column",
                    format!("{}#{}", t.id, c.name),
                    0,
                );
            }
        }
    }
    for m in &p.messages {
        if matches(q, &[&m.channel, &m.kind, &m.handler, &m.bean, &m.detail]) {
            add(
                if m.direction == "produce" { "Producer" } else { "Consumer" },
                "✦",
                format!("{} · {}", m.kind, m.channel),
                format!("{} · {}.{}()", m.direction, m.bean, m.handler),
                "messaging",
                "message",
                m.id.clone(),
                m.line,
            );
        }
    }
    for f in &p.flows {
        if matches(q, &[&f.name, &f.trigger, &f.description])
            || f.steps.iter().any(|s| matches(q, &[&s.label, &s.detail]))
        {
            add(
                if f.trigger_kind == "message" { "Message flow" } else { "Flow" },
                "≡",
                f.name.clone(),
                format!("{} · {} steps", f.trigger, f.steps.len()),
                "flows",
                "flow",
                f.id.clone(),
                0,
            );
        }
    }
    for c in &p.configs {
        if matches(q, &[&c.key, &c.value, &c.category, &c.file]) {
            add(
                "Config",
                "⚙",
                c.key.clone(),
                format!("{} · {}", config_category_label(&c.category), c.value),
                "config",
                "config",
                c.id.clone(),
                0,
            );
        }
    }
    for d in &p.dependencies {
        if matches(q, &[&d.group, &d.artifact, &d.version, &d.category]) {
            let ver = if d.version.is_empty() { "managed".to_string() } else { d.version.clone() };
            add(
                "Dependency",
                "❖",
                d.artifact.clone(),
                format!("{} · {}", d.group, ver),
                "dependencies",
                "dependency",
                format!("dep:{}:{}", d.group, d.artifact),
                0,
            );
        }
    }
    for f in p.files.iter() {
        if matches(q, &[&f.path, &f.kind]) {
            let name = f.path.rsplit('/').next().unwrap_or(&f.path).to_string();
            add("File", "❮❯", name, f.path.clone(), "source", "file", f.path.clone(), 0);
        }
    }
    // Text inside the files: the first matching line of each, after everything named.
    if q.len() >= 3 {
        for f in p.files.iter() {
            let Some(at) = find_ignore_case(&f.content, q) else { continue };
            let line = f.content[..at].matches('\n').count() + 1;
            let text = f.content.lines().nth(line - 1).unwrap_or("").trim().chars().take(90).collect::<String>();
            add("Text", "≣", text, format!("{}:{line}", f.path), "source", "file", f.path.clone(), line as u32);
        }
    }
    let ql = q.to_lowercase();
    let rank = |h: &SearchHit| -> u8 {
        let l = h.label.to_lowercase();
        if h.kind == "Text" {
            4
        } else if l == ql {
            0
        } else if l.starts_with(&ql) {
            1
        } else if h.kind == "Entity" || h.kind == "Bean" || h.kind == "Endpoint" {
            2
        } else {
            3
        }
    };
    out.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase())));
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct CodeSeg {
    pub text: String,
    pub class: &'static str,
}

fn push_code_seg(lines: &mut [Vec<CodeSeg>], class: &'static str, text: &str) {
    let Some(line) = lines.last_mut() else { return };
    if let Some(last) = line.last_mut()
        && last.class == class
    {
        last.text.push_str(text);
        return;
    }
    line.push(CodeSeg { text: text.to_string(), class });
}

const JAVA_KEYWORDS: &[&str] = &[
    "abstract",
    "assert",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "final",
    "finally",
    "float",
    "for",
    "goto",
    "if",
    "implements",
    "import",
    "instanceof",
    "int",
    "interface",
    "long",
    "native",
    "new",
    "package",
    "private",
    "protected",
    "public",
    "record",
    "return",
    "sealed",
    "short",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "try",
    "var",
    "void",
    "volatile",
    "while",
    "yield",
    "true",
    "false",
    "null",
];

/// Lightweight syntax highlighting for source lines (Java-style keywords, strings/comments,
/// annotations, numbers), preserving exact text and line boundaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeLang {
    Java,
    Sql,
    Config,
    Xml,
    Plain,
}

pub fn code_lang_for(kind: &str, path: &str) -> CodeLang {
    let lower = path.to_ascii_lowercase();
    if kind == "SQL" || lower.ends_with(".sql") {
        CodeLang::Sql
    } else if kind == "Config" || lower.ends_with(".properties") || lower.ends_with(".yml") || lower.ends_with(".yaml")
    {
        CodeLang::Config
    } else if kind == "XML" || lower.ends_with(".xml") {
        CodeLang::Xml
    } else if kind == "Java" || lower.ends_with(".java") || lower.ends_with(".gradle") || lower.ends_with(".kts") {
        CodeLang::Java
    } else {
        CodeLang::Plain
    }
}

pub fn code_highlight_lines_for(content: &str, lang: CodeLang) -> Vec<Vec<CodeSeg>> {
    match lang {
        CodeLang::Java => highlight_java(content),
        CodeLang::Sql => highlight_sql(content),
        CodeLang::Config => highlight_config(content),
        CodeLang::Xml => highlight_xml(content),
        CodeLang::Plain => highlight_plain(content),
    }
}

fn highlight_plain(content: &str) -> Vec<Vec<CodeSeg>> {
    content.lines().map(|line| vec![CodeSeg { text: line.to_string(), class: "plain" }]).collect()
}

fn highlight_java(content: &str) -> Vec<Vec<CodeSeg>> {
    if content.is_empty() {
        return Vec::new();
    }
    #[derive(Clone, Copy, PartialEq)]
    enum St {
        Normal,
        LineComment,
        BlockComment,
        TextBlock,
        StringLit,
        CharLit,
    }
    let chars: Vec<char> = content.chars().collect();
    let mut lines: Vec<Vec<CodeSeg>> = vec![Vec::new()];
    let mut state = St::Normal;
    let mut i = 0usize;
    let at = |idx: usize| -> Option<char> { chars.get(idx).copied() };
    let ident_start = |c: char| c.is_alphabetic() || c == '_' || c == '$';
    let ident_cont = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    while i < chars.len() {
        let c = chars[i];
        if c == '\n' {
            lines.push(Vec::new());
            if matches!(state, St::LineComment | St::StringLit | St::CharLit) {
                state = St::Normal;
            }
            i += 1;
            continue;
        }
        match state {
            St::Normal => {
                if c == '/' && at(i + 1) == Some('/') {
                    push_code_seg(&mut lines, "com", "//");
                    i += 2;
                    state = St::LineComment;
                } else if c == '/' && at(i + 1) == Some('*') {
                    push_code_seg(&mut lines, "com", "/*");
                    i += 2;
                    state = St::BlockComment;
                } else if c == '"' && at(i + 1) == Some('"') && at(i + 2) == Some('"') {
                    push_code_seg(&mut lines, "str", "\"\"\"");
                    i += 3;
                    state = St::TextBlock;
                } else if c == '"' {
                    push_code_seg(&mut lines, "str", "\"");
                    i += 1;
                    state = St::StringLit;
                } else if c == '\'' {
                    push_code_seg(&mut lines, "str", "'");
                    i += 1;
                    state = St::CharLit;
                } else if c == '@' && at(i + 1).is_some_and(ident_start) {
                    let start = i;
                    i += 2;
                    while i < chars.len() && ident_cont(chars[i]) {
                        i += 1;
                    }
                    let text: String = chars[start..i].iter().collect();
                    push_code_seg(&mut lines, "ann", &text);
                } else if ident_start(c) {
                    let start = i;
                    i += 1;
                    while i < chars.len() && ident_cont(chars[i]) {
                        i += 1;
                    }
                    let text: String = chars[start..i].iter().collect();
                    let class = if JAVA_KEYWORDS.contains(&text.as_str()) { "kw" } else { "plain" };
                    push_code_seg(&mut lines, class, &text);
                } else if c.is_ascii_digit() {
                    let start = i;
                    i += 1;
                    while i < chars.len() && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '_' | '.')) {
                        i += 1;
                    }
                    let text: String = chars[start..i].iter().collect();
                    push_code_seg(&mut lines, "num", &text);
                } else {
                    push_code_seg(&mut lines, "plain", &c.to_string());
                    i += 1;
                }
            }
            St::LineComment => {
                push_code_seg(&mut lines, "com", &c.to_string());
                i += 1;
            }
            St::BlockComment => {
                if c == '*' && at(i + 1) == Some('/') {
                    push_code_seg(&mut lines, "com", "*/");
                    i += 2;
                    state = St::Normal;
                } else {
                    push_code_seg(&mut lines, "com", &c.to_string());
                    i += 1;
                }
            }
            St::TextBlock => {
                if c == '\\' && i + 1 < chars.len() {
                    let text: String = chars[i..i + 2].iter().collect();
                    push_code_seg(&mut lines, "str", &text);
                    i += 2;
                } else if c == '"' && at(i + 1) == Some('"') && at(i + 2) == Some('"') {
                    push_code_seg(&mut lines, "str", "\"\"\"");
                    i += 3;
                    state = St::Normal;
                } else {
                    push_code_seg(&mut lines, "str", &c.to_string());
                    i += 1;
                }
            }
            St::StringLit => {
                if c == '\\' && i + 1 < chars.len() {
                    let text: String = chars[i..i + 2].iter().collect();
                    push_code_seg(&mut lines, "str", &text);
                    i += 2;
                } else {
                    push_code_seg(&mut lines, "str", &c.to_string());
                    i += 1;
                    if c == '"' {
                        state = St::Normal;
                    }
                }
            }
            St::CharLit => {
                if c == '\\' && i + 1 < chars.len() {
                    let text: String = chars[i..i + 2].iter().collect();
                    push_code_seg(&mut lines, "str", &text);
                    i += 2;
                } else {
                    push_code_seg(&mut lines, "str", &c.to_string());
                    i += 1;
                    if c == '\'' {
                        state = St::Normal;
                    }
                }
            }
        }
    }
    if content.ends_with('\n') && lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines
}

const SQL_KEYWORDS: &[&str] = &[
    "select",
    "from",
    "where",
    "insert",
    "into",
    "values",
    "update",
    "set",
    "delete",
    "create",
    "table",
    "alter",
    "drop",
    "truncate",
    "index",
    "unique",
    "primary",
    "key",
    "foreign",
    "references",
    "constraint",
    "not",
    "null",
    "default",
    "check",
    "join",
    "inner",
    "left",
    "right",
    "outer",
    "full",
    "cross",
    "on",
    "group",
    "by",
    "order",
    "having",
    "limit",
    "offset",
    "union",
    "all",
    "distinct",
    "as",
    "and",
    "or",
    "in",
    "is",
    "like",
    "between",
    "exists",
    "case",
    "when",
    "then",
    "else",
    "end",
    "asc",
    "desc",
    "cascade",
    "restrict",
    "add",
    "column",
    "if",
    "replace",
    "view",
    "sequence",
    "trigger",
    "procedure",
    "function",
    "begin",
    "commit",
    "rollback",
    "grant",
    "revoke",
    "using",
    "returning",
    "conflict",
    "do",
    "nothing",
    "concurrently",
    "temporary",
    "temp",
    "global",
    "local",
    "schema",
    "database",
    "auto_increment",
    "bigint",
    "int",
    "integer",
    "smallint",
    "tinyint",
    "varchar",
    "nvarchar",
    "char",
    "character",
    "text",
    "clob",
    "blob",
    "binary",
    "boolean",
    "bool",
    "timestamp",
    "datetime",
    "date",
    "time",
    "interval",
    "decimal",
    "numeric",
    "number",
    "float",
    "double",
    "precision",
    "real",
    "serial",
    "uuid",
    "json",
    "jsonb",
    "xml",
    "generated",
    "always",
    "identity",
    "unsigned",
    "signed",
    "zerofill",
];

fn highlight_sql(content: &str) -> Vec<Vec<CodeSeg>> {
    if content.is_empty() {
        return Vec::new();
    }
    #[derive(Clone, Copy, PartialEq)]
    enum St {
        Normal,
        LineComment,
        BlockComment,
        Str,
        Quoted,
    }
    let chars: Vec<char> = content.chars().collect();
    let mut lines: Vec<Vec<CodeSeg>> = vec![Vec::new()];
    let mut state = St::Normal;
    let mut i = 0usize;
    let at = |idx: usize| -> Option<char> { chars.get(idx).copied() };
    while i < chars.len() {
        let c = chars[i];
        if c == '\n' {
            lines.push(Vec::new());
            if state == St::LineComment {
                state = St::Normal;
            }
            i += 1;
            continue;
        }
        match state {
            St::Normal => {
                if c == '-' && at(i + 1) == Some('-') {
                    push_code_seg(&mut lines, "com", "--");
                    i += 2;
                    state = St::LineComment;
                } else if c == '/' && at(i + 1) == Some('*') {
                    push_code_seg(&mut lines, "com", "/*");
                    i += 2;
                    state = St::BlockComment;
                } else if c == '\'' {
                    push_code_seg(&mut lines, "str", "'");
                    i += 1;
                    state = St::Str;
                } else if c == '"' {
                    push_code_seg(&mut lines, "ann", "\"");
                    i += 1;
                    state = St::Quoted;
                } else if c.is_ascii_alphabetic() || c == '_' {
                    let start = i;
                    i += 1;
                    while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '$') {
                        i += 1;
                    }
                    let text: String = chars[start..i].iter().collect();
                    let class = if SQL_KEYWORDS.contains(&text.to_ascii_lowercase().as_str()) { "kw" } else { "plain" };
                    push_code_seg(&mut lines, class, &text);
                } else if c.is_ascii_digit() {
                    let start = i;
                    i += 1;
                    while i < chars.len() && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '_' | '.')) {
                        i += 1;
                    }
                    let text: String = chars[start..i].iter().collect();
                    push_code_seg(&mut lines, "num", &text);
                } else {
                    push_code_seg(&mut lines, "plain", &c.to_string());
                    i += 1;
                }
            }
            St::LineComment => {
                push_code_seg(&mut lines, "com", &c.to_string());
                i += 1;
            }
            St::BlockComment => {
                if c == '*' && at(i + 1) == Some('/') {
                    push_code_seg(&mut lines, "com", "*/");
                    i += 2;
                    state = St::Normal;
                } else {
                    push_code_seg(&mut lines, "com", &c.to_string());
                    i += 1;
                }
            }
            St::Str => {
                if c == '\'' && at(i + 1) == Some('\'') {
                    push_code_seg(&mut lines, "str", "''");
                    i += 2;
                } else {
                    push_code_seg(&mut lines, "str", &c.to_string());
                    i += 1;
                    if c == '\'' {
                        state = St::Normal;
                    }
                }
            }
            St::Quoted => {
                if c == '"' && at(i + 1) == Some('"') {
                    push_code_seg(&mut lines, "ann", "\"\"");
                    i += 2;
                } else {
                    push_code_seg(&mut lines, "ann", &c.to_string());
                    i += 1;
                    if c == '"' {
                        state = St::Normal;
                    }
                }
            }
        }
    }
    if content.ends_with('\n') && lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines
}

fn push_line_seg(line: &mut Vec<CodeSeg>, class: &'static str, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = line.last_mut()
        && last.class == class
    {
        last.text.push_str(text);
        return;
    }
    line.push(CodeSeg { text: text.to_string(), class });
}

fn highlight_config(content: &str) -> Vec<Vec<CodeSeg>> {
    let mut lines: Vec<Vec<CodeSeg>> = Vec::new();
    for line in content.lines() {
        let chars: Vec<char> = line.chars().collect();
        let mut line_segs: Vec<CodeSeg> = Vec::new();
        let lead = chars.iter().take_while(|c| c.is_whitespace()).count();
        if chars.get(lead).is_some_and(|c| *c == '#' || *c == '!') {
            push_line_seg(&mut line_segs, "com", line);
            lines.push(line_segs);
            continue;
        }
        // Find the first unquoted key/value separator (`=` or `:`), then color the key.
        let mut delim: Option<usize> = None;
        let mut quote: Option<char> = None;
        let mut i = 0usize;
        while i < chars.len() {
            let c = chars[i];
            if let Some(q) = quote {
                if c == '\\' && q == '"' {
                    i += 2;
                    continue;
                }
                if c == q {
                    quote = None;
                }
            } else if c == '"' || c == '\'' {
                quote = Some(c);
            } else if c == '=' || c == ':' {
                delim = Some(i);
                break;
            }
            i += 1;
        }
        let key_end = delim.unwrap_or(chars.len());
        let lead_n = chars[..key_end].iter().take_while(|c| c.is_whitespace()).count();
        let trail_n = chars[..key_end].iter().rev().take_while(|c| c.is_whitespace()).count();
        let key_stop = key_end.saturating_sub(trail_n).max(lead_n);
        let seg_text = |range: &[char]| -> String { range.iter().collect() };
        if lead_n > 0 {
            push_line_seg(&mut line_segs, "plain", &seg_text(&chars[..lead_n]));
        }
        if key_stop > lead_n {
            push_line_seg(&mut line_segs, "ann", &seg_text(&chars[lead_n..key_stop]));
        }
        if key_stop < key_end {
            push_line_seg(&mut line_segs, "plain", &seg_text(&chars[key_stop..key_end]));
        }
        let mut i = key_end;
        if let Some(d) = delim {
            push_line_seg(&mut line_segs, "plain", &seg_text(&chars[d..=d]));
            i = d + 1;
        }
        let mut quote: Option<char> = None;
        while i < chars.len() {
            let c = chars[i];
            if let Some(q) = quote {
                push_line_seg(&mut line_segs, "str", &c.to_string());
                i += 1;
                if c == '\\' && q == '"' && i < chars.len() {
                    push_line_seg(&mut line_segs, "str", &chars[i].to_string());
                    i += 1;
                } else if c == q {
                    quote = None;
                }
                continue;
            }
            if c == '#' && (i == 0 || chars[i - 1].is_whitespace()) {
                push_line_seg(&mut line_segs, "com", &seg_text(&chars[i..]));
                break;
            }
            if c == '"' || c == '\'' {
                quote = Some(c);
                push_line_seg(&mut line_segs, "str", &c.to_string());
                i += 1;
            } else if c.is_ascii_digit() {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '_' | '.')) {
                    i += 1;
                }
                push_line_seg(&mut line_segs, "num", &seg_text(&chars[start..i]));
            } else if c.is_alphabetic() || c == '_' {
                let start = i;
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '-') {
                    i += 1;
                }
                let word: String = chars[start..i].iter().collect();
                let class = if matches!(
                    word.to_ascii_lowercase().as_str(),
                    "true" | "false" | "null" | "yes" | "no" | "on" | "off"
                ) {
                    "kw"
                } else {
                    "plain"
                };
                push_line_seg(&mut line_segs, class, &word);
            } else {
                push_line_seg(&mut line_segs, "plain", &c.to_string());
                i += 1;
            }
        }
        lines.push(line_segs);
    }
    lines
}

fn highlight_xml(content: &str) -> Vec<Vec<CodeSeg>> {
    if content.is_empty() {
        return Vec::new();
    }
    #[derive(Clone, Copy, PartialEq)]
    enum St {
        Normal,
        Comment,
        Tag,
        AttrStr(char),
    }
    let chars: Vec<char> = content.chars().collect();
    let mut lines: Vec<Vec<CodeSeg>> = vec![Vec::new()];
    let mut state = St::Normal;
    let mut in_tag_name = false;
    let mut i = 0usize;
    let at = |idx: usize| -> Option<char> { chars.get(idx).copied() };
    while i < chars.len() {
        let c = chars[i];
        if c == '\n' {
            lines.push(Vec::new());
            if matches!(state, St::AttrStr(_)) {
                state = St::Tag;
            }
            i += 1;
            continue;
        }
        match state {
            St::Normal => {
                if c == '<' && at(i + 1) == Some('!') && at(i + 2) == Some('-') && at(i + 3) == Some('-') {
                    push_code_seg(&mut lines, "com", "<!--");
                    i += 4;
                    state = St::Comment;
                } else if c == '<' {
                    push_code_seg(&mut lines, "plain", "<");
                    i += 1;
                    state = St::Tag;
                    in_tag_name = true;
                } else {
                    push_code_seg(&mut lines, "plain", &c.to_string());
                    i += 1;
                }
            }
            St::Comment => {
                if c == '-' && at(i + 1) == Some('-') && at(i + 2) == Some('>') {
                    push_code_seg(&mut lines, "com", "-->");
                    i += 3;
                    state = St::Normal;
                } else {
                    push_code_seg(&mut lines, "com", &c.to_string());
                    i += 1;
                }
            }
            St::Tag => {
                if c == '>' {
                    push_code_seg(&mut lines, "plain", ">");
                    i += 1;
                    state = St::Normal;
                } else if c == '"' || c == '\'' {
                    push_code_seg(&mut lines, "str", &c.to_string());
                    i += 1;
                    state = St::AttrStr(c);
                } else if c.is_alphabetic() || c == '_' || c == ':' {
                    let start = i;
                    i += 1;
                    while i < chars.len() && (chars[i].is_alphanumeric() || matches!(chars[i], '_' | '-' | ':' | '.')) {
                        i += 1;
                    }
                    let text: String = chars[start..i].iter().collect();
                    let class = if in_tag_name { "kw" } else { "ann" };
                    push_code_seg(&mut lines, class, &text);
                    in_tag_name = false;
                } else {
                    push_code_seg(&mut lines, "plain", &c.to_string());
                    i += 1;
                }
            }
            St::AttrStr(q) => {
                push_code_seg(&mut lines, "str", &c.to_string());
                i += 1;
                if c == q {
                    state = St::Tag;
                }
            }
        }
    }
    if content.ends_with('\n') && lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines
}

#[derive(Clone, Debug, PartialEq)]
pub struct OutlineItem {
    pub line: u32,
    pub label: String,
    pub detail: String,
    pub icon: String,
}

/// Model symbols located in one source file, sorted by source line for the code viewer outline.
pub fn file_outline(p: &Project, path: &str) -> Vec<OutlineItem> {
    let mut items: Vec<OutlineItem> = Vec::new();
    for e in &p.entities {
        if e.file == path {
            items.push(OutlineItem {
                line: e.line,
                label: e.name.clone(),
                detail: format!("Entity · {}", e.table),
                icon: "▣".into(),
            });
            for f in &e.fields {
                if f.line > 0 {
                    items.push(OutlineItem {
                        line: f.line,
                        label: format!("{}.{}", e.name, f.name),
                        detail: format!("Field · {} · {}", f.ty, f.column),
                        icon: "·".into(),
                    });
                }
            }
        }
    }
    for b in &p.beans {
        if b.file == path {
            items.push(OutlineItem {
                line: b.line,
                label: b.name.clone(),
                detail: format!("{} · {}", b.stereotype, b.layer),
                icon: stereotype_icon(b).into(),
            });
            for m in &b.methods {
                if m.line > 0 {
                    items.push(OutlineItem {
                        line: m.line,
                        label: format!("{}{}", b.name, m.signature),
                        detail: format!("Method · returns {}", m.returns),
                        icon: "ƒ".into(),
                    });
                }
            }
        }
    }
    for ep in &p.endpoints {
        if ep.file == path {
            items.push(OutlineItem {
                line: ep.line,
                label: format!("{} {}", ep.method, ep.path),
                detail: format!("Endpoint · {}.{}()", ep.controller, ep.handler),
                icon: "⇄".into(),
            });
        }
    }
    for msg in &p.messages {
        if msg.file == path && msg.line > 0 {
            items.push(OutlineItem {
                line: msg.line,
                label: format!("{} · {}", msg.kind, msg.channel),
                detail: format!("{} · {}.{}()", msg.direction, msg.bean, msg.handler),
                icon: "✦".into(),
            });
        }
    }
    items.sort_by(|a, b| a.line.cmp(&b.line).then_with(|| a.label.cmp(&b.label)));
    items.dedup_by(|a, b| a.line == b.line && a.label == b.label);
    items
}

pub const ENTITY_W: f64 = 264.0;
pub const ENTITY_H: f64 = 182.0;
pub const ER_W: f64 = 296.0;

/// Simple grid layout: returns (x, y) for each of `n` items, cell size w×h, gap.
pub fn grid_positions(n: usize, cols: usize, w: f64, h: f64, gap_x: f64, gap_y: f64, pad: f64) -> Vec<(f64, f64)> {
    let cols = cols.max(1);
    (0..n)
        .map(|i| {
            let r = i / cols;
            let c = i % cols;
            (pad + c as f64 * (w + gap_x), pad + r as f64 * (h + gap_y))
        })
        .collect()
}

/// Stack variable-height nodes into `cols` columns (greedy shortest column).
/// Returns positions, total width, total height.
pub fn stacked_positions(
    heights: &[f64],
    cols: usize,
    w: f64,
    gap_y: f64,
    col_gap: f64,
    pad: f64,
    top_pad: f64,
) -> (Vec<(f64, f64)>, f64, f64) {
    let cols = cols.max(1);
    let mut col_y = vec![pad + top_pad; cols];
    let mut pos = Vec::with_capacity(heights.len());
    for &h in heights {
        let mut best = 0usize;
        for c in 1..cols {
            if col_y[c] < col_y[best] {
                best = c;
            }
        }
        let x = pad + best as f64 * (w + col_gap);
        let y = col_y[best];
        pos.push((x, y));
        col_y[best] = y + h + gap_y;
    }
    let max_y = col_y.into_iter().fold(pad, f64::max);
    let width = pad * 2.0 + cols as f64 * w + (cols as f64 - 1.0) * col_gap;
    (pos, width, max_y + pad)
}

pub fn entity_layout(n: usize) -> (Vec<(f64, f64)>, f64, f64) {
    let cols = if n <= 4 {
        2
    } else if n <= 9 {
        3
    } else {
        // wider than tall, like the canvas
        ((n as f64).sqrt() * 1.15).ceil().max(4.0) as usize
    };
    let pos = grid_positions(n, cols, ENTITY_W, ENTITY_H, 84.0, 68.0, 56.0);
    let rows = n.div_ceil(cols);
    let width = 112.0 + cols as f64 * ENTITY_W + (cols as f64 - 1.0) * 84.0;
    let height = 112.0 + rows as f64 * ENTITY_H + (rows.saturating_sub(1)) as f64 * 68.0;
    (pos, width, height)
}

pub fn table_height(columns: usize) -> f64 {
    56.0 + columns as f64 * 27.0 + 14.0
}

pub fn table_layout(tables: &[Table]) -> (Vec<(f64, f64)>, f64, f64) {
    let heights: Vec<f64> = tables.iter().map(|t| table_height(t.columns.len().max(1))).collect();
    let cols = if tables.len() <= 2 {
        tables.len().max(1)
    } else if tables.len() <= 6 {
        2
    } else {
        ((tables.len() as f64).sqrt() * 1.15).ceil().max(3.0) as usize
    };
    stacked_positions(&heights, cols, ER_W, 44.0, 46.0, 28.0, 12.0)
}

pub fn bean_layer_label(layer: &str) -> &'static str {
    match layer {
        "web" => "Web · Controllers & Resources",
        "service" => "Service · Business logic",
        "data" => "Data · Repositories",
        "messaging" => "Messaging · Event handlers",
        "client" => "Clients · Other HTTP services",
        "config" => "Configuration",
        "component" => "Components",
        _ => "Other",
    }
}

/// Bean columns, left to right.
pub const BEAN_LAYERS: [&str; 7] = ["web", "service", "data", "messaging", "client", "config", "component"];
pub const BEAN_COL_GAP: f64 = 46.0;
pub const BEAN_PAD: f64 = 36.0;
pub const BEAN_W: f64 = 214.0;
pub const BEAN_H: f64 = 92.0;

/// Layout beans grouped by layer columns. Returns positions in bean order, stage width/height.
pub fn bean_layout(beans: &[Bean]) -> (Vec<(f64, f64)>, f64, f64) {
    let present: Vec<&str> = BEAN_LAYERS.iter().copied().filter(|l| beans.iter().any(|b| b.layer == *l)).collect();
    let cols = present.len().max(1);
    let (pad, col_gap) = (BEAN_PAD, BEAN_COL_GAP);
    let top = 64.0;
    let mut positions = vec![(0.0, 0.0); beans.len()];
    let mut max_y = top;
    for (ci, layer) in present.iter().enumerate() {
        let mut y = pad + top;
        for (bi, b) in beans.iter().enumerate() {
            if b.layer == *layer {
                let x = pad + ci as f64 * (BEAN_W + col_gap);
                positions[bi] = (x, y);
                y += BEAN_H + 24.0;
            }
        }
        max_y = max_y.max(y);
    }
    let width = pad * 2.0 + cols as f64 * BEAN_W + (cols as f64 - 1.0) * col_gap;
    (positions, width, max_y + pad - 12.0)
}

pub fn bean_node_index(beans: &[Bean], name: &str) -> Option<usize> {
    beans.iter().position(|b| b.name == name)
}

// ------------------------------------------------------------------ flows

pub fn flow_actor(step: &FlowStep) -> String {
    match step.kind.as_str() {
        "client" => {
            if step.label.contains("message") || step.label.contains("Consume") {
                if let Some((kind, _)) = step.label.split_once(" message") { kind.to_string() } else { "Broker".into() }
            } else if step.label.starts_with("Timer") {
                "Scheduler".into()
            } else {
                "Client".into()
            }
        }
        "db" => "Database".into(),
        "message" => {
            let label = step.label.split('→').next().unwrap_or("Broker").trim().to_string();
            if label.is_empty() { "Broker".into() } else { label }
        }
        _ => {
            if let Some(dot) = step.label.find('.') {
                step.label[..dot].to_string()
            } else if let Some(sp) = step.label.find(' ') {
                step.label[..sp].trim_end_matches('.').to_string()
            } else {
                step.label.clone()
            }
        }
    }
}

// ------------------------------------------------------------------ source highlighting

/// Split a line into (text, is_match) segments for a case-insensitive query.
pub fn highlight_segments(line: &str, query: &str) -> Vec<(String, bool)> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return vec![(line.to_string(), false)];
    }
    let lower = line.to_lowercase();
    if !lower.contains(&q) {
        return vec![(line.to_string(), false)];
    }
    // ASCII-safe slicing: fall back to byte index (lowercase of ASCII preserves offsets for common code)
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut search = 0usize;
    while let Some(rel) = lower[search..].find(&q) {
        let m = search + rel;
        if m > start && line.is_char_boundary(start) && line.is_char_boundary(m) {
            out.push((line[start..m].to_string(), false));
        }
        let end = m + q.len();
        if line.is_char_boundary(end) {
            out.push((line[m..end].to_string(), true));
        }
        start = end;
        search = end;
        if search >= lower.len() {
            break;
        }
    }
    if start < line.len() && line.is_char_boundary(start) {
        out.push((line[start..].to_string(), false));
    }
    if out.is_empty() {
        out.push((line.to_string(), false));
    }
    out
}

pub fn parse_field_id(id: &str) -> Option<(String, String)> {
    let (e, f) = id.split_once('#')?;
    Some((e.to_string(), f.to_string()))
}

pub fn parse_column_id(id: &str) -> Option<(String, String)> {
    let (t, c) = id.split_once('#')?;
    Some((t.to_string(), c.to_string()))
}

pub fn parse_step_id(id: &str) -> Option<(String, String)> {
    let (f, s) = id.rsplit_once('#')?;
    Some((f.to_string(), s.to_string()))
}

pub fn config_category_label(cat: &str) -> &'static str {
    match cat {
        "datasource" => "Datasource & database",
        "jpa" => "JPA / Hibernate",
        "messaging" => "Messaging",
        "server" => "Server & actuator",
        "security" => "Security",
        _ => "Application",
    }
}

pub fn dependency_category_label(cat: &str) -> &'static str {
    match cat {
        "web" => "Web & REST",
        "data" => "Data & ORM",
        "messaging" => "Messaging",
        "security" => "Security",
        "platform" => "Platform & tooling",
        "test" => "Testing",
        _ => "Other",
    }
}

// ------------------------------------------------------------------ messaging topology

#[derive(Clone, PartialEq)]
pub struct ProducerNode {
    pub key: String,
    pub bean: String,
    pub handler: String,
    pub kind: String,
    pub channel: String,
}

#[derive(Clone, PartialEq)]
pub struct ChannelNode {
    pub key: String,
    pub kind: String,
    pub channel: String,
    pub detail: String,
    pub produces: usize,
    pub consumes: usize,
    pub message_id: String,
}

#[derive(Clone, PartialEq)]
pub struct ConsumerNode {
    pub key: String,
    pub bean: String,
    pub handler: String,
    pub kind: String,
    pub channel: String,
}

#[derive(Clone, PartialEq)]
pub struct Topology {
    pub producers: Vec<ProducerNode>,
    pub channels: Vec<ChannelNode>,
    pub consumers: Vec<ConsumerNode>,
    pub width: f64,
    pub height: f64,
    pub p_pos: Vec<(f64, f64)>,
    pub c_pos: Vec<(f64, f64)>,
    pub k_pos: Vec<(f64, f64)>,
}

pub const TOPO_W: f64 = 222.0;
pub const TOPO_H: f64 = 96.0;

pub fn topology(project: &Project) -> Topology {
    let mut producers: Vec<ProducerNode> = Vec::new();
    let mut consumers: Vec<ConsumerNode> = Vec::new();
    let mut channels: Vec<ChannelNode> = Vec::new();
    for m in &project.messages {
        if m.direction == "produce" {
            let key = format!("{}:{}:{}", m.kind, m.bean, m.handler);
            if !producers.iter().any(|p| p.key == key) {
                producers.push(ProducerNode {
                    key,
                    bean: m.bean.clone(),
                    handler: m.handler.clone(),
                    kind: m.kind.clone(),
                    channel: m.channel.clone(),
                });
            }
        } else {
            let key = format!("{}:{}:{}", m.kind, m.bean, m.handler);
            if !consumers.iter().any(|p| p.key == key) {
                consumers.push(ConsumerNode {
                    key,
                    bean: m.bean.clone(),
                    handler: m.handler.clone(),
                    kind: m.kind.clone(),
                    channel: m.channel.clone(),
                });
            }
        }
        let ckey = format!("{}:{}", m.kind, m.channel);
        if let Some(c) = channels.iter_mut().find(|c| c.key == ckey) {
            if m.direction == "produce" {
                c.produces += 1;
            } else {
                c.consumes += 1;
            }
            if c.detail.is_empty() {
                c.detail = m.detail.clone();
            }
        } else {
            channels.push(ChannelNode {
                key: ckey,
                kind: m.kind.clone(),
                channel: m.channel.clone(),
                detail: m.detail.clone(),
                produces: usize::from(m.direction == "produce"),
                consumes: usize::from(m.direction == "consume"),
                message_id: m.id.clone(),
            });
        }
    }
    let pad = 28.0;
    let gap_y = 22.0;
    let col_gap = 76.0;
    let top = 34.0;
    let mut p_pos = grid_positions(producers.len(), 1, TOPO_W, TOPO_H, 0.0, gap_y, pad + top);
    let mut c_pos = grid_positions(channels.len(), 1, TOPO_W, TOPO_H + 14.0, 0.0, gap_y, pad + top);
    let mut k_pos = grid_positions(consumers.len(), 1, TOPO_W, TOPO_H, 0.0, gap_y, pad + top);
    for (x, _) in p_pos.iter_mut() {
        *x = topo_col_x(0);
    }
    for (x, _) in c_pos.iter_mut() {
        *x = topo_col_x(1);
    }
    for (x, _) in k_pos.iter_mut() {
        *x = topo_col_x(2);
    }
    let width = pad * 2.0 + 3.0 * TOPO_W + 2.0 * col_gap;
    let rows = producers.len().max(channels.len()).max(consumers.len());
    let max_row_h = TOPO_H + 14.0;
    let height = pad + top + rows as f64 * (max_row_h + gap_y) + 26.0;
    Topology { producers, channels, consumers, width, height, p_pos, c_pos, k_pos }
}

/// X of a topology column (producers, channels, consumers).
pub fn topo_col_x(col: usize) -> f64 {
    28.0 + col as f64 * (TOPO_W + 76.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syntax_highlight_preserves_line_text_and_tokens() {
        let src = "package a;\n@RestController\n// note\npublic class C {\n  String s = \"hi\"; /* block\n  still */ int n = 42;\n}\n";
        let lines = code_highlight_lines_for(src, CodeLang::Java);
        assert_eq!(lines.len(), src.lines().count());
        for (i, expected) in src.lines().enumerate() {
            let got: String = lines[i].iter().map(|seg| seg.text.as_str()).collect();
            assert_eq!(got, expected, "line {i}");
        }
        let segs: Vec<(&str, &str)> = lines.iter().flatten().map(|seg| (seg.class, seg.text.as_str())).collect();
        assert!(segs.iter().any(|(c, t)| *c == "kw" && *t == "package"), "{segs:?}");
        assert!(segs.iter().any(|(c, t)| *c == "ann" && *t == "@RestController"), "{segs:?}");
        assert!(segs.iter().any(|(c, t)| *c == "com" && *t == "// note"), "{segs:?}");
        assert!(segs.iter().any(|(c, t)| *c == "num" && *t == "42"), "{segs:?}");
        assert!(segs.iter().any(|(c, t)| *c == "str" && t.contains("hi")), "{segs:?}");
        assert!(lines[4].iter().any(|seg| seg.class == "com"), "block comment starts: {:?}", lines[4]);
        assert!(lines[5].iter().any(|seg| seg.class == "com"), "block comment continues: {:?}", lines[5]);
    }

    #[test]
    fn highlights_sql_config_and_xml_without_losing_text() {
        let sql = "SELECT id, 'it''s' FROM orders -- note\nWHERE name = \"select\";\n";
        let lines = code_highlight_lines_for(sql, CodeLang::Sql);
        assert_eq!(lines.len(), sql.lines().count());
        for (i, expected) in sql.lines().enumerate() {
            let got: String = lines[i].iter().map(|seg| seg.text.as_str()).collect();
            assert_eq!(got, expected, "sql line {i}");
        }
        let segs: Vec<(&str, &str)> = lines.iter().flatten().map(|seg| (seg.class, seg.text.as_str())).collect();
        assert!(segs.iter().any(|(c, t)| *c == "kw" && *t == "SELECT"), "{segs:?}");
        assert!(segs.iter().any(|(c, t)| *c == "com" && t.contains("-- note")), "{segs:?}");
        assert!(segs.iter().any(|(c, t)| *c == "str" && t.contains("it''s")), "{segs:?}");
        assert!(segs.iter().any(|(c, t)| *c == "ann" && t.contains("select")), "{segs:?}");

        let cfg = "# comment\nserver.port=9090\nname: \"a#b\" # tail\nfeature.enabled=true\n";
        let lines = code_highlight_lines_for(cfg, CodeLang::Config);
        assert_eq!(lines.len(), cfg.lines().count());
        for (i, expected) in cfg.lines().enumerate() {
            let got: String = lines[i].iter().map(|seg| seg.text.as_str()).collect();
            assert_eq!(got, expected, "config line {i}");
        }
        let segs: Vec<(&str, &str)> = lines.iter().flatten().map(|seg| (seg.class, seg.text.as_str())).collect();
        assert!(segs.iter().any(|(c, t)| *c == "com" && t.contains("# comment")), "{segs:?}");
        assert!(segs.iter().any(|(c, t)| *c == "ann" && *t == "server.port"), "{segs:?}");
        assert!(segs.iter().any(|(c, t)| *c == "num" && *t == "9090"), "{segs:?}");
        assert!(segs.iter().any(|(c, t)| *c == "kw" && *t == "true"), "{segs:?}");
        assert!(segs.iter().any(|(c, t)| *c == "str" && t.contains("a#b")), "{segs:?}");
        assert!(segs.iter().any(|(c, t)| *c == "com" && t.contains("# tail")), "{segs:?}");

        let xml = "<root attr=\"v\">\n  <!-- note -->\n  <item>text</item>\n</root>\n";
        let lines = code_highlight_lines_for(xml, CodeLang::Xml);
        assert_eq!(lines.len(), xml.lines().count());
        for (i, expected) in xml.lines().enumerate() {
            let got: String = lines[i].iter().map(|seg| seg.text.as_str()).collect();
            assert_eq!(got, expected, "xml line {i}");
        }
        let segs: Vec<(&str, &str)> = lines.iter().flatten().map(|seg| (seg.class, seg.text.as_str())).collect();
        assert!(segs.iter().any(|(c, t)| *c == "kw" && *t == "root"), "{segs:?}");
        assert!(segs.iter().any(|(c, t)| *c == "ann" && *t == "attr"), "{segs:?}");
        assert!(segs.iter().any(|(c, t)| *c == "str" && t.contains("v")), "{segs:?}");
        assert!(segs.iter().any(|(c, t)| *c == "com" && t.contains("<!-- note -->")), "{segs:?}");
    }
}
