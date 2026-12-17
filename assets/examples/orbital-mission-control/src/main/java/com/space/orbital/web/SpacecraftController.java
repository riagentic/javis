package com.space.orbital.web;

import com.space.orbital.domain.Spacecraft;
import com.space.orbital.service.SpacecraftService;
import org.springframework.web.bind.annotation.*;
import java.util.List;

@RestController
@RequestMapping("/api/spacecraft")
public class SpacecraftController {
    private final SpacecraftService spacecraftService;

    public SpacecraftController(SpacecraftService spacecraftService) {
        this.spacecraftService = spacecraftService;
    }

    @GetMapping
    public List<Spacecraft> list() {
        return spacecraftService.list();
    }

    @GetMapping("/{id}")
    public Spacecraft get(@PathVariable Long id) {
        return spacecraftService.get(id);
    }

    @PostMapping
    public Spacecraft register(@RequestBody Spacecraft spacecraft) {
        return spacecraftService.register(spacecraft);
    }
}
