struct Point { position: vec3<f32>, normal: vec3<f32>, view: vec3<f32>, uv: vec2<f32>, time: f32 }
struct Surface { color: vec3<f32>, metallic: f32, roughness: f32, glow: vec3<f32>, alpha: f32, normal: vec3<f32> }

// Перемешивание целых: одинаковый результат на всех видеокартах, без sin.
fn forge_hash(p: vec3<i32>) -> vec3<f32> {
    var v = vec3<u32>(p) * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v = v ^ (v >> vec3<u32>(16u));
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return vec3<f32>(v & vec3<u32>(0xffffffu)) / 16777215.0;
}
// Шум по кубической сетке, от 0 до 1.
fn forge_noise(p: vec3<f32>) -> f32 {
    let i = vec3<i32>(floor(p));
    let f = fract(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let a = mix(forge_hash(i).x, forge_hash(i + vec3<i32>(1, 0, 0)).x, u.x);
    let b = mix(forge_hash(i + vec3<i32>(0, 1, 0)).x, forge_hash(i + vec3<i32>(1, 1, 0)).x, u.x);
    let c = mix(forge_hash(i + vec3<i32>(0, 0, 1)).x, forge_hash(i + vec3<i32>(1, 0, 1)).x, u.x);
    let d = mix(forge_hash(i + vec3<i32>(0, 1, 1)).x, forge_hash(i + vec3<i32>(1, 1, 1)).x, u.x);
    return mix(mix(a, b, u.y), mix(c, d, u.y), u.z);
}
fn forge_clouds(p: vec3<f32>, layers: f32) -> f32 {
    var sum = 0.0;
    var all = 0.0;
    var power = 0.5;
    var at = p;
    for (var i = 0; i < clamp(i32(layers), 1, 8); i++) {
        sum += forge_noise(at) * power;
        all += power;
        power *= 0.5;
        at = at * 2.03 + vec3<f32>(17.1, 3.7, 9.2);
    }
    return sum / all;
}
// x: до ближнего центра, y: до границы ячейки, z: постоянное число ячейки.
fn forge_cells(p: vec3<f32>) -> vec3<f32> {
    let i = vec3<i32>(floor(p));
    let f = fract(p);
    var one = 9.0;
    var two = 9.0;
    var id = 0.0;
    for (var x = -1; x <= 1; x++) {
        for (var y = -1; y <= 1; y++) {
            for (var z = -1; z <= 1; z++) {
                let o = vec3<i32>(x, y, z);
                let h = forge_hash(i + o);
                let d = length(vec3<f32>(o) + h - f);
                if d < one {
                    two = one;
                    one = d;
                    id = h.x;
                } else if d < two {
                    two = d;
                }
            }
        }
    }
    return vec3<f32>(one, two - one, id);
}
fn forge_checker(p: vec3<f32>) -> f32 {
    let i = vec3<i32>(floor(p + 0.0001));
    return f32((i.x + i.y + i.z) & 1);
}
fn forge_rotate(uv: vec2<f32>, degrees: f32) -> vec2<f32> {
    let a = radians(degrees);
    let c = uv - 0.5;
    return vec2<f32>(c.x * cos(a) - c.y * sin(a), c.x * sin(a) + c.y * cos(a)) + 0.5;
}
// Нормаль из высоты: по разнице соседних точек экрана, развёртка не нужна.
fn forge_bump(at: Point, height: f32) -> vec3<f32> {
    let px = dpdx(at.position);
    let py = dpdy(at.position);
    let r1 = cross(py, at.normal);
    let r2 = cross(at.normal, px);
    let det = dot(px, r1);
    let grad = sign(det) * (dpdx(height) * r1 + dpdy(height) * r2);
    return normalize(abs(det) * at.normal - grad + at.normal * 0.0000001);
}
