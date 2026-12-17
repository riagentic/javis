package com.insure.claims.repository;

import com.insure.claims.domain.Policy;
import jakarta.ejb.Stateless;
import jakarta.persistence.EntityManager;
import jakarta.persistence.PersistenceContext;
import java.util.List;

@Stateless
public class PolicyRepository {
    @PersistenceContext(unitName = "claimsPU")
    private EntityManager em;

    public List<Policy> findAll() {
        return em.createQuery("select p from Policy p", Policy.class).getResultList();
    }

    public Policy findById(Long id) {
        return em.find(Policy.class, id);
    }
}
