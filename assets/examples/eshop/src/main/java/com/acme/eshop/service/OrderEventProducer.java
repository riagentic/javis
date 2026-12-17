package com.acme.eshop.service;

import jakarta.ejb.Stateless;
import jakarta.inject.Inject;
import jakarta.jms.JMSContext;
import jakarta.jms.Queue;

@Stateless
public class OrderEventProducer {
    @Inject
    private JMSContext context;

    @jakarta.annotation.Resource(lookup = "java:/jms/queue/orders")
    private Queue ordersQueue;

    public void orderPlaced(Long orderId) {
        context.createProducer().send(ordersQueue, "ORDER_PLACED:" + orderId);
    }
}
