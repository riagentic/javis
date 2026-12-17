package com.cap.trading.web;

import com.cap.trading.domain.*;
import com.cap.trading.repository.*;
import com.cap.trading.service.TradingService;
import org.springframework.web.bind.annotation.*;
import java.math.BigDecimal;
import java.util.List;

@RestController
@RequestMapping("/api")
public class TradingController {
    private final PortfolioRepository portfolioRepository;
    private final PositionRepository positionRepository;
    private final TradingService tradingService;

    public TradingController(PortfolioRepository portfolioRepository, PositionRepository positionRepository,
                             TradingService tradingService) {
        this.portfolioRepository = portfolioRepository;
        this.positionRepository = positionRepository;
        this.tradingService = tradingService;
    }

    @GetMapping("/portfolios")
    public List<Portfolio> portfolios() {
        return portfolioRepository.findAll();
    }

    @GetMapping("/portfolios/{id}/positions")
    public List<Position> positions(@PathVariable Long id) {
        return positionRepository.findByPortfolioId(id);
    }

    @PostMapping("/trades")
    public Trade book(@RequestParam Long instrumentId, @RequestParam String side,
                      @RequestParam BigDecimal quantity, @RequestParam BigDecimal price) {
        return tradingService.book(instrumentId, side, quantity, price);
    }
}
