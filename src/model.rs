//! The analyzed domain model: projects, entities, beans, endpoints, tables, flows, messaging, config.
//! Every type carries `#[aio::data]` so it is saved and sent to views.

#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    pub name: String,
    pub ty: String,
    pub line: u32,
    pub column: String,
    pub is_id: bool,
    pub generated: bool,
    pub nullable: bool,
    pub unique: bool,
    pub length: String,
    /// Mapped on its getter (JPA property access), not on the field.
    pub on_getter: bool,
    pub annotations: Vec<String>,
}

#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Relation {
    pub id: String,
    pub kind: String,
    pub from: String,
    pub to: String,
    pub field: String,
    pub mapped_by: String,
    pub join_column: String,
    pub fetch: String,
    pub cascade: String,
    pub owning: bool,
}

#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entity {
    pub id: String,
    pub name: String,
    pub table: String,
    pub package: String,
    pub file: String,
    pub line: u32,
    /// Class it extends, empty when none.
    pub parent: String,
    /// Fields its mapped base classes declare; edited where they are declared.
    pub inherited: Vec<Field>,
    pub fields: Vec<Field>,
    pub annotations: Vec<String>,
}

#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BeanMethod {
    pub name: String,
    pub signature: String,
    pub line: u32,
    pub annotations: Vec<String>,
    pub returns: String,
}

#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bean {
    pub id: String,
    pub name: String,
    pub stereotype: String,
    pub layer: String,
    pub package: String,
    pub file: String,
    pub line: u32,
    pub annotations: Vec<String>,
    pub dependencies: Vec<String>,
    pub entity: String,
    pub methods: Vec<BeanMethod>,
    pub description: String,
}

#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Endpoint {
    pub id: String,
    pub method: String,
    pub path: String,
    pub controller: String,
    pub handler: String,
    pub file: String,
    pub line: u32,
    pub params: Vec<String>,
    pub returns: String,
    pub secured: bool,
    pub description: String,
}

#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableColumn {
    pub name: String,
    pub ty: String,
    pub pk: bool,
    pub fk: String,
    pub nullable: bool,
    pub unique: bool,
}

#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub id: String,
    pub name: String,
    pub entity: String,
    pub columns: Vec<TableColumn>,
    pub source: String,
}

#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlowStep {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub detail: String,
    pub file: String,
    pub line: u32,
}

#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Flow {
    pub id: String,
    pub name: String,
    pub trigger: String,
    pub trigger_kind: String,
    pub description: String,
    pub steps: Vec<FlowStep>,
}

#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub id: String,
    pub kind: String,
    pub channel: String,
    pub direction: String,
    pub handler: String,
    pub bean: String,
    pub detail: String,
    pub file: String,
    pub line: u32,
}

#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConfigItem {
    pub id: String,
    pub key: String,
    pub value: String,
    pub file: String,
    pub line: u32,
    pub category: String,
}

#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dependency {
    pub group: String,
    pub artifact: String,
    pub version: String,
    pub scope: String,
    pub category: String,
}

#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Issue {
    pub id: String,
    pub severity: String,
    pub title: String,
    pub detail: String,
    pub target_kind: String,
    pub target_id: String,
}

#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SourceFile {
    pub path: String,
    pub kind: String,
    pub lines: u32,
    pub size: u32,
    pub content: String,
}

#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub entities: u32,
    pub relations: u32,
    pub beans: u32,
    pub endpoints: u32,
    pub tables: u32,
    pub flows: u32,
    pub messages: u32,
    pub files: u32,
    pub loc: u32,
    pub dependencies: u32,
    pub issues: u32,
    pub configs: u32,
}

#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
    pub source: String,
    pub description: String,
    pub framework: String,
    pub build_tool: String,
    pub java_version: String,
    pub packaging: String,
    pub group_id: String,
    pub artifact_id: String,
    pub database: String,
    pub db_url: String,
    pub server_port: String,
    /// Path every route sits under (servlet context, Quarkus root, JAX-RS application), empty for `/`.
    pub base_path: String,
    pub main_class: String,
    pub run_command: String,
    /// Set when the person changed `run_command`: a rescan keeps theirs.
    pub run_custom: bool,
    pub tags: Vec<String>,
    pub stats: Stats,
    pub entities: Vec<Entity>,
    pub relations: Vec<Relation>,
    pub beans: Vec<Bean>,
    pub endpoints: Vec<Endpoint>,
    pub tables: Vec<Table>,
    pub flows: Vec<Flow>,
    pub messages: Vec<Message>,
    pub configs: Vec<ConfigItem>,
    pub dependencies: Vec<Dependency>,
    pub issues: Vec<Issue>,
    pub files: aio::Big<Vec<SourceFile>>,
}

#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RawFile {
    pub path: String,
    pub content: String,
}

#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScanOutcome {
    pub path: String,
    pub files: Vec<RawFile>,
    pub error: String,
}

/// Selection in the middle doc: what the right inspector shows.
#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    pub kind: String,
    pub id: String,
}

/// One place in the workspace for back/forward navigation and breadcrumbs.
#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NavLocation {
    pub project: String,
    pub view: String,
    pub kind: String,
    pub id: String,
    pub line: u32,
}
