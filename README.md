# Javis — Visual Java / Jakarta EE / Spring Boot Guru

[Repository](https://github.com/riagentic/javis) · MIT License (see [LICENSE](LICENSE)) · [Changelog](CHANGELOG.md)

A local-first **aio-rs** desktop app (Rust views, Rust/WASM capable, packaged on Electron by aio-rs) that reads any Java,
Java EE / Jakarta EE or Spring Boot project and turns it into an interactive visual model:

![Javis desktop app — Overview of the Core Banking Ledger example](docs/screenshot.png)

- **Left bar**: projects (built-in examples + scanned local folders) on top; aspect tabs below
  (Overview, Entities, ER & Database, Beans & DI, Endpoints, Flows, Messaging, Configuration,
  Dependencies, Source, Insights).
- **Center doc**: zoomable/pannable graphs, animated request sequence diagrams, code explorer, editable config rows.
- **Right inspector**: contextual properties and editing for the current selection — rename entities/fields/beans/tables/columns,
  toggle nullable/unique/generated, edit table/config values, jump to source, open endpoint flows, copy a `curl` call.

## Use it on your project

1. **Open folder** (Browse…, a typed path, or drop the folder on the window). Scanning only reads.
2. Search names and code with `Ctrl K`; go back and forward with `Alt ←` / `Alt →`; hide the side panels with `Ctrl B` and `Ctrl I`.
3. **Export report** saves the analysis as Markdown with Mermaid diagrams (tables, beans) for a wiki, a pull request or an AI
   prompt. Configuration values are left out.

Local projects are read again each time Javis starts and after every edit.

## Ten built-in enterprise examples

1. **Core Banking Ledger** — Spring Boot, PostgreSQL, JPA/Hibernate, Kafka (double-entry ledger, accounts, cards).
2. **Payments Hub (ISO 20022)** — Spring Boot, PostgreSQL, Kafka payment lifecycle, batches/beneficiaries.
3. **Trading & Risk Engine** — Spring Boot, Oracle, Kafka market data/risk, positions & instruments.
4. **Insurance Claims** — Jakarta EE 11 on WildFly, JAX-RS, EJB/CDI, JPA, JMS queue (MDB consumer/producer).
5. **Retail Order Management** — Spring Boot (Gradle), PostgreSQL, RabbitMQ topic exchange, orders/items/shipments.
6. **Loan Origination System** — Spring Boot, PostgreSQL, RabbitMQ credit checks + Kafka disbursement, lending model.
7. **Real-time Fraud Detection** — Spring Boot, PostgreSQL, Kafka streaming transactions/alerts, rules & cases.
8. **Real Estate Portal** — Spring Boot, PostgreSQL, JPA/Hibernate, Kafka eventing for listings, buyer inquiries and viewing appointments.
9. **eShop (Jakarta EE)** — Jakarta EE 11 on WildFly, JAX-RS, EJB/CDI, JPA on MySQL, JMS order queue.
10. **Orbital Mission Control** — Spring Boot, PostgreSQL, JPA/Hibernate, Kafka telemetry/anomaly streams, REST mission control API.

Each example is real Java source, config, build files and SQL embedded from `assets/examples/`.

## Analyzer (pure Rust, native + WASM)

`src/analyzer.rs` reads, with no external parser and no I/O inside cell methods:

- **Builds**: Maven and Gradle, multi-module, with properties and managed versions resolved.
- **Entities**: JPA/Hibernate, Panache, Spring Data documents; mapped superclasses, embeddables, single-table inheritance,
  field or getter mappings, join tables; merged with `schema.sql`. Implicit names follow Spring or plain JPA.
- **Beans**: Spring, CDI, EJB, HTTP clients (Feign, MicroProfile); an injected interface leads to the classes implementing it.
- **Endpoints**: Spring MVC and JAX-RS, with constants, arrays, mappings on interfaces, and routes of OpenAPI-first projects.
- **Messaging**: Kafka, RabbitMQ, JMS and reactive channels; topics from constants and `${...}` settings.
- **Flows**: from endpoints, messages and scheduled jobs through helpers, services and repositories to the tables.
- **Insights**: missing ids, eager collections, enums stored by position, circular dependencies, duplicate routes, secrets in
  config files, schema changes at startup, unconnected channels.

It reads source text, not compiled classes: code generated at build time and routes built at run time are not seen. Tests are
listed under Source and kept out of the model. A scan reads up to 6000 files of up to 400 KB each and says when it stopped.

## Editing

- Built-in examples: edits update the live analyzed model (persisted in the app store).
- Local folders: edits also patch the source files. All files of an edit are written or none, and a file changed since the
  scan is never overwritten: the edit is refused and the project read again. Class names used twice are refused.
- Run & observe (local folders, Linux): starts the project's command (editable) in its own process group, shows its log live,
  notices when it exits, stops the group safely (SIGTERM, then SIGKILL) and checks the server port. A started command
  survives a restart of Javis.

## Run, test, build

```sh
ax dev javis                 # run the desktop app (hot-patch)
ax test javis                # cell, analyzer and headless TestUi tests
ax check javis               # format, lint, web build, tests
ax build javis --smoke       # package + headless smoke
ax check javis --release     # full release gate (fmt, lint, web, tests, sizes, smoke)
```

Release versions follow SemVer and match git tags; see [CHANGELOG.md](CHANGELOG.md).

Data lives in the aio-rs app home (`ax data javis`); backups with `ax backup javis`.
