/* C side of c_helper_libm_name.cirka (BUG-0290): it defines `j0`, a function
 * of libm (the Bessel function of the first kind, j0(0) = 1), with another
 * value. A native program is linked with `-lm` before the helper (BUG-0028),
 * so the dynamic linker takes libm's `j0`; the interpreter must take the
 * same one. */
double j0(double x) { return 42.0 + x; }
