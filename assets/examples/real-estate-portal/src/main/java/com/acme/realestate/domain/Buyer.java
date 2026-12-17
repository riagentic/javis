package com.acme.realestate.domain;

import jakarta.persistence.*;
import java.util.ArrayList;
import java.util.List;

@Entity
@Table(name = "buyer")
public class Buyer {
    @Id
    @GeneratedValue(strategy = GenerationType.IDENTITY)
    private Long id;

    @Column(name = "full_name", nullable = false, length = 120)
    private String fullName;

    @Column(nullable = false, unique = true, length = 140)
    private String email;

    @Column(length = 30)
    private String phone;

    @OneToMany(mappedBy = "buyer", fetch = FetchType.LAZY)
    private List<BuyerInquiry> inquiries = new ArrayList<>();

    @OneToMany(mappedBy = "buyer", fetch = FetchType.LAZY)
    private List<ViewingAppointment> viewings = new ArrayList<>();
}
