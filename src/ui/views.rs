//! The middle doc views: one rich visual per aspect of the analyzed project.

use crate::model::*;
use crate::prelude::*;
use crate::ui::util::*;
use aio::kit::{ZoomPan, ZoomView, fit_view};

// ------------------------------------------------------------------ shared host

/// The whole graph centred; one too big for the smallest scale starts at its top left corner instead
/// of losing every edge.
fn fitted(content: (f64, f64), viewport: (f64, f64), min_scale: f64) -> ZoomView {
    let pad = 16.0;
    let v = fit_view(content, viewport, pad, (min_scale, 1.0));
    ZoomView { x: v.x.max(pad), y: v.y.max(pad), ..v }
}

/// Zoomable canvas that fits its content to the real mounted viewport on first render,
/// instead of guessing the available space from the window width.
#[component]
fn FittedZoom(
    class: String,
    data_t: String,
    content_width: f64,
    content_height: f64,
    #[props(default = 0.35)] min_scale: f64,
    children: View,
) -> View {
    let size = signal(|| None::<(f64, f64)>);
    let host_class = format!("{class} fitted-zoom");
    rsx! {
        div {
            class: host_class,
            "data-t": data_t,
            onmounted: move |e| async move {
                let (w, h) = match e.data().get_client_rect().await {
                    Ok(r) if r.width() > 0.0 && r.height() > 0.0 => (r.width(), r.height()),
                    _ => (760.0, 520.0),
                };
                size.set(Some((w, h)));
            },
            // A new size fits the graph again.
            onresize: move |e| {
                let Ok(b) = e.data().get_border_box_size() else { return };
                let now = size.get_untracked();
                if now.is_some_and(|(w, h)| (w - b.width).abs() > 8.0 || (h - b.height).abs() > 8.0) && b.width > 0.0 {
                    size.set(Some((b.width, b.height)));
                }
            },
            for (w, h) in size.get() {
                ZoomPan {
                    key: "{w}x{h}",
                    class: class.clone(),
                    initial: fitted((content_width, content_height), (w, h), min_scale),
                    {children}
                }
            }
        }
    }
}

#[component]
pub fn ViewHost(project: Project, view: String, search: String) -> View {
    let q = search;
    rsx! {
        {match view.as_str() {
            "overview" => rsx! { OverviewView { key: "overview", project: project.clone(), search: q.clone() } },
            "entities" => rsx! { EntitiesView { key: "entities", project: project.clone(), search: q.clone() } },
            "er" => rsx! { ErView { key: "er", project: project.clone(), search: q.clone() } },
            "beans" => rsx! { BeansView { key: "beans", project: project.clone(), search: q.clone() } },
            "endpoints" => rsx! { EndpointsView { key: "endpoints", project: project.clone(), search: q.clone() } },
            "flows" => rsx! { FlowsView { key: "flows", project: project.clone(), search: q.clone() } },
            "messaging" => rsx! { MessagingView { key: "messaging", project: project.clone(), search: q.clone() } },
            "config" => rsx! { ConfigView { key: "config", project: project.clone(), search: q.clone() } },
            "dependencies" => rsx! { DependenciesView { key: "dependencies", project: project.clone(), search: q.clone() } },
            "source" => rsx! { SourceView { key: "source", project: project.clone(), search: q.clone() } },
            "issues" => rsx! { IssuesView { key: "issues", project: project.clone(), search: q.clone() } },
            _ => rsx! { div { class: "empty-state", "Unknown view" } },
        }}
    }
}

#[component]
fn ViewToolbar(title: String, subtitle: String, #[props(default)] search: String) -> View {
    rsx! {
        div { class: "toolbar",
            div { class: "toolbar-title",
                h2 { "{title}" }
                p { "{subtitle}" }
            }
            div { class: "toolbar-right",
                if !search.trim().is_empty() {
                    span { class: "search-badge", "⌕ \"{search}\"" }
                }
            }
        }
    }
}

fn empty_state(title: &'static str, desc: &'static str) -> View {
    rsx! {
        div { class: "empty-state",
            div { class: "empty-icon", "✦" }
            h3 { "{title}" }
            p { "{desc}" }
        }
    }
}

// ------------------------------------------------------------------ overview

#[component]
pub fn OverviewView(project: Project, search: String) -> View {
    let _ = search;
    let p = project;
    let web = p.beans.iter().filter(|b| b.layer == "web").count();
    let svc = p.beans.iter().filter(|b| b.layer == "service").count();
    let data = p.beans.iter().filter(|b| b.layer == "data").count();
    let msg_handlers = p.beans.iter().filter(|b| b.layer == "messaging").count();
    let channel_count =
        p.messages.iter().map(|m| format!("{}:{}", m.kind, m.channel)).collect::<std::collections::HashSet<_>>().len();
    let errors = p.issues.iter().filter(|i| i.severity == "error").count();
    let warns = p.issues.iter().filter(|i| i.severity == "warn").count();
    let service_backed = p
        .endpoints
        .iter()
        .filter(|ep| {
            let flow_id = format!("flow:{}", ep.id);
            p.flows.iter().find(|f| f.id == flow_id).is_some_and(|f| f.steps.iter().any(|s| s.kind == "service"))
        })
        .count();
    let pid = p.id.clone();
    let pid_stop = pid.clone();
    let pid_stop_owner = pid.clone();
    let pid_health = pid.clone();
    let pid_clear = pid.clone();
    let command = signal(|| p.run_command.clone());
    let command_saved = p.run_command.clone();
    let command_run = p.run_command.clone();
    let pid_command = pid.clone();
    let report_of = p.clone();
    let run_status = part(|s| &s.run_status);
    let run_project = part(|s| &s.run_project);
    rsx! {
        div { class: "view overview-view",
            div { class: "view-scroll",
                section { class: "hero-card",
                    div { class: "hero-main",
                        div { class: "hero-eyebrow",
                            span { class: format!("fw-badge {}", framework_class(&p)) , "{p.framework}" }
                            span { class: "path-pill", "{p.path}" }
                        }
                        h1 { class: "hero-title", "{p.name}" }
                        p { class: "hero-desc", "{p.description}" }
                        div { class: "tag-row",
                            for t in p.tags.clone() { span { key: "{t}", class: "tag", "{t}" } }
                        }
                    }
                    div { class: "hero-actions",
                        button { class: "btn primary", "data-t": "explore-entities", onclick: move |_| act!(set_view("entities".into())), "Explore entities →" }
                        button { class: "btn", "data-t": "explore-er", onclick: move |_| act!(set_view("er".into())), "ER diagram" }
                        button { class: "btn", "data-t": "explore-flows", onclick: move |_| act!(set_view("flows".into())), "Request flows" }
                        button { class: "btn", "data-t": "export-report", title: "Save this analysis as Markdown with diagrams", onclick: move |_| {
                            aio::ui::save_file(&format!("{}.md", report_of.id), "text/markdown", crate::report::markdown(&report_of).as_bytes());
                        }, "Export report" }
                    }
                }

                section { class: "stats-grid", "aria-label": "Project statistics",
                    StatCard { icon: "▣", label: "Entities", value: format!("{}", p.stats.entities), sub: format!("{} relations", p.stats.relations), tone: "tone-blue", view: "entities" }
                    StatCard { icon: "▤", label: "Tables", value: format!("{}", p.stats.tables), sub: format!("{} · SQL", p.database.clone().if_empty("schema")), tone: "tone-teal", view: "er" }
                    StatCard { icon: "⬡", label: "Beans", value: format!("{}", p.stats.beans), sub: format!("{web} web · {svc} svc · {data} data"), tone: "tone-violet", view: "beans" }
                    StatCard { icon: "⇄", label: "Endpoints", value: format!("{}", p.stats.endpoints), sub: format!("{service_backed} via services"), tone: "tone-green", view: "endpoints" }
                    StatCard { icon: "≡", label: "Flows", value: format!("{}", p.stats.flows), sub: format!("{} traced steps", p.flows.iter().map(|f| f.steps.len()).sum::<usize>()), tone: "tone-amber", view: "flows" }
                    StatCard { icon: "✦", label: "Channels", value: format!("{channel_count}"), sub: format!("{} messages · {} handlers", p.stats.messages, msg_handlers), tone: "tone-pink", view: "messaging" }
                    StatCard { icon: "⚙", label: "Config keys", value: format!("{}", p.stats.configs), sub: format!("{} dependencies", p.stats.dependencies), tone: "tone-slate", view: "config" }
                    StatCard { icon: "⚠", label: "Insights", value: format!("{}", p.stats.issues), sub: format!("{errors} errors · {warns} warnings"), tone: if errors > 0 { "tone-red" } else { "tone-slate" }, view: "issues" }
                }

                section { class: "card arch-card",
                    div { class: "card-head",
                        h3 { "Architecture at a glance" }
                        span { class: "card-hint", "Click any layer to inspect it" }
                    }
                    div { class: "arch-flow",
                        ArchNode { icon: "☁", title: "Client", sub: "HTTP / messages", tone: "k-client", onclick_view: "endpoints" }
                        div { class: "arch-arrow", "→" }
                        ArchNode { icon: "◈", title: "Web / Controllers", sub: format!("{web} beans · {} endpoints", p.stats.endpoints), tone: "k-controller", onclick_view: "endpoints" }
                        div { class: "arch-arrow", "→" }
                        ArchNode { icon: "⚙", title: "Services", sub: format!("{svc} beans"), tone: "k-service", onclick_view: "beans" }
                        div { class: "arch-arrow", "→" }
                        ArchNode { icon: "▤", title: "Repositories", sub: format!("{data} beans · JPA"), tone: "k-repo", onclick_view: "beans" }
                        div { class: "arch-arrow", "→" }
                        ArchNode { icon: "◉", title: p.database.clone().if_empty("Database"), sub: format!("{} tables · {} FKs", p.stats.tables, p.tables.iter().flat_map(|t| t.columns.iter()).filter(|c| !c.fk.is_empty()).count()), tone: "k-db", onclick_view: "er" }
                    }
                    if p.stats.messages > 0 {
                        div { class: "arch-flow arch-flow-secondary",
                            div { class: "arch-branch-label", "Async backbone" }
                            ArchNode { icon: "✦", title: "Producers & Consumers", sub: format!("{msg_handlers} handlers"), tone: "k-msg", onclick_view: "messaging" }
                            div { class: "arch-arrow", "→" }
                            ArchNode { icon: "◈", title: "Brokers & channels", sub: format!("{channel_count} channels · {}", p.messages.iter().map(|m| m.kind.clone()).collect::<std::collections::HashSet<_>>().into_iter().collect::<Vec<_>>().join(" / ")), tone: "k-msg", onclick_view: "messaging" }
                            div { class: "arch-arrow", "→" }
                            ArchNode { icon: "◉", title: "Event handlers", sub: format!("{} consumers", p.messages.iter().filter(|m| m.direction == "consume").count()), tone: "k-service", onclick_view: "flows" }
                        }
                    }
                }

                div { class: "overview-cols",
                    section { class: "card domain-card",
                        div { class: "card-head",
                            h3 { "Domain model" }
                            button { class: "link-btn", onclick: move |_| act!(set_view("entities".into())), "Open entity graph →" }
                        }
                        div { class: "mini-entity-list",
                            for e in p.entities.clone() {
                                button { key: "{e.id}", class: "mini-entity", "data-t": "mini-{e.name}",
                                    onclick: move |_| act!(focus("entities".into(), "entity".into(), e.id.clone())),
                                    span { class: "mini-entity-icon", "▣" }
                                    span { class: "mini-entity-name", "{e.name}" }
                                    span { class: "mini-entity-table", "{e.table}" }
                                    span { class: "mini-entity-count", "{e.fields.len()} fields" }
                                }
                            }
                        }
                    }

                    section { class: "card run-card",
                        div { class: "card-head", h3 { "Run & observe" } }
                        if p.source == "disk" {
                            div { class: "run-row",
                                button { class: "btn primary", "data-t": "run-project", disabled: run_status.with(|s| s.starts_with("running") || s.starts_with("starting") || s.starts_with("stopping")), onclick: move |_| { let id = pid.clone(); if act!(run_project(id)).is_some() { aio::kit::toast(format!("Launching {command_run}"), aio::kit::Tone::Info); } }, "▶ Run project" }
                                button { class: "btn", "data-t": "stop-project", disabled: run_status.with(|s| !s.starts_with("running")) || run_project.with({ let id = pid_stop_owner.clone(); move |r| r != &id }), title: "Stop the running process group", onclick: move |_| { let id = pid_stop.clone(); if act!(stop_project(id)).is_some() { aio::kit::toast("Stopping project…", aio::kit::Tone::Info); } }, "■ Stop" }
                                button { class: "btn", "data-t": "check-health", onclick: move |_| { let id = pid_health.clone(); if act!(check_health(id)).is_some() { aio::kit::toast("Checking health…", aio::kit::Tone::Info); } }, "Check health" }
                                button { class: "btn ghost", disabled: run_project.with({ let id = pid_clear.clone(); move |r| r != &id }), onclick: move |_| act!(clear_run()), "Clear" }
                            }
                        } else {
                            div { class: "builtin-note", "Built-in snapshot · scan a local folder in the left panel to run and monitor it live." }
                        }
                        if p.source == "disk" {
                            div { class: "command-box",
                                span { class: "command-label", "Command" }
                                input { class: "edit-input", "data-t": "run-command-input", "aria-label": "Run command", placeholder: "./mvnw spring-boot:run", value: "{command}", oninput: move |ev| command.set(ev.value()) }
                                button { class: "btn small", "data-t": "save-run-command", disabled: command.get().trim().is_empty() || command.get().trim() == command_saved, onclick: move |_| act!(set_run_command(pid_command.clone(), command.get())), "Save" }
                            }
                        } else {
                            div { class: "command-box",
                                span { class: "command-label", "Command" }
                                code { "{p.run_command}" }
                            }
                        }
                        div { class: "meta-grid",
                            MetaItem { label: "Build", value: p.build_tool.clone().if_empty("—") }
                            MetaItem { label: "Java", value: p.java_version.clone().if_empty("—") }
                            MetaItem { label: "Port", value: p.server_port.clone().if_empty("—") }
                            MetaItem { label: "Main class", value: p.main_class.clone().if_empty("—") }
                            MetaItem { label: "Packaging", value: p.packaging.clone() }
                            MetaItem { label: "Source", value: if p.source == "disk" { "Local project" } else { "Built-in example" }.to_string() }
                        }
                        RunStatusPanel { project_id: p.id.clone(), path: p.path.clone() }
                    }
                }

                if !p.issues.is_empty() {
                    section { class: "card insights-card",
                        div { class: "card-head", h3 { "Insights" }, button { class: "link-btn", onclick: move |_| act!(set_view("issues".into())), "All insights →" } }
                        div { class: "issue-mini-list",
                            for i in p.issues.clone().into_iter().take(4) {
                                button { key: "{i.id}", class: "issue-mini", onclick: move |_| act!(jump_issue(i.id.clone())),
                                    span { class: format!("sev-dot {}", severity_class(&i.severity)) }
                                    span { class: "issue-mini-title", "{i.title}" }
                                    span { class: "issue-mini-detail", "{i.detail}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

trait IfEmpty {
    fn if_empty(self, fallback: &str) -> String;
}
impl IfEmpty for String {
    fn if_empty(self, fallback: &str) -> String {
        if self.trim().is_empty() { fallback.to_string() } else { self }
    }
}

#[component]
fn StatCard(icon: String, label: String, value: String, sub: String, tone: String, view: String) -> View {
    rsx! {
        button { class: format!("stat-card {tone}"), "data-t": format!("stat-{label}"), onclick: move |_| act!(set_view(view.clone())),
            span { class: "stat-icon", "{icon}" }
            span { class: "stat-value", "{value}" }
            span { class: "stat-label", "{label}" }
            span { class: "stat-sub", "{sub}" }
        }
    }
}

#[component]
fn ArchNode(icon: String, title: String, sub: String, tone: String, onclick_view: String) -> View {
    rsx! {
        button { class: format!("arch-node {tone}"), onclick: move |_| act!(set_view(onclick_view.clone())),
            span { class: "arch-node-icon", "{icon}" }
            span { class: "arch-node-title", "{title}" }
            span { class: "arch-node-sub", "{sub}" }
        }
    }
}

#[component]
fn MetaItem(label: String, value: String) -> View {
    rsx! {
        div { class: "meta-item",
            span { class: "meta-label", "{label}" }
            span { class: "meta-value", "{value}" }
        }
    }
}

/// Status and live log of the started command: read every second and a half while it runs, so a
/// crash or a finished build shows without asking.
#[component]
fn RunStatusPanel(project_id: String, path: String) -> View {
    let owner = part(|s| &s.run_project);
    let status = part(|s| &s.run_status);
    let log = signal(String::new);
    let mine = {
        let id = project_id.clone();
        memo(move || owner.with(|r| *r == id) && !status.get().is_empty())
    };
    let running = memo(move || mine.get() && status.with(|s| s.starts_with("running")));
    let read = callback(move |()| {
        let (id, cwd, now) = (project_id.clone(), path.clone(), status.get_untracked());
        spawn(async move {
            let (alive, text) = crate::watch_run(id.clone(), cwd, now.clone()).await;
            log.set(text);
            if !alive && now.starts_with("running") && status.get_untracked() == now {
                let pid = now.split(" · ").nth(1).unwrap_or("").to_string();
                act!(run_stopped(id, format!("exited · {pid}")));
            }
        });
    });
    effect(move || {
        if mine.get() {
            read.call(());
        }
    });
    aio::kit::use_interval(std::time::Duration::from_millis(1500), running, move || read.call(()));
    rsx! {
        if mine.get() {
            div { class: "run-panel",
                div { class: "run-status", "data-t": "run-status",
                    if running.get() { span { class: "pulse-dot" } }
                    span { "{status}" }
                }
                if !log.get().is_empty() {
                    pre { class: "run-log", "data-t": "run-log", "{log}" }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ entities graph

#[derive(Clone, PartialEq)]
struct EdgeLine {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    kind: String,
    from: String,
    to: String,
    label: String,
}

type EntityNodeData = (Entity, f64, f64, bool, usize, Vec<String>, Vec<Field>);

#[component]
pub fn EntitiesView(project: Project, search: String) -> View {
    let p = project;
    let q = search;
    let n = p.entities.len();
    let sel = part(|s| &s.selection);
    let (pos, width, height) = entity_layout(n);
    let centers: Vec<(f64, f64)> = pos.iter().map(|(x, y)| (x + ENTITY_W / 2.0, y + ENTITY_H / 2.0)).collect();
    let mut edges = Vec::new();
    for r in &p.relations {
        if let (Some(fi), Some(ti)) =
            (p.entities.iter().position(|e| e.name == r.from), p.entities.iter().position(|e| e.name == r.to))
        {
            let (fx, fy) = centers[fi];
            let (tx, ty) = centers[ti];
            let dx = (tx - fx).abs().max(1.0);
            let dy = (ty - fy).abs().max(1.0);
            let len = (dx * dx + dy * dy).sqrt();
            let ux = (tx - fx) / len;
            let uy = (ty - fy) / len;
            let fscale = (ENTITY_W / 2.0) / ux.abs().max(0.35);
            let tscale = (ENTITY_W / 2.0) / ux.abs().max(0.35);
            let (fx2, fy2) = if uy.abs() > 0.75 {
                (fx + ux * (ENTITY_H / 2.0 / uy.abs()), fy + uy * (ENTITY_H / 2.0 / uy.abs()))
            } else {
                (fx + ux * fscale, fy + uy * fscale)
            };
            let (tx2, ty2) = if uy.abs() > 0.75 {
                (tx - ux * (ENTITY_H / 2.0 / uy.abs()), ty - uy * (ENTITY_H / 2.0 / uy.abs()))
            } else {
                (tx - ux * tscale, ty - uy * tscale)
            };
            edges.push(EdgeLine {
                x1: fx2,
                y1: fy2,
                x2: tx2,
                y2: ty2,
                kind: r.kind.clone(),
                from: r.from.clone(),
                to: r.to.clone(),
                label: format!("{} → {}", r.from, r.to),
            });
        }
    }
    let total = p
        .entities
        .iter()
        .filter(|e| matches(&q, &[&e.name, &e.table]) || e.fields.iter().any(|f| matches(&q, &[&f.name, &f.column])))
        .count();
    let nodes: Vec<EntityNodeData> = p
        .entities
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let (x, y) = pos[i];
            let dim =
                !matches(&q, &[&e.name, &e.table]) && !e.fields.iter().any(|f| matches(&q, &[&f.name, &f.column]));
            let rel_count = p.relations.iter().filter(|r| r.from == e.name || r.to == e.name).count();
            let pk: Vec<String> =
                e.inherited.iter().chain(&e.fields).filter(|f| f.is_id).map(|f| f.name.clone()).collect();
            let preview: Vec<Field> = e
                .fields
                .iter()
                .filter(|f| !f.is_id && !f.ty.contains("List<") && !f.ty.contains("Set<"))
                .take(3)
                .cloned()
                .collect();
            (e.clone(), x, y, dim, rel_count, pk, preview)
        })
        .collect();
    rsx! {
        div { class: "view graph-view",
            ViewToolbar { title: "Entities & JPA model", subtitle: format!("{} entities · {} relations · Hibernate / JPA on {}", p.stats.entities, p.stats.relations, p.database.clone().if_empty("the database")), search: q.clone() }
            div { class: "graph-legend",
                span { class: "legend-item", span { class: "legend-dot k-controller" } "Entity" }
                span { class: "legend-item", span { class: "legend-line" } "Relation (1:N / N:1 / 1:1)" }
                span { class: "legend-item", "Click to inspect · Double-click a node to open its source · Drag to pan · Scroll to zoom" }
                if !q.trim().is_empty() { span { class: "legend-count", "{total} match(es)" } }
            }
            div { class: "graph-shell",
                FittedZoom { class: "graph-zoom".to_string(), data_t: "entities-canvas".to_string(), content_width: width, content_height: height,
                    { {
                        let sel_now = sel.get();
                        let selected_entity: Option<String> = match sel_now.kind.as_str() {
                            "entity" => sel_now.id.strip_prefix("entity:").map(str::to_string),
                            "field" => sel_now.id.strip_prefix("entity:").and_then(|r| r.split_once('#')).map(|(name, _)| name.to_string()),
                            _ => None,
                        };
                        let hot_edges: Vec<bool> = edges
                            .iter()
                            .map(|e| selected_entity.as_deref().is_some_and(|s| s == e.from || s == e.to))
                            .collect();
                        let related_nodes: Vec<bool> = nodes
                            .iter()
                            .map(|(e, ..)| {
                                selected_entity.as_deref().is_some_and(|s| {
                                    s != e.name
                                        && p.relations.iter().any(|r| {
                                            (r.from == s && r.to == e.name) || (r.to == s && r.from == e.name)
                                        })
                                })
                            })
                            .collect();
                        rsx! {
                            div { class: "graph-stage", style: format!("width:{width}px; height:{height}px;"),
                                svg { class: "graph-svg", width: "{width}", height: "{height}", view_box: format!("0 0 {width} {height}"),
                                    defs {
                                        marker { id: "arrow-entity", marker_width: "9", marker_height: "9", ref_x: "7", ref_y: "3.5", orient: "auto",
                                            path { d: "M0,0 L0,7 L8,3.5 z", class: "arrow-head" }
                                        }
                                    }
                                    for (i, e) in edges.clone().into_iter().enumerate() {
                                        path { key: "e{i}", class: format!("graph-edge edge-flow{}", if hot_edges.get(i).copied().unwrap_or(false) { " hot" } else { "" }), d: format!("M {:.1} {:.1} C {:.1} {:.1}, {:.1} {:.1}, {:.1} {:.1}", e.x1, e.y1, (e.x1 + e.x2) / 2.0, e.y1, (e.x1 + e.x2) / 2.0, e.y2, e.x2, e.y2), marker_end: "url(#arrow-entity)", "data-label": "{e.label}",
                                            title { "{e.kind} · {e.label}" }
                                        }
                                    }
                                }
                                for ((e, x, y, dim, rel_count, pk, preview), related) in nodes.clone().into_iter().zip(related_nodes).collect::<Vec<_>>() {
                                    EntityNode { key: "{e.id}", entity: e, x, y, dim, related, rel_count, pk, preview }
                                }
                            }
                        }
                    } }
                }
            }
        }
    }
}

#[component]
fn EntityNode(
    entity: Entity,
    x: f64,
    y: f64,
    dim: bool,
    related: bool,
    rel_count: usize,
    pk: Vec<String>,
    preview: Vec<Field>,
) -> View {
    let sel = part(|s| &s.selection);
    let e = entity;
    let eid = e.id.clone();
    let file = e.file.clone();
    let line = e.line;
    let related_class = if related { " related" } else { "" };
    rsx! {
        button {
            class: sel.with(|s| format!("graph-node entity-node{}{}{}", if s.kind == "entity" && s.id == e.id { " selected" } else { "" }, if dim { " dim" } else { "" }, related_class)),
            style: format!("left:{x}px; top:{y}px; width:{ENTITY_W}px; height:{ENTITY_H}px;"),
            "data-t": format!("entity-{}", e.name),
            title: "Click to inspect · double-click to open source",
            onclick: move |_| act!(select("entity".into(), eid.clone())),
            ondoubleclick: move |_| act!(open_source_at(file.clone(), line)),
            div { class: "entity-node-head",
                span { class: "entity-node-icon", "▣" }
                span { class: "entity-node-name", "{e.name}" }
            }
            div { class: "entity-node-table", "{entity_role(&e)}" }
            div { class: "entity-node-fields",
                if let Some(pk_name) = pk.first().cloned() {
                    div { class: "entity-field-row pk", span { class: "key-chip", "PK" } span { "{pk_name}" } }
                }
                for f in preview { div { key: "{f.name}", class: "entity-field-row", span { class: "field-name", "{f.name}" }, span { class: "field-type", "{f.ty}" } } }
            }
            div { class: "entity-node-foot",
                span { "{e.fields.len() + e.inherited.len()} fields" }
                if rel_count > 0 { span { class: "rel-chip", "{rel_count} relations" } }
            }
        }
    }
}

// ------------------------------------------------------------------ ER / Database

#[component]
pub fn ErView(project: Project, search: String) -> View {
    let p = project;
    let q = search;
    let sel = part(|s| &s.selection);
    let (pos, width, height) = table_layout(&p.tables);
    let table_index = |name: &str| p.tables.iter().position(|t| t.name.eq_ignore_ascii_case(name));
    let mut fk_edges: Vec<(String, String, String, String)> = Vec::new();
    for (ti, t) in p.tables.iter().enumerate() {
        for (ci, c) in t.columns.iter().enumerate() {
            if c.fk.is_empty() {
                continue;
            }
            if let Some(fi) = table_index(&c.fk) {
                let (fx, fy) = pos[fi];
                let (tx, ty) = pos[ti];
                let ref_h = table_height(p.tables[fi].columns.len().max(1));
                let own_h = table_height(t.columns.len().max(1));
                let y_col = ty + 56.0 + ci as f64 * 27.0 + 13.0;
                let d = if (tx - fx).abs() < 8.0 {
                    // Same column: connect vertically at the table centers (owning table border).
                    let midx = fx + ER_W / 2.0;
                    let (y1, y2) = if ty >= fy { (fy + ref_h, ty) } else { (fy, ty + own_h) };
                    let bend = (y1 + y2) / 2.0;
                    format!("M {midx:.1} {y1:.1} C {midx:.1} {bend:.1}, {midx:.1} {bend:.1}, {midx:.1} {y2:.1}")
                } else {
                    let x1 = if tx > fx { fx + ER_W } else { fx };
                    let y1 = fy + ref_h * 0.45;
                    let x2 = if tx > fx { tx } else { tx + ER_W };
                    let y2 = y_col;
                    let mid = (x1 + x2) / 2.0;
                    format!("M {x1:.1} {y1:.1} C {mid:.1} {y1:.1}, {mid:.1} {y2:.1}, {x2:.1} {y2:.1}")
                };
                let target_name = p.tables[fi].name.clone();
                fk_edges.push((
                    d,
                    t.name.clone(),
                    target_name.clone(),
                    format!("{}.{} → {}.{}", t.name, c.name, target_name, c.fk),
                ));
            }
        }
    }
    let fks: usize = p.tables.iter().flat_map(|t| t.columns.iter()).filter(|c| !c.fk.is_empty()).count();
    let table_nodes: Vec<(Table, f64, f64, f64, bool, String)> = p
        .tables
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let (x, y) = pos[i];
            let th = table_height(t.columns.len().max(1));
            let dim = !matches(&q, &[&t.name, &t.entity]) && !t.columns.iter().any(|c| matches(&q, &[&c.name, &c.ty]));
            let source_class = if t.source.contains("SQL") && t.source.contains("JPA") {
                "src-both"
            } else if t.source == "SQL" {
                "src-sql"
            } else {
                "src-jpa"
            };
            (t.clone(), x, y, th, dim, source_class.to_string())
        })
        .collect();
    rsx! {
        div { class: "view graph-view",
            ViewToolbar { title: "ER diagram & database schema", subtitle: format!("{} tables · {} columns · {} foreign keys · {}", p.stats.tables, p.tables.iter().map(|t| t.columns.len()).sum::<usize>(), fks, p.database.clone().if_empty("SQL")), search: q.clone() }
            div { class: "graph-legend",
                span { class: "legend-item", span { class: "key-chip", "PK" } "Primary key" }
                span { class: "legend-item", span { class: "fk-chip", "FK" } "Foreign key" }
                span { class: "legend-item", span { class: "legend-line" } "Foreign-key relation" }
                span { class: "legend-item", "Source badges show JPA entities, SQL schemas or both" }
            }
            div { class: "graph-shell",
                FittedZoom { class: "graph-zoom".to_string(), data_t: "er-canvas".to_string(), content_width: width, content_height: height, min_scale: 0.3,
                    { {
                        let sel_now = sel.get();
                        let selected_table: Option<String> = match sel_now.kind.as_str() {
                            "table" => sel_now.id.strip_prefix("table:").map(str::to_string),
                            "column" => sel_now.id.strip_prefix("table:").and_then(|r| r.split_once('#')).map(|(name, _)| name.to_string()),
                            _ => None,
                        };
                        let hot_edges: Vec<bool> = fk_edges
                            .iter()
                            .map(|(_, own, target, _)| {
                                selected_table
                                    .as_deref()
                                    .is_some_and(|s| s.eq_ignore_ascii_case(own) || s.eq_ignore_ascii_case(target))
                            })
                            .collect();
                        let related_nodes: Vec<bool> = table_nodes
                            .iter()
                            .map(|(t, ..)| {
                                selected_table.as_deref().is_some_and(|s| {
                                    !s.eq_ignore_ascii_case(&t.name)
                                        && (t.columns.iter().any(|c| c.fk.eq_ignore_ascii_case(s))
                                            || p.tables.iter().any(|other| {
                                                other.name.eq_ignore_ascii_case(s)
                                                    && other
                                                        .columns
                                                        .iter()
                                                        .any(|c| c.fk.eq_ignore_ascii_case(&t.name))
                                            }))
                                })
                            })
                            .collect();
                        rsx! {
                            div { class: "graph-stage", style: format!("width:{width}px; height:{height}px;"),
                                svg { class: "graph-svg", width: "{width}", height: "{height}", view_box: format!("0 0 {width} {height}"),
                                    defs {
                                        marker { id: "arrow-fk", marker_width: "9", marker_height: "9", ref_x: "7", ref_y: "3.5", orient: "auto",
                                            path { d: "M0,0 L0,7 L8,3.5 z", class: "arrow-head-fk" }
                                        }
                                    }
                                    for (i, (d, _own, _target, label)) in fk_edges.clone().into_iter().enumerate() {
                                        path { key: "fk{i}", class: format!("graph-edge edge-fk edge-flow{}", if hot_edges.get(i).copied().unwrap_or(false) { " hot" } else { "" }), d: "{d}", marker_end: "url(#arrow-fk)",
                                            title { "{label}" }
                                        }
                                    }
                                }
                                for ((t, x, y, th, dim, source_class), related) in table_nodes.clone().into_iter().zip(related_nodes).collect::<Vec<_>>() {
                                    TableNode { key: "{t.id}", table: t, x, y, th, dim, related, source_class }
                                }
                            }
                        }
                    } }
                }
            }
        }
    }
}

#[component]
fn TableNode(table: Table, x: f64, y: f64, th: f64, dim: bool, related: bool, source_class: String) -> View {
    let sel = part(|s| &s.selection);
    let t = table;
    let tid = t.id.clone();
    let related_class = if related { " related" } else { "" };
    rsx! {
        div {
            class: format!("graph-node table-node{}{}{} {source_class}", sel.with(|s| if (s.kind == "table" && s.id == t.id) || (s.kind == "column" && s.id.starts_with(&format!("{}#", t.id))) { " selected" } else { "" }), if dim { " dim" } else { "" }, related_class),
            style: format!("left:{x}px; top:{y}px; width:{ER_W}px; height:{th}px;"),
            div { class: "table-head",
                button { class: "table-title-btn", "data-t": format!("table-{}", t.name), onclick: move |_| act!(select("table".into(), tid.clone())),
                    span { class: "table-icon", "▤" }
                    span { class: "table-name", "{t.name}" }
                    if !t.entity.is_empty() { span { class: "table-entity", "{t.entity}" } }
                    span { class: "table-source", "{t.source}" }
                }
            }
            div { class: "table-columns",
                for c in t.columns.clone() {
                    button {
                        key: "{c.name}",
                        class: sel.with(|s| format!("table-col{}", if s.kind == "column" && s.id == format!("{}#{}", t.id, c.name) { " selected" } else { "" })),
                        onclick: { let id = format!("{}#{}", t.id, c.name); move |_| act!(select("column".into(), id.clone())) },
                        span { class: "col-flags",
                            if c.pk { span { class: "key-chip", "PK" } }
                            if !c.fk.is_empty() { span { class: "fk-chip", "FK" } }
                        }
                        span { class: "col-name", "{c.name}" }
                        span { class: "col-type", "{c.ty}" }
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ beans & DI graph

#[component]
pub fn BeansView(project: Project, search: String) -> View {
    let p = project;
    let q = search;
    let sel = part(|s| &s.selection);
    let (pos, width, height) = bean_layout(&p.beans);
    let present: Vec<&str> = BEAN_LAYERS.iter().copied().filter(|l| p.beans.iter().any(|b| b.layer == *l)).collect();
    let layer_headers: Vec<(String, f64, String)> = present
        .iter()
        .enumerate()
        .map(|(i, l)| (l.to_string(), BEAN_PAD + i as f64 * (BEAN_W + BEAN_COL_GAP), kind_class(l).to_string()))
        .collect();
    let mut di_edges: Vec<(String, String, String)> = Vec::new();
    for (i, b) in p.beans.iter().enumerate() {
        for dep in &b.dependencies {
            if let Some(j) = bean_node_index(&p.beans, dep) {
                let (sx, sy) = pos[i];
                let (tx, ty) = pos[j];
                let to_right = tx >= sx;
                let x1 = if to_right { sx + BEAN_W } else { sx };
                let y1 = sy + BEAN_H / 2.0;
                let x2 = if to_right { tx } else { tx + BEAN_W };
                let y2 = ty + BEAN_H / 2.0;
                let mid = (x1 + x2) / 2.0;
                di_edges.push((
                    format!("M {x1:.1} {y1:.1} C {mid:.1} {y1:.1}, {mid:.1} {y2:.1}, {x2:.1} {y2:.1}"),
                    b.name.clone(),
                    dep.clone(),
                ));
            }
        }
    }
    let bean_nodes: Vec<(Bean, f64, f64, bool, String)> = p
        .beans
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let (x, y) = pos[i];
            let dim = !matches(&q, &[&b.name, &b.stereotype, &b.entity])
                && !b.methods.iter().any(|m| matches(&q, &[&m.name]));
            (b.clone(), x, y, dim, kind_class(&b.layer).to_string())
        })
        .collect();
    let edge_count = di_edges.len();
    rsx! {
        div { class: "view graph-view",
            ViewToolbar { title: "Beans & dependency injection", subtitle: format!("{} beans across {} layers · {} injection edges", p.stats.beans, present.len(), edge_count), search: q.clone() }
            div { class: "graph-legend",
                for l in present.clone() {
                    span { key: "{l}", class: "legend-item", span { class: format!("legend-dot {}", kind_class(l)) } "{bean_layer_label(l)}" }
                }
            }
            div { class: "graph-shell",
                FittedZoom { class: "graph-zoom".to_string(), data_t: "beans-canvas".to_string(), content_width: width, content_height: height, min_scale: 0.3,
                    { {
                        let sel_now = sel.get();
                        let selected_bean: Option<String> = match sel_now.kind.as_str() {
                            "bean" => sel_now.id.strip_prefix("bean:").map(str::to_string),
                            "endpoint" => p.endpoints.iter().find(|e| e.id == sel_now.id).map(|e| e.controller.clone()),
                            _ => None,
                        };
                        let hot_edges: Vec<bool> = di_edges
                            .iter()
                            .map(|(_, from, to)| selected_bean.as_deref().is_some_and(|s| s == from || s == to))
                            .collect();
                        let related_nodes: Vec<bool> = bean_nodes
                            .iter()
                            .map(|(b, ..)| {
                                selected_bean.as_deref().is_some_and(|s| {
                                    s != b.name
                                        && (b.dependencies.iter().any(|d| d == s)
                                            || p.beans.iter().any(|other| {
                                                other.name == s && other.dependencies.contains(&b.name)
                                            }))
                                })
                            })
                            .collect();
                        rsx! {
                            div { class: "graph-stage", style: format!("width:{width}px; height:{height}px;"),
                                svg { class: "graph-svg", width: "{width}", height: "{height}", view_box: format!("0 0 {width} {height}"),
                                    defs {
                                        marker { id: "arrow-di", marker_width: "9", marker_height: "9", ref_x: "7", ref_y: "3.5", orient: "auto",
                                            path { d: "M0,0 L0,7 L8,3.5 z", class: "arrow-head-di" }
                                        }
                                    }
                                    for (i, (d, from, to)) in di_edges.clone().into_iter().enumerate() {
                                        path { key: "di{i}", class: format!("graph-edge edge-di edge-flow{}", if hot_edges.get(i).copied().unwrap_or(false) { " hot" } else { "" }), d: "{d}", marker_end: "url(#arrow-di)",
                                            title { "{from} injects {to}" }
                                        }
                                    }
                                }
                                for (l, lx, lcls) in layer_headers.clone() {
                                    div { key: "{l}", class: format!("layer-header {lcls}"), style: format!("left:{lx:.1}px; top:14px; width:{BEAN_W}px;"), "{bean_layer_label(&l)}" }
                                }
                                for ((b, x, y, dim, cls), related) in bean_nodes.clone().into_iter().zip(related_nodes).collect::<Vec<_>>() {
                                    BeanNode { key: "{b.id}", bean: b, x, y, dim, related, cls }
                                }
                            }
                        }
                    } }
                }
            }
        }
    }
}

#[component]
fn BeanNode(bean: Bean, x: f64, y: f64, dim: bool, related: bool, cls: String) -> View {
    let sel = part(|s| &s.selection);
    let b = bean;
    let id = b.id.clone();
    let file = b.file.clone();
    let line = b.line;
    let mcount = b.methods.len();
    let dep_count = b.dependencies.len();
    let related_class = if related { " related" } else { "" };
    rsx! {
        button {
            class: sel.with(|s| format!("graph-node bean-node {cls}{}{}{}", if s.kind == "bean" && s.id == b.id { " selected" } else { "" }, if dim { " dim" } else { "" }, related_class)),
            style: format!("left:{x}px; top:{y}px; width:{BEAN_W}px; height:{BEAN_H}px;"),
            "data-t": format!("bean-{}", b.name),
            title: "Click to inspect · double-click to open source",
            onclick: move |_| act!(select("bean".into(), id.clone())),
            ondoubleclick: move |_| act!(open_source_at(file.clone(), line)),
            div { class: "bean-head",
                span { class: "bean-icon", "{stereotype_icon(&b)}" }
                span { class: "bean-name", "{b.name}" }
            }
            div { class: "bean-stereotype", "{b.stereotype}" }
            if !b.entity.is_empty() {
                div { class: "bean-entity", "→ {b.entity}" }
            }
            div { class: "bean-foot",
                span { "{mcount} methods" }
                if dep_count > 0 { span { class: "dep-chip", "{dep_count} injected" } }
            }
        }
    }
}

// ------------------------------------------------------------------ endpoints

#[component]
pub fn EndpointsView(project: Project, search: String) -> View {
    let p = project;
    let q = search;
    let eps: Vec<Endpoint> = p
        .endpoints
        .iter()
        .filter(|e| matches(&q, &[&e.method, &e.path, &e.controller, &e.handler, &e.description]))
        .cloned()
        .collect();
    let total = p.endpoints.len();
    rsx! {
        div { class: "view list-view",
            ViewToolbar { title: "REST endpoints", subtitle: format!("{} endpoints across {} controllers / resources · {}", total, p.endpoints.iter().map(|e| e.controller.clone()).collect::<std::collections::HashSet<_>>().len(), p.framework), search: q.clone() }
            div { class: "view-body",
                if eps.is_empty() {
                    {empty_state("No endpoints match", "Clear the search or open another project.")}
                } else {
                    div { class: "endpoint-grid",
                        for e in eps {
                            EndpointCard { key: "{e.id}", endpoint: e }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn EndpointCard(endpoint: Endpoint) -> View {
    let e = endpoint;
    let eid = e.id.clone();
    let eid2 = e.id.clone();
    let file = e.file.clone();
    let line = e.line;
    rsx! {
        div { class: "endpoint-card", "data-t": format!("endpoint-{}-{}-{}", e.method, e.controller, e.handler),
            button { class: "endpoint-main", "data-t": format!("endpoint-open-{}-{}-{}", e.method, e.controller, e.handler),
                title: "Click to inspect · double-click to open handler source",
                onclick: move |_| act!(select("endpoint".into(), eid.clone())),
                ondoubleclick: move |_| act!(open_source_at(file.clone(), line)),
                div { class: "endpoint-top",
                    span { class: format!("http-badge {}", method_class(&e.method)), "{e.method}" }
                    code { class: "endpoint-path", "{e.path}" }
                    if e.secured { span { class: "lock-badge", "🔒 secured" } }
                }
                div { class: "endpoint-handler", "{e.controller}.{e.handler}()" }
                p { class: "endpoint-desc", "{e.description}" }
                div { class: "endpoint-params",
                    span { class: "param-label", "→ {e.returns}" }
                    if !e.params.is_empty() { span { class: "param-list", "{e.params.join(\", \")}" } }
                }
            }
            button { class: "endpoint-flow-btn", "data-t": format!("flow-btn-{}-{}", e.controller, e.handler), onclick: move |_| {
                let id = eid2.clone();
                if act!(open_endpoint_flow(id)).is_some() {
                    aio::kit::toast("Opened request flow", aio::kit::Tone::Info);
                }
            }, "View flow →" }
        }
    }
}

// ------------------------------------------------------------------ flows / sequence diagram

#[component]
pub fn FlowsView(project: Project, search: String) -> View {
    let p = project;
    let q = search;
    let flows: Vec<Flow> = p
        .flows
        .iter()
        .filter(|f| {
            matches(&q, &[&f.name, &f.trigger, &f.description])
                || f.steps.iter().any(|s| matches(&q, &[&s.label, &s.detail]))
        })
        .cloned()
        .collect();
    let sel = part(|s| &s.selection);
    let total = p.flows.len();
    let kinds = |kind: &str| p.flows.iter().filter(|f| f.trigger_kind == kind).count();
    let (http, consumers, jobs) = (kinds("endpoint"), kinds("message"), kinds("schedule"));
    rsx! {
        div { class: "view flows-view",
            ViewToolbar { title: "Application flows", subtitle: format!("{total} traced flows · {http} from endpoints · {consumers} from messages · {jobs} scheduled jobs · click any step"), search: q.clone() }
            div { class: "flow-strip",
                for (fi, f) in flows.clone().into_iter().enumerate() {
                    FlowCard { key: "{f.id}", index: fi, flow: f }
                }
            }
            div { class: "flow-body",
                { {
                    let s = sel.get();
                    let chosen: Option<Flow> = if s.kind == "flow" && flows.iter().any(|f| f.id == s.id) {
                        flows.iter().find(|f| f.id == s.id).cloned()
                    } else if s.kind == "step" {
                        let fid = s.id.rsplit_once('#').map(|(f, _)| f.to_string());
                        fid.and_then(|fid| flows.iter().find(|f| f.id == fid).cloned())
                    } else {
                        flows.first().cloned()
                    };
                    let active_idx = chosen.as_ref().and_then(|f| {
                        if s.kind == "step" {
                            f.steps.iter().position(|step| format!("{}#{}", f.id, step.id) == s.id)
                        } else {
                            None
                        }
                    });
                    let step_target = |idx: usize| -> Option<String> {
                        chosen.as_ref().and_then(|f| f.steps.get(idx).map(|step| format!("{}#{}", f.id, step.id)))
                    };
                    let prev_target = active_idx.and_then(|i| if i > 0 { step_target(i - 1) } else { None });
                    let next_target = match active_idx {
                        Some(i) => step_target(i + 1),
                        None => step_target(0),
                    };
                    let step_count = chosen.as_ref().map(|f| f.steps.len()).unwrap_or(0);
                    match chosen {
                        Some(flow) => rsx! {
                            div { class: "flow-main",
                                div { class: "flow-head",
                                    div {
                                        h3 { "{flow.name}" }
                                        p { "{flow.trigger} · {flow.description}" }
                                    }
                                    div { class: "flow-head-actions",
                                        div { class: "step-stepper", "aria-label": "Step through flow",
                                            button {
                                                class: "btn small", "data-t": "flow-prev-step", disabled: prev_target.is_none(),
                                                title: "Previous step",
                                                onclick: { let target = prev_target.clone(); move |_| { if let Some(t) = target.clone() { act!(select("step".into(), t)); } } },
                                                "◀ Prev"
                                            }
                                            if let Some(idx) = active_idx {
                                                span { class: "step-counter", "{idx + 1} / {step_count}" }
                                            } else {
                                                span { class: "step-counter muted", "0 / {step_count}" }
                                            }
                                            button {
                                                class: "btn small", "data-t": "flow-next-step", disabled: next_target.is_none(),
                                                title: "Next step",
                                                onclick: { let target = next_target.clone(); move |_| { if let Some(t) = target.clone() { act!(select("step".into(), t)); } } },
                                                "Next ▶"
                                            }
                                        }
                                        button { class: "link-btn", "data-t": "flow-inspector", onclick: { let id = flow.id.clone(); move |_| act!(select("flow".into(), id.clone())) }, "Flow details →" }
                                    }
                                }
                                SequenceDiagram { key: "{flow.id}", flow: flow.clone(), active_step: active_idx }
                            }
                        },
                        None => rsx! { div { class: "flow-main", {empty_state("No flows match", "Clear the search to see all traced flows.")} } },
                    }
                } }
            }
        }
    }
}

#[component]
fn FlowCard(index: usize, flow: Flow) -> View {
    let sel = part(|s| &s.selection);
    let f = flow;
    let fid = f.id.clone();
    let (kind_label, fk) = match f.trigger_kind.as_str() {
        "message" => ("message", "k-msg"),
        "schedule" => ("job", "k-config"),
        _ => ("HTTP", "k-controller"),
    };
    rsx! {
        button {
            class: sel.with(|s| format!("flow-card{}{}", if (s.kind == "flow" && s.id == f.id) || (s.kind == "step" && s.id.rsplit_once('#').map(|(x, _)| x == f.id).unwrap_or(false)) { " active" } else { "" }, "")),
            "data-t": format!("flow-{index}"),
            onclick: move |_| act!(select("flow".into(), fid.clone())),
            span { class: format!("flow-kind {fk}"), "{kind_label}" }
            span { class: "flow-card-name", "{f.name}" }
            span { class: "flow-card-meta", "{f.steps.len()} steps" }
        }
    }
}

type SeqChip = (usize, String, String, String, String, f64, f64, String, u32, bool);

#[component]
fn SequenceDiagram(flow: Flow, #[props(default)] active_step: Option<usize>) -> View {
    let steps = flow.steps.clone();
    let flow_id = flow.id.clone();
    let mut actors: Vec<String> = Vec::new();
    for s in &steps {
        let a = flow_actor(s);
        if !actors.contains(&a) {
            actors.push(a);
        }
    }
    let lane_w = 218.0_f64;
    let left = 118.0_f64;
    let top = 98.0_f64;
    let row_h = 78.0_f64;
    let width = (left * 2.0 + (actors.len().saturating_sub(1)) as f64 * lane_w).max(900.0);
    let height = top + steps.len() as f64 * row_h + 52.0;
    let lane_pos = |actor: &str| -> f64 {
        actors.iter().position(|x| x == actor).map(|i| left + i as f64 * lane_w).unwrap_or(left)
    };
    let mut arrows: Vec<(f64, f64, f64, f64, bool, String)> = Vec::new();
    let mut prev_actor = String::new();
    for (i, s) in steps.iter().enumerate() {
        let actor = flow_actor(s);
        let y = top + i as f64 * row_h + 38.0;
        let cx = lane_pos(&actor);
        let x1 = if prev_actor.is_empty() { cx } else { lane_pos(&prev_actor) };
        let self_loop = !prev_actor.is_empty() && prev_actor == actor;
        let mut cls = format!("edge-seq {}", kind_class(&s.kind));
        if active_step == Some(i) {
            cls.push_str(" hot");
        } else if active_step.is_some() {
            cls.push_str(" dim");
        }
        arrows.push((x1, y, cx, y, self_loop, cls));
        prev_actor = actor;
    }
    let actor_headers: Vec<(String, f64, String)> = actors
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let cls = if a == "Database" || a == "Client" {
                "actor-neutral"
            } else if a == "Kafka" || a == "RabbitMQ" || a == "JMS" {
                "actor-msg"
            } else {
                "actor-bean"
            };
            (a.clone(), left + i as f64 * lane_w - 83.0, cls.to_string())
        })
        .collect();
    let lifelines: Vec<(usize, f64)> = actors.iter().enumerate().map(|(i, _)| (i, left + i as f64 * lane_w)).collect();
    let chips: Vec<SeqChip> = steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let actor = flow_actor(s);
            let cx = lane_pos(&actor);
            let y = top + i as f64 * row_h + 38.0;
            let x1 = if i == 0 { cx } else { lane_pos(&flow_actor(&steps[i - 1])) };
            let self_loop = i > 0 && (x1 - cx).abs() < 1.0;
            let label_x = if self_loop { cx + 34.0 } else { (x1 + cx) / 2.0 };
            let step_id = format!("{flow_id}#{}", s.id);
            let dim = active_step.is_some_and(|active| active != i);
            (
                i,
                step_id,
                kind_class(&s.kind).to_string(),
                s.label.clone(),
                s.id.clone(),
                label_x,
                y - 22.0,
                s.file.clone(),
                s.line,
                dim,
            )
        })
        .collect();
    rsx! {
        div { class: "sequence-wrap",
            div { class: "sequence-legend",
                span { class: "legend-item", "Sequence view · animated request path" }
                span { class: "legend-item", "Click a step to inspect · double-click to open source · active step highlighted" }
            }
            FittedZoom { class: "sequence-zoom".to_string(), data_t: "sequence-canvas".to_string(), content_width: width, content_height: height,
                div { class: "sequence-stage", style: format!("width:{width}px; height:{height}px;"),
                    svg { class: "sequence-svg", width: "{width}", height: "{height}", view_box: format!("0 0 {width} {height}"),
                        defs {
                            marker { id: "arrow-seq", marker_width: "9", marker_height: "9", ref_x: "7", ref_y: "3.5", orient: "auto",
                                path { d: "M0,0 L0,7 L8,3.5 z", class: "arrow-head-seq" }
                            }
                        }
                        for (i, x) in lifelines.clone() {
                            line { key: "lane{i}", x1: "{x:.1}", y1: "74", x2: "{x:.1}", y2: "{height - 20.0:.1}", class: "lifeline" }
                        }
                        for (i, a) in arrows.clone().into_iter().enumerate() {
                            g { key: "arr{i}",
                                if a.4 {
                                    path { class: a.5, d: format!("M {:.1} {:.1} C {:.1} {:.1}, {:.1} {:.1}, {:.1} {:.1}", a.0, a.1, a.0 + 58.0, a.1, a.0 + 58.0, a.1 + 22.0, a.0, a.1 + 22.0), marker_end: "url(#arrow-seq)" }
                                } else {
                                    line { class: a.5, x1: format!("{:.1}", a.0), y1: format!("{:.1}", a.1), x2: format!("{:.1}", a.2), y2: format!("{:.1}", a.3), marker_end: "url(#arrow-seq)" }
                                }
                            }
                        }
                    }
                    for (i, (name, x, cls)) in actor_headers.clone().into_iter().enumerate() {
                        div { key: "actor{i}", class: format!("actor-head {cls}"), style: format!("left:{x:.1}px; top:20px; width:166px;"), "{name}" }
                    }
                    for (idx, sid, kcls, label, step_id, label_x, y, file, line, dim) in chips.clone().into_iter() {
                        StepChip { key: "{step_id}", idx, sid, kcls, label, label_x, y, file, line, dim }
                    }
                }
            }
        }
    }
}

#[component]
fn StepChip(
    idx: usize,
    sid: String,
    kcls: String,
    label: String,
    label_x: f64,
    y: f64,
    file: String,
    line: u32,
    dim: bool,
) -> View {
    let sel = part(|s| &s.selection);
    let sid_click = sid.clone();
    let dim_class = if dim { " dim" } else { "" };
    let title = if line > 0 {
        format!("Click to inspect · double-click to open source at line {line}")
    } else {
        "Click to inspect · double-click to open source".to_string()
    };
    rsx! {
        button {
            class: sel.with(|st| format!("step-chip {kcls}{}{dim_class}", if st.kind == "step" && st.id == sid { " selected" } else { "" })),
            style: format!("left:{label_x:.1}px; top:{y:.1}px;"),
            "data-t": format!("step-{idx}"),
            title: "{title}",
            onclick: move |_| act!(select("step".into(), sid_click.clone())),
            ondoubleclick: move |_| act!(open_source_at(file.clone(), line)),
            span { class: "step-index", "{idx + 1}" }
            span { class: "step-label", "{label}" }
        }
    }
}

// ------------------------------------------------------------------ messaging topology

#[component]
pub fn MessagingView(project: Project, search: String) -> View {
    let p = project;
    let q = search;
    let sel = part(|s| &s.selection);
    let topo = topology(&p);
    let kinds: Vec<String> = {
        let mut v: Vec<String> = Vec::new();
        for m in &p.messages {
            if !v.contains(&m.kind) {
                v.push(m.kind.clone());
            }
        }
        v
    };
    // (path, class, owner bean, channel key, tooltip)
    let mut paths: Vec<(String, String, String, String, String)> = Vec::new();
    for pr in &topo.producers {
        if let Some(ci) = topo.channels.iter().position(|c| c.kind == pr.kind && c.channel == pr.channel)
            && let Some(pi) = topo.producers.iter().position(|x| x.key == pr.key)
        {
            let (px, py) = topo.p_pos[pi];
            let (cx, cy) = topo.c_pos[ci];
            let x1 = px + TOPO_W;
            let y1 = py + TOPO_H / 2.0;
            let x2 = cx;
            let y2 = cy + (TOPO_H + 14.0) / 2.0;
            paths.push((
                format!("M {x1:.1} {y1:.1} C {:.1} {y1:.1}, {:.1} {y2:.1}, {x2:.1} {y2:.1}", x1 + 70.0, x2 - 70.0),
                msg_class(&pr.kind).to_string(),
                pr.bean.clone(),
                format!("{}:{}", pr.kind, pr.channel),
                format!("{}.{}() → {} ({})", pr.bean, pr.handler, pr.channel, pr.kind),
            ));
        }
    }
    for co in &topo.consumers {
        if let Some(ci) = topo.channels.iter().position(|c| c.kind == co.kind && c.channel == co.channel)
            && let Some(ki) = topo.consumers.iter().position(|x| x.key == co.key)
        {
            let (cx, cy) = topo.c_pos[ci];
            let (kx, ky) = topo.k_pos[ki];
            let x1 = cx + TOPO_W;
            let y1 = cy + (TOPO_H + 14.0) / 2.0;
            let x2 = kx;
            let y2 = ky + TOPO_H / 2.0;
            paths.push((
                format!("M {x1:.1} {y1:.1} C {:.1} {y1:.1}, {:.1} {y2:.1}, {x2:.1} {y2:.1}", x1 + 70.0, x2 - 70.0),
                msg_class(&co.kind).to_string(),
                co.bean.clone(),
                format!("{}:{}", co.kind, co.channel),
                format!("{} → {}.{}() ({})", co.channel, co.bean, co.handler, co.kind),
            ));
        }
    }
    let producers = topo.producers.clone();
    let channels = topo.channels.clone();
    let consumers = topo.consumers.clone();
    let p_pos = topo.p_pos.clone();
    let c_pos = topo.c_pos.clone();
    let k_pos = topo.k_pos.clone();
    let tw = topo.width;
    let th = topo.height;
    let producer_cards: Vec<(ProducerNode, f64, f64, bool, String)> = producers
        .iter()
        .enumerate()
        .map(|(i, pr)| {
            let (x, y) = p_pos[i];
            let dim = !matches(&q, &[&pr.channel, &pr.bean, &pr.handler, &pr.kind]);
            (pr.clone(), x, y, dim, format!("{}:{}", pr.kind, pr.channel))
        })
        .collect();
    let channel_cards: Vec<(ChannelNode, f64, f64, String)> = channels
        .iter()
        .enumerate()
        .map(|(i, ch)| {
            let (x, y) = c_pos[i];
            (ch.clone(), x, y, ch.key.clone())
        })
        .collect();
    let consumer_cards: Vec<(ConsumerNode, f64, f64, bool, String)> = consumers
        .iter()
        .enumerate()
        .map(|(i, co)| {
            let (x, y) = k_pos[i];
            let dim = !matches(&q, &[&co.channel, &co.bean, &co.handler, &co.kind]);
            (co.clone(), x, y, dim, format!("{}:{}", co.kind, co.channel))
        })
        .collect();
    rsx! {
        div { class: "view graph-view",
            ViewToolbar { title: "Messaging topology", subtitle: format!("{} channels · {} producers · {} consumers · {}", topo.channels.len(), topo.producers.len(), topo.consumers.len(), if kinds.is_empty() { "no brokers".to_string() } else { kinds.join(" / ") }), search: q.clone() }
            div { class: "graph-legend",
                for k in kinds.clone() { span { key: "{k}", class: "legend-item", span { class: format!("legend-dot {}", msg_class(&k)) } "{k}" } }
                span { class: "legend-item", "Producers → channels → consumers · animated edges show event flow" }
            }
            div { class: "graph-shell",
                FittedZoom { class: "graph-zoom".to_string(), data_t: "messaging-canvas".to_string(), content_width: tw, content_height: th, min_scale: 0.3,
                    { {
                        let sel_now = sel.get();
                        let selected_bean = match sel_now.kind.as_str() {
                            "bean" => sel_now.id.strip_prefix("bean:").map(str::to_string),
                            "message" => p.messages.iter().find(|m| m.id == sel_now.id).map(|m| m.bean.clone()),
                            _ => None,
                        };
                        let selected_channel = if sel_now.kind == "message" {
                            p.messages.iter().find(|m| m.id == sel_now.id).map(|m| format!("{}:{}", m.kind, m.channel))
                        } else {
                            None
                        };
                        let hot_paths: Vec<bool> = paths
                            .iter()
                            .map(|(_, _, bean, channel_key, _)| {
                                selected_bean.as_deref() == Some(bean.as_str())
                                    || selected_channel.as_deref() == Some(channel_key.as_str())
                            })
                            .collect();
                        rsx! {
                            div { class: "graph-stage", style: format!("width:{tw:.0}px; height:{th:.0}px;"),
                                svg { class: "graph-svg", width: "{tw:.0}", height: "{th:.0}", view_box: format!("0 0 {tw:.0} {th:.0}"),
                                    for (i, (d, cls, _bean, _channel_key, label)) in paths.clone().into_iter().enumerate() {
                                        path { key: "mp{i}", class: format!("graph-edge edge-msg edge-flow {cls}{}", if hot_paths.get(i).copied().unwrap_or(false) { " hot" } else { "" }), d: "{d}", marker_end: "url(#arrow-msg)",
                                            title { "{label}" }
                                        }
                                    }
                                    defs {
                                        marker { id: "arrow-msg", marker_width: "9", marker_height: "9", ref_x: "7", ref_y: "3.5", orient: "auto",
                                            path { d: "M0,0 L0,7 L8,3.5 z", class: "arrow-head-msg" }
                                        }
                                    }
                                }
                                div { class: "topo-col-label", style: format!("left:{:.0}px; top:8px;", topo_col_x(0)), "Producers" }
                                div { class: "topo-col-label", style: format!("left:{:.0}px; top:8px;", topo_col_x(1)), "Channels · brokers" }
                                div { class: "topo-col-label", style: format!("left:{:.0}px; top:8px;", topo_col_x(2)), "Consumers" }
                                for (pr, x, y, dim, channel_key) in producer_cards.clone() {
                                    ProducerCard { key: "p-{pr.key}", node: pr, x, y, dim, related: selected_channel.as_deref() == Some(channel_key.as_str()) }
                                }
                                for (ch, x, y, channel_key) in channel_cards.clone() {
                                    ChannelCard { key: "c-{ch.key}", node: ch, x, y, related: selected_channel.as_deref() == Some(channel_key.as_str()) }
                                }
                                for (co, x, y, dim, channel_key) in consumer_cards.clone() {
                                    ConsumerCard { key: "k-{co.key}", node: co, x, y, dim, related: selected_channel.as_deref() == Some(channel_key.as_str()) }
                                }
                            }
                        }
                    } }
                }
            }
        }
    }
}

#[component]
fn ProducerCard(node: ProducerNode, x: f64, y: f64, dim: bool, related: bool) -> View {
    let sel = part(|s| &s.selection);
    let pr = node;
    let bean_id = format!("bean:{}", pr.bean);
    let bean_id_click = bean_id.clone();
    let related_class = if related { " related" } else { "" };
    rsx! {
        button { class: sel.with(|s| format!("graph-node topo-node producer-node {}{}{}{}", msg_class(&pr.kind), if s.kind == "bean" && s.id == bean_id { " selected" } else { "" }, if dim { " dim" } else { "" }, related_class)),
            style: format!("left:{x:.0}px; top:{y:.0}px; width:{TOPO_W}px; height:{TOPO_H}px;"),
            onclick: move |_| act!(select("bean".into(), bean_id_click.clone())),
            div { class: "topo-node-head", span { class: "topo-dir", "PUB" }, span { class: format!("topo-kind {}", msg_class(&pr.kind)), "{pr.kind}" } }
            div { class: "topo-node-bean", "{pr.bean}" }
            div { class: "topo-node-handler", "{pr.handler}()" }
            div { class: "topo-node-channel", "→ {pr.channel}" }
        }
    }
}

#[component]
fn ChannelCard(node: ChannelNode, x: f64, y: f64, related: bool) -> View {
    let sel = part(|s| &s.selection);
    let ch = node;
    let mid = ch.message_id.clone();
    let related_class = if related { " related" } else { "" };
    rsx! {
        button { class: sel.with(|s| format!("graph-node topo-node channel-node {}{}{}", msg_class(&ch.kind), if s.kind == "message" && s.id == ch.message_id { " selected" } else { "" }, related_class)),
            style: format!("left:{x:.0}px; top:{y:.0}px; width:{TOPO_W}px; height:{:.0}px;", TOPO_H + 14.0),
            onclick: move |_| act!(select("message".into(), mid.clone())),
            div { class: "topo-node-head", span { class: format!("topo-kind {}", msg_class(&ch.kind)), "{ch.kind}" }, span { class: "topo-channel-badge", "channel" } }
            div { class: "topo-channel-name", "{ch.channel}" }
            div { class: "topo-channel-detail", "{ch.detail}" }
            div { class: "topo-channel-counts", span { "{ch.produces} pub" }, span { "{ch.consumes} sub" } }
        }
    }
}

#[component]
fn ConsumerCard(node: ConsumerNode, x: f64, y: f64, dim: bool, related: bool) -> View {
    let sel = part(|s| &s.selection);
    let co = node;
    let bean_id = format!("bean:{}", co.bean);
    let bean_id_click = bean_id.clone();
    let related_class = if related { " related" } else { "" };
    rsx! {
        button { class: sel.with(|s| format!("graph-node topo-node consumer-node {}{}{}{}", msg_class(&co.kind), if s.kind == "bean" && s.id == bean_id { " selected" } else { "" }, if dim { " dim" } else { "" }, related_class)),
            style: format!("left:{x:.0}px; top:{y:.0}px; width:{TOPO_W}px; height:{TOPO_H}px;"),
            onclick: move |_| act!(select("bean".into(), bean_id_click.clone())),
            div { class: "topo-node-head", span { class: "topo-dir", "SUB" }, span { class: format!("topo-kind {}", msg_class(&co.kind)), "{co.kind}" } }
            div { class: "topo-node-bean", "{co.bean}" }
            div { class: "topo-node-handler", "{co.handler}()" }
            div { class: "topo-node-channel", "← {co.channel}" }
        }
    }
}

// ------------------------------------------------------------------ config

#[component]
pub fn ConfigView(project: Project, search: String) -> View {
    let p = project;
    let q = search;
    let cats = ["datasource", "jpa", "messaging", "server", "security", "other"];
    let items: Vec<ConfigItem> =
        p.configs.iter().filter(|c| matches(&q, &[&c.key, &c.value, &c.category, &c.file])).cloned().collect();
    let cat_groups: Vec<(String, Vec<ConfigItem>)> = cats
        .iter()
        .map(|cat| ((*cat).to_string(), items.iter().filter(|c| c.category == *cat).cloned().collect::<Vec<_>>()))
        .filter(|(_, group)| !group.is_empty())
        .collect();
    let mut profiles: Vec<String> = Vec::new();
    for c in &p.configs {
        let name = c.file.rsplit('/').next().unwrap_or("");
        let of_file = name.strip_prefix("application-").and_then(|n| n.rsplit_once('.')).map(|(n, _)| n);
        let of_key = c.key.strip_prefix('%').and_then(|k| k.split_once('.')).map(|(n, _)| n);
        if let Some(profile) = of_file.or(of_key)
            && !profiles.iter().any(|x| x == profile)
        {
            profiles.push(profile.to_string());
        }
    }
    let profiles = if profiles.is_empty() { "default".to_string() } else { profiles.join(", ") };
    rsx! {
        div { class: "view list-view",
            ViewToolbar { title: "Configuration", subtitle: format!("{} keys · {} · click a key to edit its value in the right panel", p.stats.configs, p.database.clone().if_empty("no datasource")), search: q.clone() }
            div { class: "view-body",
                div { class: "config-info-strip",
                    span { class: "info-pill", span { class: "info-label", "Datasource" } span { class: "info-value", "{p.db_url.clone().if_empty(\"—\")}" } }
                    span { class: "info-pill", span { class: "info-label", "Port" } span { class: "info-value", "{p.server_port.clone().if_empty(\"—\")}" } }
                    span { class: "info-pill", span { class: "info-label", "Profiles" } span { class: "info-value", "{profiles}" } }
                }
                if items.is_empty() {
                    {empty_state("No configuration keys", "This project ships no properties, YAML or persistence config.")}
                } else {
                    for (cat, group) in cat_groups {
                        ConfigGroup { key: "{cat}", cat, group }
                    }
                }
            }
        }
    }
}

#[component]
fn ConfigGroup(cat: String, group: Vec<ConfigItem>) -> View {
    rsx! {
        section { class: "config-group",
            div { class: "group-head",
                h3 { "{config_category_label(&cat)}" }
                span { class: "group-count", "{group.len()}" }
            }
            div { class: "config-list",
                for (ci, c) in group.into_iter().enumerate() {
                    ConfigRow { key: "{c.id}", index: ci, item: c.clone() }
                }
            }
        }
    }
}

#[component]
fn ConfigRow(index: usize, item: ConfigItem) -> View {
    let sel = part(|s| &s.selection);
    let c = item;
    let id = c.id.clone();
    let file = c.file.clone();
    let line = c.line;
    rsx! {
        button { "data-t": format!("config-{index}-{}", c.key), class: sel.with(|s| format!("config-row{}", if s.kind == "config" && s.id == c.id { " selected" } else { "" })),
            title: if line > 0 { format!("Click to inspect · double-click to open {} at line {}", file, line) } else { "Click to inspect".to_string() },
            onclick: move |_| act!(select("config".into(), id.clone())),
            ondoubleclick: move |_| act!(open_source_at(file.clone(), line)),
            span { class: "config-key", "{c.key}" }
            span { class: "config-eq", "=" }
            span { class: "config-val", "{c.value}" }
            span { class: "config-file", "{c.file}" }
        }
    }
}

// ------------------------------------------------------------------ dependencies

fn dep_id(d: &Dependency) -> String {
    format!("dep:{}:{}", d.group, d.artifact)
}

#[component]
pub fn DependenciesView(project: Project, search: String) -> View {
    let p = project;
    let q = search;
    let cats = ["web", "data", "messaging", "security", "platform", "test", "other"];
    let deps: Vec<Dependency> = p
        .dependencies
        .iter()
        .filter(|d| matches(&q, &[&d.group, &d.artifact, &d.version, &d.category]))
        .cloned()
        .collect();
    let dep_groups: Vec<(String, Vec<Dependency>)> = cats
        .iter()
        .map(|cat| ((*cat).to_string(), deps.iter().filter(|d| d.category == *cat).cloned().collect::<Vec<_>>()))
        .filter(|(_, group)| !group.is_empty())
        .collect();
    rsx! {
        div { class: "view list-view",
            ViewToolbar { title: "Dependencies & stack", subtitle: format!("{} · {} · Java {} · {} dependencies", p.build_tool.clone().if_empty("Build"), p.framework, p.java_version.clone().if_empty("—"), p.stats.dependencies), search: q.clone() }
            div { class: "view-body",
                div { class: "build-card",
                    MetaItem { label: "Build tool", value: p.build_tool.clone().if_empty("—") }
                    MetaItem { label: "Artifact", value: format!("{}:{}", p.group_id.clone().if_empty("—"), p.artifact_id.clone().if_empty(&p.name)) }
                    MetaItem { label: "Java", value: p.java_version.clone().if_empty("—") }
                    MetaItem { label: "Packaging", value: p.packaging.clone() }
                    MetaItem { label: "Framework", value: p.framework.clone() }
                    MetaItem { label: "Database", value: p.database.clone().if_empty("—") }
                }
                if deps.is_empty() {
                    {empty_state("No dependencies found", "No Maven pom.xml or Gradle build file was recognized.")}
                } else {
                    for (cat, group) in dep_groups {
                        DepGroup { key: "{cat}", cat, group }
                    }
                }
            }
        }
    }
}

#[component]
fn DepGroup(cat: String, group: Vec<Dependency>) -> View {
    rsx! {
        section { class: "config-group",
            div { class: "group-head",
                h3 { "{dependency_category_label(&cat)}" }
                span { class: "group-count", "{group.len()}" }
            }
            div { class: "dep-grid",
                for (di, d) in group.into_iter().enumerate() {
                    DepCard { key: "{dep_id(&d)}", index: di, dep: d.clone() }
                }
            }
        }
    }
}

#[component]
fn DepCard(index: usize, dep: Dependency) -> View {
    let sel = part(|s| &s.selection);
    let d = dep;
    let id = dep_id(&d);
    let id_click = id.clone();
    let ver = if d.version.is_empty() { "managed".to_string() } else { d.version.clone() };
    rsx! {
        button { "data-t": format!("dep-{index}-{}", d.artifact), class: sel.with(|s| format!("dep-card{}", if s.kind == "dependency" && s.id == id { " selected" } else { "" })),
            onclick: move |_| act!(select("dependency".into(), id_click.clone())),
            span { class: "dep-artifact", "{d.artifact}" }
            span { class: "dep-group", "{d.group}" }
            span { class: "dep-version", "{ver}" }
            if !d.scope.is_empty() { span { class: "dep-scope", "{d.scope}" } }
        }
    }
}

// ------------------------------------------------------------------ source browser

#[component]
pub fn SourceView(project: Project, search: String) -> View {
    let p = project;
    let q = search;
    let sel = part(|s| &s.selection);
    let source_line = part(|s| &s.source_line);
    let wrap = signal(|| false);
    let font_size = signal(|| 11u8);
    let goto_line = signal(String::new);
    let all_shown = q.trim().is_empty();
    // (path, kind, lines, whether the text matches)
    let files: Vec<(String, String, u32, bool)> = p
        .files
        .iter()
        .map(|f| (f, !all_shown && find_ignore_case(&f.content, &q).is_some()))
        .filter(|(f, hit)| all_shown || *hit || matches(&q, &[&f.path]))
        .map(|(f, hit)| (f.path.clone(), f.kind.clone(), f.lines, hit))
        .collect();
    effect(move || {
        let line = source_line.get();
        let s = sel.get();
        if s.kind == "file" {
            if line > 0 {
                aio::ui::window::reveal_id(&format!("source-line-{line}"), true);
            } else {
                aio::ui::window::set_scroll(".code-scroll", 0.0);
            }
        }
    });
    rsx! {
        div { class: "view source-view",
            ViewToolbar { title: "Source explorer", subtitle: format!("{} files · {} lines · read any Java, SQL, XML or config file", p.stats.files, p.stats.loc), search: q.clone() }
            div { class: "source-layout",
                div { class: "source-tree",
                    if files.is_empty() {
                        div { class: "source-empty-note", "No files match the search." }
                    }
                    for (path, kind, lines, matched) in files.clone() {
                        FileRow { key: "{path}", path, kind, lines, matched }
                    }
                }
                div { class: "source-main",
                    { {
                        let s = sel.get();
                        let target_line = source_line.get();
                        let chosen: Option<SourceFile> = if s.kind == "file" {
                            p.files.iter().find(|f| f.path == s.id).cloned()
                        } else {
                            files
                                .iter()
                                .find(|(_, kind, ..)| kind == "Java")
                                .or(files.first())
                                .and_then(|(path, ..)| p.files.iter().find(|f| f.path == *path).cloned())
                        };
                        match chosen {
                            Some(f) => {
                                let lang = code_lang_for(&f.kind, &f.path);
                                let styled = code_highlight_lines_for(&f.content, lang);
                                let qq = q.clone();
                                let line_total = styled.len();
                                let outline = file_outline(&p, &f.path);
                                let file_matches = if qq.trim().is_empty() {
                                    0usize
                                } else {
                                    f.content.to_lowercase().matches(qq.trim().to_lowercase().as_str()).count()
                                };
                                let path_goto = f.path.clone();
                                let path_copy = f.path.clone();
                                let content_copy = f.content.clone();
                                rsx! {
                                    div { class: "source-head",
                                        span { class: "source-kind", "{f.kind}" }
                                        code { class: "source-path", "{f.path}" }
                                        span { class: "source-meta", "{f.lines} lines · {} bytes", f.size }
                                        if !qq.trim().is_empty() {
                                            span { class: "source-match-chip", "{file_matches} in file" }
                                        }
                                        if target_line > 0 && target_line as usize <= line_total {
                                            span { class: "source-line-chip", "line {target_line}" }
                                        }
                                        div { class: "source-actions",
                                            div { class: "source-goto",
                                                input {
                                                    class: "edit-input source-goto-input", "data-t": "source-goto-input", "aria-label": "Go to line",
                                                    placeholder: "Line #", value: "{goto_line}",
                                                    oninput: move |ev| goto_line.set(ev.value()),
                                                    onkeydown: { let path = path_goto.clone(); move |e| {
                                                        if e.key() == Key::Enter {
                                                            e.prevent_default();
                                                            if let Ok(line) = goto_line.get().trim().parse::<u32>()
                                                                && line > 0
                                                            {
                                                                act!(open_source_at(path.clone(), line));
                                                            }
                                                        }
                                                    } }
                                                }
                                                button { class: "btn small", "data-t": "source-goto-line", title: "Jump to line", onclick: { let path = path_goto.clone(); move |_| {
                                                    if let Ok(line) = goto_line.get().trim().parse::<u32>()
                                                        && line > 0
                                                    {
                                                        act!(open_source_at(path.clone(), line));
                                                    }
                                                } }, "Go" }
                                            }
                                            button { class: if wrap.get() { "btn small active" } else { "btn small" }, "data-t": "source-wrap", title: "Toggle line wrapping", onclick: move |_| wrap.set(!wrap.get()), if wrap.get() { "Wrap on" } else { "Wrap" } }
                                            button { class: "btn small", "data-t": "source-font-down", title: "Smaller code font", onclick: move |_| font_size.set(font_size.get().saturating_sub(1).max(9)), "A−" }
                                            button { class: "btn small", "data-t": "source-font-up", title: "Larger code font", onclick: move |_| font_size.set((font_size.get() + 1).min(17)), "A+" }
                                            button { class: "btn small", "data-t": "source-copy-path", title: "Copy file path", onclick: { let text = path_copy.clone(); move |_| { let text = text.clone(); spawn(async move {
                                                if aio::ui::window::copy(&text).await { aio::kit::toast("File path copied", aio::kit::Tone::Success); } else { aio::kit::toast("Clipboard unavailable", aio::kit::Tone::Error); }
                                            }); } }, "Copy path" }
                                            button { class: "btn small primary", "data-t": "source-copy", title: "Copy entire file", onclick: { let text = content_copy.clone(); move |_| { let text = text.clone(); spawn(async move {
                                                if aio::ui::window::copy(&text).await { aio::kit::toast("File content copied", aio::kit::Tone::Success); } else { aio::kit::toast("Clipboard unavailable", aio::kit::Tone::Error); }
                                            }); } }, "Copy code" }
                                        }
                                    }
                                    if !outline.is_empty() {
                                        div { class: "source-outline", "data-t": "source-outline",
                                            span { class: "outline-label", "Outline" }
                                            for (oi, item) in outline.into_iter().enumerate() {
                                                button {
                                                    key: "{oi}",
                                                    class: format!("outline-chip{}", if item.line == target_line { " active" } else { "" }),
                                                    "data-t": format!("outline-{oi}"),
                                                    title: format!("Jump to line {} — {}", item.line, item.detail),
                                                    onclick: { let path = f.path.clone(); let line = item.line; move |_| act!(open_source_at(path.clone(), line)) },
                                                    span { class: "outline-icon", "{item.icon}" }
                                                    span { class: "outline-name", "{item.label}" }
                                                    span { class: "outline-line", "L{item.line}" }
                                                }
                                            }
                                        }
                                    }
                                    div { class: "code-scroll",
                                        if styled.is_empty() {
                                            div { class: "source-empty-note", "This file is empty." }
                                        } else {
                                            pre {
                                                class: wrap.with(|w| if *w { "code-block wrap".to_string() } else { "code-block".to_string() }),
                                                style: font_size.with(|s| format!("font-size:{s}px")),
                                                for (i, segs) in styled.into_iter().enumerate() {
                                                    CodeLine { key: "{i}", index: i, segs, target_line, query: qq.clone() }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            None => rsx! { div { class: "source-empty", {empty_state("No source files", "No files match the search or the project has no source files.")} } },
                        }
                    } }
                }
            }
        }
    }
}

#[component]
fn CodeLine(index: usize, segs: Vec<CodeSeg>, target_line: u32, query: String) -> View {
    let is_target = target_line == (index + 1) as u32;
    let is_blank = segs.iter().all(|seg| seg.text.trim().is_empty());
    let line_class =
        format!("code-line{}{}", if is_target { " target" } else { "" }, if is_blank { " blank" } else { "" });
    rsx! {
        div { id: format!("source-line-{}", index + 1), "data-t": format!("source-line-{}", index + 1), class: line_class,
            span { class: "line-no", "{index + 1}" }
            code { class: "line-code",
                for (si, seg) in segs.into_iter().enumerate() {
                    CodeSegView { key: "{si}", seg, query: query.clone() }
                }
            }
        }
    }
}

#[component]
fn CodeSegView(seg: CodeSeg, query: String) -> View {
    let base = format!("tok-{}", seg.class);
    if query.trim().is_empty() {
        rsx! { span { class: base, "{seg.text}" } }
    } else {
        let parts = highlight_segments(&seg.text, &query);
        rsx! {
            for (qsi, (txt, hl)) in parts.into_iter().enumerate() {
                span { key: "{qsi}", class: if hl { format!("{base} hl") } else { base.clone() }, "{txt}" }
            }
        }
    }
}

#[component]
fn FileRow(path: String, kind: String, lines: u32, matched: bool) -> View {
    let sel = part(|s| &s.selection);
    let id = path.clone();
    let kind_icon = match kind.as_str() {
        "Java" => "☕",
        "Build" => "⚙",
        "SQL" => "▤",
        "Config" => "❖",
        "XML" => "◇",
        "Doc" => "▤",
        _ => "•",
    };
    rsx! {
        button { class: format!("file-row{}{}", sel.with(|s| if s.kind == "file" && s.id == path { " active" } else { "" }), if matched { " matched" } else { "" }),
            "data-t": format!("file-{path}"),
            onclick: move |_| act!(select("file".into(), id.clone())),
            span { class: "file-icon", "{kind_icon}" }
            span { class: "file-path", "{path}" }
            span { class: "file-lines", "{lines}" }
        }
    }
}

// ------------------------------------------------------------------ issues / insights

#[component]
pub fn IssuesView(project: Project, search: String) -> View {
    let p = project;
    let q = search;
    let issues: Vec<Issue> =
        p.issues.iter().filter(|i| matches(&q, &[&i.title, &i.detail, &i.severity])).cloned().collect();
    let errors = p.issues.iter().filter(|i| i.severity == "error").count();
    let warns = p.issues.iter().filter(|i| i.severity == "warn").count();
    let infos = p.issues.iter().filter(|i| i.severity == "info").count();
    rsx! {
        div { class: "view list-view",
            ViewToolbar { title: "Insights & code health", subtitle: format!("{} findings · {errors} errors · {warns} warnings · {infos} tips · heuristic checks over entities, relations and layers", p.stats.issues), search: q.clone() }
            div { class: "view-body",
                if issues.is_empty() {
                    {empty_state("No insights yet", if p.issues.is_empty() { "The analyzer found no issues in this project." } else { "No findings match the current search." })}
                } else {
                    div { class: "issues-list",
                        for (ii, i) in issues.into_iter().enumerate() {
                            IssueCard { key: "{i.id}", index: ii, issue: i }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn IssueCard(index: usize, issue: Issue) -> View {
    let sel = part(|s| &s.selection);
    let i = issue;
    let id = i.id.clone();
    let id_sel = i.id.clone();
    rsx! {
        div { "data-t": format!("issue-{index}"), class: sel.with(|s| format!("issue-card {}{}", severity_class(&i.severity), if s.kind == "issue" && s.id == i.id { " selected" } else { "" })),
            button { class: "issue-main", onclick: move |_| act!(select("issue".into(), id_sel.clone())),
                span { class: format!("sev-badge {}", severity_class(&i.severity)), "{i.severity.to_uppercase()}" }
                div { class: "issue-body",
                    div { class: "issue-title", "{i.title}" }
                    div { class: "issue-detail", "{i.detail}" }
                    div { class: "issue-target", "target: {i.target_kind} · {i.target_id}" }
                }
            }
            button { class: "btn small", onclick: move |_| act!(jump_issue(id.clone())), "Inspect →" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_graph_too_big_to_fit_starts_at_its_corner() {
        let small = fitted((400.0, 300.0), (800.0, 600.0), 0.35);
        assert_eq!((small.x, small.y, small.scale), (200.0, 150.0, 1.0));
        let wide = fitted((4000.0, 300.0), (260.0, 220.0), 0.35);
        assert_eq!((wide.x, wide.scale), (16.0, 0.35));
        assert!(wide.y > 16.0);
    }
}
