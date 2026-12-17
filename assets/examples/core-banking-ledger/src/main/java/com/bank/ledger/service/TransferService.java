package com.bank.ledger.service;

import com.bank.ledger.domain.Account;
import com.bank.ledger.repository.AccountRepository;
import org.springframework.kafka.core.KafkaTemplate;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import java.math.BigDecimal;

@Service
public class TransferService {
    private final AccountRepository accountRepository;
    private final LedgerService ledgerService;
    private final KafkaTemplate<String, Object> kafkaTemplate;

    public TransferService(AccountRepository accountRepository, LedgerService ledgerService,
                            KafkaTemplate<String, Object> kafkaTemplate) {
        this.accountRepository = accountRepository;
        this.ledgerService = ledgerService;
        this.kafkaTemplate = kafkaTemplate;
    }

    @Transactional
    public String transfer(String fromIban, String toIban, BigDecimal amount, String reference) {
        Account from = accountRepository.findByIban(fromIban).orElseThrow();
        Account to = accountRepository.findByIban(toIban).orElseThrow();
        ledgerService.postEntry(from.getId(), amount.negate(), "DEBIT", reference);
        ledgerService.postEntry(to.getId(), amount, "CREDIT", reference);
        kafkaTemplate.send("transfer.completed", reference, fromIban);
        return reference;
    }
}
