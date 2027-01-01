/* A C library of a program that calls `lgamma` without
 * __declspec(dllimport) (BUG-0352). The UCRT exports lgamma only as data
 * (`lgamma DATA`), so libucrt.a of the mingw form defines only __imp_lgamma,
 * and a plain call can be resolved only by lld's automatic import, as a
 * 32-bit runtime pseudo relocation. No header: the declaration is the one
 * that a C library without dllimport has. Built by
 * scripts/check-mingw-pseudo-reloc.sh; never run. */
double lgamma(double);

double cirka_test_lgamma(double x) {
    return lgamma(x);
}
