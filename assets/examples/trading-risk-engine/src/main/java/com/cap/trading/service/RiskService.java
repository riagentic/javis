package com.cap.trading.service;

import com.cap.trading.domain.*;
import com.cap.trading.repository.*;
import org.springframework.kafka.core.KafkaTemplate;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import java.math.BigDecimal;
import java.time.LocalDate;
import java.util.List;

@Service
public class RiskService {
    private final PositionRepository positionRepository;
    private final RiskMetricRepository metricRepository;
    private final KafkaTemplate<String, Object> kafkaTemplate;

    public RiskService(PositionRepository positionRepository, RiskMetricRepository metricRepository,
                       KafkaTemplate<String, Object> kafkaTemplate) {
        this.positionRepository = positionRepository;
        this.metricRepository = metricRepository;
        this.kafkaTemplate = kafkaTemplate;
    }

    @Transactional(readOnly = true)
    public List<RiskMetric> metrics(Long positionId) {
        return metricRepository.findByPositionId(positionId);
    }

    @Transactional
    public void revalue(Long positionId, BigDecimal price) {
        Position position = positionRepository.findById(positionId).orElseThrow();
        RiskMetric metric = new RiskMetric();
        metric.setPosition(position);
        metric.setMetricDate(LocalDate.now());
        metric.setMetricType("VAR_99");
        metric.setValue(position.getQuantity().multiply(price).multiply(new BigDecimal("0.02")));
        metricRepository.save(metric);
        if (metric.getValue().compareTo(new BigDecimal("1000000")) > 0) {
            kafkaTemplate.send("risk.breach", position.getId().toString(), metric);
        }
    }
}
