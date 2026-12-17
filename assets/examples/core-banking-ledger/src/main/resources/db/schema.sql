CREATE TABLE customer (
    id BIGSERIAL PRIMARY KEY,
    full_name VARCHAR(160) NOT NULL,
    tax_id VARCHAR(40) UNIQUE NOT NULL,
    segment VARCHAR(30) NOT NULL,
    created_at TIMESTAMP NOT NULL
);
CREATE TABLE account (
    id BIGSERIAL PRIMARY KEY,
    iban VARCHAR(34) UNIQUE NOT NULL,
    currency VARCHAR(3) NOT NULL,
    balance NUMERIC(19,2) NOT NULL,
    status VARCHAR(20) NOT NULL,
    customer_id BIGINT NOT NULL REFERENCES customer(id)
);
CREATE TABLE ledger_entry (
    id BIGSERIAL PRIMARY KEY,
    amount NUMERIC(19,2) NOT NULL,
    direction VARCHAR(8) NOT NULL,
    reference VARCHAR(64) NOT NULL,
    posted_at TIMESTAMP NOT NULL,
    account_id BIGINT NOT NULL REFERENCES account(id)
);
CREATE INDEX idx_ledger_entry_account_posted ON ledger_entry(account_id, posted_at);

CREATE TABLE card (
    id BIGSERIAL PRIMARY KEY,
    card_number VARCHAR(19) UNIQUE NOT NULL,
    network VARCHAR(20) NOT NULL,
    expiry_date DATE NOT NULL,
    status VARCHAR(20) NOT NULL,
    daily_limit NUMERIC(19,2) NOT NULL,
    account_id BIGINT NOT NULL REFERENCES account(id)
);
