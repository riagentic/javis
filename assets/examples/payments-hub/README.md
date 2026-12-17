# Payments Hub (ISO 20022)

Payment initiation, batching and settlement hub. Spring Boot, JPA/Hibernate on PostgreSQL,
Kafka for the payment lifecycle (`payments.initiated`, `payments.settled`, `payments.failed`).

- REST: initiate payment, cancel, query, batch upload
- Relations: PaymentBatch 1—N Payment N—1 Beneficiary, Payment 1—N PaymentEvent
- Run: `./mvnw spring-boot:run` (port 8082)
