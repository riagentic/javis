package com.fin.payments.repository;

import com.fin.payments.domain.PaymentEvent;
import org.springframework.data.jpa.repository.JpaRepository;
import java.util.List;

public interface PaymentEventRepository extends JpaRepository<PaymentEvent, Long> {
    List<PaymentEvent> findByPaymentIdOrderByOccurredAtDesc(Long paymentId);
}
