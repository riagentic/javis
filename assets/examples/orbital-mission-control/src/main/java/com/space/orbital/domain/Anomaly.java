package com.space.orbital.domain;

import jakarta.persistence.*;
import java.time.Instant;

@Entity
@Table(name = "anomaly")
public class Anomaly {
    @Id
    @GeneratedValue(strategy = GenerationType.IDENTITY)
    private Long id;

    @Column(nullable = false, length = 20)
    private String severity;

    @Column(nullable = false, length = 240)
    private String summary;

    @Column(nullable = false, length = 20)
    private String status;

    @Column(name = "detected_at", nullable = false)
    private Instant detectedAt;

    @ManyToOne(fetch = FetchType.LAZY)
    @JoinColumn(name = "mission_id", nullable = false)
    private Mission mission;

    @ManyToOne(fetch = FetchType.LAZY)
    @JoinColumn(name = "reading_id")
    private TelemetryReading reading;

    @ManyToOne(fetch = FetchType.LAZY)
    @JoinColumn(name = "assigned_controller_id")
    private FlightController assignedController;
}
