# Real Estate Web Portal

Property listings, buyer inquiries and viewing appointments for a modern brokerage. Spring Boot,
JPA/Hibernate on PostgreSQL, Kafka eventing and a REST API for agents and buyers.

- REST: properties, listings, inquiries, viewings
- Relations: Agent 1—N Listing N—1 Property, Buyer 1—N BuyerInquiry N—1 Listing, ViewingAppointment N—1 Listing/Buyer/Agent
- Topics: `listings.published`, `inquiries.created` (produce), `viewings.requested` (consume)
- Run: `./mvnw spring-boot:run` (port 8088)
