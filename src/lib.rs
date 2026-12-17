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

fn patch_table_name(content: &str, old: &str, new: &str) -> String {
    let Some(pos) = content.find("@Table") else { return content.to_string() };
    let rest = &content[pos..];
    let Some(open) = rest.find('(') else { return content.to_string() };
    let Some(close) = rest[open..].find(')').map(|p| open + p) else { return content.to_string() };
    let annotation = &rest[..=close];
    let needle = format!("\"{old}\"");
    let updated = if annotation.contains(&needle) {
        annotation.replacen(&needle, &format!("\"{new}\""), 1)
    } else {
        let inner = rest[open + 1..close].trim();
        if inner.contains("name") {
            return content.to_string();
        }
        if inner.is_empty() {
            format!("{}(name = \"{new}\")", &rest[..open])
        } else {
            format!("{}(name = \"{new}\", {inner})", &rest[..open])
        }
    };
    format!("{}{updated}{}", &content[..pos], &rest[close + 1..])
}

fn patch_config_value(content: &str, key: &str, new_value: &str) -> String {
    if content.contains("<property") {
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
    for line in content.lines() {
        let trimmed = line.trim_start();
        let indent = &line[..line.len() - trimmed.len()];
        if trimmed.starts_with('#') || trimmed.starts_with('!') {
            lines.push(line.to_string());
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix(key) {
            let rest_t = rest.trim_start();
            if rest_t.starts_with('=') || rest_t.starts_with(':') {
                let sep = rest_t.chars().next().unwrap();
                lines.push(format!("{indent}{key}{sep} {new_value}"));
                continue;
            }
        }
        // yml nested: key is last dotted segment
        if key.contains('.') {
            let last = key.rsplit('.').next().unwrap_or(key);
            if let Some(rest) = trimmed.strip_prefix(last) {
                let rest_t = rest.trim_start();
                if rest_t.starts_with(':') && !rest_t.starts_with("::") {
                    lines.push(format!("{indent}{last}: {new_value}"));
                    continue;
                }
            }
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
    let starts: Vec<usize> = std::iter::once(0).chain(content.match_indices('\n').map(|(i, _)| i + 1)).collect();
    let line_at = |i: usize| -> &str {
        let start = starts[i];
        let end = starts.get(i + 1).map(|e| e.saturating_sub(1)).unwrap_or(content.len());
        &content[start..end]
    };
    let nlines = if content.ends_with('\n') { starts.len().saturating_sub(1) } else { starts.len() };
    let Some(fi) = (0..nlines).find(|&i| line_has_field_decl(line_at(i), field_name)) else {
        return content.to_string();
    };
    let mut apos: Option<usize> = None;
    let fi_line = line_at(fi);
    if let Some(p) = fi_line.find("@Column")
        && fi_line[p..].contains('(')
    {
        apos = Some(starts[fi] + p);
    }
    if apos.is_none() {
        let mut i = fi;
        let mut scanned = 0usize;
        while i > 0 && scanned < 12 {
            i -= 1;
            scanned += 1;
            let line = line_at(i);
            if let Some(p) = line.find("@Column")
                && line[p..].contains('(')
            {
                apos = Some(starts[i] + p);
                break;
            }
            let t = line.trim();
            if t.ends_with(';') || t.ends_with('}') || t.ends_with('{') {
                break;
            }
        }
    }
    match apos {
        Some(apos) => {
            let rest = &content[apos..];
            let Some(open_rel) = rest.find('(') else { return content.to_string() };
            let open = apos + open_rel;
            let Some(close) = find_close_paren(content, open) else { return content.to_string() };
            let inner = content[open + 1..close].trim();
            let mut parts: Vec<String> =
                inner.split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
            let mut replaced = false;
            for p in &mut parts {
                let pt = p.trim_start();
                if pt.starts_with(&format!("{key} ")) || pt.starts_with(&format!("{key}=")) {
                    *p = format!("{key} = {value}");
                    replaced = true;
                    break;
                }
            }
            if !replaced {
                parts.push(format!("{key} = {value}"));
            }
            let name = content[apos..open].trim_end();
            let updated = format!("{name}({})", parts.join(", "));
            format!("{}{}{}", &content[..apos], updated, &content[close + 1..])
        }
        None => {
            let line_start = starts[fi];
            let indent: String = content[line_start..].chars().take_while(|c| c.is_whitespace()).collect();
            format!("{}{indent}@Column({key} = {value})\n{}", &content[..line_start], &content[line_start..])
        }
    }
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
async fn blocking_write(root: String, changes: Vec<(String, String)>) -> Result<usize, String> {
    let task = move || {
        let base = std::path::Path::new(&root);
        let mut n = 0usize;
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
async fn blocking_write(_root: String, _changes: Vec<(String, String)>) -> Result<usize, String> {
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
            let mut changes: Vec<(String, String)> = Vec::new();
            if is_disk {
                for f in &mut proj.files {
                    if f.path.ends_with(".java") || f.path.ends_with(".sql") || f.path.ends_with(".xml") {
                        let replaced = replace_word(&f.content, &old, &new_name);
                        if replaced != f.content {
                            f.content = replaced.clone();
                            changes.push((f.path.clone(), replaced));
                        }
                    }
                }
            }
            let e = &mut proj.entities[eidx];
            e.name = new_name.clone();
            e.id = format!("entity:{new_name}");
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
                for dep in &mut b.dependencies {
                    if dep == &old {
                        *dep = new_name.clone();
                    }
                }
            }
            for ep in &mut proj.endpoints {
                if ep.controller == old {
                    ep.controller = new_name.clone();
                }
            }
            for msg in &mut proj.messages {
                if msg.bean == old {
                    msg.bean = new_name.clone();
                }
            }
            for flow in &mut proj.flows {
                for step in &mut flow.steps {
                    if step.label.contains(&old) {
                        step.label = replace_word(&step.label, &old, &new_name);
                    }
                }
            }
            if sel.kind == "entity" && sel.id == entity_id {
                sel.id = format!("entity:{new_name}");
            }
            if sel.kind == "field" && sel.id.starts_with(&format!("entity:{old}#")) {
                let rest = sel.id.split_once('#').map(|(_, r)| r.to_string()).unwrap_or_default();
                sel.id = format!("entity:{new_name}#{rest}");
            }
            if !changes.is_empty() {
                let root = proj.path.clone();
                let old_c = old.clone();
                let new_c = new_name.clone();
                cx.run(
                    Effect::new("write_sources", move |h: Handle<Javis>| async move {
                        let result = blocking_write(root, changes).await;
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
                    if f.path == efile {
                        let mut replaced = replace_word(&f.content, &old, &new_name);
                        if old_col == snake_case(&old) && new_col != old_col {
                            let quoted_col = format!("\"{new_col}\"");
                            replaced = patch_column_attr(&replaced, &new_name, "name", &quoted_col);
                        }
                        if replaced != f.content {
                            f.content = replaced.clone();
                            changes.push((f.path.clone(), replaced));
                        }
                    }
                }
            }
            let f = &mut proj.entities[eidx].fields[fidx];
            f.name = new_name.clone();
            f.column = new_col.clone();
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
            if !changes.is_empty() {
                let root = proj.path.clone();
                let new_c = new_name.clone();
                cx.run(
                    Effect::new("write_sources", move |h: Handle<Javis>| async move {
                        let result = blocking_write(root, changes).await;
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
                        patch_table_name(&f.content, &old_table, &new_table)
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
            if !changes.is_empty() {
                let root = proj.path.clone();
                let new_c = new_table.clone();
                cx.run(
                    Effect::new("write_sources", move |h: Handle<Javis>| async move {
                        let result = blocking_write(root, changes).await;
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
                    if f.path == efile {
                        let replaced = patch_column_attr(&f.content, &field_name, "name", &quoted_new);
                        if replaced != f.content {
                            f.content = replaced.clone();
                            changes.push((f.path.clone(), replaced));
                        }
                    }
                }
            }
            proj.entities[eidx].fields[fidx].column = new_column.clone();
            if let Some(t) = proj.tables.iter_mut().find(|t| t.name == table_name)
                && let Some(c) = t.columns.iter_mut().find(|c| c.name == old_col)
            {
                c.name = new_column.clone();
            }
            if !changes.is_empty() {
                let root = proj.path.clone();
                let new_c = new_column.clone();
                cx.run(
                    Effect::new("write_sources", move |h: Handle<Javis>| async move {
                        let result = blocking_write(root, changes).await;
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
            let mut src_key = String::new();
            match prop.as_str() {
                "nullable" => {
                    proj.entities[eidx].fields[fidx].nullable = flag;
                    src_key = "nullable".into();
                }
                "unique" => {
                    proj.entities[eidx].fields[fidx].unique = flag;
                    src_key = "unique".into();
                }
                "generated" => {
                    proj.entities[eidx].fields[fidx].generated = flag;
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
            if proj.source == "disk" && !src_key.is_empty() {
                let val = if flag { "true" } else { "false" };
                for f in &mut proj.files {
                    if f.path == efile {
                        let replaced = patch_column_attr(&f.content, &field_name, &src_key, val);
                        if replaced != f.content {
                            f.content = replaced.clone();
                            changes.push((f.path.clone(), replaced));
                        }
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
                        match blocking_write(root, changes).await {
                            Ok(n) => _ = h.patched(true, format!("Saved {n} file(s) — {fname}.{prop_c} updated")),
                            Err(e) => _ = h.patched(true, format!("Updated in workspace; source write failed: {e}")),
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
            let mut changes = Vec::new();
            if is_disk {
                for f in &mut proj.files {
                    if f.path.ends_with(".java") || f.path.ends_with(".xml") {
                        let replaced = replace_word(&f.content, &old, &new_name);
                        if replaced != f.content {
                            f.content = replaced.clone();
                            changes.push((f.path.clone(), replaced));
                        }
                    }
                }
            }
            proj.beans[bidx].name = new_name.clone();
            proj.beans[bidx].id = format!("bean:{new_name}");
            for b in &mut proj.beans {
                for dep in &mut b.dependencies {
                    if dep == &old {
                        *dep = new_name.clone();
                    }
                }
            }
            for ep in &mut proj.endpoints {
                if ep.controller == old {
                    ep.controller = new_name.clone();
                    ep.id = format!("endpoint:{}:{}:{}#{}", ep.method, ep.path, ep.controller, ep.handler);
                }
            }
            for msg in &mut proj.messages {
                if msg.bean == old {
                    msg.bean = new_name.clone();
                }
                msg.id = msg.id.replace(&old, &new_name);
            }
            for flow in &mut proj.flows {
                for step in &mut flow.steps {
                    if step.label.contains(&old) {
                        step.label = replace_word(&step.label, &old, &new_name);
                    }
                }
                flow.trigger = replace_word(&flow.trigger, &old, &new_name);
                flow.id = flow.id.replace(&old, &new_name);
            }
            if sel.kind == "bean" && sel.id == bean_id {
                sel.id = format!("bean:{new_name}");
            }
            if sel.kind == "flow" || sel.kind == "step" {
                sel.id = sel.id.replace(&old, &new_name);
            }
            if !changes.is_empty() {
                let root = proj.path.clone();
                let new_c = new_name.clone();
                cx.run(
                    Effect::new("write_sources", move |h: Handle<Javis>| async move {
                        let result = blocking_write(root, changes).await;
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
                        let result = blocking_write(root, changes).await;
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
    once(|| {
        if javis().projects.is_empty() {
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
        h.set_table_name(pid.clone(), entity.id.clone(), "renamed_table".into()).unwrap();
        {
            let st = h.state();
            assert!(st.projects.iter().find(|p| p.id == pid).unwrap().tables.iter().any(|t| t.name == "renamed_table"));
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
        let java = std::fs::read_to_string(root.join("src/main/java/demo/Item.java")).unwrap();
        assert!(java.contains("CatalogItem"));
        h.rename_field(p.id.clone(), "entity:CatalogItem".into(), "itemName".into(), "displayName".into()).unwrap();
        t.settle();
        let java = std::fs::read_to_string(root.join("src/main/java/demo/Item.java")).unwrap();
        assert!(java.contains("displayName"));
        assert!(java.contains("@Column(name = \"display_name\""), "java: {java}");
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
        let java = std::fs::read_to_string(root.join("src/main/java/demo/Item.java")).unwrap();
        assert!(java.contains("@Table(name = \"catalog_item\")"), "java: {java}");
        assert!(java.contains("display_code"), "java: {java}");
        let sql = std::fs::read_to_string(root.join("src/main/resources/db/schema.sql")).unwrap();
        assert!(sql.contains("CREATE TABLE catalog_item"), "sql: {sql}");
        let cfg = p.configs.iter().find(|c| c.key == "server.port").unwrap().clone();
        h.update_config(p.id.clone(), cfg.id.clone(), "9091".into()).unwrap();
        t.settle();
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
        let refreshed_entity =
            refreshed.entities.iter().find(|e| e.name == "CatalogItem").expect("entity after refresh");
        assert_eq!(refreshed_entity.table, "catalog_item");
        assert!(
            refreshed_entity.fields.iter().any(|f| f.name == "displayName" && f.column == "display_code"),
            "fields after refresh: {:?}",
            refreshed_entity.fields
        );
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
    fn the_saved_shape_is_as_kept() {
        aio::testing::saved_shape("saved-shape.json").cell::<Javis>().check();
    }
}
