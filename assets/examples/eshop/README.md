# eShop (Jakarta EE 11)

Online storefront catalog and order placement on WildFly. JAX-RS resources, CDI services,
JPA on MySQL and a JMS order queue — no Spring.

- REST: products, customers, orders (`/api/products`, `/api/customers`, `/api/orders` after the `/api` application path)
- Relations: Customer 1—N Order 1—N OrderItem N—1 Product N—1 Category
- Messaging: JMS queue `java:/jms/queue/orders` (produce + MDB consumer)
- Deploy: `mvn package` then deploy the WAR to WildFly (`~/opt/wildfly/bin/standalone.sh`)
