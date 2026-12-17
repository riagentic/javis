package com.space.orbital.domain;

import jakarta.persistence.*;
import java.util.ArrayList;
import java.util.List;

@Entity
@Table(name = "flight_controller")
public class FlightController {
    @Id
    @GeneratedValue(strategy = GenerationType.IDENTITY)
    private Long id;

    @Column(name = "full_name", nullable = false, length = 120)
    private String fullName;

    @Column(nullable = false, unique = true, length = 40)
    private String callsign;

    @Column(nullable = false, length = 20)
    private String shift;

    @OneToMany(mappedBy = "controller", fetch = FetchType.LAZY)
    private List<Mission> missions = new ArrayList<>();

    @OneToMany(mappedBy = "assignedController", fetch = FetchType.LAZY)
    private List<Anomaly> anomalies = new ArrayList<>();
}
