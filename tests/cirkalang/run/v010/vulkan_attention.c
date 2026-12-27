/* The SPIR-V code of the shaders vulkan_attention.<name>.comp, which the test
 * harness compiles with `glslc -mfmt=c` to <name>.spv.inc (FEAT-0331).
 * The symbols are named for the test: the interpreter loads the C helpers of
 * all tests into one process with global symbols, so that two tests with a
 * `matmul_spv` would read each other's shader (v006 vulkan_compute has one). */
#include <stddef.h>
#include <stdint.h>

const uint32_t vulkan_attention_attention_spv[] =
#include "attention.spv.inc"
;

size_t vulkan_attention_attention_spv_size(void) { return sizeof vulkan_attention_attention_spv; }
