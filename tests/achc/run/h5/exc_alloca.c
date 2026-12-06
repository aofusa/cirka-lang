/* C side of exc_alloca.hs (FEAT-0145): the bytes that glibc's malloc has
   mapped with mmap (blocks above the mmap threshold, 128 KiB by default). */
#include <malloc.h>

long exc_alloca_mapped(void) {
  struct mallinfo2 m = mallinfo2();
  return (long)m.hblkhd;
}
