package com.space.orbital.service;

import com.space.orbital.domain.*;
import com.space.orbital.repository.*;
import org.springframework.kafka.core.KafkaTemplate;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import java.time.Instant;
import java.util.List;

@Service
public class TelemetryService {
    private final TelemetryReadingRepository telemetryRepository;
    private final MissionRepository missionRepository;
    private final SpacecraftRepository spacecraftRepository;
    private final KafkaTemplate<String, Object> kafkaTemplate;

    public TelemetryService(TelemetryReadingRepository telemetryRepository, MissionRepository missionRepository,
                            SpacecraftRepository spacecraftRepository, KafkaTemplate<String, Object> kafkaTemplate) {
        this.telemetryRepository = telemetryRepository;
        this.missionRepository = missionRepository;
        this.spacecraftRepository = spacecraftRepository;
        this.kafkaTemplate = kafkaTemplate;
    }

    public List<TelemetryReading> listByMission(Long missionId) {
        return telemetryRepository.findByMissionIdOrderByRecordedAtDesc(missionId);
    }

    @Transactional
    public TelemetryReading ingest(Long missionId, String metric, double value, String unit) {
        Mission mission = missionRepository.findById(missionId).orElseThrow();
        Spacecraft spacecraft = spacecraftRepository.findById(mission.getSpacecraft().getId()).orElseThrow();
        TelemetryReading reading = new TelemetryReading();
        reading.setMission(mission);
        reading.setSpacecraft(spacecraft);
        reading.setMetric(metric);
        reading.setValue(value);
        reading.setUnit(unit);
        reading.setRecordedAt(Instant.now());
        TelemetryReading saved = telemetryRepository.save(reading);
        kafkaTemplate.send("telemetry.normalized", saved.getId().toString(), metric);
        return saved;
    }
}
