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
  toggle nullable/unique/generated, edit table/config values, jump to source, open endpoint flows.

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

`src/analyzer.rs` parses Maven/Gradle builds, Java sources (annotations, classes, fields, methods, bodies),
Spring/Jakarta annotations, JPA relations, JAX-RS/REST endpoints, Kafka/RabbitMQ/JMS producers & listeners,
properties/YAML/persistence.xml configs and `schema.sql`, then derives tables/FKs, dependency-injection graph,
request/sequence flows, insights and stats. No external parser crates, no I/O inside cell methods.

## Editing

- Built-in examples: edits update the live analyzed model (persisted in the app store).
- Local folders: rename/table/column/bean/config edits also patch source files on disk via effects (`src/lib.rs`).
- Run & observe (local folders): launches the project's run command in its own process group with a log, shows status/log,
  stops the process group safely (SIGTERM, then SIGKILL only if the same project-owned process survives), and checks the
  configured server port for local health.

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
