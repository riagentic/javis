package com.acme.realestate.domain;

import jakarta.persistence.*;
import java.util.ArrayList;
import java.util.List;

@Entity
@Table(name = "agent")
public class Agent {
    @Id
    @GeneratedValue(strategy = GenerationType.IDENTITY)
    private Long id;

    @Column(name = "full_name", nullable = false, length = 120)
    private String fullName;

    @Column(nullable = false, unique = true, length = 140)
    private String email;

    @Column(length = 30)
    private String phone;

    @Column(name = "license_number", nullable = false, unique = true, length = 40)
    private String licenseNumber;

    @OneToMany(mappedBy = "agent", fetch = FetchType.LAZY)
    private List<Listing> listings = new ArrayList<>();
}
