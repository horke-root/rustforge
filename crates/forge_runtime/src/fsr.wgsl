// FSR 1, увеличение картинки (EASU). Перенос на WGSL для Forge. Исходник AMD, лицензия MIT:
//
// Copyright (c) 2021 Advanced Micro Devices, Inc. All rights reserved.
// Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated
// documentation files (the "Software"), to deal in the Software without restriction, including without limitation
// the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and
// to permit persons to whom the Software is furnished to do so, subject to the following conditions:
// The above copyright notice and this permission notice shall be included in all copies or substantial portions of
// the Software.
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO
// THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF
// CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS
// IN THE SOFTWARE.
//
// Отличия от исходника: точки читаются по номерам и не выходят за нарисованную часть, приближённые деления точные.

struct Sizes { drawn: vec2<f32>, full: vec2<f32> }
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var<uniform> sizes: Sizes;

// Яркое сжимается до 0…1 и потом разжимается обратно: фильтру нужны обычные числа, а сцена в HDR.
fn load(p: vec2<i32>) -> vec3<f32> {
    let c = max(textureLoad(source, clamp(p, vec2<i32>(0), vec2<i32>(sizes.drawn) - 1), 0).rgb, vec3<f32>(0.0));
    return c / (max(c.r, max(c.g, c.b)) + 1.0);
}
fn luma(c: vec3<f32>) -> f32 { return c.b * 0.5 + (c.r * 0.5 + c.g); }

struct Edge { dir: vec2<f32>, len: f32 }
fn gather(e: Edge, w: f32, a: f32, b: f32, c: f32, d: f32, f: f32) -> Edge {
    var o = e;
    let dx = d - b;
    let lx = clamp(abs(dx) / max(max(abs(d - c), abs(c - b)), 0.0000001), 0.0, 1.0);
    let dy = f - a;
    let ly = clamp(abs(dy) / max(max(abs(f - c), abs(c - a)), 0.0000001), 0.0, 1.0);
    o.dir += vec2<f32>(dx, dy) * w;
    o.len += (lx * lx + ly * ly) * w;
    return o;
}
fn tap(sum: vec4<f32>, off: vec2<f32>, dir: vec2<f32>, len: vec2<f32>, lob: f32, clp: f32, c: vec3<f32>) -> vec4<f32> {
    let v = vec2<f32>(off.x * dir.x + off.y * dir.y, off.x * -dir.y + off.y * dir.x) * len;
    let d2 = min(dot(v, v), clp);
    var b = 0.4 * d2 - 1.0;
    var a = lob * d2 - 1.0;
    b *= b;
    a *= a;
    b = 1.5625 * b - 0.5625;
    let w = b * a;
    return sum + vec4<f32>(c * w, w);
}

@fragment
fn fragment(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    var pp = at.xy * sizes.drawn / sizes.full - 0.5;
    let fp = floor(pp);
    pp -= fp;
    let i0 = vec2<i32>(fp);
    //    b c
    //  e f g h
    //  i j k l
    //    n o
    let b = load(i0 + vec2<i32>(0, -1));
    let c = load(i0 + vec2<i32>(1, -1));
    let e = load(i0 + vec2<i32>(-1, 0));
    let f = load(i0);
    let g = load(i0 + vec2<i32>(1, 0));
    let h = load(i0 + vec2<i32>(2, 0));
    let i = load(i0 + vec2<i32>(-1, 1));
    let j = load(i0 + vec2<i32>(0, 1));
    let k = load(i0 + vec2<i32>(1, 1));
    let l = load(i0 + vec2<i32>(2, 1));
    let n = load(i0 + vec2<i32>(0, 2));
    let o = load(i0 + vec2<i32>(1, 2));
    let bl = luma(b); let cl = luma(c); let el = luma(e); let fl = luma(f); let gl = luma(g); let hl = luma(h);
    let il = luma(i); let jl = luma(j); let kl = luma(k); let ll = luma(l); let nl = luma(n); let ol = luma(o);

    var edge = Edge(vec2<f32>(0.0), 0.0);
    edge = gather(edge, (1.0 - pp.x) * (1.0 - pp.y), bl, el, fl, gl, jl);
    edge = gather(edge, pp.x * (1.0 - pp.y), cl, fl, gl, hl, kl);
    edge = gather(edge, (1.0 - pp.x) * pp.y, fl, il, jl, kl, nl);
    edge = gather(edge, pp.x * pp.y, gl, jl, kl, ll, ol);

    let r2 = dot(edge.dir, edge.dir);
    let flat_area = r2 < 1.0 / 32768.0;
    var dir = edge.dir;
    if flat_area { dir = vec2<f32>(1.0, 0.0); } else { dir = dir / sqrt(r2); }
    var len = edge.len * 0.5;
    len *= len;
    let stretch = dot(dir, dir) / max(abs(dir.x), abs(dir.y));
    let len2 = vec2<f32>(1.0 + (stretch - 1.0) * len, 1.0 - 0.5 * len);
    let lob = 0.5 + (0.21 - 0.5) * len;
    let clp = 1.0 / lob;

    var s = vec4<f32>(0.0);
    s = tap(s, vec2<f32>(0.0, -1.0) - pp, dir, len2, lob, clp, b);
    s = tap(s, vec2<f32>(1.0, -1.0) - pp, dir, len2, lob, clp, c);
    s = tap(s, vec2<f32>(-1.0, 1.0) - pp, dir, len2, lob, clp, i);
    s = tap(s, vec2<f32>(0.0, 1.0) - pp, dir, len2, lob, clp, j);
    s = tap(s, vec2<f32>(0.0, 0.0) - pp, dir, len2, lob, clp, f);
    s = tap(s, vec2<f32>(-1.0, 0.0) - pp, dir, len2, lob, clp, e);
    s = tap(s, vec2<f32>(1.0, 1.0) - pp, dir, len2, lob, clp, k);
    s = tap(s, vec2<f32>(2.0, 1.0) - pp, dir, len2, lob, clp, l);
    s = tap(s, vec2<f32>(2.0, 0.0) - pp, dir, len2, lob, clp, h);
    s = tap(s, vec2<f32>(1.0, 0.0) - pp, dir, len2, lob, clp, g);
    s = tap(s, vec2<f32>(1.0, 2.0) - pp, dir, len2, lob, clp, o);
    s = tap(s, vec2<f32>(0.0, 2.0) - pp, dir, len2, lob, clp, n);
    // Не даём появиться яркости, которой рядом не было.
    let x = clamp(s.rgb / s.w, min(min(f, g), min(j, k)), max(max(f, g), max(j, k)));
    return vec4<f32>(x / max(1.0 / 32768.0, 1.0 - max(x.r, max(x.g, x.b))), 1.0);
}
