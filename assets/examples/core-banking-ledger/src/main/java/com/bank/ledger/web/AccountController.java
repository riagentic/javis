package com.bank.ledger.web;

import com.bank.ledger.domain.Account;
import com.bank.ledger.domain.LedgerEntry;
import com.bank.ledger.repository.AccountRepository;
import com.bank.ledger.service.LedgerService;
import org.springframework.web.bind.annotation.*;
import java.util.List;

@RestController
@RequestMapping("/api/accounts")
public class AccountController {
    private final AccountRepository accountRepository;
    private final LedgerService ledgerService;

    public AccountController(AccountRepository accountRepository, LedgerService ledgerService) {
        this.accountRepository = accountRepository;
        this.ledgerService = ledgerService;
    }

    @GetMapping
    public List<Account> list() {
        return accountRepository.findAll();
    }

    @GetMapping("/{id}")
    public Account get(@PathVariable Long id) {
        return accountRepository.findById(id).orElseThrow();
    }

    @GetMapping("/{id}/entries")
    public List<LedgerEntry> entries(@PathVariable Long id) {
        return ledgerService.statement(id);
    }
}
