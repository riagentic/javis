package com.space.orbital.domain;

import jakarta.persistence.*;
import java.time.Instant;
import java.util.ArrayList;
import java.util.List;

@Entity
@Table(name = "mission")
public class Mission {
    @Id
    @GeneratedValue(strategy = GenerationType.IDENTITY)
    private Long id;

    @Column(name = "mission_code", nullable = false, unique = true, length = 32)
    private String missionCode;

    @Column(nullable = false, length = 240)
    private String objective;

    @Column(nullable = false, length = 30)
    private String status;

    @Column(name = "launched_at")
    private Instant launchedAt;

    @ManyToOne(fetch = FetchType.LAZY)
    @JoinColumn(name = "spacecraft_id", nullable = false)
    private Spacecraft spacecraft;

    @ManyToOne(fetch = FetchType.LAZY)
    @JoinColumn(name = "controller_id", nullable = false)
    private FlightController controller;

    @OneToMany(mappedBy = "mission", fetch = FetchType.LAZY)
    private List<TelemetryReading> readings = new ArrayList<>();

    @OneToMany(mappedBy = "mission", fetch = FetchType.LAZY)
    private List<Anomaly> anomalies = new ArrayList<>();
}
