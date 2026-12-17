package com.insure.claims.domain;

import jakarta.persistence.*;
import java.math.BigDecimal;
import java.time.Instant;
import java.util.ArrayList;
import java.util.List;

@Entity
@Table(name = "claim")
public class Claim {
    @Id
    @GeneratedValue(strategy = GenerationType.IDENTITY)
    private Long id;

    @Column(name = "claim_number", nullable = false, unique = true, length = 24)
    private String claimNumber;

    @Column(name = "incident_date", nullable = false)
    private Instant incidentDate;

    @Column(nullable = false, length = 20)
    private String status;

    @Column(name = "reserve_amount", precision = 19, scale = 2)
    private BigDecimal reserveAmount;

    @ManyToOne(fetch = FetchType.LAZY)
    @JoinColumn(name = "policy_id", nullable = false)
    private Policy policy;

    @OneToMany(mappedBy = "claim", cascade = CascadeType.ALL, fetch = FetchType.LAZY)
    private List<ClaimLine> lines = new ArrayList<>();
}
