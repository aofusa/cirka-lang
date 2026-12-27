// Meshes (FEAT-0332): the vertex shader of `Vulkan.meshPipeline`.
//
// The position goes to clip space by `mvp`. The normal turns by the
// columns n0, n1, n2 (the rotation of the model), and the light is
// computed for each vertex: the color times
// `w + (1 - w) * max(0, dot(normal, -direction))`, where the direction is
// light.xyz and the ambient part is light.w. Alpha stays.
//
// Inputs: 0 = position (vec3), 1 = normal (vec3), 2 = color (vec4, from
// 4 bytes). Push constants (std430, 128 bytes): mvp (mat4), n0, n1, n2,
// light (vec4 each).
#version 450
layout(location = 0) in vec3 pos;
layout(location = 1) in vec3 normal;
layout(location = 2) in vec4 color;
layout(push_constant) uniform Transform {
    mat4 mvp;
    vec4 n0;
    vec4 n1;
    vec4 n2;
    vec4 light;
} t;
layout(location = 0) out vec4 fragColor;

void main() {
    gl_Position = t.mvp * vec4(pos, 1.0);
    vec3 n = normalize(mat3(t.n0.xyz, t.n1.xyz, t.n2.xyz) * normal);
    float diffuse = max(dot(n, -normalize(t.light.xyz)), 0.0);
    float k = t.light.w + (1.0 - t.light.w) * diffuse;
    fragColor = vec4(color.rgb * k, color.a);
}
