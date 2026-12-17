package com.shop.oms.messaging;

import com.shop.oms.service.ShippingService;
import org.springframework.amqp.rabbit.annotation.RabbitListener;
import org.springframework.stereotype.Component;

@Component
public class ShippingListener {
    private final ShippingService shippingService;

    public ShippingListener(ShippingService shippingService) {
        this.shippingService = shippingService;
    }

    @RabbitListener(queues = "shipping.created")
    public void onShipmentRequested(String payload) {
        shippingService.ship(1L, "DHL");
    }
}
