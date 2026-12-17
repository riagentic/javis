package com.space.orbital.domain;

import jakarta.persistence.*;
import java.util.ArrayList;
import java.util.List;

@Entity
@Table(name = "spacecraft")
public class Spacecraft {
    @Id
    @GeneratedValue(strategy = GenerationType.IDENTITY)
    private Long id;

    @Column(nullable = false, length = 80)
    private String name;

    @Column(nullable = false, length = 60)
    private String model;

    @Column(nullable = false, length = 30)
    private String status;

    @OneToMany(mappedBy = "spacecraft", fetch = FetchType.LAZY)
    private List<Mission> missions = new ArrayList<>();

    @OneToMany(mappedBy = "spacecraft", fetch = FetchType.LAZY)
    private List<TelemetryReading> readings = new ArrayList<>();
}
