package com.space.orbital.repository;

import com.space.orbital.domain.TelemetryReading;
import org.springframework.data.jpa.repository.JpaRepository;
import java.util.List;

public interface TelemetryReadingRepository extends JpaRepository<TelemetryReading, Long> {
    List<TelemetryReading> findByMissionIdOrderByRecordedAtDesc(Long missionId);
}
