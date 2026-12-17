package com.bank.fraud.repository;

import com.bank.fraud.domain.CaseInvestigation;
import org.springframework.data.jpa.repository.JpaRepository;

public interface CaseInvestigationRepository extends JpaRepository<CaseInvestigation, Long> {
}
