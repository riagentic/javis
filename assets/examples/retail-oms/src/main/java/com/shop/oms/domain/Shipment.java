package com.shop.oms.domain;

import jakarta.persistence.*;
import java.time.Instant;

@Entity
@Table(name = "shipment")
public class Shipment {
    @Id
    @GeneratedValue(strategy = GenerationType.IDENTITY)
    private Long id;

    @Column(name = "tracking_number", unique = true, length = 40)
    private String trackingNumber;

    @Column(nullable = false, length = 24)
    private String carrier;

    @Column(name = "shipped_at")
    private Instant shippedAt;

    @OneToOne(fetch = FetchType.LAZY)
    @JoinColumn(name = "order_id", nullable = false)
    private Order order;
}
