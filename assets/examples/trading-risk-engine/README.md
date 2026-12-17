# Trading & Risk Engine

Capital-markets trading book and intraday risk analytics. Spring Boot, Hibernate/JPA on Oracle,
Kafka for market data and trade execution events.

- REST: portfolios, positions, risk metrics, trade booking
- Relations: Portfolio 1—N Position N—1 Instrument, Position 1—N RiskMetric, Trade N—1 Instrument
- Topics: `market.prices` (consume), `trade.executed` (produce), `risk.breach` (produce)
- Run: `./mvnw spring-boot:run` (port 8083)
