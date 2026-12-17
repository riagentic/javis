package com.acme.eshop.service;

import com.acme.eshop.domain.Category;
import com.acme.eshop.domain.Product;
import com.acme.eshop.repository.CategoryRepository;
import com.acme.eshop.repository.ProductRepository;
import jakarta.ejb.Stateless;
import jakarta.inject.Inject;
import jakarta.transaction.Transactional;
import java.util.List;

@Stateless
public class ProductService {
    @Inject
    private ProductRepository productRepository;

    @Inject
    private CategoryRepository categoryRepository;

    public List<Product> list() {
        return productRepository.findAll();
    }

    public Product get(Long id) {
        return productRepository.findById(id);
    }

    @Transactional
    public Product create(Product product) {
        Category category = categoryRepository.findById(product.getCategory().getId());
        product.setCategory(category);
        return productRepository.save(product);
    }
}
