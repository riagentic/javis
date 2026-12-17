package com.cap.trading.messaging;

import com.cap.trading.service.RiskService;
import org.springframework.kafka.annotation.KafkaListener;
import org.springframework.stereotype.Component;
import java.math.BigDecimal;

@Component
public class MarketDataConsumer {
    private final RiskService riskService;

    public MarketDataConsumer(RiskService riskService) {
        this.riskService = riskService;
    }

    @KafkaListener(topics = "market.prices", groupId = "risk-engine")
    public void onPrice(String message) {
        riskService.revalue(1L, new BigDecimal(message));
    }
}
