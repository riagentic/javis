package com.space.orbital.service;

import com.space.orbital.domain.*;
import com.space.orbital.repository.*;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import java.time.Instant;
import java.util.List;

@Service
public class MissionService {
    private final MissionRepository missionRepository;
    private final SpacecraftRepository spacecraftRepository;
    private final FlightControllerRepository controllerRepository;

    public MissionService(MissionRepository missionRepository, SpacecraftRepository spacecraftRepository,
                          FlightControllerRepository controllerRepository) {
        this.missionRepository = missionRepository;
        this.spacecraftRepository = spacecraftRepository;
        this.controllerRepository = controllerRepository;
    }

    public List<Mission> list() {
        return missionRepository.findAll();
    }

    public Mission get(Long id) {
        return missionRepository.findById(id).orElseThrow();
    }

    @Transactional
    public Mission launch(Long spacecraftId, Long controllerId, String objective) {
        Spacecraft spacecraft = spacecraftRepository.findById(spacecraftId).orElseThrow();
        FlightController controller = controllerRepository.findById(controllerId).orElseThrow();
        Mission mission = new Mission();
        mission.setMissionCode("MSN-" + System.currentTimeMillis());
        mission.setObjective(objective);
        mission.setStatus("ACTIVE");
        mission.setLaunchedAt(Instant.now());
        mission.setSpacecraft(spacecraft);
        mission.setController(controller);
        return missionRepository.save(mission);
    }
}
