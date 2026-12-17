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

pub fn match_count(p: &Project, query: &str) -> usize {
    let q = query.trim();
    if q.is_empty() {
        return 0;
    }
    let mut n = 0usize;
    for e in &p.entities {
        if matches(q, &[&e.name, &e.table]) {
            n += 1;
        }
        for f in &e.fields {
            if matches(q, &[&f.name, &f.column, &f.ty]) {
                n += 1;
            }
        }
    }
    for b in &p.beans {
        if matches(q, &[&b.name, &b.stereotype]) {
            n += 1;
        }
    }
    for ep in &p.endpoints {
        if matches(q, &[&ep.path, &ep.handler, &ep.controller, &ep.method]) {
            n += 1;
        }
    }
    for t in &p.tables {
        if matches(q, &[&t.name, &t.entity]) {
            n += 1;
        }
        for c in &t.columns {
            if matches(q, &[&c.name, &c.ty]) {
                n += 1;
            }
        }
    }
    for m in &p.messages {
        if matches(q, &[&m.channel, &m.kind, &m.handler, &m.bean]) {
            n += 1;
        }
    }
    for f in &p.flows {
        if matches(q, &[&f.name, &f.trigger]) {
            n += 1;
        }
    }
    for c in &p.configs {
        if matches(q, &[&c.key, &c.value]) {
            n += 1;
        }
    }
    for d in &p.dependencies {
        if matches(q, &[&d.artifact, &d.group]) {
            n += 1;
        }
    }
    n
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
