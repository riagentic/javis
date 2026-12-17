package com.fin.payments.service;

import com.fin.payments.domain.Payment;
import com.fin.payments.domain.PaymentEvent;
import com.fin.payments.repository.PaymentEventRepository;
import com.fin.payments.repository.PaymentRepository;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import java.time.Instant;

@Service
public class SettlementService {
    private final PaymentRepository paymentRepository;
    private final PaymentEventRepository eventRepository;

    public SettlementService(PaymentRepository paymentRepository, PaymentEventRepository eventRepository) {
        this.paymentRepository = paymentRepository;
        this.eventRepository = eventRepository;
    }

    @Transactional
    public void settle(String endToEndId, String settlementRef) {
        Payment payment = paymentRepository.findByEndToEndId(endToEndId).orElseThrow();
        payment.setStatus("SETTLED");
        paymentRepository.save(payment);
        PaymentEvent event = new PaymentEvent();
        event.setPayment(payment);
        event.setEventType("SETTLED");
        event.setDetail(settlementRef);
        event.setOccurredAt(Instant.now());
        eventRepository.save(event);
    }
}
