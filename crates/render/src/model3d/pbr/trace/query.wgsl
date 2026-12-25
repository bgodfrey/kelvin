enable wgpu_ray_query;
@group(0) @binding(1) var scene: acceleration_structure;

fn intersect(o: vec3f, d: vec3f, distance: f32, shadow: bool) -> Hit {
    var hit = ground(o, d, distance);
    var query: ray_query;
    rayQueryInitialize(&query, scene, RayDesc(select(0u, 4u, shadow), 255u, 0.000001, hit.t, o, d));
    while rayQueryProceed(&query) {
        let candidate = rayQueryGetCandidateIntersection(&query);
        let obj = objects[candidate.instance_custom_data];
        let tri = triangles[obj.first + candidate.primitive_index];
        if visible(tri, obj.opacity, shadow) {
            rayQueryConfirmIntersection(&query);
        }
    }
    let best = rayQueryGetCommittedIntersection(&query);
    if best.kind != 0u {
        let id = best.instance_custom_data;
        hit = Hit(best.t, objects[id].first + best.primitive_index, id, best.barycentrics);
    }
    return hit;
}
