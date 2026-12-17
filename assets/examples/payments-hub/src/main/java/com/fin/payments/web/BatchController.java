package com.fin.payments.web;

import com.fin.payments.domain.PaymentBatch;
import com.fin.payments.repository.PaymentBatchRepository;
import org.springframework.web.bind.annotation.*;
import java.util.List;

@RestController
@RequestMapping("/api/batches")
public class BatchController {
    private final PaymentBatchRepository batchRepository;

    public BatchController(PaymentBatchRepository batchRepository) {
        this.batchRepository = batchRepository;
    }

    @GetMapping
    public List<PaymentBatch> list() {
        return batchRepository.findAll();
    }

    @GetMapping("/{id}")
    public PaymentBatch get(@PathVariable Long id) {
        return batchRepository.findById(id).orElseThrow();
    }
}
