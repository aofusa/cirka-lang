/* cirka_lib.h - the C API of a Cirka library made with
 * `--emit=obj|staticlib|cdylib` (docs/design/08-ffi.md §10,
 * docs/design/05-runtime.md §7.1, ADR-238).
 * Keep in sync with crates/cirka-runtime/src/library.rs (checked by its
 * unit tests). */
#ifndef CIRKA_LIB_H
#define CIRKA_LIB_H

#ifdef __cplusplus
extern "C" {
#endif

/* Starts using the Cirka runtime: the first call sets it up. Reference
 * counted and thread-safe: match every call with one cirka_rt_shutdown.
 * A thread calls Cirka code only after an init that happens before it;
 * calling cirka_rt_init itself suffices. Cirka code runs on the caller's
 * stack, and the runtime installs no signal handler. Returns 0. */
int cirka_rt_init(void);

/* Stops using the Cirka runtime. The last call (the count back to 0) waits
 * for the threads the Cirka code started, stops the runtime's thread pool,
 * flushes the standard output, prints the statistics (CIRKA_STATS=1) and,
 * with the debug runtime and CIRKA_LEAK_CHECK=1, the leaks, then returns;
 * cirka_rt_init may start the runtime again. Returns 0, or -1 (and does
 * nothing) when the runtime is not initialized. */
int cirka_rt_shutdown(void);

#ifdef __cplusplus
}
#endif

#endif
