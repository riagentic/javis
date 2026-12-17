package com.fin.payments.domain;

import jakarta.persistence.*;
import java.util.ArrayList;
import java.util.List;

@Entity
@Table(name = "beneficiary")
public class Beneficiary {
    @Id
    @GeneratedValue(strategy = GenerationType.IDENTITY)
    private Long id;

    @Column(nullable = false, length = 120)
    private String name;

    @Column(nullable = false, length = 34)
    private String iban;

    @Column(name = "bic", nullable = false, length = 11)
    private String bic;

    @OneToMany(mappedBy = "beneficiary", fetch = FetchType.LAZY)
    private List<Payment> payments = new ArrayList<>();
}
