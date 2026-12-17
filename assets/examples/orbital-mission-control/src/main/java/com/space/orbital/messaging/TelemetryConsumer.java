package com.space.orbital.messaging;

import com.space.orbital.service.TelemetryService;
import org.springframework.kafka.annotation.KafkaListener;
import org.springframework.stereotype.Component;

@Component
public class TelemetryConsumer {
    private final TelemetryService telemetryService;

    public TelemetryConsumer(TelemetryService telemetryService) {
        this.telemetryService = telemetryService;
    }

    @KafkaListener(topics = "telemetry.incoming")
    public void onTelemetry(String payload) {
        telemetryService.ingest(1L, "uplink.signal", 42.0, "dB");
    }
}
