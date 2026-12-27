// A sprite vertex shader whose push constant block holds a row-major
// mat2x4 after the size (FEAT-0332): std430 stores its 4 rows of 2 floats
// with MatrixStride 8, so the block is 40 bytes. A pipeline that declares
// 6 push constants (24 bytes) stops with `Invalid`.
#version 450
layout(location = 0) in vec2 pos;
layout(location = 1) in vec2 uv;
layout(location = 2) in vec4 color;
layout(push_constant) uniform Target {
    vec2 size;
    layout(row_major) mat2x4 m;
} target;
layout(location = 0) out vec2 fragUv;
layout(location = 1) out vec4 fragColor;

void main() {
    gl_Position = vec4(pos / target.size * 2.0 - 1.0, 0.0, 1.0) + target.m[0] * 0.0;
    fragUv = uv;
    fragColor = color;
}
