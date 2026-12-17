package com.cap.trading.repository;

import com.cap.trading.domain.RiskMetric;
import org.springframework.data.jpa.repository.JpaRepository;
import java.util.List;

public interface RiskMetricRepository extends JpaRepository<RiskMetric, Long> {
    List<RiskMetric> findByPositionId(Long positionId);
}
