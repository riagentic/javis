package com.fin.payments.repository;

import com.fin.payments.domain.PaymentBatch;
import org.springframework.data.jpa.repository.JpaRepository;

public interface PaymentBatchRepository extends JpaRepository<PaymentBatch, Long> {
    PaymentBatch findByBatchRef(String batchRef);
}
