package com.space.orbital.service;

import com.space.orbital.domain.Spacecraft;
import com.space.orbital.repository.SpacecraftRepository;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import java.util.List;

@Service
public class SpacecraftService {
    private final SpacecraftRepository spacecraftRepository;

    public SpacecraftService(SpacecraftRepository spacecraftRepository) {
        this.spacecraftRepository = spacecraftRepository;
    }

    public List<Spacecraft> list() {
        return spacecraftRepository.findAll();
    }

    public Spacecraft get(Long id) {
        return spacecraftRepository.findById(id).orElseThrow();
    }

    @Transactional
    public Spacecraft register(Spacecraft spacecraft) {
        return spacecraftRepository.save(spacecraft);
    }
}
