/* The C helper of dense_ffi.cirka (FEAT-0328): reads the data of a dense
   array by its address, and gives C memory to copy dense arrays to and
   from. */
#include <stdlib.h>

long sum_f32_x4(long p, long n) {
  const float *f = (const float *)p;
  float s = 0;
  for (long i = 0; i < n; i++) {
    s += f[i];
  }
  return (long)(s * 4);
}

long buf_new(long bytes) { return (long)calloc(1, (size_t)bytes); }

void buf_double_f32(long p, long n) {
  float *f = (float *)p;
  for (long i = 0; i < n; i++) {
    f[i] *= 2;
  }
}

void buf_free(long p) { free((void *)p); }
