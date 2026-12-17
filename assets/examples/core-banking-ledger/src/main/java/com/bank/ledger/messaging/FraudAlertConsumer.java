package com.bank.ledger.messaging;

import com.bank.ledger.service.LedgerService;
import org.springframework.kafka.annotation.KafkaListener;
import org.springframework.stereotype.Component;

@Component
public class FraudAlertConsumer {
    private final LedgerService ledgerService;

    public FraudAlertConsumer(LedgerService ledgerService) {
        this.ledgerService = ledgerService;
    }

    @KafkaListener(topics = "fraud.flagged", groupId = "ledger-compliance")
    public void onFraudFlagged(String payload) {
        ledgerService.statement(1L);
    }
}
