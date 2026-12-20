// bindgen: --file=*/wide.h
// Declarations wider than the 100 columns of `cirka fmt`, as vulkan_core.h
// has thousands (open item 32 of 12-cirkalang.md §9.1): bindgen prints
// each on one line (wide.cirka), and `cirka bindgen --syntax=v2` writes
// the v2 syntax in the canonical form of `cirka fmt`, which breaks them
// (wide.v2.cirka).
#include <stdint.h>

struct device;
typedef void (*report_callback)(struct device *device, uint32_t severity, uint32_t category, uint64_t timestamp, const char *message, void *user_data);
int configure_device(struct device *device, const char *application_name, uint32_t application_version, const char *engine_name, uint32_t engine_version);
