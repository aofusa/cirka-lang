// bindgen: --file=*/names.h
// C names that are not CirkaLang names, and C names that the names made
// by the printer would meet (BUG-0084). Characters that CirkaLang names
// do not have (`$`, which clang accepts, and letters outside ASCII) become
// `_`, and a type whose name has a digit after its leading `_`s takes a
// `C_`; such functions are skipped. The constructor `MkT` of a struct,
// union or enum `T` and the functions `dyn_T` and `wrap_T` of a function
// pointer type miss the C names: the C declarations keep theirs.

int a$b(int x$y);
int café(int été);
int _6f(int _7p, int x$y);

/* Entity kinds of a foreign import, here C names (`static dynamic`). */
int dynamic(int x);
int wrapper(int x);

struct t$u {
    int f$g;
    int f_g;
    int é;
};

typedef int größe;

enum e$num { E$A = 1, b$c = 2, E_A = 3, b_c = 4 };

#define K$1 3
#define K_1 5

struct _1abc {
    int x;
};

/* Meets `_1abc`, which is `C_1abc` too. */
struct C_1abc {
    int y;
};

enum _2e { _3c = 1 };

typedef int _4t;

#define _5K 7

/* Taken before the struct: the struct moves. */
typedef int MkPoint;

struct point {
    int x;
};

union size {
    int w;
    float f;
};

/* Taken after the union: the constant moves. */
#define MkSize 4

enum color { MkColor = 1 };

typedef int (*cb)(int);

int dyn_Cb(int x);
int wrap_Cb(int x);
int dyn_Cb_(int x);
