package com.bank.fraud.domain;

import jakarta.persistence.*;
import java.util.ArrayList;
import java.util.List;

@Entity
@Table(name = "investigator")
public class Investigator {
    @Id
    @GeneratedValue(strategy = GenerationType.IDENTITY)
    private Long id;

    @Column(nullable = false, length = 120)
    private String fullName;

    @Column(nullable = false, unique = true, length = 120)
    private String email;

    @Column(nullable = false, length = 30)
    private String team;

    @OneToMany(mappedBy = "investigator", fetch = FetchType.LAZY)
    private List<CaseInvestigation> cases = new ArrayList<>();
}
