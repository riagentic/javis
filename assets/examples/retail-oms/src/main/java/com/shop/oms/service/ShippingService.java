package com.shop.oms.service;

import com.shop.oms.domain.Order;
import com.shop.oms.domain.Shipment;
import com.shop.oms.repository.OrderRepository;
import com.shop.oms.repository.ShipmentRepository;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import java.time.Instant;

@Service
public class ShippingService {
    private final ShipmentRepository shipmentRepository;
    private final OrderRepository orderRepository;

    public ShippingService(ShipmentRepository shipmentRepository, OrderRepository orderRepository) {
        this.shipmentRepository = shipmentRepository;
        this.orderRepository = orderRepository;
    }

    @Transactional
    public Shipment ship(Long orderId, String carrier) {
        Order order = orderRepository.findById(orderId).orElseThrow();
        Shipment shipment = new Shipment();
        shipment.setOrder(order);
        shipment.setCarrier(carrier);
        shipment.setTrackingNumber("TRK" + System.nanoTime());
        shipment.setShippedAt(Instant.now());
        order.setStatus("SHIPPED");
        orderRepository.save(order);
        return shipmentRepository.save(shipment);
    }
}
