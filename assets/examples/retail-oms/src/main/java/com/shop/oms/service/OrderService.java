package com.shop.oms.service;

import com.shop.oms.domain.*;
import com.shop.oms.repository.*;
import org.springframework.amqp.rabbit.core.RabbitTemplate;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import java.math.BigDecimal;
import java.time.Instant;
import java.util.List;

@Service
public class OrderService {
    private final OrderRepository orderRepository;
    private final CustomerRepository customerRepository;
    private final ProductRepository productRepository;
    private final RabbitTemplate rabbitTemplate;

    public OrderService(OrderRepository orderRepository, CustomerRepository customerRepository,
                        ProductRepository productRepository, RabbitTemplate rabbitTemplate) {
        this.orderRepository = orderRepository;
        this.customerRepository = customerRepository;
        this.productRepository = productRepository;
        this.rabbitTemplate = rabbitTemplate;
    }

    @Transactional
    public Order place(Long customerId, List<OrderItem> lines) {
        Customer customer = customerRepository.findById(customerId).orElseThrow();
        Order order = new Order();
        order.setCustomer(customer);
        order.setOrderRef("ORD-" + System.currentTimeMillis());
        order.setStatus("PLACED");
        order.setPlacedAt(Instant.now());
        BigDecimal total = BigDecimal.ZERO;
        for (OrderItem item : lines) {
            Product product = productRepository.findById(item.getProduct().getId()).orElseThrow();
            item.setOrder(order);
            item.setProduct(product);
            total = total.add(item.getUnitPrice().multiply(BigDecimal.valueOf(item.getQuantity())));
        }
        order.setItems(lines);
        order.setTotalAmount(total);
        Order saved = orderRepository.save(order);
        rabbitTemplate.convertAndSend("order.exchange", "order.created", saved.getOrderRef());
        return saved;
    }
}
