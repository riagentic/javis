# Orbital Mission Control

Real-time spacecraft telemetry, anomaly triage and mission tracking for a launch operator.
Spring Boot, JPA/Hibernate on PostgreSQL, Kafka streams and a mission control REST API.

- REST: spacecraft, missions, telemetry, anomalies
- Relations: Spacecraft 1—N Mission 1—N TelemetryReading, Mission 1—N Anomaly N—1 TelemetryReading, FlightController 1—N Mission & Anomaly
- Topics: `telemetry.incoming` (consume), `telemetry.normalized` and `mission.alerts` (produce)
- Run: `./mvnw spring-boot:run` (port 8090)
