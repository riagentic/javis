package com.bank.loan.web;

import com.bank.loan.domain.LoanApplication;
import com.bank.loan.repository.LoanApplicationRepository;
import com.bank.loan.service.LoanApplicationService;
import org.springframework.web.bind.annotation.*;
import java.math.BigDecimal;
import java.util.List;

@RestController
@RequestMapping("/api/loan-applications")
public class LoanApplicationController {
    private final LoanApplicationRepository applicationRepository;
    private final LoanApplicationService applicationService;

    public LoanApplicationController(LoanApplicationRepository applicationRepository,
                                     LoanApplicationService applicationService) {
        this.applicationRepository = applicationRepository;
        this.applicationService = applicationService;
    }

    @GetMapping
    public List<LoanApplication> list() {
        return applicationRepository.findAll();
    }

    @GetMapping("/{id}")
    public LoanApplication get(@PathVariable Long id) {
        return applicationRepository.findById(id).orElseThrow();
    }

    @PostMapping
    public LoanApplication submit(@RequestParam Long borrowerId, @RequestParam BigDecimal amount,
                                  @RequestParam Integer termMonths) {
        return applicationService.submit(borrowerId, amount, termMonths);
    }
}
