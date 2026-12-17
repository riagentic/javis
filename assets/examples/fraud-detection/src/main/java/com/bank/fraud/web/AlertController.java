package com.bank.fraud.web;

import com.bank.fraud.domain.Alert;
import com.bank.fraud.domain.CaseInvestigation;
import com.bank.fraud.repository.AlertRepository;
import com.bank.fraud.service.AlertService;
import org.springframework.web.bind.annotation.*;
import java.util.List;

@RestController
@RequestMapping("/api/alerts")
public class AlertController {
    private final AlertRepository alertRepository;
    private final AlertService alertService;

    public AlertController(AlertRepository alertRepository, AlertService alertService) {
        this.alertRepository = alertRepository;
        this.alertService = alertService;
    }

    @GetMapping
    public List<Alert> list() {
        return alertRepository.findAll();
    }

    @GetMapping("/open")
    public List<Alert> open() {
        return alertService.openAlerts();
    }

    @GetMapping("/{id}")
    public Alert get(@PathVariable Long id) {
        return alertRepository.findById(id).orElseThrow();
    }

    @PostMapping("/{id}/cases")
    public CaseInvestigation openCase(@PathVariable Long id, @RequestParam String investigator) {
        return alertService.openCase(id, investigator);
    }
}
