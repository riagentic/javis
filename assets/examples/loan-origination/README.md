# Loan Origination System

End-to-end retail/ SME lending: application capture, underwriting, credit bureau checks,
disbursement and repayment scheduling. Spring Boot, JPA/Hibernate on PostgreSQL, RabbitMQ + Kafka.

- REST: loan applications, decisions, loans, disbursement
- Relations: Borrower 1—N LoanApplication 1—N Collateral, LoanApplication 1—1 Loan 1—N RepaymentSchedule
- Messaging: RabbitMQ `credit.check.requests` / `credit.check.results`, Kafka `loan.disbursed`
- Run: `./mvnw spring-boot:run` (port 8086)
