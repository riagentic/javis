package com.acme.realestate.service;

import com.acme.realestate.domain.Property;
import com.acme.realestate.repository.PropertyRepository;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import java.util.List;

@Service
public class PropertyService {
    private final PropertyRepository propertyRepository;

    public PropertyService(PropertyRepository propertyRepository) {
        this.propertyRepository = propertyRepository;
    }

    public List<Property> list() {
        return propertyRepository.findAll();
    }

    public Property get(Long id) {
        return propertyRepository.findById(id).orElseThrow();
    }

    @Transactional
    public Property create(Property property) {
        return propertyRepository.save(property);
    }
}
