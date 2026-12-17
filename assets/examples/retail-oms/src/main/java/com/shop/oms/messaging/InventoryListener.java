package com.shop.oms.messaging;

import com.shop.oms.service.InventoryService;
import org.springframework.amqp.rabbit.annotation.RabbitListener;
import org.springframework.stereotype.Component;

@Component
public class InventoryListener {
    private final InventoryService inventoryService;

    public InventoryListener(InventoryService inventoryService) {
        this.inventoryService = inventoryService;
    }

    @RabbitListener(queues = "inventory.reserve")
    public void onOrderCreated(String orderRef) {
        inventoryService.reserve(orderRef);
    }
}
