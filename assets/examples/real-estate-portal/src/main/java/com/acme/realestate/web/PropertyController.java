package com.acme.realestate.web;

import com.acme.realestate.domain.Property;
import com.acme.realestate.service.PropertyService;
import org.springframework.web.bind.annotation.*;
import java.util.List;

@RestController
@RequestMapping("/api/properties")
public class PropertyController {
    private final PropertyService propertyService;

    public PropertyController(PropertyService propertyService) {
        this.propertyService = propertyService;
    }

    @GetMapping
    public List<Property> list() {
        return propertyService.list();
    }

    @GetMapping("/{id}")
    public Property get(@PathVariable Long id) {
        return propertyService.get(id);
    }

    @PostMapping
    public Property create(@RequestBody Property property) {
        return propertyService.create(property);
    }
}
