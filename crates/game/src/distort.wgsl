// The scene moved by what its translucent surfaces add up (`FDistortionApplyScreenPixelShader`):
// red and green less blue and alpha, a quarter of the screen to the whole of it, y upward; a place
// off the screen is drawn unmoved.
#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput

@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var moves: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

@fragment
fn apply(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let m = textureSampleLevel(moves, samp, in.uv, 0.0);
    let at = in.uv + (m.xy - m.zw) * vec2<f32>(0.25, -0.25);
    let off = any(at < vec2<f32>(0.0)) || any(at > vec2<f32>(1.0));
    return textureSampleLevel(scene, samp, select(at, in.uv, off), 0.0);
}

// (debugging, `DH_SHOW_DISTORT`: right and up in red and green, left and down in blue)
@fragment
fn show(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let m = textureSampleLevel(moves, samp, in.uv, 0.0);
    return vec4<f32>(m.x, m.y, max(m.z, m.w), 1.0);
}
