use super::*;

pub(super) fn inspect<const SELECT: u32>(
    p: &Plan,
    links: &Links,
    site: &mut impl FnMut(AdmissionSite, &str),
    record: &mut impl FnMut(&str, usize),
) {
    if links.fetches.is_none() && !p.fetches.is_empty() {
        record("fetches.unlinked", 1);
    }
    for fetch in &p.fetches {
        let source = p.sources.get(fetch.source.0 as usize);
        if source.map(|s| s.params.len) != Some(fetch.params.len) {
            record("fetches.signature", 1);
        }
    }
    let mut oversized = 0;
    let viewport = links.data.and_then(|data| data.viewport);
    let terminal_surface = links.data.and_then(|data| data.terminal_surface);
    let host_facts = links.data.and_then(|data| data.host_facts);
    // A reply must fit the declared resource type. Until it arrives, the
    // engine must be able to construct a stand-in of that type.
    for (index, r) in p.resources.iter().enumerate() {
        let res_id = exact_plan::ResourcesId(index as u32);
        let mut missing_resource = |key: &str| {
            site(AdmissionSite::Resource(res_id), key);
            record(key, 1);
        };
        let signature = p.sources.iter().find(|s| s.name == r.source);
        if r.each.len != 0 && !links.data.is_some_and(|link| link.members) {
            missing_resource("resources.members-unlinked");
        }
        let src = p.str(r.source);
        let page = SELECT & PAGINATED != 0 && p.pagination(res_id).is_some();
        if page && p.fetch_named(src).is_some() && links.fetches.is_some_and(|f| f.page.is_none()) {
            missing_resource("fetches.page-unlinked");
        }
        // A page or a family member settles one element of the aggregate.
        let answer = (r.each.len == 0 && !page)
            .then_some(r.ty)
            .or(p.type_(r.ty).elem);
        let sampled_viewport = viewport.is_some() && src == "exactViewport";
        let sampled_surface = terminal_surface.is_some() && src == "exactSurface";
        let sampled_host = !sampled_surface
            && host_facts.is_some()
            && exact_core_data::host_facts::is_host_resource(src);
        let geometry = matches!(src, "exactGeometry" | "exactNativeChain");
        if geometry && state::geometry::checked(p, r, links.data.and_then(|d| d.geometry)).is_none()
        {
            missing_resource("resources.geometry-fields");
        }
        let sampled = geometry || sampled_viewport || sampled_surface || sampled_host;
        if sampled_viewport
            && (r.args.len != 0
                || r.each.len != 0
                || viewport.is_none_or(|f| f(p, r.ty, &Default::default()).is_none()))
        {
            missing_resource("resources.viewport-fields");
        }
        if sampled_surface && !terminal::surface_fields_ok(p, r, terminal_surface) {
            missing_resource("resources.terminal-surface-fields");
        }
        if sampled_host && host_facts.is_none_or(|f| f(p, r, &Default::default()).is_none()) {
            missing_resource("resources.host-fact-fields");
        }
        if signature.is_some_and(|s| {
            (!sampled && !answer.is_some_and(|a| exact_core_data::same_type(p, s.ty, a)))
                || s.params.len != r.args.len
        }) {
            missing_resource("resources.signature");
        }
        oversized += usize::from(!exact_core_data::stand_in_fits(p, r.ty));
    }
    for m in &p.mutations {
        oversized += usize::from(!exact_core_data::stand_in_fits(p, m.ty));
    }
    record("resources.stand-in", oversized);
}
