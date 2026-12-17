package com.acme.realestate.messaging;

import com.acme.realestate.service.ViewingService;
import org.springframework.kafka.annotation.KafkaListener;
import org.springframework.stereotype.Component;
import java.time.Instant;

@Component
public class ViewingEventConsumer {
    private final ViewingService viewingService;

    public ViewingEventConsumer(ViewingService viewingService) {
        this.viewingService = viewingService;
    }

    @KafkaListener(topics = "viewings.requested")
    public void onViewingRequested(String payload) {
        viewingService.schedule(1L, 1L, 1L, Instant.now());
    }
}
