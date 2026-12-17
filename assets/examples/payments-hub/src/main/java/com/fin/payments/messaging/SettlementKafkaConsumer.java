package com.fin.payments.messaging;

import com.fin.payments.service.SettlementService;
import org.springframework.kafka.annotation.KafkaListener;
import org.springframework.stereotype.Component;

@Component
public class SettlementKafkaConsumer {
    private final SettlementService settlementService;

    public SettlementKafkaConsumer(SettlementService settlementService) {
        this.settlementService = settlementService;
    }

    @KafkaListener(topics = "payments.settled", groupId = "payments-settlement")
    public void onSettled(String message) {
        settlementService.settle(message, "CORE-SETTLEMENT");
    }
}
