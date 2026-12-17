package com.shop.oms.web;

import com.shop.oms.domain.Order;
import com.shop.oms.domain.OrderItem;
import com.shop.oms.repository.OrderRepository;
import com.shop.oms.service.OrderService;
import com.shop.oms.service.ShippingService;
import org.springframework.web.bind.annotation.*;
import java.util.List;

@RestController
@RequestMapping("/api/orders")
public class OrderController {
    private final OrderRepository orderRepository;
    private final OrderService orderService;
    private final ShippingService shippingService;

    public OrderController(OrderRepository orderRepository, OrderService orderService,
                            ShippingService shippingService) {
        this.orderRepository = orderRepository;
        this.orderService = orderService;
        this.shippingService = shippingService;
    }

    @GetMapping
    public List<Order> list() {
        return orderRepository.findAll();
    }

    @GetMapping("/{id}")
    public Order get(@PathVariable Long id) {
        return orderRepository.findById(id).orElseThrow();
    }

    @PostMapping
    public Order place(@RequestParam Long customerId, @RequestBody List<OrderItem> items) {
        return orderService.place(customerId, items);
    }

    @PostMapping("/{id}/ship")
    public void ship(@PathVariable Long id, @RequestParam String carrier) {
        shippingService.ship(id, carrier);
    }
}
