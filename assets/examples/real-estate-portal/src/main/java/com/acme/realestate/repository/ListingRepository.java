package com.acme.realestate.repository;

import com.acme.realestate.domain.Listing;
import org.springframework.data.jpa.repository.JpaRepository;
import java.util.List;
import java.util.Optional;

public interface ListingRepository extends JpaRepository<Listing, Long> {
    Optional<Listing> findByListingRef(String listingRef);
    List<Listing> findByStatus(String status);
}
