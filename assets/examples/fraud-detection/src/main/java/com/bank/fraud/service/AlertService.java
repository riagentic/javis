package com.bank.fraud.service;

import com.bank.fraud.domain.*;
import com.bank.fraud.repository.*;
import org.springframework.kafka.core.KafkaTemplate;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import java.math.BigDecimal;
import java.time.Instant;
import java.util.List;
import java.util.UUID;

@Service
public class AlertService {
    private final AlertRepository alertRepository;
    private final CaseInvestigationRepository caseRepository;
    private final RuleEngine ruleEngine;
    private final KafkaTemplate<String, Object> kafkaTemplate;

    public AlertService(AlertRepository alertRepository, CaseInvestigationRepository caseRepository,
                        RuleEngine ruleEngine, KafkaTemplate<String, Object> kafkaTemplate) {
        this.alertRepository = alertRepository;
        this.caseRepository = caseRepository;
        this.ruleEngine = ruleEngine;
        this.kafkaTemplate = kafkaTemplate;
    }

    @Transactional
    public Alert raise(TransactionRecord txn, FraudRule rule) {
        BigDecimal score = ruleEngine.score(txn.getAmount(), txn.getCountry());
        Alert alert = new Alert();
        alert.setAlertRef("ALT-" + UUID.randomUUID());
        alert.setTransaction(txn);
        alert.setRule(rule);
        alert.setScore(score);
        alert.setSeverity(score.compareTo(new BigDecimal("70")) >= 0 ? "HIGH" : "MEDIUM");
        alert.setStatus("OPEN");
        alert.setRaisedAt(Instant.now());
        Alert saved = alertRepository.save(alert);
        kafkaTemplate.send("fraud.alerts", saved.getAlertRef(), saved);
        return saved;
    }

    @Transactional
    public CaseInvestigation openCase(Long alertId, String investigator) {
        Alert alert = alertRepository.findById(alertId).orElseThrow();
        CaseInvestigation c = new CaseInvestigation();
        c.setAlert(alert);
        c.setStatus("IN_PROGRESS");
        c.setOpenedAt(Instant.now());
        alert.setStatus("UNDER_REVIEW");
        alertRepository.save(alert);
        return caseRepository.save(c);
    }

    @Transactional(readOnly = true)
    public List<Alert> openAlerts() {
        return alertRepository.findByStatusOrderByScoreDesc("OPEN");
    }
}
