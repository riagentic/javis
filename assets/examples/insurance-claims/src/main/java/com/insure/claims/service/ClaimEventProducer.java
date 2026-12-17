package com.insure.claims.service;

import jakarta.ejb.Stateless;
import jakarta.inject.Inject;
import jakarta.jms.JMSContext;
import jakarta.jms.Queue;

@Stateless
public class ClaimEventProducer {
    @Inject
    private JMSContext context;

    @jakarta.annotation.Resource(lookup = "java:/jms/queue/claims")
    private Queue claimsQueue;

    public void claimOpened(Long claimId) {
        context.createProducer().send(claimsQueue, "CLAIM_OPENED:" + claimId);
    }
}
