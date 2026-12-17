CREATE TABLE agent (
  id BIGINT PRIMARY KEY,
  full_name VARCHAR(120) NOT NULL,
  email VARCHAR(140) NOT NULL UNIQUE,
  phone VARCHAR(30),
  license_number VARCHAR(40) NOT NULL UNIQUE
);
CREATE TABLE property (
  id BIGINT PRIMARY KEY,
  title VARCHAR(160) NOT NULL,
  address VARCHAR(240) NOT NULL,
  city VARCHAR(80) NOT NULL,
  property_type VARCHAR(40) NOT NULL,
  listing_price NUMERIC(19,2) NOT NULL
);
CREATE TABLE listing (
  id BIGINT PRIMARY KEY,
  listing_ref VARCHAR(32) NOT NULL UNIQUE,
  status VARCHAR(20) NOT NULL,
  list_price NUMERIC(19,2) NOT NULL,
  listed_at TIMESTAMP WITH TIME ZONE,
  agent_id BIGINT NOT NULL REFERENCES agent(id),
  property_id BIGINT NOT NULL REFERENCES property(id)
);
CREATE TABLE buyer (
  id BIGINT PRIMARY KEY,
  full_name VARCHAR(120) NOT NULL,
  email VARCHAR(140) NOT NULL UNIQUE,
  phone VARCHAR(30)
);
CREATE TABLE buyer_inquiry (
  id BIGINT PRIMARY KEY,
  message VARCHAR(500) NOT NULL,
  status VARCHAR(20) NOT NULL,
  created_at TIMESTAMP WITH TIME ZONE NOT NULL,
  listing_id BIGINT NOT NULL REFERENCES listing(id),
  buyer_id BIGINT NOT NULL REFERENCES buyer(id)
);
CREATE TABLE viewing_appointment (
  id BIGINT PRIMARY KEY,
  scheduled_at TIMESTAMP WITH TIME ZONE NOT NULL,
  status VARCHAR(20) NOT NULL,
  notes VARCHAR(500),
  listing_id BIGINT NOT NULL REFERENCES listing(id),
  buyer_id BIGINT NOT NULL REFERENCES buyer(id),
  agent_id BIGINT NOT NULL REFERENCES agent(id)
);
