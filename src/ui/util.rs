//! Pure UI helpers: matching, graph layout, labels and formatting.

use crate::model::*;

pub fn matches(query: &str, haystack: &[&str]) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    haystack.iter().any(|h| h.to_lowercase().contains(&q))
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
        "client" => "k-client",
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
    for f in &p.files {
        if matches(q, &[&f.path, &f.kind]) {
            let name = f.path.rsplit('/').next().unwrap_or(&f.path).to_string();
            add("File", "❮❯", name, f.path.clone(), "source", "file", f.path.clone(), 0);
        }
    }
    let ql = q.to_lowercase();
    let rank = |h: &SearchHit| -> u8 {
        let l = h.label.to_lowercase();
        if l == ql {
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
pub fn code_highlight_lines(content: &str) -> Vec<Vec<CodeSeg>> {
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
        4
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
        3
    };
    stacked_positions(&heights, cols, ER_W, 44.0, 46.0, 28.0, 12.0)
}

pub fn bean_layer_label(layer: &str) -> &'static str {
    match layer {
        "web" => "Web · Controllers & Resources",
        "service" => "Service · Business logic",
        "data" => "Data · Repositories",
        "messaging" => "Messaging · Event handlers",
        "config" => "Configuration",
        "component" => "Components",
        _ => "Other",
    }
}

pub const BEAN_W: f64 = 214.0;
pub const BEAN_H: f64 = 92.0;

/// Layout beans grouped by layer columns. Returns positions in bean order, stage width/height.
pub fn bean_layout(beans: &[Bean]) -> (Vec<(f64, f64)>, f64, f64) {
    let layers = ["web", "service", "data", "messaging", "config", "component"];
    let present: Vec<&str> = layers.iter().copied().filter(|l| beans.iter().any(|b| b.layer == *l)).collect();
    let cols = present.len().max(1);
    let pad = 36.0;
    let col_gap = 46.0;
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
        let lines = code_highlight_lines(src);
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
}
