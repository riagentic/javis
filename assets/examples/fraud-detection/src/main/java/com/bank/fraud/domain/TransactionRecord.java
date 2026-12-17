package com.bank.fraud.domain;

import jakarta.persistence.*;
import java.math.BigDecimal;
import java.time.Instant;

@Entity
@Table(name = "transaction_record")
public class TransactionRecord {
    @Id
    @GeneratedValue(strategy = GenerationType.IDENTITY)
    private Long id;

    @Column(name = "txn_ref", nullable = false, unique = true, length = 40)
    private String txnRef;

    @Column(name = "account_iban", nullable = false, length = 34)
    private String accountIban;

    @Column(nullable = false, precision = 19, scale = 2)
    private BigDecimal amount;

    @Column(nullable = false, length = 3)
    private String currency;

    @Column(nullable = false, length = 2)
    private String country;

    @Column(name = "merchant_category", length = 4)
    private String merchantCategory;

    @Column(name = "received_at", nullable = false)
    private Instant receivedAt;
}
