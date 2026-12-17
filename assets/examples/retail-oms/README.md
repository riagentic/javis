# Retail Order Management (OMS)

Order capture, reservation and fulfilment for an omnichannel retailer. Spring Boot (Gradle),
JPA/Hibernate on PostgreSQL, RabbitMQ with topic exchange for order events.

- REST: orders, products, ship
- Relations: Customer 1—N Order 1—N OrderItem N—1 Product, Order 1—1 Shipment
- Queues/Exchanges: exchange `order.exchange` (topic), queues `inventory.reserve`, `shipping.created`
- Run: `./gradlew bootRun` (port 8085)
