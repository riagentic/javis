package com.bank.ledger.service;

import com.bank.ledger.domain.*;
import com.bank.ledger.repository.*;
import org.springframework.kafka.core.KafkaTemplate;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import java.math.BigDecimal;
import java.time.Instant;
import java.util.List;

@Service
public class LedgerService {
    private final AccountRepository accountRepository;
    private final LedgerEntryRepository entryRepository;
    private final KafkaTemplate<String, Object> kafkaTemplate;

    public LedgerService(AccountRepository accountRepository, LedgerEntryRepository entryRepository,
                         KafkaTemplate<String, Object> kafkaTemplate) {
        this.accountRepository = accountRepository;
        this.entryRepository = entryRepository;
        this.kafkaTemplate = kafkaTemplate;
    }

    @Transactional
    public LedgerEntry postEntry(Long accountId, BigDecimal amount, String direction, String reference) {
        Account account = accountRepository.findById(accountId).orElseThrow();
        LedgerEntry entry = new LedgerEntry();
        entry.setAccount(account);
        entry.setAmount(amount);
        entry.setDirection(direction);
        entry.setReference(reference);
        entry.setPostedAt(Instant.now());
        LedgerEntry saved = entryRepository.save(entry);
        kafkaTemplate.send("ledger.posted", saved.getId().toString(), saved);
        return saved;
    }

    @Transactional(readOnly = true)
    public List<LedgerEntry> statement(Long accountId) {
        return entryRepository.findByAccountIdOrderByPostedAtDesc(accountId);
    }
}
