package com.cap.trading.repository;

import com.cap.trading.domain.Trade;
import org.springframework.data.jpa.repository.JpaRepository;

public interface TradeRepository extends JpaRepository<Trade, Long> {
    Trade findByTradeRef(String tradeRef);
}
