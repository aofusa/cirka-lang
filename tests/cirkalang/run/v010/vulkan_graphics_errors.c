/* The SPIR-V code of the shaders vulkan_graphics_errors.<name>.vert / .frag, which the test
 * harness compiles with `glslc -mfmt=c` to <name>.vert.spv.inc /
 * <name>.frag.spv.inc (FEAT-0332). The symbols are named for the test
 * (BUG-0290): the interpreter loads the C helpers of all tests into one
 * process with global symbols. */
#include <stddef.h>
#include <stdint.h>

const uint32_t vulkan_graphics_errors_sprite_vert_spv[] =
#include "sprite.vert.spv.inc"
;

size_t vulkan_graphics_errors_sprite_vert_spv_size(void) { return sizeof vulkan_graphics_errors_sprite_vert_spv; }

const uint32_t vulkan_graphics_errors_sprite_frag_spv[] =
#include "sprite.frag.spv.inc"
;

size_t vulkan_graphics_errors_sprite_frag_spv_size(void) { return sizeof vulkan_graphics_errors_sprite_frag_spv; }

const uint32_t vulkan_graphics_errors_mesh_vert_spv[] =
#include "mesh.vert.spv.inc"
;

size_t vulkan_graphics_errors_mesh_vert_spv_size(void) { return sizeof vulkan_graphics_errors_mesh_vert_spv; }

const uint32_t vulkan_graphics_errors_mesh_frag_spv[] =
#include "mesh.frag.spv.inc"
;

size_t vulkan_graphics_errors_mesh_frag_spv_size(void) { return sizeof vulkan_graphics_errors_mesh_frag_spv; }

const uint32_t vulkan_graphics_errors_badinput_vert_spv[] =
#include "badinput.vert.spv.inc"
;

size_t vulkan_graphics_errors_badinput_vert_spv_size(void) { return sizeof vulkan_graphics_errors_badinput_vert_spv; }

const uint32_t vulkan_graphics_errors_sampler_vert_spv[] =
#include "sampler.vert.spv.inc"
;

size_t vulkan_graphics_errors_sampler_vert_spv_size(void) { return sizeof vulkan_graphics_errors_sampler_vert_spv; }

const uint32_t vulkan_graphics_errors_ubo_frag_spv[] =
#include "ubo.frag.spv.inc"
;

size_t vulkan_graphics_errors_ubo_frag_spv_size(void) { return sizeof vulkan_graphics_errors_ubo_frag_spv; }

const uint32_t vulkan_graphics_errors_rowmajor_vert_spv[] =
#include "rowmajor.vert.spv.inc"
;

size_t vulkan_graphics_errors_rowmajor_vert_spv_size(void) { return sizeof vulkan_graphics_errors_rowmajor_vert_spv; }

/* Words that are not SPIR-V code (no magic number). */
const uint32_t vulkan_graphics_errors_junk[] = {1, 2, 3, 4, 5, 6, 7, 8};
