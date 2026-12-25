import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::globals;

struct Params { p: array<vec4<f32>, 16> }
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: Params;

// Числа приходят из полей «Параметры шейдера» по порядку: params.p[0], params.p[1]…
@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let wave = 0.5 + 0.5 * sin(in.world_position.xyz * 3.0 + globals.time);
    return vec4<f32>(wave, 1.0);
}
