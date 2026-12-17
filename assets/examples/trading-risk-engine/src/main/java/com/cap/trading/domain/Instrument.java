package com.cap.trading.domain;

import jakarta.persistence.*;
import java.util.ArrayList;
import java.util.List;

@Entity
@Table(name = "instrument")
public class Instrument {
    @Id
    @GeneratedValue(strategy = GenerationType.IDENTITY)
    private Long id;

    @Column(nullable = false, unique = true, length = 24)
    private String isin;

    @Column(nullable = false, length = 120)
    private String name;

    @Column(name = "asset_class", nullable = false, length = 30)
    private String assetClass;

    @Column(nullable = false, length = 3)
    private String currency;

    @OneToMany(mappedBy = "instrument", fetch = FetchType.LAZY)
    private List<Position> positions = new ArrayList<>();
}
