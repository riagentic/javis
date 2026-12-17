package com.fin.payments.domain;

import jakarta.persistence.*;
import java.time.Instant;

@Entity
@Table(name = "payment_event")
public class PaymentEvent {
    @Id
    @GeneratedValue(strategy = GenerationType.IDENTITY)
    private Long id;

    @ManyToOne(fetch = FetchType.LAZY)
    @JoinColumn(name = "payment_id", nullable = false)
    private Payment payment;

    @Column(nullable = false, length = 30)
    private String eventType;

    @Column(nullable = false, length = 255)
    private String detail;

    @Column(name = "occurred_at", nullable = false)
    private Instant occurredAt;
}
