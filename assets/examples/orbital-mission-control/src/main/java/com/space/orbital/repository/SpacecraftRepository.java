package com.space.orbital.repository;

import com.space.orbital.domain.Spacecraft;
import org.springframework.data.jpa.repository.JpaRepository;
import java.util.List;

public interface SpacecraftRepository extends JpaRepository<Spacecraft, Long> {
    List<Spacecraft> findByStatus(String status);
}
