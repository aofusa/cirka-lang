/* C side of callback_struct_args_late_yield.cirka (BUG-0342, BUG-0345): C calls a
 * CirkaLang callback and an export with structs by value, one passed in
 * registers (`small`) and one passed in memory (`large`). After each call
 * returns, C overwrites the structs it passed and the memory they were
 * passed in: the frame of the trampoline, which copied the struct passed in
 * registers (a large frame filled with a pattern), and the caller's argument
 * area of the struct passed in memory (another call with a struct in
 * memory). A CirkaLang function that kept its argument without looking at
 * it must still see the values passed. */
#include <sched.h>
#include <stddef.h>

typedef struct {
    int x, y;
} small;

typedef struct {
    long a, b, c, d, e;
} large;

typedef void (*joiner_fn)(int);

/* Exported by the program. */
joiner_fn bug0345y_keep(small s, large l);

/* The structs passed (external, so that their overwriting is kept). */
small bug0345y_small_arg;
large bug0345y_large_arg;

static int scrubbed;
/* Calls of bug0345y_scrubbed: the handshake that makes the thread yield
 * at least once. */
static int checks;
static joiner_fn joiner;

/* Fills a large frame below the caller's with a pattern: the stack where
 * the trampoline of the call that has returned kept its copy of a struct
 * passed in registers. Not inlined: its frame must be below the caller's. */
__attribute__((noinline)) void bug0345y_scrub_stack(void) {
    volatile unsigned char frame[16384];
    for (size_t i = 0; i < sizeof frame; i++) {
        frame[i] = 0x5a;
    }
}

/* Takes a struct in memory: the caller writes it to its outgoing argument
 * area, where the struct of its earlier call was. Not inlined, and the
 * memory clobber keeps the caller's writes to that area. */
__attribute__((noinline)) void bug0345y_scrub_args(large l) {
    __asm__ volatile("" ::: "memory");
    volatile long sum = l.a + l.b + l.c + l.d + l.e;
    (void)sum;
}

/* In the function that made the call (not in a function of its own, whose
 * outgoing argument area would be below the caller's). */
#define OVERWRITE()                                                   \
    do {                                                              \
        bug0345y_small_arg = (small){-1, -1};                         \
        bug0345y_large_arg = (large){-1, -1, -1, -1, -1};             \
        bug0345y_scrub_args(bug0345y_large_arg);                      \
        bug0345y_scrub_stack();                                       \
    } while (0)

void bug0345y_call_small(void (*f)(small)) {
    bug0345y_small_arg = (small){11, 22};
    f(bug0345y_small_arg);
    OVERWRITE();
}

void bug0345y_call_large(void (*f)(large)) {
    bug0345y_large_arg = (large){31, 32, 33, 34, 35};
    f(bug0345y_large_arg);
    OVERWRITE();
}

/* Calls the export; the thread it starts waits for `bug0345y_scrubbed`. */
void bug0345y_call_export(void) {
    bug0345y_small_arg = (small){41, 42};
    bug0345y_large_arg = (large){51, 52, 53, 54, 55};
    joiner = bug0345y_keep(bug0345y_small_arg, bug0345y_large_arg);
    /* Wait until the thread has checked once (it saw 0, so it yields),
     * then overwrite: no sleep, the order follows from this handshake
     * alone. */
    while (__atomic_load_n(&checks, __ATOMIC_SEQ_CST) < 1) {
        sched_yield();
    }
    OVERWRITE();
    __atomic_store_n(&scrubbed, 1, __ATOMIC_SEQ_CST);
}

int bug0345y_scrubbed(void) {
    int v = __atomic_load_n(&scrubbed, __ATOMIC_SEQ_CST);
    __atomic_fetch_add(&checks, 1, __ATOMIC_SEQ_CST);
    return v;
}

joiner_fn bug0345y_joiner(void) { return joiner; }
