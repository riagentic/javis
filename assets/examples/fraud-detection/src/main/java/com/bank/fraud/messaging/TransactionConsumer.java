package com.bank.fraud.messaging;

import com.bank.fraud.domain.FraudRule;
import com.bank.fraud.domain.TransactionRecord;
import com.bank.fraud.repository.FraudRuleRepository;
import com.bank.fraud.service.AlertService;
import org.springframework.kafka.annotation.KafkaListener;
import org.springframework.stereotype.Component;
import java.math.BigDecimal;
import java.time.Instant;

@Component
public class TransactionConsumer {
    private final AlertService alertService;
    private final FraudRuleRepository ruleRepository;

    public TransactionConsumer(AlertService alertService, FraudRuleRepository ruleRepository) {
        this.alertService = alertService;
        this.ruleRepository = ruleRepository;
    }

    @KafkaListener(topics = "transactions.incoming", groupId = "fraud-scoring")
    public void onTransaction(String payload) {
        TransactionRecord txn = new TransactionRecord();
        txn.setTxnRef("TXN-" + System.nanoTime());
        txn.setAccountIban("DE89370400440532013000");
        txn.setAmount(new BigDecimal(payload));
        txn.setCurrency("EUR");
        txn.setCountry("DE");
        txn.setReceivedAt(Instant.now());
        FraudRule rule = ruleRepository.findAll().stream().findFirst().orElseThrow();
        alertService.raise(txn, rule);
    }
}
