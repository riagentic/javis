package com.insure.claims.web;

import com.insure.claims.domain.Claim;
import com.insure.claims.service.ClaimService;
import jakarta.inject.Inject;
import jakarta.ws.rs.*;
import jakarta.ws.rs.core.MediaType;
import java.util.List;

@Path("/claims")
@Produces(MediaType.APPLICATION_JSON)
@Consumes(MediaType.APPLICATION_JSON)
public class ClaimResource {
    @Inject
    private ClaimService claimService;

    @GET
    public List<Claim> list() {
        return claimService.list();
    }

    @GET
    @Path("/{id}")
    public Claim get(@PathParam("id") Long id) {
        return claimService.list().stream().filter(c -> c.getId().equals(id)).findFirst().orElseThrow();
    }
}
