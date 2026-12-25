// Звёздное небо. Перенос на WESL из O3DE (Gems/Stars), лицензия MIT:
// Copyright (c) Contributors to the Open 3D Engine Project.
import bevy_pbr::render::mesh_functions::get_world_from_local;
import bevy_pbr::render::mesh_view_bindings::{globals, view};

struct Stars { exposure: f32, twinkle: f32, radius: f32, fade: f32 }
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> stars: Stars;

struct In {
    @builtin(instance_index) instance: u32,
    @location(0) position: vec3<f32>,
    @location(2) corner: vec2<f32>,
    @location(5) color: vec4<f32>,
}
struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) corner: vec2<f32>,
}

fn flicker(p: vec3<f32>) -> f32 {
    var table = array<vec2<f32>, 8>(
        vec2(0.897907815, -0.347608525), vec2(0.550299290, 0.273586675), vec2(0.823885965, 0.098853070), vec2(0.922739035, -0.122108860),
        vec2(0.800630175, -0.088956800), vec2(0.711673375, 0.158864420), vec2(0.870537795, 0.085484560), vec2(0.956022355, -0.058114540));
    let hash = fract(p.xy * 256.0);
    let index = fract(hash.x + (hash.y + 1.0) * stars.twinkle * globals.time) * 8.0;
    let i = min(u32(index), 7u);
    return table[i].x + fract(index) * table[i].y;
}

// Размер в долях экрана: на маленьком окне звёзды мельче, а не крупнее.
fn size() -> f32 { return stars.radius * min(1.0, min(view.viewport.z / 1280.0, view.viewport.w / 720.0)); }

@vertex
fn vertex(v: In) -> Out {
    var o: Out;
    let turn = get_world_from_local(v.instance);
    // Ноль в последнем числе уносит звезду в бесконечность: от движения камеры она не сдвигается.
    let p = normalize((turn * vec4(v.position, 0.0)).xyz);
    o.position = view.clip_from_world * vec4(p, 0.0);
    // Глубина обратная, ноль это самая дальняя граница.
    o.position.z = 0.0;
    // Видимая звёздная величина: от 6.5 (едва видно глазом) до -1.44 (Сириус). Шкала логарифмическая.
    let magnitude = 6.5 + v.color.a * (-1.44 - 6.5);
    let bright = flicker(v.position) * pow(5.0, (-magnitude - 1.44) / 2.5);
    o.color = vec4(bright * v.color.rgb, bright);
    o.position += vec4((v.corner * 2.0 - 1.0) * size() / view.viewport.zw * o.position.w, 0.0, 0.0);
    o.corner = v.corner;
    return o;
}

@fragment
fn fragment(v: Out) -> @location(0) vec4<f32> {
    let d = 3.5 * (v.corner - 0.5);
    let k = exp(-dot(d, d));
    let light = exp2(stars.exposure) * min(1.0, size()) * stars.fade;
    let color = light * (v.color.rgb * k + 5.0 * v.color.a * pow(k, 10.0));
    return vec4(color * k, 0.0);
}
