package com.space.orbital.repository;

import com.space.orbital.domain.Anomaly;
import org.springframework.data.jpa.repository.JpaRepository;
import java.util.List;

public interface AnomalyRepository extends JpaRepository<Anomaly, Long> {
    List<Anomaly> findBySeverityAndStatus(String severity, String status);
}
