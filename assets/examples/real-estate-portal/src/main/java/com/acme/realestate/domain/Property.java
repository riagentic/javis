package com.acme.realestate.domain;

import jakarta.persistence.*;
import java.math.BigDecimal;
import java.util.ArrayList;
import java.util.List;

@Entity
@Table(name = "property")
public class Property {
    @Id
    @GeneratedValue(strategy = GenerationType.IDENTITY)
    private Long id;

    @Column(nullable = false, length = 160)
    private String title;

    @Column(nullable = false, length = 240)
    private String address;

    @Column(nullable = false, length = 80)
    private String city;

    @Column(name = "property_type", nullable = false, length = 40)
    private String propertyType;

    @Column(name = "listing_price", nullable = false, precision = 19, scale = 2)
    private BigDecimal listingPrice;

    @OneToMany(mappedBy = "property", fetch = FetchType.LAZY)
    private List<Listing> listings = new ArrayList<>();
}
