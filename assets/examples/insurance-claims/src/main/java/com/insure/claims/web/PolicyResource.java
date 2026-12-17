package com.insure.claims.web;

import com.insure.claims.domain.Policy;
import com.insure.claims.repository.PolicyRepository;
import jakarta.inject.Inject;
import jakarta.ws.rs.*;
import jakarta.ws.rs.core.MediaType;
import java.util.List;

@Path("/policies")
@Produces(MediaType.APPLICATION_JSON)
public class PolicyResource {
    @Inject
    private PolicyRepository policyRepository;

    @GET
    public List<Policy> list() {
        return policyRepository.findAll();
    }

    @GET
    @Path("/{id}")
    public Policy get(@PathParam("id") Long id) {
        return policyRepository.findById(id);
    }
}
