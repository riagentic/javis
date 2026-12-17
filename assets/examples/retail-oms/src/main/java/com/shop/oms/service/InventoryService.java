package com.shop.oms.service;

import com.shop.oms.domain.Product;
import com.shop.oms.repository.ProductRepository;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;

@Service
public class InventoryService {
    private final ProductRepository productRepository;

    public InventoryService(ProductRepository productRepository) {
        this.productRepository = productRepository;
    }

    @Transactional
    public void reserve(String orderRef) {
        Product product = productRepository.findAll().stream().findFirst().orElseThrow();
        product.setStockQuantity(Math.max(0, product.getStockQuantity() - 1));
        productRepository.save(product);
    }
}
