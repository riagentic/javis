package com.bank.loan.web;

import com.bank.loan.domain.Loan;
import com.bank.loan.repository.LoanRepository;
import com.bank.loan.service.LoanService;
import org.springframework.web.bind.annotation.*;
import java.math.BigDecimal;
import java.util.List;

@RestController
@RequestMapping("/api/loans")
public class LoanController {
    private final LoanRepository loanRepository;
    private final LoanService loanService;

    public LoanController(LoanRepository loanRepository, LoanService loanService) {
        this.loanRepository = loanRepository;
        this.loanService = loanService;
    }

    @GetMapping
    public List<Loan> list() {
        return loanRepository.findAll();
    }

    @PostMapping("/originate/{applicationId}")
    public Loan originate(@PathVariable Long applicationId, @RequestParam BigDecimal rate) {
        return loanService.originate(applicationId, rate);
    }
}
