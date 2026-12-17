# Core Banking Ledger

Double-entry ledger for retail and corporate accounts. Spring Boot 3.5, JPA/Hibernate on PostgreSQL,
Kafka events for every posted ledger entry consumed by fraud screening and notifications.

- REST: accounts, balances, statements, transfers
- Relations: Customer 1—N Account 1—N LedgerEntry
- Topics: `ledger.posted` (produce), `ledger.posted` (consume), `fraud.flagged`
- Run: `./mvnw spring-boot:run` (port 8081)
