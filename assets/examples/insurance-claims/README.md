# Insurance Claims (Jakarta EE 11 / WildFly)

Property & casualty claims handling on WildFly 42 (Jakarta EE 11 full platform).
JAX-RS resources, CDI services, JPA on PostgreSQL and JMS queue for claim events — no Spring.

- REST: claims, policies (`/api/claims`, `/api/policies`)
- Relations: PolicyHolder 1—N Policy 1—N Claim 1—N ClaimLine
- Messaging: JMS queue `java:/jms/queue/claims` (produce + MDB consumer)
- Deploy: `mvn package` then deploy the WAR to WildFly (`~/opt/wildfly/bin/standalone.sh`)
