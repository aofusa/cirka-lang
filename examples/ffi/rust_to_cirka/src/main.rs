//! Rust calls a CirkaLang library through the C ABI (FEAT-1041,
//! docs/design/08-ffi.md §10). The declarations are written by hand from
//! the generated header demo.h; the layout of `Point` is checked against
//! the header's own `_Static_assert` (build.rs reads it) when this compiles.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::mem::{align_of, offset_of, size_of};

// HEADER_POINT_SIZE, _ALIGN, _X and _Y: the numbers of demo.h.
include!(concat!(env!("OUT_DIR"), "/layout.rs"));

/// `struct Point` of demo.h.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Point {
    x: f64,
    y: f64,
}

const _: () = {
    assert!(size_of::<Point>() == HEADER_POINT_SIZE);
    assert!(align_of::<Point>() == HEADER_POINT_ALIGN);
    assert!(offset_of!(Point, x) == HEADER_POINT_X);
    assert!(offset_of!(Point, y) == HEADER_POINT_Y);
};

unsafe extern "C" {
    fn cirka_rt_init() -> c_int;
    fn cirka_rt_shutdown() -> c_int;
    fn demo_add(a: i64, b: i64) -> i64;
    fn demo_mul(a: c_int, b: c_int) -> c_int;
    fn demo_sum(xs: *mut f64, n: usize) -> f64;
    fn demo_scale(xs: *mut f64, n: usize, k: f64);
    fn demo_point_norm(p: *mut Point) -> f64;
    fn demo_point_scale(p: *mut Point, k: f64);
    fn demo_point_add(a: Point, b: Point) -> Point;
    fn demo_apply_twice(f: extern "C" fn(c_int) -> c_int, x: c_int) -> c_int;
    fn demo_each(xs: *mut f64, n: usize, cb: extern "C" fn(*mut c_void, f64), ctx: *mut c_void);
    fn demo_greet(name: *const c_char, out: *mut c_char, cap: usize) -> c_int;
}

extern "C" fn triple(x: c_int) -> c_int {
    3 * x
}

/// The callback of `demo_each`: adds into the `f64` that `ctx` points to.
extern "C" fn accumulate(ctx: *mut c_void, v: f64) {
    // SAFETY: `run` passes the address of a live `f64` as the context.
    unsafe { *ctx.cast::<f64>() += v };
}

/// Counts the checks that do not hold.
struct Checks(u32);

impl Checks {
    fn that(&mut self, ok: bool, what: &str) {
        if !ok {
            eprintln!("check failed: {what}");
            self.0 += 1;
        }
    }
}

/// Calls every export; the runtime is initialized.
fn run(c: &mut Checks) {
    // SAFETY: the exports have the C signatures of demo.h; the pointers
    // point to live memory of the right size, which Cirka only reads and
    // writes during the call.
    unsafe {
        println!("demo_add(40, 2) = {}", demo_add(40, 2));
        println!("demo_mul(6, -7) = {}", demo_mul(6, -7));
        c.that(demo_add(40, 2) == 42 && demo_mul(6, -7) == -42, "scalars");

        let mut xs = [1.5, 2.5, 3.0, 4.0];
        println!("demo_sum = {:.3}", demo_sum(xs.as_mut_ptr(), xs.len()));
        demo_scale(xs.as_mut_ptr(), xs.len(), 2.0);
        println!(
            "scaled = {:.3} {:.3} {:.3} {:.3}",
            xs[0], xs[1], xs[2], xs[3]
        );
        c.that(xs == [3.0, 5.0, 6.0, 8.0], "demo_scale");

        let mut p = Point { x: 3.0, y: 4.0 };
        println!("demo_point_norm = {:.3}", demo_point_norm(&mut p));
        demo_point_scale(&mut p, 2.0);
        println!("point = ({:.3}, {:.3})", p.x, p.y);
        let r = demo_point_add(p, Point { x: 0.5, y: -1.0 });
        println!("demo_point_add = ({:.3}, {:.3})", r.x, r.y);
        c.that(r == Point { x: 6.5, y: 7.0 }, "demo_point_add");

        println!(
            "demo_apply_twice(triple, 5) = {}",
            demo_apply_twice(triple, 5)
        );
        c.that(demo_apply_twice(triple, 5) == 45, "demo_apply_twice");
        let mut total = 0.0f64;
        demo_each(
            xs.as_mut_ptr(),
            xs.len(),
            accumulate,
            (&mut total as *mut f64).cast(),
        );
        println!("demo_each total = {total:.3}");
        c.that(total == 22.0, "demo_each");

        let name = CString::new("Rust").expect("no NUL in the name");
        let mut buf: [c_char; 64] = [0; 64];
        let n = demo_greet(name.as_ptr(), buf.as_mut_ptr(), buf.len());
        let greeting = CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned();
        println!("demo_greet = {n} \"{greeting}\"");
        c.that(n == 12 && greeting == "Hello, Rust!", "demo_greet");
    }
}

fn main() {
    // SAFETY: the C API of cirka_lib.h; one init, matched by one shutdown.
    if unsafe { cirka_rt_init() } != 0 {
        eprintln!("cirka_rt_init failed");
        std::process::exit(1);
    }
    let mut checks = Checks(0);
    run(&mut checks);
    // SAFETY: as above; no Cirka code runs afterwards.
    let code = unsafe { cirka_rt_shutdown() };
    println!("cirka_rt_shutdown = {code}");
    if code != 0 || checks.0 != 0 {
        std::process::exit(1);
    }
}
