package com.bank.fraud.repository;

import com.bank.fraud.domain.Alert;
import org.springframework.data.jpa.repository.JpaRepository;
import java.util.List;

public interface AlertRepository extends JpaRepository<Alert, Long> {
    List<Alert> findByStatusOrderByScoreDesc(String status);
}
