package com.space.orbital.web;

import com.space.orbital.domain.TelemetryReading;
import com.space.orbital.service.TelemetryService;
import org.springframework.web.bind.annotation.*;
import java.util.List;

@RestController
@RequestMapping("/api/telemetry")
public class TelemetryController {
    private final TelemetryService telemetryService;

    public TelemetryController(TelemetryService telemetryService) {
        this.telemetryService = telemetryService;
    }

    @GetMapping
    public List<TelemetryReading> list(@RequestParam Long missionId) {
        return telemetryService.listByMission(missionId);
    }

    @PostMapping
    public TelemetryReading ingest(@RequestParam Long missionId, @RequestParam String metric,
                                   @RequestParam double value, @RequestParam String unit) {
        return telemetryService.ingest(missionId, metric, value, unit);
    }
}
