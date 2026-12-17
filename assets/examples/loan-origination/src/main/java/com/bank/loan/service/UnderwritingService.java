package com.bank.loan.service;

import com.bank.loan.domain.LoanApplication;
import com.bank.loan.repository.LoanApplicationRepository;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;

@Service
public class UnderwritingService {
    private final LoanApplicationRepository applicationRepository;

    public UnderwritingService(LoanApplicationRepository applicationRepository) {
        this.applicationRepository = applicationRepository;
    }

    @Transactional
    public void applyCreditDecision(String applicationRef, int score) {
        LoanApplication app = applicationRepository.findByApplicationRef(applicationRef).orElseThrow();
        app.setStatus(score >= 620 ? "APPROVED" : "DECLINED");
        applicationRepository.save(app);
    }
}
