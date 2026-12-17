package com.space.orbital.repository;

import com.space.orbital.domain.FlightController;
import org.springframework.data.jpa.repository.JpaRepository;
import java.util.Optional;

public interface FlightControllerRepository extends JpaRepository<FlightController, Long> {
    Optional<FlightController> findByCallsign(String callsign);
}
