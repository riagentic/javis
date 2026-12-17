package com.space.orbital.service;

import com.space.orbital.domain.Anomaly;
import com.space.orbital.repository.AnomalyRepository;
import com.space.orbital.repository.MissionRepository;
import org.springframework.kafka.core.KafkaTemplate;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import java.util.List;

@Service
public class AnomalyService {
    private final AnomalyRepository anomalyRepository;
    private final MissionRepository missionRepository;
    private final KafkaTemplate<String, Object> kafkaTemplate;

    public AnomalyService(AnomalyRepository anomalyRepository, MissionRepository missionRepository,
                          KafkaTemplate<String, Object> kafkaTemplate) {
        this.anomalyRepository = anomalyRepository;
        this.missionRepository = missionRepository;
        this.kafkaTemplate = kafkaTemplate;
    }

    public List<Anomaly> list() {
        return anomalyRepository.findAll();
    }

    @Transactional
    public Anomaly escalate(Long anomalyId, String summary) {
        Anomaly anomaly = anomalyRepository.findById(anomalyId).orElseThrow();
        anomaly.setStatus("ESCALATED");
        anomaly.setSummary(summary);
        Anomaly saved = anomalyRepository.save(anomaly);
        kafkaTemplate.send("mission.alerts", saved.getId().toString(), summary);
        return saved;
    }
}
