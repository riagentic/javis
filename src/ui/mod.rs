//! The app shell: macOS-style header, split left sidebar, center doc, right inspector, status bar.

use crate::VIEWS;
use crate::model::Project;
use crate::prelude::*;
use crate::ui::util::*;
use aio::kit::{Chord, Modal, Tone, WindowEvent, toast, use_global_key, use_window_event};
use aio::ui::window::{Pick, pick};

mod inspector;
mod util;
mod views;

pub use inspector::Inspector;
pub use views::ViewHost;

#[component]
pub fn Shell() -> View {
    let open_dialog = signal(|| false);
    let (left, right) = (signal(|| true), signal(|| true));
    use_global_key(Chord::parse("mod+b").unwrap(), move |_| left.set(!left.get()));
    use_global_key(Chord::parse("mod+i").unwrap(), move |_| right.set(!right.get()));
    rsx! {
        div { class: "javis-app",
            Header { open_dialog, left, right }
            div { class: format!("workspace{}{}", if left.get() { "" } else { " no-left" }, if right.get() { "" } else { " no-right" }),
                aside { class: "sidebar left", "aria-label": "Projects and aspects",
                    ProjectsPanel { open_dialog: open_dialog }
                    AspectsPanel {}
                }
                main { class: "doc", "data-t": "doc-area",
                    Center {}
                }
                aside { class: "sidebar right", "aria-label": "Inspector",
                    RightPanel {}
                }
            }
            StatusBar {}
            OpenProjectModal { open_dialog: open_dialog }
        }
    }
}

// ------------------------------------------------------------------ header

/// Go to a search result; a text match opens its file at the line.
fn open_hit(hit: &SearchHit) -> bool {
    if hit.kind == "Text" {
        act!(open_source_at(hit.target_id.clone(), hit.line)).is_some()
    } else {
        act!(focus(hit.view.to_string(), hit.target_kind.to_string(), hit.target_id.clone())).is_some()
    }
}

pub fn mod_key() -> &'static str {
    if cfg!(target_os = "macos") { "⌘K" } else { "Ctrl K" }
}

#[component]
fn Header(open_dialog: Signal<bool>, left: Signal<bool>, right: Signal<bool>) -> View {
    let projects = part(|s| &s.projects);
    let active = part(|s| &s.active);
    let search = part(|s| &s.search);
    let busy = part(|s| &s.busy);
    let nav_back = part(|s| &s.nav_back);
    let nav_forward = part(|s| &s.nav_forward);
    let search_ref = signal(|| None::<std::rc::Rc<MountedData>>);
    let hit_cursor = signal(|| 0usize);
    let current = memo(move || projects.with(|ps| ps.iter().find(|p| p.id == active.get()).cloned()));
    let hits = memo(move || {
        let q = search.get();
        if q.trim().is_empty() {
            return Vec::new();
        }
        active.with(|id| {
            projects.with(|ps| ps.iter().find(|p| p.id == *id).map(|p| search_hits(p, &q)).unwrap_or_default())
        })
    });
    use_global_key(Chord::parse("mod+k").unwrap().in_fields(), move |_| {
        let el = search_ref.read_untracked().clone();
        if let Some(el) = el {
            spawn(async move { _ = el.set_focus(true).await });
        }
    });
    use_global_key(Chord::parse("alt+left").unwrap(), move |_| {
        let _ = act!(back());
    });
    use_global_key(Chord::parse("alt+right").unwrap(), move |_| {
        let _ = act!(forward());
    });
    let hit_count = memo(move || hits.with(|h| h.len()));
    let hit_label = memo(move || {
        let n = hit_count.get();
        if n == 1 { "1 match".to_string() } else { format!("{n} matches") }
    });
    rsx! {
        header { class: "topbar", "data-t": "topbar",
            div { class: "brand",
                div { class: "brand-mark",
                    svg { width: "26", height: "26", view_box: "0 0 32 32", fill: "none",
                        rect { x: "2", y: "2", width: "28", height: "28", rx: "8", fill: "url(#jg)" }
                        path { d: "M11 10v9.5c0 2.6-1.5 4-4 4", stroke: "white", stroke_width: "2.6", stroke_linecap: "round" }
                        path { d: "M17 11l4.5 5.2L26 11v11", stroke: "white", stroke_width: "2.6", stroke_linecap: "round", stroke_linejoin: "round" }
                        defs { linearGradient { id: "jg", x1: "0", y1: "0", x2: "32", y2: "32", linear_gradient_units: "userSpaceOnUse",
                            stop { offset: "0", stop_color: "#6ea8fe" }
                            stop { offset: "1", stop_color: "#b197fc" }
                        } }
                    }
                }
                div { class: "brand-text",
                    span { class: "brand-name", "Javis" }
                    span { class: "brand-sub", "Visual Java Guru" }
                }
            }
            div { class: "topbar-nav", "aria-label": "Navigation history",
                button {
                    class: "nav-btn", "data-t": "nav-back", title: "Back (Alt ←)", "aria-label": "Navigate back",
                    disabled: nav_back.with(|v| v.is_empty()),
                    onclick: move |_| { let _ = act!(back()); },
                    "‹"
                }
                button {
                    class: "nav-btn", "data-t": "nav-forward", title: "Forward (Alt →)", "aria-label": "Navigate forward",
                    disabled: nav_forward.with(|v| v.is_empty()),
                    onclick: move |_| { let _ = act!(forward()); },
                    "›"
                }
                button {
                    class: "nav-btn", "data-t": "toggle-left", title: "Show or hide projects (Ctrl B)", "aria-label": "Projects panel",
                    "aria-pressed": left.get().to_string(), onclick: move |_| left.set(!left.get()), "◧"
                }
                button {
                    class: "nav-btn", "data-t": "toggle-right", title: "Show or hide the inspector (Ctrl I)", "aria-label": "Inspector panel",
                    "aria-pressed": right.get().to_string(), onclick: move |_| right.set(!right.get()), "◨"
                }
            }
            div { class: "topbar-context",
                {match current.get() {
                    Some(p) => rsx! {
                        span { class: format!("fw-badge small {}", framework_class(&p)), "{framework_short(&p)}" }
                        div { class: "context-text",
                            span { class: "context-name", "{p.name}" }
                            span { class: "context-path", "{p.path}" }
                        }
                    },
                    None => rsx! { span { class: "context-name", "No project" } },
                }}
            }
            div { class: "search-wrap",
                span { class: "search-icon", "⌕" }
                input {
                    class: "global-search", "data-t": "global-search", r#type: "search", "aria-label": "Search entities, fields, beans, endpoints and configuration",
                    placeholder: "Search names and code…",
                    title: format!("Search ({})", mod_key()),
                    value: "{search}",
                    onmounted: move |e| *search_ref.write() = Some(e.data()),
                    oninput: move |e| { hit_cursor.set(0); act!(set_search(e.value())); },
                    onkeydown: move |e| match e.key() {
                        Key::Escape => {
                            act!(set_search(String::new()));
                            hit_cursor.set(0);
                            e.prevent_default();
                        }
                        Key::ArrowDown => {
                            let len = hits.with(|h| h.len());
                            if len > 0 {
                                let cur = hit_cursor.get().min(len - 1);
                                hit_cursor.set((cur + 1) % len);
                                e.prevent_default();
                            }
                        }
                        Key::ArrowUp => {
                            let len = hits.with(|h| h.len());
                            if len > 0 {
                                let cur = hit_cursor.get().min(len - 1);
                                hit_cursor.set(if cur == 0 { len - 1 } else { cur - 1 });
                                e.prevent_default();
                            }
                        }
                        Key::Enter => {
                            let len = hits.with(|h| h.len());
                            if len > 0 {
                                let cur = hit_cursor.get().min(len - 1);
                                if let Some(hit) = hits.with(|h| h.get(cur).cloned()) {
                                    e.prevent_default();
                                    if open_hit(&hit) {
                                        act!(set_search(String::new()));
                                        hit_cursor.set(0);
                                    }
                                }
                            }
                        }
                        _ => {}
                    },
                }
                if !search.get().trim().is_empty() {
                    span { class: "match-pill", "{hit_label}" }
                    button { class: "search-clear", "data-t": "clear-search", "aria-label": "Clear search", onclick: move |_| { act!(set_search(String::new())); hit_cursor.set(0); }, "×" }
                } else {
                    kbd { class: "search-kbd", "{mod_key()}" }
                }
                if !search.get().trim().is_empty() {
                    { {
                        let total = hits.with(|h| h.len());
                        let cursor_now = hit_cursor.get().min(total.saturating_sub(1));
                        let shown: Vec<SearchHit> = hits.with(|h| h.iter().take(18).cloned().collect());
                        rsx! {
                            div { class: "search-palette", "data-t": "search-results",
                                div { class: "search-palette-head",
                                    span { "{hit_label} across the model" }
                                    span { class: "search-palette-hint", "↑↓ move · Enter open · Esc close" }
                                }
                                if shown.is_empty() {
                                    div { class: "search-palette-empty", "Nothing in this project matches, in names or in code." }
                                } else {
                                    for (i, hit) in shown.into_iter().enumerate() {
                                        button {
                                            key: format!("{}-{}-{}", hit.kind, hit.label, hit.target_id),
                                            class: format!("search-hit{}", if i == cursor_now { " active" } else { "" }),
                                            "data-t": format!("search-hit-{i}"),
                                            onclick: {
                                                let hit = hit.clone();
                                                move |_| {
                                                    if open_hit(&hit) {
                                                        act!(set_search(String::new()));
                                                        hit_cursor.set(0);
                                                    }
                                                }
                                            },
                                            span { class: "search-hit-icon", "{hit.icon}" }
                                            div { class: "search-hit-text",
                                                span { class: "search-hit-label", "{hit.label}" }
                                                span { class: "search-hit-sub", "{hit.sub}" }
                                            }
                                            span { class: "search-hit-kind", "{hit.kind}" }
                                        }
                                    }
                                    if total > 18 {
                                        div { class: "search-palette-more", "Showing 18 of {total} — refine the query to narrow results" }
                                    }
                                }
                            }
                        }
                    } }
                }
            }
            div { class: "topbar-actions",
                if busy.get() {
                    span { class: "busy-pill", span { class: "spinner-dot" } "Scanning…" }
                }
                {match current.get() {
                    Some(p) if p.source == "disk" => {
                        let pid = p.id.clone();
                        rsx! { button { class: "icon-btn", title: "Rescan local project", "data-t": "refresh-project", onclick: move |_| { let id = pid.clone(); if act!(refresh_project(id)).is_some() { toast("Refreshing project from disk…", Tone::Info); } }, "⟳" } }
                    }
                    _ => rsx! {},
                }}
                button { class: "btn primary small", "data-t": "open-project", onclick: move |_| open_dialog.set(true), "＋ Open folder" }
            }
        }
    }
}

// ------------------------------------------------------------------ left: projects

#[component]
fn ProjectsPanel(open_dialog: Signal<bool>) -> View {
    let projects = part(|s| &s.projects);

    rsx! {
        section { class: "left-pane projects-pane", "data-t": "projects-panel",
            div { class: "pane-head",
                span { class: "pane-title", "Projects" }
                span { class: "count-badge", "{projects.with(|p| p.len())}" }
                button { class: "mini-icon-btn", title: "Open project folder", "data-t": "open-project-mini", onclick: move |_| open_dialog.set(true), "＋" }
            }
            div { class: "project-list",
                for p in projects.with(|ps| ps.to_vec()) {
                    ProjectRow { key: "{p.id}", project: p }
                }
            }
            div { class: "pane-foot",
                button { class: "ghost-btn", "data-t": "restore-examples", onclick: move |_| act!(restore_examples()), "Restore built-in examples" }
            }
        }
    }
}

#[component]
fn ProjectRow(project: Project) -> View {
    let active = part(|s| &s.active);
    let p = project;
    let pid = p.id.clone();
    let disk = p.source == "disk";
    rsx! {
        div { class: format!("project-row{}", if p.id == active.get() { " active" } else { "" }),
            button { class: "project-main", "data-t": format!("project-{}", p.id), onclick: move |_| act!(set_active(pid.clone())),
                span { class: format!("project-avatar {}", framework_class(&p)), "{framework_short(&p)}" }
                div { class: "project-info",
                    span { class: "project-name", "{p.name}" }
                    span { class: "project-sub", "{p.framework} · {p.database}" }
                }
                if p.id == active.get() { span { class: "active-dot" } }
            }
            if disk {
                button { class: "project-remove", title: "Remove project", onclick: { let id = p.id.clone(); move |_| { if act!(remove_project(id.clone())).is_some() { toast("Project removed", Tone::Info); } } }, "×" }
            }
        }
    }
}

#[component]
fn AspectTab(id: String, label: String, icon: String) -> View {
    let projects = part(|s| &s.projects);
    let active = part(|s| &s.active);
    let view = part(|s| &s.view);
    let current = memo(move || projects.with(|ps| ps.iter().find(|p| p.id == active.get()).cloned()));
    let id_count = id.clone();
    let count = memo(move || view_count(current.get().as_ref(), &id_count));
    let id_click = id.clone();
    rsx! {
        button { class: format!("aspect-tab{}", if view.get() == id { " active" } else { "" }), "data-t": format!("nav-{id}"), onclick: move |_| act!(set_view(id_click.clone())),
            span { class: "aspect-icon", "{icon}" }
            span { class: "aspect-label", "{label}" }
            if !count.get().is_empty() && count.get() != "0" { span { class: "aspect-count", "{count}" } }
        }
    }
}

// ------------------------------------------------------------------ left: aspect tabs

#[component]
fn AspectsPanel() -> View {
    rsx! {
        nav { class: "left-pane aspects-pane", "aria-label": "App aspects", "data-t": "aspects-panel",
            div { class: "pane-head",
                span { class: "pane-title", "Aspects" }
                span { class: "pane-hint", "Explore & edit" }
            }
            div { class: "aspect-list",
                for (id, label, icon) in VIEWS.iter() {
                    AspectTab { key: "{id}", id: (*id).to_string(), label: (*label).to_string(), icon: (*icon).to_string() }
                }
            }
            div { class: "pane-foot aspects-foot",
                div { class: "legend-mini",
                    span { class: "legend-item", span { class: "legend-dot k-controller" } "Web" }
                    span { class: "legend-item", span { class: "legend-dot k-service" } "Service" }
                    span { class: "legend-item", span { class: "legend-dot k-repo" } "Data" }
                    span { class: "legend-item", span { class: "legend-dot k-msg" } "Messaging" }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ center host

#[component]
fn Center() -> View {
    let projects = part(|s| &s.projects);
    let active = part(|s| &s.active);
    let view = part(|s| &s.view);
    let search = part(|s| &s.search);
    let current = memo(move || projects.with(|ps| ps.iter().find(|p| p.id == active.get()).cloned()));
    rsx! {
        {match current.get() {
            Some(p) => {
                let v = view.get();
                let q = search.get();
                rsx! { ViewHost { key: "{v}", project: p.clone(), view: v.clone(), search: q } }
            }
            None => rsx! {
                div { class: "view empty-project",
                    div { class: "empty-state",
                        div { class: "empty-icon", "✦" }
                        h3 { "Open a Java project" }
                        p { "Scan a local folder or pick one of the ten built-in enterprise examples on the left." }
                    }
                }
            },
        }}
    }
}

// ------------------------------------------------------------------ right: inspector host

#[component]
fn RightPanel() -> View {
    let projects = part(|s| &s.projects);
    let active = part(|s| &s.active);
    let current = memo(move || projects.with(|ps| ps.iter().find(|p| p.id == active.get()).cloned()));
    rsx! {
        Inspector { project: current.get() }
    }
}

// ------------------------------------------------------------------ status bar

#[component]
fn StatusBar() -> View {
    let version = crate::APP_VERSION.get().copied().unwrap_or_default();
    let notice = part(|s| &s.notice);
    // A refused write must not pass as a line in the status bar.
    effect(move || {
        let text = notice.get();
        if text.starts_with("Nothing was written") {
            toast(text, Tone::Error);
        }
    });
    let busy = part(|s| &s.busy);
    let projects = part(|s| &s.projects);
    let active = part(|s| &s.active);
    let current = memo(move || projects.with(|ps| ps.iter().find(|p| p.id == active.get()).cloned()));
    rsx! {
        footer { class: "statusbar",
            div { class: "status-left",
                span { class: format!("status-dot{}", if busy.get() { " busy" } else { " ok" }) }
                span { class: "status-text", "data-t": "notice", "{notice}" }
            }
            div { class: "status-right",
                {match current.get() {
                    Some(p) => rsx! { span { class: "status-chip", "{p.stats.files} files · {p.stats.loc} LOC" } },
                    None => rsx! {},
                }}
                span { class: "status-chip", "Local · offline" }
                span { class: "status-chip", "Javis {version}" }
            }
        }
    }
}

// ------------------------------------------------------------------ open project modal

#[component]
fn OpenProjectModal(open_dialog: Signal<bool>) -> View {
    let path = signal(String::new);
    let close = move || {
        open_dialog.set(false);
        path.set(String::new());
    };
    // A project folder dropped anywhere on the window opens it.
    use_window_event(move |e| {
        if let WindowEvent::Dropped { paths, .. } = e
            && let Some(p) = paths.first()
            && act!(scan_path(p.to_string())).is_some()
        {
            open_dialog.set(false);
            toast(format!("Scanning {p}…"), Tone::Info);
        }
    });
    let browse = move || {
        spawn(async move {
            match pick(&Pick { title: "Choose a Java project folder".into(), folder: true, ..Default::default() }).await
            {
                Ok(Some(p)) => path.set(p),
                Ok(None) => {}
                Err(e) => toast(format!("No folder dialog here ({e}) — type the path instead"), Tone::Error),
            }
        });
    };
    let submit = move || {
        let p = path.get().trim().to_string();
        if p.is_empty() {
            toast("Enter a folder path first", Tone::Error);
            return;
        }
        if act!(scan_path(p.clone())).is_some() {
            open_dialog.set(false);
            path.set(String::new());
            toast(format!("Scanning {p}…"), Tone::Info);
        }
    };
    let supported = [
        "Spring Boot",
        "Jakarta EE",
        "Quarkus",
        "Plain Java",
        "Maven",
        "Gradle",
        "JPA / Hibernate",
        "Kafka",
        "RabbitMQ",
        "JMS",
    ];
    rsx! {
        Modal {
            open: open_dialog.get(),
            title: "Open a Java project folder",
            onclose: move |_| close(),
            footer: rsx! {
                button { class: "btn", "data-t": "cancel-open", onclick: move |_| close(), "Cancel" }
                button { class: "btn primary", "data-t": "scan-folder", disabled: path.get().trim().is_empty(), onclick: move |_| submit(), "Scan project" }
            },
            div { class: "open-modal",
                p { class: "modal-desc", "Point Javis at any local Java, Jakarta EE / Java EE or Spring Boot project. It reads build files, Java sources, JPA annotations, SQL schemas, configs and messaging bindings — entirely offline." }
                label { class: "field-label", "Project folder path" }
                div { class: "edit-row",
                    input {
                        class: "edit-input large", "data-t": "project-path-input", "aria-label": "Project folder path",
                        placeholder: "/home/you/projects/my-bank-app  or  ~/work/orders",
                        value: "{path}",
                        onmounted: move |e| {
                            let el = e.data();
                            spawn(async move { _ = el.set_focus(true).await });
                        },
                        oninput: move |e| path.set(e.value()),
                        onkeydown: move |e| {
                            if e.key() == Key::Enter {
                                e.prevent_default();
                                submit();
                            }
                        },
                    }
                    button { class: "btn", "data-t": "browse-folder", onclick: move |_| browse(), "Browse…" }
                }
                div { class: "modal-tags",
                    for s in supported { span { key: "{s}", class: "tag soft", "{s}" } }
                }
                div { class: "modal-note",
                    span { "◎ " }
                    "You can also drop a folder on the window. Scanning only reads; files change when you apply an edit in the right panel."
                }
            }
        }
    }
}
