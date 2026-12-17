package com.insure.claims.service;

import com.insure.claims.domain.Claim;
import com.insure.claims.domain.ClaimLine;
import com.insure.claims.repository.ClaimRepository;
import com.insure.claims.repository.PolicyRepository;
import jakarta.ejb.Stateless;
import jakarta.inject.Inject;
import jakarta.transaction.Transactional;
import java.math.BigDecimal;
import java.time.Instant;
import java.util.List;

@Stateless
public class ClaimService {
    @Inject
    private ClaimRepository claimRepository;

    @Inject
    private PolicyRepository policyRepository;

    @Inject
    private ClaimEventProducer eventProducer;

    public List<Claim> list() {
        return claimRepository.findAll();
    }

    @Transactional
    public Claim openClaim(Long policyId, List<ClaimLine> lines) {
        Claim claim = new Claim();
        claim.setPolicy(policyRepository.findById(policyId));
        claim.setClaimNumber("CLM-" + System.currentTimeMillis());
        claim.setIncidentDate(Instant.now());
        claim.setStatus("OPEN");
        claim.setReserveAmount(BigDecimal.ZERO);
        for (ClaimLine line : lines) {
            line.setClaim(claim);
        }
        claim.getLines().addAll(lines);
        Claim saved = claimRepository.save(claim);
        eventProducer.claimOpened(saved.getId());
        return saved;
    }
}
