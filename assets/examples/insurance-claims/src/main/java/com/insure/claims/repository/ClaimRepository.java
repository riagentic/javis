package com.insure.claims.repository;

import com.insure.claims.domain.Claim;
import jakarta.ejb.Stateless;
import jakarta.persistence.EntityManager;
import jakarta.persistence.PersistenceContext;
import java.util.List;

@Stateless
public class ClaimRepository {
    @PersistenceContext(unitName = "claimsPU")
    private EntityManager em;

    public List<Claim> findAll() {
        return em.createQuery("select c from Claim c", Claim.class).getResultList();
    }

    public Claim findById(Long id) {
        return em.find(Claim.class, id);
    }

    public Claim save(Claim claim) {
        if (claim.getId() == null) {
            em.persist(claim);
            return claim;
        }
        return em.merge(claim);
    }
}
