# Changelog

All notable changes to Javis are documented here. Versions follow SemVer and
match the git tags (`v<version>`).

## [0.1.9] - 2026-12-17

First public release.

### Added

- Local-first visual analyzer for Java, Jakarta EE, Spring Boot, Quarkus and
  plain Java projects; scans local folders and keeps workspace state locally.
- Analyzer coverage for Maven/Gradle builds and dependencies, Java annotations
  and classes, JPA/Hibernate entities, fields, relations and constraints,
  JAX-RS and Spring endpoints, Kafka/RabbitMQ/JMS producers and consumers,
  properties/YAML/persistence.xml config, SQL schemas and tables, call/request
  flows, dependency injection, insights and source line metadata.
- Ten embedded enterprise examples: Core Banking Ledger, Payments Hub (ISO
  20022), Trading & Risk Engine, Insurance Claims (Jakarta EE), Retail Order
  Management, Loan Origination System, Real-time Fraud Detection, Real Estate
  Portal, eShop (Jakarta EE) and Orbital Mission Control.
- Eleven aspect views (Overview, Entities, ER & Database, Beans & DI,
  Endpoints, Flows, Messaging, Configuration, Dependencies, Source, Insights)
  with zoomable graphs, selection-aware highlighting, animated sequence
  diagrams and messaging topology.
- Global search palette with ranked model hits and keyboard navigation;
  project-aware back/forward history across projects, views and selections.
- Code viewer with Java/SQL/config/XML syntax highlighting, file outline,
  go-to-line, wrap and font controls, copy code/path, target-line
  highlighting and jump-to-code from inspectors, graph nodes, flow steps,
  issues, config items, bean methods and project entry points.
- Safe live editing for entities, fields, tables, columns, beans, endpoints
  and configuration: built-in examples update the live model; scanned local
  projects also patch source, annotations, SQL and config files precisely.
- Local project run/stop with process groups, log capture, server port health
  checks and project-scoped run sessions.
- MIT license, repository metadata and release changelog.

### Changed

- Navigation, search, source viewer and graph interactions refined around a
  viewer-first workflow; editing controls remain contextual in the inspector.
- Embedded examples index, README, UI copy and tests updated for ten examples.

### Fixed / hardened

- Source patching respects comments, string literals, annotation arguments,
  Java identifiers, SQL quoted identifiers, schema qualifiers and multi-word
  SQL types; renames stay consistent across model, relations, SQL and flows.
- Analyzer parsing hardened for annotation arrays, generic methods, text
  blocks, `@interface` declarations, legacy `javax` namespaces, Gradle/Maven
  variants, quoted SQL identifiers, multi-word SQL types, properties/YAML/XML
  variants and unified Kafka/RabbitMQ/JMS message-send detection.
