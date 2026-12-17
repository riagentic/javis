package com.fin.payments.web;

import com.fin.payments.domain.Payment;
import com.fin.payments.repository.PaymentRepository;
import com.fin.payments.service.PaymentService;
import org.springframework.web.bind.annotation.*;
import java.math.BigDecimal;
import java.util.List;

@RestController
@RequestMapping("/api/payments")
public class PaymentController {
    private final PaymentRepository paymentRepository;
    private final PaymentService paymentService;

    public PaymentController(PaymentRepository paymentRepository, PaymentService paymentService) {
        this.paymentRepository = paymentRepository;
        this.paymentService = paymentService;
    }

    @GetMapping
    public List<Payment> list() {
        return paymentRepository.findAll();
    }

    @GetMapping("/{id}")
    public Payment get(@PathVariable Long id) {
        return paymentRepository.findById(id).orElseThrow();
    }

    @PostMapping
    public Payment initiate(@RequestParam Long beneficiaryId, @RequestParam BigDecimal amount,
                            @RequestParam String currency, @RequestParam String remittanceInfo) {
        return paymentService.initiate(beneficiaryId, amount, currency, remittanceInfo);
    }

    @PostMapping("/{id}/cancel")
    public Payment cancel(@PathVariable Long id) {
        return paymentService.cancel(id);
    }
}
