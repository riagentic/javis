package com.bank.fraud.web;

import com.bank.fraud.domain.FraudRule;
import com.bank.fraud.repository.FraudRuleRepository;
import org.springframework.web.bind.annotation.*;
import java.util.List;

@RestController
@RequestMapping("/api/rules")
public class RuleController {
    private final FraudRuleRepository ruleRepository;

    public RuleController(FraudRuleRepository ruleRepository) {
        this.ruleRepository = ruleRepository;
    }

    @GetMapping
    public List<FraudRule> list() {
        return ruleRepository.findAll();
    }

    @PostMapping
    public FraudRule create(@RequestBody FraudRule rule) {
        return ruleRepository.save(rule);
    }
}
