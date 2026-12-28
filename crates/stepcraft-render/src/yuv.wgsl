// A video frame as decoders make it, onto a texture of the same size (yuv.rs).

// Its upper and its lower half.
@group(0) @binding(0) var luma: texture_2d_array<f32>;
@group(0) @binding(1) var blue: texture_2d<f32>;
@group(0) @binding(2) var red: texture_2d<f32>;
// Every colour ready to show, by luma, blue and red difference.
@group(0) @binding(3) var colors: texture_3d<f32>;
@group(0) @binding(4) var samp: sampler;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_yuv(@builtin(vertex_index) vi: u32) -> Out {
    // One triangle over everything.
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var out: Out;
    out.uv = uv;
    out.clip = vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
    return out;
}

@fragment
fn fs_yuv(in: Out) -> @location(0) vec4<f32> {
    let at = vec2<u32>(in.clip.xy);
    let half = textureDimensions(luma).y;
    let c = vec3<f32>(
        textureLoad(luma, vec2<u32>(at.x, at.y % half), at.y / half, 0).r,
        textureSample(blue, samp, in.uv).r,
        textureSample(red, samp, in.uv).r,
    );
    // The first and the last colour lie half a texel inside the edges.
    let n = f32(textureDimensions(colors).x);
    return vec4<f32>(textureSample(colors, samp, c * ((n - 1.0) / n) + 0.5 / n).rgb, 1.0);
}
