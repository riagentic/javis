package com.space.orbital.repository;

import com.space.orbital.domain.Mission;
import org.springframework.data.jpa.repository.JpaRepository;
import java.util.List;
import java.util.Optional;

public interface MissionRepository extends JpaRepository<Mission, Long> {
    Optional<Mission> findByMissionCode(String missionCode);
    List<Mission> findByStatus(String status);
}
