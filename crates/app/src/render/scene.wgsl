// Everything is drawn in pixels with premultiplied alpha, in the same gamma space as the interface.

struct Globals {
    size: vec2f,
    corner: f32,
    to_linear: f32,
    dim: f32,
    blur: f32,
    // Part of the background image that covers the canvas.
    image_scale: vec2f,
}

@group(0) @binding(0) var<uniform> globals: Globals;
@group(1) @binding(0) var image: texture_2d<f32>;
@group(1) @binding(1) var image_sampler: sampler;
@group(1) @binding(2) var blurred: texture_2d<f32>;

fn to_clip(pixel: vec2f) -> vec4f {
    let p = pixel / globals.size * 2.0 - 1.0;
    return vec4f(p.x, -p.y, 0.0, 1.0);
}

fn corner_of(index: u32) -> vec2f {
    return vec2f(f32(index & 1u), f32(index >> 1u)) * 2.0 - 1.0;
}

// ---- Shapes ----

const DISC = 0;
const RING = 1;
const GLOW = 2;
const CAPSULE = 3;
const CROSS = 4;
const ARROW = 5;
const GLYPH = 6;
const BOX = 7;

struct Shape {
    @location(0) center: vec2f,
    @location(1) half: vec2f,
    @location(2) direction: vec2f,
    // Kind of shape, and how additive its blending is.
    @location(3) style: vec2f,
    @location(4) color: vec4f,
    @location(5) color2: vec4f,
    @location(6) params: vec4f,
}

struct ShapeOut {
    @builtin(position) position: vec4f,
    @location(0) local: vec2f,
    @location(1) @interpolate(flat) half: vec2f,
    @location(2) @interpolate(flat) style: vec2f,
    @location(3) @interpolate(flat) color: vec4f,
    @location(4) @interpolate(flat) color2: vec4f,
    @location(5) @interpolate(flat) params: vec4f,
}

@vertex
fn shape_vertex(@builtin(vertex_index) index: u32, shape: Shape) -> ShapeOut {
    let local = corner_of(index) * shape.half;
    let d = shape.direction;
    let turned = vec2f(local.x * d.x - local.y * d.y, local.x * d.y + local.y * d.x);
    var out: ShapeOut;
    out.position = to_clip(shape.center + turned);
    out.local = local;
    out.half = shape.half;
    out.style = shape.style;
    out.color = shape.color;
    out.color2 = shape.color2;
    out.params = shape.params;
    return out;
}

// Coverage of a pixel at a signed distance from an edge.
fn cover(distance: f32) -> f32 {
    return clamp(0.5 - distance, 0.0, 1.0);
}

fn segment(p: vec2f, a: vec2f, b: vec2f) -> f32 {
    let ab = b - a;
    let t = clamp(dot(p - a, ab) / max(dot(ab, ab), 1e-6), 0.0, 1.0);
    return length(p - a - ab * t);
}

@fragment
fn shape_fragment(in: ShapeOut) -> @location(0) vec4f {
    let p = in.local;
    let a = in.params;
    var color = in.color;
    var coverage = 0.0;
    // Sampled outside of the switch because the derivatives have to be uniform.
    let uv = mix(a.xy, a.zw, p / in.half * 0.5 + 0.5);
    let glyph = textureSample(image, image_sampler, uv).r;
    switch i32(in.style.x) {
        case DISC: {
            let d = length(p);
            color = mix(in.color, in.color2, pow(clamp(d / a.x, 0.0, 1.0), max(a.y, 0.01)));
            coverage = cover(d - a.x);
        }
        case RING: {
            let d = length(p);
            coverage = cover(abs(d - a.x) - a.y * 0.5);
            if a.w > 0.0 {
                let turn = fract(atan2(p.x, -p.y) / 6.2831853 - a.z + 1.0);
                coverage *= select(0.0, 1.0, turn <= a.w);
            }
        }
        case GLOW: {
            let d = length(p) / a.x;
            let falloff = clamp(1.0 - d, 0.0, 1.0);
            coverage = pow(falloff, a.y);
        }
        case CAPSULE: {
            let along = clamp((p.x + a.x) / max(2.0 * a.x, 1e-3), 0.0, 1.0);
            color = mix(in.color, in.color2, along);
            coverage = cover(segment(p, vec2f(-a.x, 0.0), vec2f(a.x, 0.0)) - a.y);
        }
        case CROSS: {
            let q = vec2f(p.x + p.y, p.y - p.x) * 0.70710678;
            let d = min(segment(q, vec2f(-a.x, 0.0), vec2f(a.x, 0.0)), segment(q, vec2f(0.0, -a.x), vec2f(0.0, a.x)));
            coverage = cover(d - a.y);
        }
        case ARROW: {
            let tip = vec2f(a.x * 0.5, 0.0);
            let q = vec2f(p.x, abs(p.y));
            coverage = cover(segment(q, tip, vec2f(-a.x * 0.5, a.x)) - a.y);
        }
        case GLYPH: {
            coverage = glyph;
        }
        default: {
            let q = abs(p) - a.xy + a.z;
            let d = length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - a.z;
            coverage = select(cover(d), cover(abs(d) - a.w * 0.5), a.w > 0.0);
        }
    }
    let alpha = color.a * coverage;
    return vec4f(color.rgb * alpha, alpha * (1.0 - in.style.y));
}

// ---- Slider bodies ----
// Each body is first drawn as the distance in pixels to its path, keeping the smallest one, and then
// coloured in a single go. This way it can cross itself and still fade as one piece.

struct SegmentIn {
    @location(0) a: vec2f,
    @location(1) b: vec2f,
    @location(2) reach: f32,
}

struct SegmentOut {
    @builtin(position) position: vec4f,
    @location(0) pixel: vec2f,
    @location(1) @interpolate(flat) a: vec2f,
    @location(2) @interpolate(flat) b: vec2f,
}

@vertex
fn segment_vertex(@builtin(vertex_index) index: u32, in: SegmentIn) -> SegmentOut {
    let corner = corner_of(index);
    let ab = in.b - in.a;
    let size = length(ab);
    let x = select(vec2f(1.0, 0.0), ab / max(size, 1e-6), size > 1e-4);
    let y = vec2f(-x.y, x.x);
    let end = select(in.a, in.b, corner.x > 0.0);
    let pixel = end + (x * corner.x + y * corner.y) * in.reach;
    var out: SegmentOut;
    out.position = to_clip(pixel);
    out.pixel = pixel;
    out.a = in.a;
    out.b = in.b;
    return out;
}

@fragment
fn segment_fragment(in: SegmentOut) -> @location(0) f32 {
    return segment(in.pixel, in.a, in.b);
}

struct Body {
    @location(0) low: vec2f,
    @location(1) high: vec2f,
    @location(2) radius_alpha: vec2f,
    @location(3) color: vec3f,
}

struct BodyOut {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) radius_alpha: vec2f,
    @location(1) @interpolate(flat) color: vec3f,
}

@group(1) @binding(0) var distances: texture_2d<f32>;

@vertex
fn body_vertex(@builtin(vertex_index) index: u32, body: Body) -> BodyOut {
    var out: BodyOut;
    out.position = to_clip(mix(body.low, body.high, corner_of(index) * 0.5 + 0.5));
    out.radius_alpha = body.radius_alpha;
    out.color = body.color;
    return out;
}

@fragment
fn body_fragment(in: BodyOut) -> @location(0) vec4f {
    let radius = in.radius_alpha.x;
    let distance = textureLoad(distances, vec2i(in.position.xy), 0).r;
    let d = distance / radius;
    let border = 0.115;

    let inside = cover(distance - radius);
    let in_border = inside * cover((1.0 - border) * radius - distance);
    let depth = clamp(d / (1.0 - border), 0.0, 1.0);
    // Darker towards the edge, so that the track looks sunken.
    let track = mix(in.color * 0.34 + 0.05, in.color * 0.10 + 0.02, smoothstep(0.0, 1.0, depth));
    let rim = mix(vec3f(1.0), in.color, 0.22);
    let color = mix(track, rim, in_border);
    let alpha = inside * mix(0.82, 1.0, in_border);
    let shadow = (1.0 - inside) * 0.40 * pow(clamp(1.0 - (d - 1.0) / 0.2, 0.0, 1.0), 2.0);
    return vec4f(color * alpha, alpha + shadow) * in.radius_alpha.y;
}

// ---- Background and final copy ----

struct ScreenOut {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn screen_vertex(@builtin(vertex_index) index: u32) -> ScreenOut {
    let corner = corner_of(index);
    var out: ScreenOut;
    out.position = vec4f(corner.x, -corner.y, 0.0, 1.0);
    out.uv = corner * 0.5 + 0.5;
    return out;
}

@fragment
fn background_fragment(in: ScreenOut) -> @location(0) vec4f {
    let uv = (in.uv - 0.5) * globals.image_scale + 0.5;
    let sharp = textureSample(image, image_sampler, uv).rgb;
    let soft = textureSample(blurred, image_sampler, uv).rgb;
    let picture = mix(sharp, soft, globals.blur);
    let vignette = 1.0 - 0.35 * smoothstep(0.35, 0.95, length(in.uv - 0.5) * 1.3);
    let base = vec3f(0.027, 0.027, 0.035);
    return vec4f(mix(base, picture, (1.0 - globals.dim) * vignette), 1.0);
}

@fragment
fn copy_fragment(in: ScreenOut) -> @location(0) vec4f {
    let p = abs((in.uv - 0.5) * globals.size) - globals.size * 0.5 + globals.corner;
    let d = length(max(p, vec2f(0.0))) + min(max(p.x, p.y), 0.0) - globals.corner;
    var color = textureSampleLevel(image, image_sampler, in.uv, 0.0).rgb;
    if globals.to_linear > 0.5 {
        color = select(pow((color + 0.055) / 1.055, vec3f(2.4)), color / 12.92, color <= vec3f(0.04045));
    }
    let alpha = cover(d);
    return vec4f(color * alpha, alpha);
}
