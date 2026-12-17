package com.bank.ledger.repository;

import com.bank.ledger.domain.Customer;
import org.springframework.data.jpa.repository.JpaRepository;

public interface CustomerRepository extends JpaRepository<Customer, Long> {
    Customer findByTaxId(String taxId);
}
