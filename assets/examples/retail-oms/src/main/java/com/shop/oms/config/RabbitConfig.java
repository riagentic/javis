package com.shop.oms.config;

import org.springframework.amqp.core.*;
import org.springframework.context.annotation.Bean;
import org.springframework.context.annotation.Configuration;

@Configuration
public class RabbitConfig {
    @Bean
    public TopicExchange orderExchange() {
        return new TopicExchange("order.exchange", true, false);
    }

    @Bean
    public Queue inventoryQueue() {
        return new Queue("inventory.reserve", true);
    }

    @Bean
    public Queue shippingQueue() {
        return new Queue("shipping.created", true);
    }

    @Bean
    public Binding inventoryBinding(Queue inventoryQueue, TopicExchange orderExchange) {
        return BindingBuilder.bind(inventoryQueue).to(orderExchange).with("order.created");
    }

    @Bean
    public Binding shippingBinding(Queue shippingQueue, TopicExchange orderExchange) {
        return BindingBuilder.bind(shippingQueue).to(orderExchange).with("order.shipped");
    }
}
