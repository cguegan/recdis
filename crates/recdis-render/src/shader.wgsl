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
    // Hidden at scales larger than this (denominator smaller); 0: never.
    @location(5) scamax: f32,
    // Metres along the line, dash and gap in mm (gap 0: solid).
    @location(6) dash: vec3<f32>,
    // Area pattern: kind (0 none, 1 diagonal, 2 cross, 3 dots), spacing
    // and width in mm.
    @location(7) hatch: vec3<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) colour: vec4<f32>,
    @location(1) dash: vec3<f32>,
    @location(2) hatch: vec3<f32>,
    // Position in screen millimetres, fixed to the chart.
    @location(3) mm: vec2<f32>,
};

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    let half = u.viewport * 0.5;
    let px = (v.pos - u.centre) / u.metres_per_px + v.normal * v.half_width_mm * u.px_per_mm;
    var out: VertexOut;
    out.clip = vec4<f32>(px / half, 0.0, 1.0);
    if (u.scale > v.scamin || u.scale < v.scamax) {
        // Below SCAMIN: move every vertex outside the clip volume, so the
        // triangle is dropped.
        out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    out.colour = v.colour;
    out.dash = v.dash;
    out.hatch = v.hatch;
    out.mm = v.pos / u.metres_per_px / u.px_per_mm;
    return out;
}

@fragment
fn fs_main(v: VertexOut) -> @location(0) vec4<f32> {
    if (v.hatch.x > 0.5) {
        // Area patterns, measured on the screen but fixed to the chart.
        let s = v.hatch.y;
        let w = v.hatch.z;
        var on = false;
        if (v.hatch.x < 2.5) {
            let d1 = (v.mm.x + v.mm.y) * 0.70710678;
            on = d1 - floor(d1 / s) * s < w;
            if (v.hatch.x > 1.5) {
                let d2 = (v.mm.x - v.mm.y) * 0.70710678;
                on = on || (d2 - floor(d2 / s) * s < w);
            }
        } else {
            let c = v.mm - floor(v.mm / s) * s - vec2<f32>(s * 0.5);
            on = length(c) < w * 0.5;
        }
        if (!on) {
            discard;
        }
    }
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
