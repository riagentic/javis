CREATE TABLE spacecraft (
  id BIGINT PRIMARY KEY,
  name VARCHAR(80) NOT NULL,
  model VARCHAR(60) NOT NULL,
  status VARCHAR(30) NOT NULL
);
CREATE TABLE flight_controller (
  id BIGINT PRIMARY KEY,
  full_name VARCHAR(120) NOT NULL,
  callsign VARCHAR(40) NOT NULL UNIQUE,
  shift VARCHAR(20) NOT NULL
);
CREATE TABLE mission (
  id BIGINT PRIMARY KEY,
  mission_code VARCHAR(32) NOT NULL UNIQUE,
  objective VARCHAR(240) NOT NULL,
  status VARCHAR(30) NOT NULL,
  launched_at TIMESTAMP WITH TIME ZONE,
  spacecraft_id BIGINT NOT NULL REFERENCES spacecraft(id),
  controller_id BIGINT NOT NULL REFERENCES flight_controller(id)
);
CREATE TABLE telemetry_reading (
  id BIGINT PRIMARY KEY,
  metric VARCHAR(80) NOT NULL,
  value DOUBLE PRECISION NOT NULL,
  unit VARCHAR(20) NOT NULL,
  recorded_at TIMESTAMP WITH TIME ZONE NOT NULL,
  mission_id BIGINT NOT NULL REFERENCES mission(id),
  spacecraft_id BIGINT NOT NULL REFERENCES spacecraft(id)
);
CREATE TABLE anomaly (
  id BIGINT PRIMARY KEY,
  severity VARCHAR(20) NOT NULL,
  summary VARCHAR(240) NOT NULL,
  status VARCHAR(20) NOT NULL,
  detected_at TIMESTAMP WITH TIME ZONE NOT NULL,
  mission_id BIGINT NOT NULL REFERENCES mission(id),
  reading_id BIGINT REFERENCES telemetry_reading(id),
  assigned_controller_id BIGINT REFERENCES flight_controller(id)
);
CREATE INDEX idx_telemetry_mission ON telemetry_reading(mission_id, recorded_at);
