package com.cap.trading.service;

import com.cap.trading.domain.*;
import com.cap.trading.repository.*;
import org.springframework.kafka.core.KafkaTemplate;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import java.math.BigDecimal;
import java.time.Instant;

@Service
public class TradingService {
    private final TradeRepository tradeRepository;
    private final InstrumentRepository instrumentRepository;
    private final KafkaTemplate<String, Object> kafkaTemplate;

    public TradingService(TradeRepository tradeRepository, InstrumentRepository instrumentRepository,
                          KafkaTemplate<String, Object> kafkaTemplate) {
        this.tradeRepository = tradeRepository;
        this.instrumentRepository = instrumentRepository;
        this.kafkaTemplate = kafkaTemplate;
    }

    @Transactional
    public Trade book(Long instrumentId, String side, BigDecimal quantity, BigDecimal price) {
        Instrument instrument = instrumentRepository.findById(instrumentId).orElseThrow();
        Trade trade = new Trade();
        trade.setTradeRef("TRD-" + System.nanoTime());
        trade.setInstrument(instrument);
        trade.setSide(side);
        trade.setQuantity(quantity);
        trade.setPrice(price);
        trade.setExecutedAt(Instant.now());
        Trade saved = tradeRepository.save(trade);
        kafkaTemplate.send("trade.executed", saved.getTradeRef(), saved);
        return saved;
    }
}
