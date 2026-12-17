package com.acme.eshop.web;

import com.acme.eshop.domain.Order;
import com.acme.eshop.service.OrderService;
import jakarta.inject.Inject;
import jakarta.ws.rs.*;
import jakarta.ws.rs.core.MediaType;
import java.util.List;

@Path("/orders")
@Produces(MediaType.APPLICATION_JSON)
@Consumes(MediaType.APPLICATION_JSON)
public class OrderResource {
    @Inject
    private OrderService orderService;

    @GET
    public List<Order> list() {
        return orderService.list();
    }

    @GET
    @Path("/{id}")
    public Order get(@PathParam("id") Long id) {
        return orderService.get(id);
    }

    @POST
    public Order place(@QueryParam("customerId") Long customerId,
                       @QueryParam("productId") Long productId,
                       @QueryParam("quantity") int quantity) {
        return orderService.placeOrder(customerId, productId, quantity);
    }
}
