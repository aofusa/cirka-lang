/* The SPIR-V code of the shaders vulkan_matmul.<name>.comp, which the test
 * harness compiles with `glslc -mfmt=c` to <name>.spv.inc (FEAT-0331). */
#include <stddef.h>
#include <stdint.h>

const uint32_t matmul_spv[] =
#include "matmul.spv.inc"
;

size_t matmul_spv_size(void) { return sizeof matmul_spv; }
