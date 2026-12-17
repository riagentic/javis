package com.bank.loan.service;

import com.bank.loan.domain.*;
import com.bank.loan.repository.*;
import org.springframework.amqp.rabbit.core.RabbitTemplate;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import java.math.BigDecimal;
import java.time.Instant;
import java.util.UUID;

@Service
public class LoanApplicationService {
    private final LoanApplicationRepository applicationRepository;
    private final BorrowerRepository borrowerRepository;
    private final RabbitTemplate rabbitTemplate;

    public LoanApplicationService(LoanApplicationRepository applicationRepository,
                                  BorrowerRepository borrowerRepository, RabbitTemplate rabbitTemplate) {
        this.applicationRepository = applicationRepository;
        this.borrowerRepository = borrowerRepository;
        this.rabbitTemplate = rabbitTemplate;
    }

    @Transactional
    public LoanApplication submit(Long borrowerId, BigDecimal amount, Integer termMonths) {
        Borrower borrower = borrowerRepository.findById(borrowerId).orElseThrow();
        LoanApplication app = new LoanApplication();
        app.setBorrower(borrower);
        app.setApplicationRef(UUID.randomUUID().toString());
        app.setAmount(amount);
        app.setTermMonths(termMonths);
        app.setStatus("SUBMITTED");
        app.setSubmittedAt(Instant.now());
        LoanApplication saved = applicationRepository.save(app);
        rabbitTemplate.convertAndSend("credit.check.requests", saved.getApplicationRef());
        return saved;
    }
}
