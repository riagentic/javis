package com.bank.loan.service;

import com.bank.loan.domain.*;
import com.bank.loan.repository.*;
import org.springframework.kafka.core.KafkaTemplate;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import java.math.BigDecimal;
import java.time.LocalDate;
import java.util.ArrayList;
import java.util.List;

@Service
public class LoanService {
    private final LoanRepository loanRepository;
    private final LoanApplicationRepository applicationRepository;
    private final RepaymentScheduleRepository scheduleRepository;
    private final KafkaTemplate<String, Object> kafkaTemplate;

    public LoanService(LoanRepository loanRepository, LoanApplicationRepository applicationRepository,
                       RepaymentScheduleRepository scheduleRepository, KafkaTemplate<String, Object> kafkaTemplate) {
        this.loanRepository = loanRepository;
        this.applicationRepository = applicationRepository;
        this.scheduleRepository = scheduleRepository;
        this.kafkaTemplate = kafkaTemplate;
    }

    @Transactional
    public Loan originate(Long applicationId, BigDecimal rate) {
        LoanApplication app = applicationRepository.findById(applicationId).orElseThrow();
        Loan loan = new Loan();
        loan.setApplication(app);
        loan.setLoanNumber("LN-" + System.nanoTime());
        loan.setPrincipal(app.getAmount());
        loan.setInterestRate(rate);
        loan.setStartDate(LocalDate.now());
        loan.setStatus("ACTIVE");
        List<RepaymentSchedule> schedule = new ArrayList<>();
        for (int i = 1; i <= app.getTermMonths(); i++) {
            RepaymentSchedule rs = new RepaymentSchedule();
            rs.setLoan(loan);
            rs.setInstallmentNo(i);
            rs.setDueDate(LocalDate.now().plusMonths(i));
            rs.setAmount(app.getAmount().divide(BigDecimal.valueOf(app.getTermMonths()), 2, java.math.RoundingMode.HALF_UP));
            rs.setStatus("PENDING");
            schedule.add(rs);
        }
        loan.setSchedule(schedule);
        Loan saved = loanRepository.save(loan);
        kafkaTemplate.send("loan.disbursed", saved.getLoanNumber(), saved);
        return saved;
    }
}
