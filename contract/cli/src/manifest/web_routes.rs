/// Keep the route restrictions identical for checking and publication.
pub fn reserved_literals_refusal(plan: &exact_plan::Plan) -> Option<&'static str> {
    let refused = !plan.route_params.is_empty()
        || !plan.redirects.is_empty()
        || plan
            .routes
            .iter()
            .any(|r| plan.str(r.pages) == exact_plan::STATIC_PAGES);
    refused.then_some(
        "web_routes.reserved_literals requires routes without typed parameters, redirects or static pages",
    )
}
