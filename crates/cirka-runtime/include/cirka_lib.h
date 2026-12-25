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

/* The results of cirka_rt_init and cirka_rt_shutdown. */
#define CIRKA_RT_OK 0
/* A shutdown without an init: nothing done. */
#define CIRKA_RT_NOT_INITIALIZED (-1)
/* An init or a shutdown on a thread the Cirka runtime started (a C
 * callback on a Cirka thread or a pool worker): nothing done, the count
 * unchanged. Such a thread already runs inside an initialized runtime and
 * needs neither. A host should treat it as "already inside the runtime",
 * not as a failure: exported functions can be called there. */
#define CIRKA_RT_ON_RUNTIME_THREAD (-2)
/* The last shutdown while threads the Cirka code started still run: the
 * runtime counts as shut down and the output is flushed, but the thread
 * pool keeps running and no leak report is made (those threads may use
 * any object). */
#define CIRKA_RT_THREADS_RUNNING 1

/* Starts using the Cirka runtime: the first call sets it up. Reference
 * counted and thread-safe: match every call with one cirka_rt_shutdown.
 * A thread calls Cirka code only after an init that happens before it;
 * calling cirka_rt_init itself suffices. Cirka code runs on the caller's
 * stack, and the runtime installs no signal handler. Returns CIRKA_RT_OK,
 * or CIRKA_RT_ON_RUNTIME_THREAD. */
int cirka_rt_init(void);

/* Stops using the Cirka runtime. The last call (the count back to 0)
 * flushes the standard output and prints the statistics (CIRKA_STATS=1);
 * when no thread the Cirka code started still runs, it also stops the
 * runtime's thread pool and, with the debug runtime and
 * CIRKA_LEAK_CHECK=1, reports the leaks. It never waits for those threads.
 * Then it returns; cirka_rt_init may start the runtime again. Returns
 * CIRKA_RT_OK, CIRKA_RT_THREADS_RUNNING, CIRKA_RT_NOT_INITIALIZED or
 * CIRKA_RT_ON_RUNTIME_THREAD. */
int cirka_rt_shutdown(void);

#ifdef __cplusplus
}
#endif

#endif
