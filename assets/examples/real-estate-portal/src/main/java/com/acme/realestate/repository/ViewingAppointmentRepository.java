package com.acme.realestate.repository;

import com.acme.realestate.domain.ViewingAppointment;
import org.springframework.data.jpa.repository.JpaRepository;
import java.util.List;

public interface ViewingAppointmentRepository extends JpaRepository<ViewingAppointment, Long> {
    List<ViewingAppointment> findByAgentId(Long agentId);
}
