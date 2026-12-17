package com.acme.eshop.web;

import com.acme.eshop.domain.Product;
import com.acme.eshop.service.ProductService;
import jakarta.inject.Inject;
import jakarta.ws.rs.*;
import jakarta.ws.rs.core.MediaType;
import java.util.List;

@Path("/products")
@Produces(MediaType.APPLICATION_JSON)
@Consumes(MediaType.APPLICATION_JSON)
public class ProductResource {
    @Inject
    private ProductService productService;

    @GET
    public List<Product> list() {
        return productService.list();
    }

    @GET
    @Path("/{id}")
    public Product get(@PathParam("id") Long id) {
        return productService.get(id);
    }

    @POST
    public Product create(Product product) {
        return productService.create(product);
    }
}
