package com.acme.realestate.web;

import com.acme.realestate.domain.ViewingAppointment;
import com.acme.realestate.service.ViewingService;
import org.springframework.web.bind.annotation.*;
import java.time.Instant;
import java.util.List;

@RestController
@RequestMapping("/api/viewings")
public class ViewingController {
    private final ViewingService viewingService;

    public ViewingController(ViewingService viewingService) {
        this.viewingService = viewingService;
    }

    @GetMapping
    public List<ViewingAppointment> list() {
        return viewingService.list();
    }

    @PostMapping
    public ViewingAppointment schedule(@RequestParam Long listingId, @RequestParam Long buyerId,
                                       @RequestParam Long agentId, @RequestParam Instant scheduledAt) {
        return viewingService.schedule(listingId, buyerId, agentId, scheduledAt);
    }

    @PostMapping("/{id}/confirm")
    public ViewingAppointment confirm(@PathVariable Long id) {
        return viewingService.confirm(id);
    }
}
