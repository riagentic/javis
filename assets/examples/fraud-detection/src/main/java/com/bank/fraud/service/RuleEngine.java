package com.bank.fraud.service;

import com.bank.fraud.domain.FraudRule;
import com.bank.fraud.repository.FraudRuleRepository;
import org.springframework.stereotype.Service;
import java.math.BigDecimal;
import java.util.List;

@Service
public class RuleEngine {
    private final FraudRuleRepository ruleRepository;

    public RuleEngine(FraudRuleRepository ruleRepository) {
        this.ruleRepository = ruleRepository;
    }

    public BigDecimal score(BigDecimal amount, String country) {
        List<FraudRule> rules = ruleRepository.findByEnabledTrue();
        BigDecimal score = BigDecimal.ZERO;
        for (FraudRule rule : rules) {
            if (amount.compareTo(new BigDecimal("10000")) > 0) {
                score = score.add(rule.getRiskScore());
            }
        }
        return score.min(new BigDecimal("100.00"));
    }
}
