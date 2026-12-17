package com.bank.loan.repository;

import com.bank.loan.domain.LoanApplication;
import org.springframework.data.jpa.repository.JpaRepository;
import java.util.Optional;

public interface LoanApplicationRepository extends JpaRepository<LoanApplication, Long> {
    Optional<LoanApplication> findByApplicationRef(String applicationRef);
}
