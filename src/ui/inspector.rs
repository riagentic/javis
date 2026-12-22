//! Right-hand contextual inspector: properties and editing for the selected thing.

use crate::model::*;
use crate::prelude::*;
use crate::ui::util::*;

#[component]
fn InspectorFrame(title: String, subtitle: String, badge: String, badge_class: String, children: View) -> View {
    rsx! {
        div { class: "inspector", "data-t": "inspector",
            div { class: "inspector-head",
                span { class: format!("inspector-badge {badge_class}"), "{badge}" }
                div { class: "inspector-titles",
                    h2 { "{title}" }
                    p { "{subtitle}" }
                }
            }
            div { class: "inspector-body", {children} }
        }
    }
}

#[component]
fn PropRow(label: String, value: String) -> View {
    rsx! {
        div { class: "prop-row",
            span { class: "prop-label", "{label}" }
            span { class: "prop-value", "{value}" }
        }
    }
}

#[component]
fn EmptyInspector() -> View {
    rsx! {
        InspectorFrame { title: "Project overview", subtitle: "Select anything in the canvas to inspect and edit it", badge: "PROJECT", badge_class: "b-neutral",
            div { class: "inspector-empty",
                div { class: "empty-icon", "◎" }
                h3 { "Nothing selected" }
                p { "Click an entity, table, bean, endpoint, flow step, message channel or config key to see its properties here." }
                div { class: "shortcut-list",
                    div { span { kbd { "Drag" } } span { "Pan any graph" } }
                    div { span { kbd { "Scroll" } } span { "Zoom at pointer" } }
                    div { span { kbd { "+ − 0" } } span { "Zoom in / out / reset when graph focused" } }
                    div { span { kbd { {crate::ui::mod_key()} } } span { "Search everything (top bar)" } }
                    div { span { kbd { "Ctrl B / I" } } span { "Hide the side panels" } }
                    div { span { kbd { "Esc" } } span { "Clear the search query" } }
                }
            }
        }
    }
}

#[component]
pub fn Inspector(project: Option<Project>) -> View {
    let sel = part(|s| &s.selection);
    rsx! {
        div { class: "inspector-host",
            {match project {
                None => rsx! { EmptyInspector { key: "none" } },
                Some(p) => {
                    let s = sel.get();
                    let build_file = p
                        .files
                        .iter()
                        .find(|f| {
                            matches!(f.path.rsplit('/').next().unwrap_or(&f.path), "pom.xml" | "build.gradle" | "build.gradle.kts")
                        })
                        .map(|f| f.path.clone())
                        .unwrap_or_default();
                    match s.kind.as_str() {
                        "" => rsx! { ProjectSummary { key: format!("summary-{}", p.id), project: p.clone() } },
                        "entity" => {
                            match p.entities.iter().find(|e| e.id == s.id).cloned() {
                                Some(e) => rsx! { EntityInspector { key: "{e.id}", project_id: p.id.clone(), entity: e.clone(), relations: p.relations.clone(), entities: p.entities.clone() } },
                                None => rsx! { MissingInspector { key: "missing-entity", what: "entity" } },
                            }
                        }
                        "field" => {
                            let found = parse_field_id(&s.id).and_then(|(eid, fname)| {
                                p.entities.iter().find(|e| e.id == eid).and_then(|e| e.fields.iter().find(|f| f.name == fname).map(|f| (e.clone(), f.clone())))
                            });
                            match found {
                                Some((e, f)) => rsx! { FieldInspector { key: "{s.id}", project_id: p.id.clone(), entity_id: e.id.clone(), entity_name: e.name.clone(), field: f, file: e.file.clone() } },
                                None => rsx! { MissingInspector { key: "missing-field", what: "field" } },
                            }
                        }
                        "bean" => {
                            match p.beans.iter().find(|b| b.id == s.id).cloned() {
                                Some(b) => rsx! { BeanInspector { key: "{b.id}", project_id: p.id.clone(), bean: b.clone(), beans: p.beans.clone() } },
                                None => rsx! { MissingInspector { key: "missing-bean", what: "bean" } },
                            }
                        }
                        "endpoint" => {
                            match p.endpoints.iter().find(|e| e.id == s.id).cloned() {
                                Some(e) => rsx! { EndpointInspector { key: "{e.id}", project_id: p.id.clone(), endpoint: e.clone(), beans: p.beans.clone(), curl: crate::report::curl(&p, &e) } },
                                None => rsx! { MissingInspector { key: "missing-endpoint", what: "endpoint" } },
                            }
                        }
                        "table" => {
                            match p.tables.iter().find(|t| t.id == s.id).cloned() {
                                Some(t) => rsx! { TableInspector { key: "{t.id}", table: t.clone(), entities: p.entities.clone() } },
                                None => rsx! { MissingInspector { key: "missing-table", what: "table" } },
                            }
                        }
                        "column" => {
                            let found = parse_column_id(&s.id).and_then(|(tid, cname)| {
                                p.tables.iter().find(|t| t.id == tid).and_then(|t| t.columns.iter().find(|c| c.name == cname).map(|c| (t.clone(), c.clone())))
                            });
                            match found {
                                Some((t, c)) => rsx! { ColumnInspector { key: "{s.id}", table: t.clone(), column: c, entities: p.entities.clone(), tables: p.tables.clone() } },
                                None => rsx! { MissingInspector { key: "missing-column", what: "column" } },
                            }
                        }
                        "flow" => {
                            match p.flows.iter().find(|f| f.id == s.id).cloned() {
                                Some(f) => rsx! { FlowInspector { key: "{f.id}", flow: f.clone() } },
                                None => rsx! { MissingInspector { key: "missing-flow", what: "flow" } },
                            }
                        }
                        "step" => {
                            let found = parse_step_id(&s.id).and_then(|(fid, sid)| {
                                p.flows.iter().find(|f| f.id == fid).and_then(|f| f.steps.iter().find(|st| st.id == sid).map(|st| (f.clone(), st.clone())))
                            });
                            match found {
                                Some((f, st)) => rsx! { StepInspector { key: "{s.id}", flow: f, step: st } },
                                None => rsx! { MissingInspector { key: "missing-step", what: "flow step" } },
                            }
                        }
                        "message" => {
                            match p.messages.iter().find(|m| m.id == s.id).cloned() {
                                Some(m) => rsx! { MessageInspector { key: "{m.id}", message: m.clone() } },
                                None => rsx! { MissingInspector { key: "missing-message", what: "message channel" } },
                            }
                        }
                        "config" => {
                            match p.configs.iter().find(|c| c.id == s.id).cloned() {
                                Some(c) => rsx! { ConfigInspector { key: "{c.id}", project_id: p.id.clone(), item: c.clone() } },
                                None => rsx! { MissingInspector { key: "missing-config", what: "configuration key" } },
                            }
                        }
                        "dependency" => {
                            match p.dependencies.iter().find(|d| format!("dep:{}:{}", d.group, d.artifact) == s.id).cloned() {
                                Some(d) => rsx! { DependencyInspector { key: "{s.id}", dep: d.clone(), build_file: build_file.clone() } },
                                None => rsx! { MissingInspector { key: "missing-dep", what: "dependency" } },
                            }
                        }
                        "file" => {
                            match p.files.iter().find(|f| f.path == s.id).cloned() {
                                Some(f) => rsx! { FileInspector { key: "{f.path}", file: f.clone() } },
                                None => rsx! { MissingInspector { key: "missing-file", what: "file" } },
                            }
                        }
                        "issue" => {
                            match p.issues.iter().find(|i| i.id == s.id).cloned() {
                                Some(i) => {
                                    let source: Option<(String, u32)> = match i.target_kind.as_str() {
                                        "entity" => p.entities.iter().find(|e| e.id == i.target_id).map(|e| (e.file.clone(), e.line)),
                                        "field" => parse_field_id(&i.target_id).and_then(|(eid, fname)| {
                                            p.entities.iter().find(|e| e.id == eid).map(|e| {
                                                let line = e
                                                    .fields
                                                    .iter()
                                                    .find(|f| f.name == fname)
                                                    .map(|f| f.line)
                                                    .filter(|l| *l > 0)
                                                    .unwrap_or(e.line);
                                                (e.file.clone(), line)
                                            })
                                        }),
                                        "bean" => p.beans.iter().find(|b| b.id == i.target_id).map(|b| (b.file.clone(), b.line)),
                                        "endpoint" => p.endpoints.iter().find(|e| e.id == i.target_id).map(|e| (e.file.clone(), e.line)),
                                        "table" => p.tables.iter().find(|t| t.id == i.target_id).and_then(|t| {
                                            p.entities.iter().find(|e| e.name == t.entity).map(|e| (e.file.clone(), e.line))
                                        }),
                                        "column" => parse_column_id(&i.target_id).and_then(|(tid, cname)| {
                                            p.tables.iter().find(|t| t.id == tid).and_then(|t| {
                                                p.entities.iter().find(|e| e.name == t.entity).map(|e| {
                                                    let line = e
                                                        .fields
                                                        .iter()
                                                        .find(|f| f.column == cname || f.name == cname)
                                                        .map(|f| f.line)
                                                        .filter(|l| *l > 0)
                                                        .unwrap_or(e.line);
                                                    (e.file.clone(), line)
                                                })
                                            })
                                        }),
                                        _ => None,
                                    };
                                    rsx! { IssueInspector { key: "{i.id}", issue: i.clone(), source } }
                                }
                                None => rsx! { MissingInspector { key: "missing-issue", what: "insight" } },
                            }
                        }
                        _ => rsx! { EmptyInspector { key: "unknown" } },
                    }
                }
            }}
        }
    }
}

#[component]
fn MissingInspector(what: String) -> View {
    rsx! {
        InspectorFrame { title: "Not found", subtitle: format!("This {what} is no longer in the analyzed model — refresh the project."), badge: "—", badge_class: "b-neutral",
            div { class: "inspector-empty" }
        }
    }
}

#[component]
fn ProjectSummary(project: Project) -> View {
    let p = project;
    rsx! {
        InspectorFrame { title: p.name.clone(), subtitle: p.path.clone(), badge: "PROJECT", badge_class: "b-accent",
            div { class: "inspector-section",
                div { class: "badge-row",
                    span { class: format!("fw-badge {}", framework_class(&p)), "{p.framework}" }
                    span { class: "soft-badge", "{p.build_tool}" }
                    span { class: "soft-badge", "Java {p.java_version.clone().if_empty(\"—\")}" }
                }
                p { class: "inspector-desc", "{p.description}" }
            }
            div { class: "inspector-section",
                h4 { "At a glance" }
                div { class: "prop-card",
                    PropRow { label: "Entities", value: format!("{}", p.stats.entities) }
                    PropRow { label: "Relations", value: format!("{}", p.stats.relations) }
                    PropRow { label: "Beans", value: format!("{}", p.stats.beans) }
                    PropRow { label: "Endpoints", value: format!("{}", p.stats.endpoints) }
                    PropRow { label: "Tables", value: format!("{}", p.stats.tables) }
                    PropRow { label: "Database", value: p.database.clone().if_empty("—") }
                    PropRow { label: "Port", value: p.server_port.clone().if_empty("—") }
                    PropRow { label: "Source", value: if p.source == "disk" { "Local project".to_string() } else { "Built-in example".to_string() } }
                }
            }
            div { class: "inspector-section",
                h4 { "Run command" }
                div { class: "command-box compact", code { "{p.run_command}" } }
            }
            {
                let main_simple = p.main_class.rsplit('.').next().unwrap_or("").to_string();
                let main_file = p.files.iter().find(|f| {
                    !main_simple.is_empty()
                        && (f.path.ends_with(&format!("/{main_simple}.java")) || f.path == format!("{main_simple}.java"))
                }).map(|f| f.path.clone());
                let main_line = p.beans.iter().find(|b| b.name == main_simple).map(|b| b.line).unwrap_or(0);
                match main_file {
                    Some(path) => rsx! {
                        div { class: "inspector-section",
                            h4 { "Entry point" }
                            div { class: "readonly-box", code { "{p.main_class}" } }
                            SourceLink { path, line: main_line }
                        }
                    },
                    None => rsx! {},
                }
            }
            div { class: "inspector-hint",
                span { class: "hint-icon", "◎" }
                p { "Pick any node, row or step in the center canvas — its properties, source location and edit controls appear here." }
            }
        }
    }
}

trait IfEmpty2 {
    fn if_empty(self, fallback: &str) -> String;
}
impl IfEmpty2 for String {
    fn if_empty(self, fallback: &str) -> String {
        if self.trim().is_empty() { fallback.to_string() } else { self }
    }
}

// ------------------------------------------------------------------ entity & field

#[component]
fn SourceLink(path: String, #[props(default)] line: u32) -> View {
    let p = path.clone();
    let title = if line > 0 { format!("Open source at line {line}") } else { "Open source".to_string() };
    rsx! {
        button { class: "source-link", "data-t": "source-link", title: "{title}", onclick: move |_| act!(open_source_at(p.clone(), line)),
            span { class: "file-icon", "❮❯" }
            span { class: "source-link-path", "{path}" }
            if line > 0 { span { class: "source-link-line", "L{line}" } }
        }
    }
}

#[component]
fn EntityInspector(project_id: String, entity: Entity, relations: Vec<Relation>, entities: Vec<Entity>) -> View {
    let name = signal(|| entity.name.clone());
    let table = signal(|| entity.table.clone());
    let e = entity;
    let eid = e.id.clone();
    let eid2 = e.id.clone();
    let pid1 = project_id.clone();
    let pid2 = project_id.clone();
    let name1 = name;
    let table1 = table;
    let outgoing: Vec<(Relation, bool)> = relations
        .iter()
        .filter(|r| r.from == e.name)
        .cloned()
        .map(|r| {
            let exists = entities.iter().any(|x| x.name == r.to);
            (r, exists)
        })
        .collect();
    let incoming: Vec<(Relation, bool)> = relations
        .iter()
        .filter(|r| r.to == e.name)
        .cloned()
        .map(|r| {
            let exists = entities.iter().any(|x| x.name == r.from);
            (r, exists)
        })
        .collect();
    let relation_total = outgoing.len() + incoming.len();
    let parent_id = format!("entity:{}", e.parent);
    let parent_known = entities.iter().any(|x| x.id == parent_id);
    rsx! {
        InspectorFrame { title: e.name.clone(), subtitle: entity_role(&e), badge: "ENTITY", badge_class: "b-blue",
            div { class: "inspector-section",
                div { class: "badge-row",
                    span { class: "soft-badge", "{e.package}" }
                    for a in e.annotations.clone() { span { key: "{a}", class: "ann-chip", "{a}" } }
                }
                SourceLink { path: e.file.clone(), line: e.line }
            }
            div { class: "inspector-section",
                h4 { "Rename & map" }
                label { class: "field-label", "Class name" }
                div { class: "edit-row",
                    input { class: "edit-input", "data-t": "entity-name-input", "aria-label": "Entity class name", value: "{name}", oninput: move |ev| name.set(ev.value()), placeholder: "Entity class" }
                    button { class: "btn small primary", "data-t": "rename-entity", disabled: name.get().trim().is_empty() || name.get() == e.name, onclick: move |_| {
                        if act!(rename_entity(pid1.clone(), eid.clone(), name1.get())).is_some() {
                            aio::kit::toast("Entity renamed", aio::kit::Tone::Success);
                        }
                    }, "Rename" }
                }
                label { class: "field-label", "Table name" }
                div { class: "edit-row",
                    input { class: "edit-input", "data-t": "table-name-input", "aria-label": "Database table name", value: "{table}", oninput: move |ev| table.set(ev.value()), placeholder: "table_name" }
                    button { class: "btn small primary", "data-t": "rename-table", disabled: table.get().trim().is_empty() || table.get() == e.table, onclick: move |_| {
                        if act!(set_table_name(pid2.clone(), eid2.clone(), table1.get())).is_some() {
                            aio::kit::toast("Table renamed", aio::kit::Tone::Success);
                        }
                    }, "Apply" }
                }
                p { class: "field-hint", "Renaming the class updates Java references across the project. Table rename patches @Table / SQL for local projects." }
            }
            if relation_total > 0 {
                div { class: "inspector-section",
                    div { class: "section-title-row", h4 { "Relations" }, span { class: "count-badge", "{relation_total}" } }
                    div { class: "relation-list",
                        for (r, exists) in outgoing.clone() {
                            RelationRow { key: "out-{r.id}", relation: r, outgoing: true, current_name: e.name.clone(), target_exists: exists }
                        }
                        for (r, exists) in incoming.clone() {
                            RelationRow { key: "in-{r.id}-{r.field}", relation: r, outgoing: false, current_name: e.name.clone(), target_exists: exists }
                        }
                    }
                }
            }
            div { class: "inspector-section",
                div { class: "section-title-row", h4 { "Fields" }, span { class: "count-badge", "{e.fields.len()}" } }
                div { class: "field-list",
                    for f in e.fields.clone() {
                        FieldCard { key: "{f.name}", entity_id: e.id.clone(), field: f }
                    }
                }
            }
            if !e.inherited.is_empty() {
                div { class: "inspector-section", "data-t": "inherited-fields",
                    div { class: "section-title-row", h4 { "Inherited fields" }, span { class: "count-badge", "{e.inherited.len()}" } }
                    div { class: "prop-card",
                        for f in e.inherited.clone() { PropRow { key: "{f.name}", label: f.name.clone(), value: format!("{} · {}", f.ty, f.column) } }
                    }
                    if parent_known {
                        button { class: "back-link", "data-t": "open-parent", onclick: move |_| act!(select("entity".into(), parent_id.clone())), "Edit them in {e.parent} →" }
                    }
                }
            }
        }
    }
}

#[component]
fn RelationRow(relation: Relation, outgoing: bool, current_name: String, target_exists: bool) -> View {
    let r = relation;
    let target = if outgoing { r.to.clone() } else { r.from.clone() };
    let target_id = format!("entity:{target}");
    let target_label = target.clone();
    let label = if outgoing {
        format!("{} → {}", r.field, r.to)
    } else {
        format!("{}.{} → {}", r.from, r.field, current_name)
    };
    let mut bits: Vec<String> = vec![r.kind.clone()];
    if !r.mapped_by.is_empty() {
        bits.push(format!("mappedBy {}", r.mapped_by));
    }
    if !r.join_column.is_empty() {
        bits.push(format!("@JoinColumn {}", r.join_column));
    }
    if !r.fetch.is_empty() {
        bits.push(format!("fetch {}", r.fetch));
    }
    if !r.owning {
        bits.push("inverse".into());
    }
    let sub = bits.join(" · ");
    let title = if target_exists {
        format!("Open entity {target_label}")
    } else {
        format!("Target entity {target_label} is not in this project")
    };
    rsx! {
        button {
            class: "relation-row",
            "data-t": format!("relation-{}-{}", r.from, r.field),
            title: "{title}",
            disabled: !target_exists,
            onclick: move |_| {
                act!(select("entity".into(), target_id.clone()));
            },
            span { class: "relation-kind", "{r.kind}" }
            div { class: "relation-text",
                span { class: "relation-label", "{label}" }
                span { class: "relation-sub", "{sub}" }
            }
            span { class: "chevron", "›" }
        }
    }
}

#[component]
fn FieldCard(entity_id: String, field: Field) -> View {
    let f = field;
    let fid = format!("{entity_id}#{}", f.name);
    rsx! {
        button { class: "field-card", "data-t": format!("field-{}", f.name), onclick: move |_| act!(select("field".to_string(), fid.clone())),
            div { class: "field-card-top",
                if f.is_id { span { class: "key-chip", "PK" } }
                span { class: "field-card-name", "{f.name}" }
                span { class: "field-card-type", "{f.ty}" }
            }
            div { class: "field-card-sub",
                code { "{f.column}" }
                if !f.nullable { span { class: "mini-badge", "not null" } }
                if f.unique { span { class: "mini-badge", "unique" } }
                if f.generated { span { class: "mini-badge", "generated" } }
                span { class: "chevron", "›" }
            }
        }
    }
}

#[component]
fn FieldInspector(project_id: String, entity_id: String, entity_name: String, field: Field, file: String) -> View {
    let name = signal(|| field.name.clone());
    let column = signal(|| field.column.clone());
    let f = field;
    let pid1 = project_id.clone();
    let pid2 = project_id.clone();
    let pid3 = project_id.clone();
    let pid4 = project_id.clone();
    let eid1 = entity_id.clone();
    let fname = f.name.clone();
    let name1 = name;
    let col1 = column;
    let nullable_now = f.nullable;
    let unique_now = f.unique;
    let generated_now = f.generated;
    rsx! {
        InspectorFrame { title: f.name.clone(), subtitle: format!("{entity_name} · {} {}", f.ty, f.column), badge: "FIELD", badge_class: "b-teal",
            div { class: "inspector-section",
                button { class: "back-link", "data-t": "back-link", onclick: { let id = entity_id.clone(); move |_| act!(select("entity".to_string(), id.clone())) }, "← {entity_name}" }
            }
            div { class: "inspector-section",
                h4 { "Rename" }
                label { class: "field-label", "Java field" }
                div { class: "edit-row",
                    input { class: "edit-input", "data-t": "field-name-input", "aria-label": "Java field name", value: "{name}", oninput: move |ev| name.set(ev.value()) }
                    button { class: "btn small primary", "data-t": "rename-field", disabled: name.get().trim().is_empty() || name.get() == f.name, onclick: move |_| {
                        if act!(rename_field(pid1.clone(), eid1.clone(), fname.clone(), name1.get())).is_some() {
                            aio::kit::toast("Field renamed — source updated", aio::kit::Tone::Success);
                        }
                    }, "Rename" }
                }
                label { class: "field-label", "Database column" }
                div { class: "edit-row",
                    input { class: "edit-input", "data-t": "column-name-input", "aria-label": "Database column name", value: "{column}", oninput: move |ev| column.set(ev.value()) }
                    button { class: "btn small primary", "data-t": "rename-column", disabled: column.get().trim().is_empty() || column.get() == f.column, onclick: move |_| {
                        if act!(set_column_name(pid2.clone(), entity_id.clone(), fname.clone(), col1.get())).is_some() {
                            aio::kit::toast("Column renamed — source updated", aio::kit::Tone::Success);
                        }
                    }, "Apply" }
                }
            }
            div { class: "inspector-section",
                h4 { "Column constraints" }
                div { class: "prop-card",
                    PropRow { label: "Java type", value: f.ty.clone() }
                    PropRow { label: "Column", value: f.column.clone() }
                    PropRow { label: "Primary key", value: if f.is_id { "Yes" } else { "No" }.to_string() }
                    PropRow { label: "Length", value: if f.length.is_empty() { "—".to_string() } else { f.length.clone() } }
                    PropRow { label: "Line", value: if f.line == 0 { "—".to_string() } else { format!("{}", f.line) } }
                }
                div { class: "toggle-row",
                    button { class: if nullable_now { "toggle-chip on" } else { "toggle-chip" }, "data-t": "toggle-nullable", onclick: { let p = pid3.clone(); let e = entity_id.clone(); let fnm = f.name.clone(); move |_| { act!(set_field_prop(p.clone(), e.clone(), fnm.clone(), "nullable".to_string(), if nullable_now { "false".to_string() } else { "true".to_string() })); } },
                        if nullable_now { "Nullable · on" } else { "Nullable · off" }
                    }
                    button { class: if unique_now { "toggle-chip on" } else { "toggle-chip" }, "data-t": "toggle-unique", onclick: { let p = pid3.clone(); let e = entity_id.clone(); let fnm = f.name.clone(); move |_| { act!(set_field_prop(p.clone(), e.clone(), fnm.clone(), "unique".to_string(), if unique_now { "false".to_string() } else { "true".to_string() })); } },
                        if unique_now { "Unique · on" } else { "Unique · off" }
                    }
                    button { class: if generated_now { "toggle-chip on" } else { "toggle-chip" }, "data-t": "toggle-generated", onclick: { let p = pid4.clone(); let e = entity_id.clone(); let fnm = f.name.clone(); move |_| { act!(set_field_prop(p.clone(), e.clone(), fnm.clone(), "generated".to_string(), if generated_now { "false".to_string() } else { "true".to_string() })); } },
                        if generated_now { "Generated · on" } else { "Generated · off" }
                    }
                }
            }
            div { class: "inspector-section",
                h4 { "Annotations" }
                div { class: "badge-row",
                    for a in f.annotations.clone() { span { key: "{a}", class: "ann-chip", "{a}" } }
                }
                SourceLink { path: file.clone(), line: f.line }
            }
        }
    }
}

// ------------------------------------------------------------------ bean / endpoint

#[component]
fn BeanInspector(project_id: String, bean: Bean, beans: Vec<Bean>) -> View {
    let name = signal(|| bean.name.clone());
    let b = bean;
    let name1 = name;
    let eid = b.id.clone();
    let pid = project_id.clone();
    let deps: Vec<(String, String, bool)> =
        b.dependencies.iter().map(|d| (d.clone(), format!("bean:{d}"), beans.iter().any(|x| x.name == *d))).collect();
    let badge_cls = if b.layer == "web" {
        "b-blue"
    } else if b.layer == "service" {
        "b-violet"
    } else if b.layer == "data" {
        "b-teal"
    } else if b.layer == "messaging" {
        "b-pink"
    } else {
        "b-slate"
    };
    rsx! {
        InspectorFrame { title: b.name.clone(), subtitle: format!("{} · {}", b.stereotype, b.description), badge: b.stereotype.clone().to_uppercase(), badge_class: badge_cls.to_string(),
            div { class: "inspector-section",
                div { class: "badge-row",
                    span { class: format!("soft-badge {}", kind_class(&b.layer)), "{bean_layer_label(&b.layer)}" }
                    for a in b.annotations.clone() { span { key: "{a}", class: "ann-chip", "{a}" } }
                }
                if !b.entity.is_empty() {
                    div { class: "repo-target", span { class: "prop-label", "Manages entity" } span { class: "entity-pill", "{b.entity}" } }
                }
                SourceLink { path: b.file.clone(), line: b.line }
            }
            div { class: "inspector-section",
                h4 { "Rename class" }
                div { class: "edit-row",
                    input { class: "edit-input", "data-t": "bean-name-input", "aria-label": "Bean class name", value: "{name}", oninput: move |ev| name.set(ev.value()) }
                    button { class: "btn small primary", "data-t": "rename-bean", disabled: name.get().trim().is_empty() || name.get() == b.name, onclick: move |_| {
                        if act!(rename_bean(pid.clone(), eid.clone(), name1.get())).is_some() {
                            aio::kit::toast("Bean renamed — references updated", aio::kit::Tone::Success);
                        }
                    }, "Rename" }
                }
                p { class: "field-hint", "Dependency injection graph and flow labels follow the new name." }
            }
            div { class: "inspector-section",
                div { class: "section-title-row", h4 { "Injected dependencies" }, span { class: "count-badge", "{b.dependencies.len()}" } }
                if b.dependencies.is_empty() {
                    p { class: "muted-note", "No bean dependencies — standalone component." }
                } else {
                    div { class: "dep-list",
                        for (dname, did, clickable) in deps.clone() {
                            DepRow { key: "{dname}", name: dname.clone(), target: did, clickable }
                        }
                    }
                }
            }
            div { class: "inspector-section",
                div { class: "section-title-row", h4 { "Methods" }, span { class: "count-badge", "{b.methods.len()}" } }
                div { class: "method-list",
                    for m in b.methods.clone() {
                        button {
                            key: "{m.name}-{m.line}",
                            class: "method-card method-source",
                            "data-t": format!("method-{}", m.name),
                            title: if m.line > 0 { format!("Open source at line {}", m.line) } else { "Open source".to_string() },
                            disabled: b.file.is_empty(),
                            onclick: { let file = b.file.clone(); let line = m.line; move |_| act!(open_source_at(file.clone(), line)) },
                            div { class: "method-sig-row",
                                div { class: "method-sig", code { "{m.signature}" } }
                                if m.line > 0 { span { class: "method-line", "L{m.line}" } }
                            }
                            div { class: "method-anns",
                                for a in m.annotations.clone() { span { key: "{a}", class: "ann-chip", "{a}" } }
                                if m.annotations.is_empty() { span { class: "muted-note", "→ {m.returns}" } }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn EndpointInspector(project_id: String, endpoint: Endpoint, beans: Vec<Bean>, curl: String) -> View {
    let path = signal(|| endpoint.path.clone());
    let e = endpoint;
    let controller_is_bean = beans.iter().any(|b| b.name == e.controller);
    let ctrl_id = format!("bean:{}", e.controller);
    let eid = e.id.clone();
    let pid = project_id.clone();
    let path1 = path;
    rsx! {
        InspectorFrame { title: format!("{} {}", e.method, e.path), subtitle: format!("{}.{}()", e.controller, e.handler), badge: "ENDPOINT", badge_class: "b-green",
            div { class: "inspector-section",
                div { class: "badge-row",
                    span { class: format!("http-badge {}", method_class(&e.method)), "{e.method}" }
                    if e.secured { span { class: "lock-badge", "🔒 secured" } }
                    span { class: "soft-badge", "returns {e.returns}" }
                }
                p { class: "inspector-desc", "{e.description}" }
                SourceLink { path: e.file.clone(), line: e.line }
            }
            div { class: "inspector-section",
                h4 { "Rename route" }
                label { class: "field-label", "Path" }
                div { class: "edit-row",
                    input { class: "edit-input", "data-t": "endpoint-path-input", "aria-label": "Endpoint route path", value: "{path}", oninput: move |ev| path.set(ev.value()), placeholder: "/api/resource" }
                    button { class: "btn small primary", "data-t": "rename-endpoint", disabled: path.get().trim().is_empty() || path.get() == e.path, onclick: move |_| {
                        if act!(rename_endpoint(pid.clone(), eid.clone(), path1.get())).is_some() {
                            aio::kit::toast("Endpoint path updated", aio::kit::Tone::Success);
                        }
                    }, "Apply" }
                }
                p { class: "field-hint", "Built-in examples update the live model. Local projects also patch the controller mapping annotation on disk." }
            }
            div { class: "inspector-section",
                h4 { "Request flow" }
                button { class: "btn primary wide", "data-t": "open-endpoint-flow", onclick: move |_| {
                    if act!(open_endpoint_flow(eid.clone())).is_some() {
                        aio::kit::toast("Opened request flow", aio::kit::Tone::Info);
                    }
                }, "Open sequence diagram →" }
            }
            div { class: "inspector-section",
                h4 { "Try it" }
                div { class: "command-box", code { "data-t": "endpoint-curl", title: "{curl}", "{curl}" } }
                button { class: "btn small", "data-t": "copy-curl", onclick: move |_| { let text = curl.clone(); spawn(async move {
                    if aio::ui::window::copy(&text).await { aio::kit::toast("curl command copied", aio::kit::Tone::Success); } else { aio::kit::toast("Clipboard unavailable", aio::kit::Tone::Error); }
                }); }, "Copy curl" }
            }
            div { class: "inspector-section",
                h4 { "Handler" }
                div { class: "prop-card",
                    PropRow { label: "Controller", value: e.controller.clone() }
                    PropRow { label: "Method", value: e.handler.clone() }
                    PropRow { label: "Line", value: format!("{}", e.line) }
                    PropRow { label: "Parameters", value: if e.params.is_empty() { "—".to_string() } else { e.params.join(", ") } }
                }
                if controller_is_bean {
                    button { class: "back-link", onclick: move |_| act!(select("bean".to_string(), ctrl_id.clone())), "Inspect {e.controller} bean →" }
                }
            }
        }
    }
}

#[component]
fn DepRow(name: String, target: String, clickable: bool) -> View {
    rsx! {
        if clickable {
            button { class: "dep-link", onclick: move |_| act!(select("bean".to_string(), target.clone())), span { class: "dep-arrow", "→" } span { "{name}" } }
        } else {
            div { class: "dep-chip-row", span { class: "dep-arrow", "→" } span { "{name}" } }
        }
    }
}

// ------------------------------------------------------------------ database tables & columns

#[component]
fn TableInspector(table: Table, entities: Vec<Entity>) -> View {
    let t = table;
    let entity = entities.iter().find(|e| e.name == t.entity).cloned();
    let _tid = t.id.clone();
    rsx! {
        InspectorFrame { title: t.name.clone(), subtitle: format!("{} columns · {}", t.columns.len(), t.source), badge: "TABLE", badge_class: "b-teal",
            div { class: "inspector-section",
                div { class: "badge-row",
                    span { class: "soft-badge", "{t.source}" }
                    if !t.entity.is_empty() { span { class: "entity-pill", "▣ {t.entity}" } }
                }
                if let Some(e) = entity.clone() {
                    div { class: "action-row",
                        button { class: "btn small primary", onclick: { let eid = e.id.clone(); move |_| act!(focus("entities".to_string(), "entity".to_string(), eid.clone())) }, "Open entity" }
                        button { class: "btn small", onclick: { let path = e.file.clone(); let line = e.line; move |_| act!(open_source_at(path.clone(), line)) }, "View source" }
                    }
                }
            }
            div { class: "inspector-section",
                div { class: "section-title-row", h4 { "Columns" }, span { class: "count-badge", "{t.columns.len()}" } }
                div { class: "column-list",
                    for c in t.columns.clone() {
                        ColumnRow { key: "{c.name}", table_id: t.id.clone(), column: c }
                    }
                }
            }
            div { class: "inspector-hint", p { "Select a column to see constraints and foreign-key target. Edit names, nullability and uniqueness from the entity inspector." } }
        }
    }
}

#[component]
fn ColumnRow(table_id: String, column: TableColumn) -> View {
    let c = column;
    let cid = format!("{table_id}#{}", c.name);
    rsx! {
        button { class: "column-row", onclick: move |_| act!(select("column".to_string(), cid.clone())),
            span { class: "col-flags",
                if c.pk { span { class: "key-chip", "PK" } }
                if !c.fk.is_empty() { span { class: "fk-chip", "FK" } }
            }
            span { class: "col-name", "{c.name}" }
            span { class: "col-type", "{c.ty}" }
            span { class: "chevron", "›" }
        }
    }
}

#[component]
fn ColumnInspector(table: Table, column: TableColumn, entities: Vec<Entity>, tables: Vec<Table>) -> View {
    let c = column;
    let entity = entities.iter().find(|e| e.name == table.entity).cloned();
    let fk_table =
        if c.fk.is_empty() { None } else { tables.iter().find(|t| t.name.eq_ignore_ascii_case(&c.fk)).cloned() };
    let tid = table.id.clone();
    let _tid2 = table.id.clone();
    let source: Option<(String, u32)> = entity.as_ref().map(|e| {
        let line = e
            .fields
            .iter()
            .find(|f| f.column == c.name || f.name == c.name)
            .map(|f| f.line)
            .filter(|l| *l > 0)
            .unwrap_or(e.line);
        (e.file.clone(), line)
    });
    rsx! {
        InspectorFrame { title: c.name.clone(), subtitle: format!("{}.{} · {}", table.name, c.name, c.ty), badge: "COLUMN", badge_class: "b-slate",
            div { class: "inspector-section",
                button { class: "back-link", onclick: move |_| act!(select("table".to_string(), tid.clone())), "← {table.name}" }
                div { class: "badge-row",
                    if c.pk { span { class: "key-chip", "PK" } }
                    if !c.fk.is_empty() { span { class: "fk-chip", "FK" } }
                    if !c.nullable { span { class: "mini-badge", "not null" } } else { span { class: "mini-badge", "nullable" } }
                    if c.unique { span { class: "mini-badge", "unique" } }
                }
            }
            div { class: "inspector-section",
                h4 { "Definition" }
                div { class: "prop-card",
                    PropRow { label: "Table", value: table.name.clone() }
                    PropRow { label: "SQL type", value: c.ty.clone() }
                    PropRow { label: "Primary key", value: if c.pk { "Yes" } else { "No" }.to_string() }
                    PropRow { label: "Nullable", value: if c.nullable { "Yes" } else { "No" }.to_string() }
                    PropRow { label: "Unique", value: if c.unique { "Yes" } else { "No" }.to_string() }
                    PropRow { label: "References", value: if c.fk.is_empty() { "—".to_string() } else { c.fk.clone() } }
                }
            }
            div { class: "inspector-section",
                h4 { "Links" }
                div { class: "action-row",
                    if let Some(e) = entity.clone() {
                        button { class: "btn small primary", onclick: { let eid = e.id.clone(); move |_| act!(focus("entities".to_string(), "entity".to_string(), eid.clone())) }, "Entity {e.name}" }
                    }
                    if let Some(t) = fk_table.clone() {
                        button { class: "btn small", onclick: { let fid = t.id.clone(); move |_| act!(focus("er".to_string(), "table".to_string(), fid.clone())) }, "Referenced table {t.name}" }
                    }
                    if let Some((file, line)) = source.clone() {
                        button { class: "btn small", "data-t": "column-open-source", onclick: move |_| act!(open_source_at(file.clone(), line)), if line > 0 { "View source · L{line}" } else { "View source" } }
                    }
                }
                div { class: "muted-note", "To change nullability or uniqueness, select a field of the entity in the Entities view." }
            }
        }
    }
}

#[component]
fn FlowInspector(flow: Flow) -> View {
    rsx! {
        InspectorFrame { title: flow.name.clone(), subtitle: flow.trigger.clone(), badge: "FLOW", badge_class: "b-violet",
            div { class: "inspector-section",
                p { class: "inspector-desc", "{flow.description}" }
                div { class: "prop-card",
                    PropRow { label: "Trigger", value: flow.trigger.clone() }
                    PropRow { label: "Kind", value: if flow.trigger_kind == "message" { "Message consumer" } else { "HTTP endpoint" }.to_string() }
                    PropRow { label: "Steps", value: format!("{}", flow.steps.len()) }
                    PropRow { label: "ID", value: flow.id.clone() }
                }
            }
            div { class: "inspector-section",
                div { class: "section-title-row", h4 { "Traced steps" }, span { class: "count-badge", "{flow.steps.len()}" } }
                div { class: "step-list",
                    for (i, st) in flow.steps.clone().into_iter().enumerate() {
                        FlowStepRow { key: "{st.id}", flow_id: flow.id.clone(), index: i, step: st }
                    }
                }
            }
        }
    }
}

#[component]
fn FlowStepRow(flow_id: String, index: usize, step: FlowStep) -> View {
    let st = step;
    let sid = format!("{flow_id}#{}", st.id);
    let file = st.file.clone();
    let line = st.line;
    let has_file = !st.file.is_empty();
    rsx! {
        button { class: format!("step-insp-row {}", kind_class(&st.kind)),
            title: if has_file { "Click to inspect · double-click to open source" } else { "Click to inspect" },
            onclick: move |_| act!(select("step".to_string(), sid.clone())),
            ondoubleclick: move |_| { if has_file { act!(open_source_at(file.clone(), line)); } },
            span { class: "step-insp-num", "{index + 1}" }
            div { class: "step-insp-text",
                span { class: "step-insp-label", "{st.label}" }
                span { class: "step-insp-detail", "{st.detail}" }
            }
            span { class: "chevron", "›" }
        }
    }
}

#[component]
fn StepInspector(flow: Flow, step: FlowStep) -> View {
    let st = step;
    let fid = flow.id.clone();
    let path = st.file.clone();
    let has_file = !st.file.is_empty();
    let flow_name = flow.name.clone();
    rsx! {
        InspectorFrame { title: st.label.clone(), subtitle: format!("Step in {}", flow_name), badge: "STEP", badge_class: "b-violet",
            div { class: "inspector-section",
                button { class: "back-link", "data-t": "back-link", onclick: move |_| act!(select("flow".to_string(), fid.clone())), "← Back to flow" }
                div { class: "badge-row",
                    span { class: format!("soft-badge {}", kind_class(&st.kind)), "{st.kind.to_uppercase()}" }
                }
                p { class: "inspector-desc", "{st.detail}" }
            }
            div { class: "inspector-section",
                h4 { "Source location" }
                div { class: "prop-card",
                    PropRow { label: "File", value: if st.file.is_empty() { "—".to_string() } else { st.file.clone() } }
                    PropRow { label: "Line", value: if st.line == 0 { "—".to_string() } else { format!("{}", st.line) } }
                }
                if has_file {
                    div { class: "action-row",
                        button { class: "btn small primary", "data-t": "step-open-source", onclick: move |_| act!(open_source_at(path.clone(), st.line)), if st.line > 0 { "Open source · line {st.line}" } else { "Open in source explorer" } }
                    }
                }
            }
        }
    }
}

#[component]
fn MessageInspector(message: Message) -> View {
    let m = message;
    let dir = if m.direction == "produce" { "Producer · publishes" } else { "Consumer · subscribes" };
    let bean_id = format!("bean:{}", m.bean);
    rsx! {
        InspectorFrame { title: m.channel.clone(), subtitle: format!("{} · {}", m.kind, dir), badge: m.kind.to_uppercase().to_string(), badge_class: match m.kind.as_str() { "Kafka" => "b-pink", "RabbitMQ" => "b-amber", _ => "b-blue" }.to_string(),
            div { class: "inspector-section",
                div { class: "badge-row",
                    span { class: format!("msg-badge {}", msg_class(&m.kind)), "{m.kind}" }
                    span { class: "soft-badge", "{m.direction}" }
                }
                p { class: "inspector-desc", "{m.detail}" }
            }
            div { class: "inspector-section",
                h4 { "Binding" }
                div { class: "prop-card",
                    PropRow { label: "Channel", value: m.channel.clone() }
                    PropRow { label: "Broker", value: m.kind.clone() }
                    PropRow { label: "Direction", value: m.direction.clone() }
                    PropRow { label: "Handler", value: format!("{}.{}()", m.bean, m.handler) }
                    PropRow { label: "File", value: m.file.clone() }
                    PropRow { label: "Line", value: if m.line == 0 { "—".to_string() } else { format!("{}", m.line) } }
                }
                div { class: "action-row",
                    button { class: "btn small primary", onclick: move |_| act!(select("bean".to_string(), bean_id.clone())), "Inspect handler bean" }
                    button { class: "btn small", onclick: { let p = m.file.clone(); let line = m.line; move |_| act!(open_source_at(p.clone(), line)) }, "View source" }
                }
            }
        }
    }
}

#[component]
fn ConfigInspector(project_id: String, item: ConfigItem) -> View {
    let value = signal(|| item.value.clone());
    let c = item;
    let val1 = value;
    let pid = project_id.clone();
    let iid = c.id.clone();
    rsx! {
        InspectorFrame { title: c.key.clone(), subtitle: format!("{} · {}", config_category_label(&c.category), c.file), badge: "CONFIG", badge_class: "b-amber",
            div { class: "inspector-section",
                h4 { "Value" }
                label { class: "field-label", "Key" }
                div { class: "readonly-box", code { "{c.key}" } }
                label { class: "field-label", "Value" }
                textarea { class: "edit-textarea", rows: "3", "data-t": "config-value-input", "aria-label": "Configuration value", value: "{value}", oninput: move |ev| value.set(ev.value()) }
                div { class: "edit-row end",
                    button { class: "btn small primary", "data-t": "apply-config", disabled: value.get().trim().is_empty() || value.get().trim() == c.value, onclick: move |_| {
                        if act!(update_config(pid.clone(), iid.clone(), val1.get())).is_some() {
                            aio::kit::toast("Configuration updated", aio::kit::Tone::Success);
                        }
                    }, "Apply value" }
                }
                p { class: "field-hint", "Built-in examples update the live model. Local projects also patch the properties / YAML / persistence.xml file on disk." }
            }
            div { class: "inspector-section",
                h4 { "Location" }
                div { class: "prop-card",
                    PropRow { label: "Category", value: config_category_label(&c.category).to_string() }
                    PropRow { label: "File", value: c.file.clone() }
                }
                SourceLink { path: c.file.clone(), line: c.line }
            }
        }
    }
}

#[component]
fn DependencyInspector(dep: Dependency, #[props(default)] build_file: String) -> View {
    let d = dep;
    rsx! {
        InspectorFrame { title: d.artifact.clone(), subtitle: d.group.clone(), badge: "DEPENDENCY", badge_class: "b-slate",
            div { class: "inspector-section",
                div { class: "badge-row",
                    span { class: "soft-badge", "{dependency_category_label(&d.category)}" }
                    if !d.scope.is_empty() { span { class: "soft-badge", "{d.scope}" } }
                }
            }
            div { class: "inspector-section",
                h4 { "Coordinates" }
                div { class: "prop-card",
                    PropRow { label: "Group", value: d.group.clone() }
                    PropRow { label: "Artifact", value: d.artifact.clone() }
                    PropRow { label: "Version", value: if d.version.is_empty() { "managed by parent / BOM".to_string() } else { d.version.clone() } }
                    PropRow { label: "Scope", value: if d.scope.is_empty() { "compile".to_string() } else { d.scope.clone() } }
                    PropRow { label: "Category", value: dependency_category_label(&d.category).to_string() }
                }
            }
            if !build_file.is_empty() {
                div { class: "inspector-section",
                    h4 { "Build file" }
                    SourceLink { path: build_file.clone() }
                }
            }
            div { class: "inspector-hint", p { "Dependencies power the framework, ORM, database driver and messaging detections across the model." } }
        }
    }
}

#[component]
fn FileInspector(file: SourceFile) -> View {
    let f = file;
    let path = f.path.clone();
    rsx! {
        InspectorFrame { title: f.path.rsplit('/').next().unwrap_or(&f.path).to_string(), subtitle: f.path.clone(), badge: f.kind.clone().to_uppercase(), badge_class: "b-slate",
            div { class: "inspector-section",
                div { class: "prop-card",
                    PropRow { label: "Kind", value: f.kind.clone() }
                    PropRow { label: "Lines", value: format!("{}", f.lines) }
                    PropRow { label: "Size", value: format!("{} bytes", f.size) }
                    PropRow { label: "Path", value: f.path.clone() }
                }
                div { class: "action-row",
                    button { class: "btn small primary", onclick: move |_| act!(open_source(path.clone())), "Open in source explorer" }
                }
            }
        }
    }
}

#[component]
fn IssueInspector(issue: Issue, #[props(default)] source: Option<(String, u32)>) -> View {
    let i = issue;
    let iid = i.id.clone();
    let source_click = source.clone();
    rsx! {
        InspectorFrame { title: i.title.clone(), subtitle: format!("{} insight", i.severity), badge: i.severity.to_uppercase(), badge_class: match i.severity.as_str() { "error" => "b-red", "warn" => "b-amber", _ => "b-blue" }.to_string(),
            div { class: "inspector-section",
                p { class: "inspector-desc", "{i.detail}" }
            }
            div { class: "inspector-section",
                h4 { "Target" }
                div { class: "prop-card",
                    PropRow { label: "Kind", value: i.target_kind.clone() }
                    PropRow { label: "ID", value: i.target_id.clone() }
                }
                button { class: "btn primary wide", "data-t": "jump-issue", onclick: move |_| act!(jump_issue(iid.clone())), "Inspect target →" }
                if let Some((file, line)) = source_click.clone() {
                    button { class: "btn wide", "data-t": "issue-open-code", onclick: move |_| act!(open_source_at(file.clone(), line)), if line > 0 { "Open code · line {line}" } else { "Open code" } }
                }
            }
        }
    }
}
