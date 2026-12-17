package com.acme.realestate.service;

import com.acme.realestate.domain.*;
import com.acme.realestate.repository.*;
import org.springframework.kafka.core.KafkaTemplate;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import java.math.BigDecimal;
import java.time.Instant;
import java.util.List;

@Service
public class ListingService {
    private final ListingRepository listingRepository;
    private final AgentRepository agentRepository;
    private final PropertyRepository propertyRepository;
    private final KafkaTemplate<String, Object> kafkaTemplate;

    public ListingService(ListingRepository listingRepository, AgentRepository agentRepository,
                          PropertyRepository propertyRepository, KafkaTemplate<String, Object> kafkaTemplate) {
        this.listingRepository = listingRepository;
        this.agentRepository = agentRepository;
        this.propertyRepository = propertyRepository;
        this.kafkaTemplate = kafkaTemplate;
    }

    public List<Listing> list() {
        return listingRepository.findAll();
    }

    public Listing get(Long id) {
        return listingRepository.findById(id).orElseThrow();
    }

    @Transactional
    public Listing create(Long propertyId, Long agentId, BigDecimal listPrice) {
        Property property = propertyRepository.findById(propertyId).orElseThrow();
        Agent agent = agentRepository.findById(agentId).orElseThrow();
        Listing listing = new Listing();
        listing.setListingRef("LST-" + System.currentTimeMillis());
        listing.setStatus("DRAFT");
        listing.setListPrice(listPrice);
        listing.setProperty(property);
        listing.setAgent(agent);
        return listingRepository.save(listing);
    }

    @Transactional
    public Listing publish(Long listingId) {
        Listing listing = listingRepository.findById(listingId).orElseThrow();
        listing.setStatus("PUBLISHED");
        listing.setListedAt(Instant.now());
        Listing saved = listingRepository.save(listing);
        kafkaTemplate.send("listings.published", saved.getListingRef(), saved);
        return saved;
    }
}
