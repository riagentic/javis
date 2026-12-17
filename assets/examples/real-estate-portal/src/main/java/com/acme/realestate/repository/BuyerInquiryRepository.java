package com.acme.realestate.repository;

import com.acme.realestate.domain.BuyerInquiry;
import org.springframework.data.jpa.repository.JpaRepository;
import java.util.List;

public interface BuyerInquiryRepository extends JpaRepository<BuyerInquiry, Long> {
    List<BuyerInquiry> findByListingIdOrderByCreatedAtDesc(Long listingId);
}
