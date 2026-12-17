package com.acme.eshop.repository;

import com.acme.eshop.domain.OrderItem;
import jakarta.ejb.Stateless;
import jakarta.persistence.EntityManager;
import jakarta.persistence.PersistenceContext;
import java.util.List;

@Stateless
public class OrderItemRepository {
    @PersistenceContext(unitName = "eshopPU")
    private EntityManager em;

    public List<OrderItem> findAll() {
        return em.createQuery("select i from OrderItem i", OrderItem.class).getResultList();
    }

    public OrderItem findById(Long id) {
        return em.find(OrderItem.class, id);
    }

    public OrderItem save(OrderItem entity) {
        if (entity.getId() == null) {
            em.persist(entity);
            return entity;
        }
        return em.merge(entity);
    }
}
