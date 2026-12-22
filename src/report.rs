//! A project as one Markdown document with Mermaid diagrams: for a wiki, a pull request or an AI prompt.

use crate::model::*;
use std::fmt::Write;

/// A table cell: one line, with pipes escaped.
fn cell(text: &str) -> String {
    text.replace(['\n', '\r'], " ").replace('|', "\\|")
}

/// An identifier Mermaid accepts.
fn node(name: &str) -> String {
    name.chars().map(|c| if c.is_alphanumeric() || c == '_' { c } else { '_' }).collect()
}

fn table(out: &mut String, title: &str, head: &[&str], rows: Vec<Vec<String>>) {
    if rows.is_empty() {
        return;
    }
    _ = writeln!(out, "\n## {title}\n\n| {} |\n|{}", head.join(" | "), "---|".repeat(head.len()));
    for row in rows {
        _ = writeln!(out, "| {} |", row.iter().map(|c| cell(c)).collect::<Vec<_>>().join(" | "));
    }
}

fn er_diagram(tables: &[Table]) -> String {
    let mut out = String::from("```mermaid\nerDiagram\n");
    for t in tables {
        _ = writeln!(out, "  {} {{", node(&t.name));
        for c in &t.columns {
            let ty = if c.ty.is_empty() { "unknown".to_string() } else { node(&c.ty) };
            let key = match (c.pk, c.fk.is_empty()) {
                (true, true) => " PK",
                (true, false) => " PK, FK",
                (false, false) => " FK",
                (false, true) => "",
            };
            _ = writeln!(out, "    {ty} {}{key}", node(&c.name));
        }
        out.push_str("  }\n");
    }
    for t in tables {
        for c in t.columns.iter().filter(|c| !c.fk.is_empty()) {
            _ = writeln!(out, "  {} ||--o{{ {} : \"{}\"", node(&c.fk), node(&t.name), c.name.replace('"', ""));
        }
    }
    out + "```\n"
}

fn bean_diagram(beans: &[Bean]) -> String {
    let mut out = String::from("```mermaid\nflowchart LR\n");
    for b in beans {
        for d in &b.dependencies {
            _ = writeln!(out, "  {} --> {}", node(&b.name), node(d));
        }
    }
    out + "```\n"
}

/// The whole analyzed project as Markdown. Configuration values are left out: they may hold secrets.
pub fn markdown(p: &Project) -> String {
    let mut out = format!("# {}\n\n{}\n\n", p.name, p.description);
    let facts = [
        ("Framework", &p.framework),
        ("Build", &p.build_tool),
        ("Java", &p.java_version),
        ("Database", &p.database),
        ("Port", &p.server_port),
        ("Base path", &p.base_path),
        ("Main class", &p.main_class),
        ("Run", &p.run_command),
    ];
    for (label, value) in facts.iter().filter(|(_, v)| !v.is_empty()) {
        _ = writeln!(out, "- **{label}:** {value}");
    }
    let s = &p.stats;
    _ = writeln!(
        out,
        "- **Size:** {} files, {} lines, {} entities, {} beans, {} endpoints, {} tables",
        s.files, s.loc, s.entities, s.beans, s.endpoints, s.tables
    );
    table(
        &mut out,
        "Insights",
        &["Severity", "Finding", "Detail"],
        p.issues.iter().map(|i| vec![i.severity.clone(), i.title.clone(), i.detail.clone()]).collect(),
    );
    table(
        &mut out,
        "Endpoints",
        &["Method", "Path", "Handler", "Secured", "Calls"],
        p.endpoints
            .iter()
            .map(|e| {
                let flow = p.flows.iter().find(|f| f.id == format!("flow:{}", e.id));
                let calls: Vec<&str> =
                    flow.map(|f| f.steps.iter().skip(2).map(|s| s.label.as_str()).collect()).unwrap_or_default();
                vec![
                    e.method.clone(),
                    format!("{}{}", p.base_path, e.path),
                    format!("{}.{}", e.controller, e.handler),
                    if e.secured { "yes".into() } else { String::new() },
                    calls.join(" → "),
                ]
            })
            .collect(),
    );
    if !p.tables.is_empty() {
        _ = write!(out, "\n## Database\n\n{}", er_diagram(&p.tables));
    }
    if p.beans.iter().any(|b| !b.dependencies.is_empty()) {
        _ = write!(out, "\n## Beans\n\n{}", bean_diagram(&p.beans));
    }
    table(
        &mut out,
        "Messaging",
        &["Broker", "Channel", "Direction", "Handler"],
        p.messages
            .iter()
            .map(|m| vec![m.kind.clone(), m.channel.clone(), m.direction.clone(), format!("{}.{}", m.bean, m.handler)])
            .collect(),
    );
    table(
        &mut out,
        "Dependencies",
        &["Artifact", "Version", "Scope"],
        p.dependencies
            .iter()
            .map(|d| vec![format!("{}:{}", d.group, d.artifact), d.version.clone(), d.scope.clone()])
            .collect(),
    );
    out
}

/// A `curl` command for an endpoint of the locally running project.
pub fn curl(p: &Project, e: &Endpoint) -> String {
    let port = if p.server_port.is_empty() { "8080" } else { &p.server_port };
    let url = format!("http://localhost:{port}{}{}", p.base_path, e.path).replace('\'', "%27");
    let body = if matches!(e.method.as_str(), "POST" | "PUT" | "PATCH") {
        " -H 'Content-Type: application/json' -d '{}'"
    } else {
        ""
    };
    // -g: braces of path variables are sent as they are until they are filled in
    format!("curl -g -X {} '{url}'{body}", e.method)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_covers_every_example_and_hides_config_values() {
        for p in crate::analyzer::all_examples() {
            let md = markdown(&p);
            assert!(md.starts_with(&format!("# {}\n", p.name)));
            for t in &p.tables {
                assert!(md.contains(&format!("  {} {{\n", t.name)), "{} has {}", p.name, t.name);
            }
            for e in &p.endpoints {
                assert!(md.contains(&e.path), "{} has {}", p.name, e.path);
            }
            for c in p.configs.iter().filter(|c| c.key.ends_with("password") && c.value.len() > 5) {
                assert!(!md.contains(&c.value), "{} leaks {}", p.name, c.key);
            }
            assert_eq!(md.matches("```").count() % 2, 0);
        }
    }

    #[test]
    fn curl_names_the_running_project() {
        let p = Project { server_port: "9966".into(), base_path: "/api".into(), ..Default::default() };
        let e = Endpoint { method: "POST".into(), path: "/owners/{id}".into(), ..Default::default() };
        assert_eq!(
            curl(&p, &e),
            "curl -g -X POST 'http://localhost:9966/api/owners/{id}' -H 'Content-Type: application/json' -d '{}'"
        );
    }
}
