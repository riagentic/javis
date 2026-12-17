package com.bank.fraud.domain;

import jakarta.persistence.*;
import java.math.BigDecimal;

@Entity
@Table(name = "fraud_rule")
public class FraudRule {
    @Id
    @GeneratedValue(strategy = GenerationType.IDENTITY)
    private Long id;

    @Column(nullable = false, unique = true, length = 40)
    private String code;

    @Column(nullable = false, length = 255)
    private String expression;

    @Column(nullable = false, precision = 5, scale = 2)
    private BigDecimal riskScore;

    @Column(nullable = false)
    private Boolean enabled;
}
