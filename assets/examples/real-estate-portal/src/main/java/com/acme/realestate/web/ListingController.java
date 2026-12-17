package com.acme.realestate.web;

import com.acme.realestate.domain.Listing;
import com.acme.realestate.service.ListingService;
import org.springframework.web.bind.annotation.*;
import java.math.BigDecimal;
import java.util.List;

@RestController
@RequestMapping("/api/listings")
public class ListingController {
    private final ListingService listingService;

    public ListingController(ListingService listingService) {
        this.listingService = listingService;
    }

    @GetMapping
    public List<Listing> list() {
        return listingService.list();
    }

    @GetMapping("/{id}")
    public Listing get(@PathVariable Long id) {
        return listingService.get(id);
    }

    @PostMapping
    public Listing create(@RequestParam Long propertyId, @RequestParam Long agentId,
                          @RequestParam BigDecimal listPrice) {
        return listingService.create(propertyId, agentId, listPrice);
    }

    @PostMapping("/{id}/publish")
    public Listing publish(@PathVariable Long id) {
        return listingService.publish(id);
    }
}
