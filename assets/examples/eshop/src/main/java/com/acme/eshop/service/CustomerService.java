package com.acme.eshop.service;

import com.acme.eshop.domain.Customer;
import com.acme.eshop.repository.CustomerRepository;
import jakarta.ejb.Stateless;
import jakarta.inject.Inject;
import jakarta.transaction.Transactional;
import java.time.Instant;
import java.util.List;

@Stateless
public class CustomerService {
    @Inject
    private CustomerRepository customerRepository;

    public List<Customer> list() {
        return customerRepository.findAll();
    }

    public Customer get(Long id) {
        return customerRepository.findById(id);
    }

    @Transactional
    public Customer register(Customer customer) {
        customer.setCreatedAt(Instant.now());
        return customerRepository.save(customer);
    }
}
