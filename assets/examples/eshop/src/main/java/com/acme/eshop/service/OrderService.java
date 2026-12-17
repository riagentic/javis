package com.acme.eshop.service;

import com.acme.eshop.domain.*;
import com.acme.eshop.repository.*;
import jakarta.ejb.Stateless;
import jakarta.inject.Inject;
import jakarta.transaction.Transactional;
import java.math.BigDecimal;
import java.time.Instant;
import java.util.List;

@Stateless
public class OrderService {
    @Inject
    private OrderRepository orderRepository;

    @Inject
    private CustomerRepository customerRepository;

    @Inject
    private ProductRepository productRepository;

    @Inject
    private OrderEventProducer orderEventProducer;

    public List<Order> list() {
        return orderRepository.findAll();
    }

    public Order get(Long id) {
        return orderRepository.findById(id);
    }

    @Transactional
    public Order placeOrder(Long customerId, Long productId, int quantity) {
        Customer customer = customerRepository.findById(customerId);
        Product product = productRepository.findById(productId);
        Order order = new Order();
        order.setOrderNumber("ORD-" + System.currentTimeMillis());
        order.setStatus("PLACED");
        order.setCreatedAt(Instant.now());
        order.setCustomer(customer);
        OrderItem item = new OrderItem();
        item.setOrder(order);
        item.setProduct(product);
        item.setQuantity(quantity);
        item.setUnitPrice(product.getPrice());
        order.getItems().add(item);
        order.setTotalAmount(product.getPrice().multiply(BigDecimal.valueOf(quantity)));
        Order saved = orderRepository.save(order);
        orderEventProducer.orderPlaced(saved.getId());
        return saved;
    }
}
