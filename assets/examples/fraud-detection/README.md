# Real-time Fraud Detection

Streaming transaction scoring and case management for a bank. Spring Boot, JPA/Hibernate on PostgreSQL,
Kafka streams (`transactions.incoming`, `fraud.alerts`) and a rule engine with versioned rules.

- REST: alerts, investigations, fraud rules
- Relations: FraudRule 1—N Alert, TransactionRecord 1—N Alert 1—1? N—1 CaseInvestigation, Investigator 1—N CaseInvestigation
- Topics: `transactions.incoming` (consume), `fraud.alerts` (produce), `cases.updated` (produce)
- Run: `./mvnw spring-boot:run` (port 8087)
