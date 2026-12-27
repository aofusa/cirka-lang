// Sprites (FEAT-0332): the vertex shader of `Vulkan.spritePipeline`.
//
// A position is in pixels from the top left of the render target, whose
// size is the push constant: it becomes clip space with y down, the order
// of the rows of the image. The texture coordinates and the color go on
// to the fragment shader.
//
// Inputs: 0 = position (vec2), 1 = texture coordinates (vec2),
// 2 = color (vec4, from 4 bytes). Push constants: the size (vec2).
#version 450
layout(location = 0) in vec2 pos;
layout(location = 1) in vec2 uv;
layout(location = 2) in vec4 color;
layout(push_constant) uniform Target {
    vec2 size;
} target;
layout(location = 0) out vec2 fragUv;
layout(location = 1) out vec4 fragColor;

void main() {
    gl_Position = vec4(pos / target.size * 2.0 - 1.0, 0.0, 1.0);
    fragUv = uv;
    fragColor = color;
}
