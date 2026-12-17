package com.space.orbital.web;

import com.space.orbital.domain.Mission;
import com.space.orbital.service.MissionService;
import org.springframework.web.bind.annotation.*;
import java.util.List;

@RestController
@RequestMapping("/api/missions")
public class MissionController {
    private final MissionService missionService;

    public MissionController(MissionService missionService) {
        this.missionService = missionService;
    }

    @GetMapping
    public List<Mission> list() {
        return missionService.list();
    }

    @GetMapping("/{id}")
    public Mission get(@PathVariable Long id) {
        return missionService.get(id);
    }

    @PostMapping
    public Mission launch(@RequestParam Long spacecraftId, @RequestParam Long controllerId,
                          @RequestParam String objective) {
        return missionService.launch(spacecraftId, controllerId, objective);
    }
}
