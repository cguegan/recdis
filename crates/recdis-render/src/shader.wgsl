// Chart geometry: positions in projected metres relative to the scene
// origin, plus a screen-space offset (normal times half-width in mm) for
// lines and dots, so their width stays the same at every scale.

struct Uniforms {
    // Centre of the view relative to the scene origin, metres.
    centre: vec2<f32>,
    // Projected metres per pixel.
    metres_per_px: f32,
    // Pixels per millimetre.
    px_per_mm: f32,
    // Viewport size in pixels.
    viewport: vec2<f32>,
    // Display scale denominator, for SCAMIN.
    scale: f32,
    // 1.0 when the target is not sRGB and colours must be encoded here.
    srgb_encode: f32,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

struct VertexIn {
    @location(0) pos: vec2<f32>,
    @location(1) normal: vec2<f32>,
    @location(2) half_width_mm: f32,
    @location(3) colour: vec4<f32>,
    @location(4) scamin: f32,
    // Metres along the line, dash and gap in mm (gap 0: solid).
    @location(5) dash: vec3<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) colour: vec4<f32>,
    @location(1) dash: vec3<f32>,
};

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    let half = u.viewport * 0.5;
    let px = (v.pos - u.centre) / u.metres_per_px + v.normal * v.half_width_mm * u.px_per_mm;
    var out: VertexOut;
    out.clip = vec4<f32>(px / half, 0.0, 1.0);
    if (u.scale > v.scamin) {
        // Below SCAMIN: move every vertex outside the clip volume, so the
        // triangle is dropped.
        out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    out.colour = v.colour;
    out.dash = v.dash;
    return out;
}

@fragment
fn fs_main(v: VertexOut) -> @location(0) vec4<f32> {
    if (v.dash.z > 0.0) {
        // Dashes measured on the screen, so they keep their size at every
        // scale: leave out the gaps.
        let mm = v.dash.x / u.metres_per_px / u.px_per_mm;
        let period = v.dash.y + v.dash.z;
        if (mm - floor(mm / period) * period > v.dash.y) {
            discard;
        }
    }
    if (u.srgb_encode > 0.5) {
        let c = v.colour.rgb;
        let lo = c * 12.92;
        let hi = 1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055;
        return vec4<f32>(select(hi, lo, c <= vec3<f32>(0.0031308)), v.colour.a);
    }
    return v.colour;
}
