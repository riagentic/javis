package com.acme.realestate.service;

import com.acme.realestate.domain.*;
import com.acme.realestate.repository.*;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import java.time.Instant;
import java.util.List;

@Service
public class ViewingService {
    private final ViewingAppointmentRepository viewingRepository;
    private final ListingRepository listingRepository;
    private final BuyerRepository buyerRepository;
    private final AgentRepository agentRepository;

    public ViewingService(ViewingAppointmentRepository viewingRepository, ListingRepository listingRepository,
                          BuyerRepository buyerRepository, AgentRepository agentRepository) {
        this.viewingRepository = viewingRepository;
        this.listingRepository = listingRepository;
        this.buyerRepository = buyerRepository;
        this.agentRepository = agentRepository;
    }

    public List<ViewingAppointment> list() {
        return viewingRepository.findAll();
    }

    @Transactional
    public ViewingAppointment schedule(Long listingId, Long buyerId, Long agentId, Instant scheduledAt) {
        Listing listing = listingRepository.findById(listingId).orElseThrow();
        Buyer buyer = buyerRepository.findById(buyerId).orElseThrow();
        Agent agent = agentRepository.findById(agentId).orElseThrow();
        ViewingAppointment appointment = new ViewingAppointment();
        appointment.setListing(listing);
        appointment.setBuyer(buyer);
        appointment.setAgent(agent);
        appointment.setScheduledAt(scheduledAt);
        appointment.setStatus("REQUESTED");
        return viewingRepository.save(appointment);
    }

    @Transactional
    public ViewingAppointment confirm(Long viewingId) {
        ViewingAppointment appointment = viewingRepository.findById(viewingId).orElseThrow();
        appointment.setStatus("CONFIRMED");
        return viewingRepository.save(appointment);
    }
}
