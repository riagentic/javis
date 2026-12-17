package com.acme.realestate.service;

import com.acme.realestate.domain.*;
import com.acme.realestate.repository.*;
import org.springframework.kafka.core.KafkaTemplate;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import java.time.Instant;
import java.util.List;

@Service
public class InquiryService {
    private final BuyerInquiryRepository inquiryRepository;
    private final ListingRepository listingRepository;
    private final BuyerRepository buyerRepository;
    private final KafkaTemplate<String, Object> kafkaTemplate;

    public InquiryService(BuyerInquiryRepository inquiryRepository, ListingRepository listingRepository,
                          BuyerRepository buyerRepository, KafkaTemplate<String, Object> kafkaTemplate) {
        this.inquiryRepository = inquiryRepository;
        this.listingRepository = listingRepository;
        this.buyerRepository = buyerRepository;
        this.kafkaTemplate = kafkaTemplate;
    }

    public List<BuyerInquiry> list() {
        return inquiryRepository.findAll();
    }

    @Transactional
    public BuyerInquiry create(Long listingId, Long buyerId, String message) {
        Listing listing = listingRepository.findById(listingId).orElseThrow();
        Buyer buyer = buyerRepository.findById(buyerId).orElseThrow();
        BuyerInquiry inquiry = new BuyerInquiry();
        inquiry.setListing(listing);
        inquiry.setBuyer(buyer);
        inquiry.setMessage(message);
        inquiry.setStatus("NEW");
        inquiry.setCreatedAt(Instant.now());
        BuyerInquiry saved = inquiryRepository.save(inquiry);
        kafkaTemplate.send("inquiries.created", saved.getId().toString(), saved);
        return saved;
    }
}
