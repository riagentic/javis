package com.bank.loan.messaging;

import com.bank.loan.service.UnderwritingService;
import org.springframework.amqp.rabbit.annotation.RabbitListener;
import org.springframework.stereotype.Component;

@Component
public class CreditCheckListener {
    private final UnderwritingService underwritingService;

    public CreditCheckListener(UnderwritingService underwritingService) {
        this.underwritingService = underwritingService;
    }

    @RabbitListener(queues = "credit.check.results")
    public void onCreditResult(String payload) {
        underwritingService.applyCreditDecision(payload, 700);
    }
}
