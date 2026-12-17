package com.acme.realestate.web;

import com.acme.realestate.domain.BuyerInquiry;
import com.acme.realestate.service.InquiryService;
import org.springframework.web.bind.annotation.*;
import java.util.List;

@RestController
@RequestMapping("/api/inquiries")
public class InquiryController {
    private final InquiryService inquiryService;

    public InquiryController(InquiryService inquiryService) {
        this.inquiryService = inquiryService;
    }

    @GetMapping
    public List<BuyerInquiry> list() {
        return inquiryService.list();
    }

    @PostMapping
    public BuyerInquiry create(@RequestParam Long listingId, @RequestParam Long buyerId,
                               @RequestParam String message) {
        return inquiryService.create(listingId, buyerId, message);
    }
}
