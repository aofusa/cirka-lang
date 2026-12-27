/* cirka_rt.h - public C ABI of libcirka_rt.a (docs/design/05-runtime.md).
 * Keep in sync with crates/cirka-runtime/src (checked by unit tests). */
#ifndef CIRKA_RT_H
#define CIRKA_RT_H
#include <stddef.h>
#include <stdint.h>

/* Object header: 8 bytes, followed by 8-byte fields (pointers first). */
typedef struct cirka_header {
    int32_t  rc;   /* >0 single-threaded count, <0 shared (atomic), 0 immortal */
    uint16_t tag;  /* constructor tag / closure arity / PAP argument count */
    uint8_t  nptr; /* number of RC-managed pointer fields */
    uint8_t  kind; /* CIRKA_KIND_* */
} cirka_header;

#define CIRKA_KIND_CON       0
#define CIRKA_KIND_FUN       1
#define CIRKA_KIND_PAP       2
#define CIRKA_KIND_THUNK     3
#define CIRKA_KIND_BLACKHOLE 4
#define CIRKA_KIND_IND       5
#define CIRKA_KIND_ARRAY     6
#define CIRKA_KIND_BYTES     7
#define CIRKA_KIND_BIGINT    8
#define CIRKA_KIND_FOREIGN   9
#define CIRKA_KIND_MUTVAR    10
#define CIRKA_KIND_MVAR      11
#define CIRKA_KIND_DENSE     12

/* allocation and reference counting */
void *cirka_alloc(size_t size);
void  cirka_free_object(void *obj);
void  cirka_free_raw(void *obj);
void  cirka_dup(void *obj);
void  cirka_drop(void *obj);
void  cirka_dec_ref_slow(void *obj);
void  cirka_drop_fields(void *obj);
void *cirka_drop_reuse(void *obj);
void  cirka_mark_shared(void *obj);

/* evaluation */
void *cirka_force(void *thunk);
void *cirka_mk_pap(void *fun, size_t n, void *const *args);

/* runtime errors and exit */
_Noreturn void cirka_panic(const char *msg, size_t len);
/* Returns, with the message pending, in a program that unwinds exceptions. */
void cirka_panic_bytes(void *bytes);
/* Exit codes outside 0..255 end the program with 255 (05-runtime.md §7). */
_Noreturn void cirka_exit(int64_t code);
/* Ends the program by the signal's default action, or with 255 when that
   does not end the process (05-runtime.md §7). */
_Noreturn void cirka_exit_signal(int64_t sig);

/* exceptions (05-runtime.md §6; called by the generated code) */
void    cirka_exception_enable(void);
void   *cirka_exception_begin(void *value);
void   *cirka_exception_take(void *ue);
void    cirka_exception_pend(void *ue);
void   *cirka_exception_pending(void);
void   *cirka_exception_take_pending(void);
int64_t cirka_uncaught(void *ue);
_Noreturn void cirka_uncaught_exit(void *ue);
int64_t cirka_uncaught_nested(void *ue);
_Noreturn void cirka_raise_abort(void *value);
/* The uncaught-exception hook (05-runtime.md §6.5): registered by
   cirka_main when the program has one; it gets an exception that is not a
   message of the runtime (owned) and returns the exit code. */
void    cirka_exception_hook(int64_t (*hook)(void *value));
/* 1 when an exception is a message of the runtime (a byte string). */
int64_t cirka_exception_is_message(void *value);
/* Prints "<prog>: <msg>" to stderr, after stdout is flushed. */
void    cirka_report_error(void *msg);
_Noreturn void cirka_exception_fatal(int32_t code);
void   *cirka_thunk_reraise(void *thunk);
int32_t cirka_personality(int32_t version, int32_t actions, uint64_t cls,
                          void *ue, void *ctx);

/* the C entries of exported functions (`export "C" fn`, 08-ffi.md §10.2,
   ADR-248; called by the generated code) */
const char *cirka_export_enter(const char *sym);
void        cirka_export_leave(const char *prev);
/* An exception reached the entry of the export `sym`: reports it and
   aborts, never returning into C. */
_Noreturn void cirka_export_uncaught(const char *sym, void *ue);

/* I/O */
void    cirka_write_i64(int64_t n);
void    cirka_write_f64(double x);
void    cirka_write_char(int64_t c);
void    cirka_write_bytes(void *bytes);
void    cirka_ewrite_bytes(void *bytes);
void    cirka_flush(void);
/* The output of aCHC's handles (BUG-0062, BUG-0063): the buffering mode of
 * a standard descriptor (0 none, 1 line, 2 block, -n a block of n); the
 * commit of the first k bytes that hPutStr staged in `staged` (borrowed;
 * how: 1 flushes stdout after, 4 checks for a surrogate) and hPutChar.
 * The result is 0, the code + 1 of a surrogate that UTF-8 cannot encode
 * (the bytes before it are written), or -errno of a failed write. The
 * ASCII start of a short string is staged in the k low bytes of a word
 * (cirka_put_word), moved to a byte string of cap bytes when it outgrows
 * it (cirka_bytes_of_word, owned). cirka_std_put_char is hPutChar of a
 * standard descriptor with its mode, and cirka_std_put_message the message
 * (owned) of GHC's error when one of them cannot encode the character of
 * code r - 1 (mode 0: in hPutChar, else in commitBuffer). */
int64_t cirka_std_mode(int64_t fd);
void    cirka_set_std_mode(int64_t fd, int64_t mode);
int64_t cirka_put_commit(int64_t fd, void *staged, int64_t k, int64_t how);
int64_t cirka_put_word(int64_t fd, int64_t w, int64_t k, int64_t how);
void   *cirka_bytes_of_word(int64_t w, int64_t cap);
int64_t cirka_put_char(int64_t fd, int64_t mode, int64_t c);
int64_t cirka_std_put_char(int64_t fd, int64_t c);
void   *cirka_std_put_message(int64_t fd, int64_t mode, int64_t r);
int64_t cirka_read_byte(void);
/* The text of stdin for aCHC (BUG-0061): the next character, -1 at the end,
 * or -1 - b before a malformed UTF-8 sequence that starts with the byte b
 * (it stays unread); the next line with its newline, or the first byte of
 * a malformed sequence in it (nothing read). `cirka_utf8_decode` gives
 * `code point << 3 | length` of the sequence at `i` of the first `n` bytes
 * of `s`, or -1. */
int64_t cirka_peek_byte(void);
int64_t cirka_read_char(void);
void   *cirka_read_text_line(void);
int64_t cirka_utf8_decode(void *s, int64_t i, int64_t n);
int64_t cirka_argc(void);
void   *cirka_arg(int64_t i);
void   *cirka_bytes_from(const uint8_t *p, size_t len);
void   *cirka_bytes_new(int64_t len);
void   *cirka_array_new(int64_t len, void *init);
void   *cirka_array_unique(void *a);
void   *cirka_bytes_unique(void *b);
/* Cycle collector (--cycles=collect, 04-memory-model.md §5). */
void    cirka_cycles_enable(void);
void    cirka_cycle_candidate(void *o);
/* Region arenas (04-memory-model.md §6). A cell is addressed by an integer. */
void   *cirka_region_new(void);
int64_t cirka_region_free(void *r);
int64_t cirka_region_cell(void *r, void *v);
void   *cirka_region_get(int64_t cell);
int64_t cirka_region_set(int64_t cell, void *v);
void   *cirka_f32_show_hs(double x);
double  cirka_f32_round(double x);
int64_t cirka_f64_bits(double x);
/* Raw memory access for Foreign.Storable (kind: see mem.rs). */
int64_t cirka_mem_read(int64_t addr, int64_t kind);
void cirka_mem_write(int64_t addr, int64_t kind, int64_t val);
double cirka_mem_read_f(int64_t addr, int64_t kind);
void cirka_mem_write_f(int64_t addr, int64_t kind, double val);
double  cirka_f64_from_bits(int64_t b);

/* Integer (BYTES objects in cirka-bigint's encoding; arguments borrowed) */
void   *cirka_big_from_int(int64_t x);
int64_t cirka_big_fits_int(void *a);
int64_t cirka_big_to_int(void *a);
double  cirka_big_to_double(void *a);
void   *cirka_big_from_double(double x);
void   *cirka_big_op(int64_t op, void *a, void *b);
int64_t cirka_big_cmp(void *a, void *b);
void   *cirka_big_show(void *a);
void   *cirka_big_read(void *digits, int64_t neg);

/* Mutable references (IORef / STRef; arguments borrowed). */
void   *cirka_mutvar_new(void *v);
void   *cirka_mutvar_read(void *r);
int64_t cirka_mutvar_write(void *r, void *v);
int64_t cirka_mutvar_cas(void *r, void *old_v, void *new_v);

/* Concurrency (05-runtime.md §9; pointer arguments borrowed). */
void   *cirka_thread_spawn(void *io);
void   *cirka_thread_join(void *handle);
int64_t cirka_thread_id(void);
int64_t cirka_thread_yield(void);
int64_t cirka_cpu_count(void);
/* Calls f(a0, a1, a2, a3) on the process's first thread and returns its
 * result (21-gui-input-audio.md §6.1): served by the first thread on macOS
 * when the runtime started the program, in place otherwise. f takes up to
 * 4 integer or pointer arguments; the result's upper bits are unspecified
 * (truncate it to f's result type: the low 8 bits of a bool). */
uint64_t cirka_main_thread_call(uint64_t (*f)(uint64_t, uint64_t, uint64_t, uint64_t),
                                uint64_t a0, uint64_t a1, uint64_t a2, uint64_t a3);
/* Calls f() as cirka_main_thread_call does (never blocks; in place when the
 * first thread does not serve or is the caller) and, within the same
 * request on the same thread, copies the string it returns into dst: a
 * string that the first thread owns may be freed by its next request, so
 * it is never read after the round trip (21-gui-input-audio.md §6.1).
 * Returns the bytes written, without the NUL. The copy: dst is always
 * NUL-terminated; a null string gives ""; a string longer than cap - 1
 * bytes is cut at cap - 1, moved back to the start of a well-formed UTF-8
 * character that the cut would split (invalid UTF-8 there is cut as it
 * is); at most cap bytes of the string are read; a null dst or cap == 0
 * writes nothing and gives 0. dst must not overlap the string. A null f
 * ends the program. */
uint64_t cirka_main_thread_call_cstr(const char *(*f)(void), char *dst, uint64_t cap);
/* Calls f(a0, a1, a2, a3) as cirka_main_thread_call does, then, within the
 * same request on the same thread, copies the string at *slot into dst
 * when *tag == want, and writes "" otherwise (the copy rules of
 * cirka_main_thread_call_cstr). For a tagged record that f writes whose
 * string field is valid only for some tags and only until the thread's
 * next call (an event's text). Returns f's result (upper bits unspecified,
 * as for cirka_main_thread_call).
 * The caller makes *tag differ from want before the call, so that a call
 * that writes no record copies nothing. tag points to 4 bytes aligned to
 * 4 and slot to 8 bytes aligned to 8, valid until the call returns (a
 * null one counts as a tag that does not match). dst must not overlap the
 * record that f writes, *tag, *slot or the string. */
uint64_t cirka_main_thread_call_copy(uint64_t (*f)(uint64_t, uint64_t, uint64_t, uint64_t),
                                     uint64_t a0, uint64_t a1, uint64_t a2, uint64_t a3,
                                     const uint32_t *tag, uint32_t want,
                                     const char *const *slot, char *dst, uint64_t cap);
void   *cirka_mvar_new(void *v);
void   *cirka_mvar_new_empty(void);
void   *cirka_mvar_take(void *m);
void   *cirka_mvar_read(void *m);
int64_t cirka_mvar_put(void *m, void *v);
void   *cirka_mvar_try_take(void *m, void *dflt);
int64_t cirka_mvar_try_put(void *m, void *v);
void   *cirka_chan_new(void);
int64_t cirka_chan_send(void *c, void *v);
void   *cirka_chan_recv(void *c);
void   *cirka_chan_try_recv(void *c, void *dflt);
int64_t cirka_chan_len(void *c);

/* Event loops and sockets (05-runtime.md §10; pointer arguments borrowed;
 * failures are -errno). A loop is used by the thread that created it;
 * other threads post to it through a remote. */
void   *cirka_loop_new(void);
void   *cirka_loop_current(void);
int64_t cirka_loop_watch(void *loop, int64_t fd, int64_t events, void *io);
int64_t cirka_loop_unwatch(void *loop, int64_t fd);
int64_t cirka_loop_events(void *loop);
int64_t cirka_loop_timer(void *loop, int64_t ms, void *io);
int64_t cirka_loop_cancel(void *loop, int64_t timer);
int64_t cirka_loop_run(void *loop);
int64_t cirka_loop_stop(void *loop);
void   *cirka_loop_remote(void *loop);
int64_t cirka_remote_post(void *remote, void *io);
int64_t cirka_loop_blocking(void *loop, void *work, void *done);
int64_t cirka_net_listen(void *host, int64_t port, int64_t backlog);
int64_t cirka_net_accept(int64_t fd);
int64_t cirka_net_connect(void *host, int64_t port);
int64_t cirka_net_connect_result(int64_t fd);
int64_t cirka_net_local_port(int64_t fd);
int64_t cirka_net_set_nodelay(int64_t fd, int64_t on);
int64_t cirka_net_shutdown(int64_t fd, int64_t how);
void   *cirka_net_resolve(void *host);
int64_t cirka_net_send(int64_t fd, void *data, int64_t off);
int64_t cirka_fd_write_from(int64_t fd, void *data, int64_t off);
int64_t cirka_fd_set_nonblocking(int64_t fd, int64_t on);
int64_t cirka_fd_limit_raise(void);

/* The event loop of this thread as the libraries use it (spec-v0.0.5.md
 * §2; callbacks and continuations are closures, handles borrowed). */
int64_t cirka_async_run(void *io);
int64_t cirka_async_watch(void *handle, int64_t events, int64_t ms, void *k);
int64_t cirka_async_events(void);
int64_t cirka_async_timer(int64_t ms, void *k);
int64_t cirka_async_cancel(int64_t timer);
int64_t cirka_async_stop(void);
void   *cirka_async_remote(void);
int64_t cirka_async_blocking(void *work, void *k);

/* Descriptor objects (kind FOREIGN, closed when freed) and sockets. */
void   *cirka_fd_handle(int64_t fd);
int64_t cirka_handle_fd(void *h);
int64_t cirka_handle_close(void *h);
int64_t cirka_sock_accept(void *h);
void   *cirka_sock_recv(void *h, int64_t max);
int64_t cirka_sock_send(void *h, void *data, int64_t off);
int64_t cirka_sock_sendto(void *h, void *data, void *host, int64_t port);
void   *cirka_sock_recvfrom(void *h, int64_t max);
int64_t cirka_net_udp_bind(void *host, int64_t port);
void   *cirka_net_peer_host(void);
int64_t cirka_net_peer_port(void);

/* C function pointers for closures (08-ffi.md §7.2): a stub that calls
 * `target` with `env` in r10; `cirka_callback_free` drops `env`. */
int64_t cirka_callback_new(void *target, void *env);
void    cirka_callback_free(int64_t f);

/* Input and output of the libraries (spec-v0.0.2.md §8.3; strings
 * borrowed; failures are -errno, or an empty string with errno set). */
int64_t cirka_errno(void);
void   *cirka_strerror(int64_t e);
int64_t cirka_fs_open(void *path, int64_t mode);
int64_t cirka_fs_remove(void *path);
void   *cirka_fd_read(int64_t fd, int64_t max);
/* System.IO's handles (FEAT-0148): `max` bytes and the rest of a UTF-8
 * sequence they cut; the kind of an open file (1 regular, 2 directory,
 * 0 other, or -errno). */
void   *cirka_fd_read_text(int64_t fd, int64_t max);
int64_t cirka_fd_kind(int64_t fd);
int64_t cirka_fd_write(int64_t fd, void *data);
int64_t cirka_fd_close(int64_t fd);
int64_t cirka_stdin_eof(void);
void   *cirka_read_line(void);
void   *cirka_getenv(void *name);
int64_t cirka_env_has(void *name);
int64_t cirka_clock_ns(int64_t clock);
int64_t cirka_random_u64(void);
int64_t cirka_cstring_new(void *s);
void   *cirka_cstring_peek(int64_t p, int64_t n);

/* The operating system layer (05-runtime.md §11; strings and handles
 * borrowed). Results beyond the return value are read with
 * cirka_os_result. */
int64_t cirka_os_result(int64_t i);
int64_t cirka_os_spawn(void *argv, int64_t flags);
int64_t cirka_os_wait(int64_t pid, int64_t nohang);
int64_t cirka_os_kill(int64_t pid, int64_t sig);
void   *cirka_os_communicate(int64_t in, int64_t out, int64_t err, void *input);
int64_t cirka_os_signal_action(int64_t sig, int64_t action);
int64_t cirka_os_raise(int64_t sig);
int64_t cirka_os_signal_mask(int64_t how, int64_t mask);
int64_t cirka_os_signal_wait(int64_t mask, int64_t ms);
int64_t cirka_os_signalfd(int64_t mask);
int64_t cirka_os_signalfd_read(void *h);
void   *cirka_os_map_file(void *path);
int64_t cirka_os_map_len(void *m);
void   *cirka_os_map_slice(void *m, int64_t off, int64_t n);
int64_t cirka_os_map_byte(void *m, int64_t i);
int64_t cirka_os_map_count(void *m, int64_t byte, int64_t from, int64_t to);
int64_t cirka_os_map_find(void *m, int64_t byte, int64_t from);
void   *cirka_fs_list(void *path);
int64_t cirka_fs_stat(void *path, int64_t follow);
int64_t cirka_fs_mkdir(void *path, int64_t mode);
int64_t cirka_fs_rmdir(void *path);
int64_t cirka_fs_rename(void *from, void *to);
void   *cirka_os_getcwd(void);
int64_t cirka_os_chdir(void *path);
void   *cirka_os_hostname(void);

/* Dense numeric arrays (kind DENSE, docs/design/19-dense-simd.md §8.2).
 * Element codes: F32 0, F16 1, Q4_0 2, Q8_0 8, I8 24, I32 26, BF16 30,
 * U8 0x8000. Arrays are borrowed unless noted; offsets and lengths count
 * elements (a quantized range starts and ends on a block of 32). Every
 * entry point checks its arguments first: on an error ("dense: bad length",
 * "dense: out of bounds", "dense: shape mismatch", "dense: wrong element
 * type", "dense: too large", "dense: aliased output") it ends the program,
 * or, in a program that unwinds exceptions, returns 0 / 0.0 / NULL with the
 * message pending and every array unchanged. An output must be writable
 * (count 1, storage inside; see cirka_dense_unique) and overlap no input. */
void   *cirka_dense_new(int64_t code, int64_t n);   /* zero-filled, owned */
int64_t cirka_dense_len(void *o);
int64_t cirka_dense_bytes(void *o);
int64_t cirka_dense_code(void *o);
void   *cirka_dense_unique(void *o);   /* consumes o: o if writable, else a copy */
void   *cirka_dense_copy(void *o);     /* owned copy, storage inside */
int64_t cirka_dense_writable(void *o);
double  cirka_dense_get_f(void *o, int64_t i);
int64_t cirka_dense_get_i(void *o, int64_t i);
int64_t cirka_dense_set_f(void *o, int64_t i, double x);
int64_t cirka_dense_set_i(void *o, int64_t i, int64_t x);
int64_t cirka_dense_byte(void *o, int64_t i);
void   *cirka_dense_from_bytes(int64_t code, void *bytes);
void   *cirka_dense_from_words(int64_t code, void *bytes, int64_t is_float);
void   *cirka_dense_to_words(void *o, int64_t is_float);   /* owned BYTES */
int64_t cirka_dense_convert(void *x, int64_t xoff, void *y, int64_t yoff, int64_t n);
/* op: 0 axpy, 1 scale, 2 add, 3 mul, 4 softmax */
int64_t cirka_dense_map(int64_t op, double alpha, void *x, int64_t xoff, void *y,
                        int64_t yoff, int64_t n);
int64_t cirka_dense_rmsnorm(void *x, int64_t xoff, void *w, int64_t woff, void *y,
                            int64_t yoff, int64_t n, double eps);
int64_t cirka_dense_rope_cache(void *cs, int64_t csoff, int64_t pos, int64_t d,
                               double base);
int64_t cirka_dense_rope(void *cs, int64_t csoff, void *y, int64_t yoff, int64_t n);
double  cirka_dense_dot(void *x, int64_t xoff, void *y, int64_t yoff, int64_t n);
int64_t cirka_dense_gemv(int64_t trans, int64_t rows, int64_t cols, double alpha,
                         void *a, int64_t aoff, int64_t lda, void *x, int64_t xoff,
                         double beta, void *y, int64_t yoff);
int64_t cirka_dense_gemm(int64_t ta, int64_t tb, int64_t m, int64_t n, int64_t k,
                         double alpha, void *a, int64_t aoff, int64_t lda, void *b,
                         int64_t boff, int64_t ldb, double beta, void *c,
                         int64_t coff, int64_t ldc);
int64_t cirka_dense_addr(void *o);
int64_t cirka_dense_touch(void *o);
int64_t cirka_dense_store(void *o, int64_t off, int64_t n, int64_t addr);
int64_t cirka_dense_load(void *o, int64_t off, int64_t n, int64_t addr);
int64_t cirka_dense_kernels(void);   /* 0 scalar, 1 AVX2, 2 NEON */

/* provided by generated code */
int64_t cirka_main(void);
void   *cirka_call_1(void *f, void *arg);
extern void *cirka_caf_roots[];
extern int64_t cirka_caf_count;

#endif
