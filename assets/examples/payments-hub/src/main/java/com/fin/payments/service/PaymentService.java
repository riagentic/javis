package com.fin.payments.service;

import com.fin.payments.domain.*;
import com.fin.payments.repository.*;
import org.springframework.kafka.core.KafkaTemplate;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import java.math.BigDecimal;
import java.time.Instant;
import java.util.UUID;

@Service
public class PaymentService {
    private final PaymentRepository paymentRepository;
    private final BeneficiaryRepository beneficiaryRepository;
    private final KafkaTemplate<String, Object> kafkaTemplate;

    public PaymentService(PaymentRepository paymentRepository, BeneficiaryRepository beneficiaryRepository,
                          KafkaTemplate<String, Object> kafkaTemplate) {
        this.paymentRepository = paymentRepository;
        this.beneficiaryRepository = beneficiaryRepository;
        this.kafkaTemplate = kafkaTemplate;
    }

    @Transactional
    public Payment initiate(Long beneficiaryId, BigDecimal amount, String currency, String remittanceInfo) {
        Beneficiary beneficiary = beneficiaryRepository.findById(beneficiaryId).orElseThrow();
        Payment payment = new Payment();
        payment.setEndToEndId(UUID.randomUUID().toString());
        payment.setBeneficiary(beneficiary);
        payment.setAmount(amount);
        payment.setCurrency(currency);
        payment.setRemittanceInfo(remittanceInfo);
        payment.setStatus("INITIATED");
        payment.setCreatedAt(Instant.now());
        Payment saved = paymentRepository.save(payment);
        kafkaTemplate.send("payments.initiated", saved.getEndToEndId(), saved);
        return saved;
    }

    @Transactional
    public Payment cancel(Long id) {
        Payment payment = paymentRepository.findById(id).orElseThrow();
        payment.setStatus("CANCELLED");
        return paymentRepository.save(payment);
    }
}
