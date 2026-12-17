package com.acme.eshop.web;

import com.acme.eshop.domain.Customer;
import com.acme.eshop.service.CustomerService;
import jakarta.inject.Inject;
import jakarta.ws.rs.*;
import jakarta.ws.rs.core.MediaType;
import java.util.List;

@Path("/customers")
@Produces(MediaType.APPLICATION_JSON)
@Consumes(MediaType.APPLICATION_JSON)
public class CustomerResource {
    @Inject
    private CustomerService customerService;

    @GET
    public List<Customer> list() {
        return customerService.list();
    }

    @GET
    @Path("/{id}")
    public Customer get(@PathParam("id") Long id) {
        return customerService.get(id);
    }

    @POST
    public Customer register(Customer customer) {
        return customerService.register(customer);
    }
}
