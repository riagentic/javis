package com.bank.ledger.web;

import com.bank.ledger.service.TransferService;
import org.springframework.web.bind.annotation.*;
import java.math.BigDecimal;

@RestController
@RequestMapping("/api/transfers")
public class TransferController {
    private final TransferService transferService;

    public TransferController(TransferService transferService) {
        this.transferService = transferService;
    }

    @PostMapping
    public String transfer(@RequestParam String from, @RequestParam String to,
                           @RequestParam BigDecimal amount, @RequestParam String reference) {
        return transferService.transfer(from, to, amount, reference);
    }
}
