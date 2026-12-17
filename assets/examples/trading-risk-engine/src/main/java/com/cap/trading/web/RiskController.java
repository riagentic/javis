package com.cap.trading.web;

import com.cap.trading.domain.RiskMetric;
import com.cap.trading.service.RiskService;
import org.springframework.web.bind.annotation.*;
import java.math.BigDecimal;
import java.util.List;

@RestController
@RequestMapping("/api/risk")
public class RiskController {
    private final RiskService riskService;

    public RiskController(RiskService riskService) {
        this.riskService = riskService;
    }

    @GetMapping("/positions/{id}/metrics")
    public List<RiskMetric> metrics(@PathVariable Long id) {
        return riskService.metrics(id);
    }

    @PostMapping("/positions/{id}/revalue")
    public void revalue(@PathVariable Long id, @RequestParam BigDecimal price) {
        riskService.revalue(id, price);
    }
}
