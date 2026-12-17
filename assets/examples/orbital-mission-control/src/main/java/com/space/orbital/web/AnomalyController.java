package com.space.orbital.web;

import com.space.orbital.domain.Anomaly;
import com.space.orbital.service.AnomalyService;
import org.springframework.web.bind.annotation.*;
import java.util.List;

@RestController
@RequestMapping("/api/anomalies")
public class AnomalyController {
    private final AnomalyService anomalyService;

    public AnomalyController(AnomalyService anomalyService) {
        this.anomalyService = anomalyService;
    }

    @GetMapping
    public List<Anomaly> list() {
        return anomalyService.list();
    }

    @PostMapping("/{id}/escalate")
    public Anomaly escalate(@PathVariable Long id, @RequestParam String summary) {
        return anomalyService.escalate(id, summary);
    }
}
