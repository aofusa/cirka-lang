// bindgen: --file=*/keywords.h
// C names that are words of CirkaLang (BUG-0084, FEAT-0306): fields and
// parameters take a `_` after them and functions are skipped; the v2
// syntax reserves more words than the legacy one. A renamed field that
// would meet another field or its accessors (`set_f`, `ptr_f`) takes more
// `_`s. A variadic function type, which CirkaLang cannot write, is the
// code pointer `FunPtr ()` with a note.
typedef int (*vfn)(int, ...);

struct kw {
    int match;
    int fn;
    int lin;
    int many;
    int erased;
    int implicit;
    int refined;
    int effect;
    int borrow;
    int borrowIO;
    int test;
    int tests;
    int property;
    int deriving;
    int decreasing;
    int as;
    int Upper;
};

struct clash {
    int type;
    int type_;
    int x;
    int set_x;
};

/* A union has no `set_` accessors: nothing to rename. */
union uclash {
    int x;
    int set_x;
};

struct callbacks {
    int (*log)(const char *format, ...);
    vfn typed;
};

int match(int x);
int test(int x);
int deriving(int x);
int ok_fn(int effect, int fn, int type);
int call_raw(int (*f)(int, ...), int x);
int call_typed(vfn f, int x);
