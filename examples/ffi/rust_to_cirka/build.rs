//! Links the static CirkaLang library that build.sh made, and turns the
//! layout of `struct Point` in its generated header into constants, which
//! `src/main.rs` checks its `#[repr(C)]` struct against at compile time.

use std::env;
use std::fs;
use std::path::PathBuf;

/// The numbers of the `_Static_assert` that `cirka build --emit-header`
/// writes for `struct Point`: its size, its alignment and the offsets of
/// its fields.
struct Layout {
    size: usize,
    align: usize,
    x: usize,
    y: usize,
}

fn layout_of_point(header: &str) -> Layout {
    let line = header
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("_Static_assert(sizeof(struct Point)"))
        .expect("the header has no _Static_assert for struct Point");
    // `_Static_assert(<a> == N && <b> == M, "the layout of struct Point");`
    let body = line
        .trim_start_matches("_Static_assert(")
        .split(", \"")
        .next()
        .expect("a _Static_assert without a condition");
    let (mut size, mut align, mut x, mut y) = (None, None, None, None);
    for clause in body.split(" && ") {
        let (what, value) = clause
            .rsplit_once(" == ")
            .unwrap_or_else(|| panic!("cannot read `{clause}` of the header"));
        let value: usize = value
            .trim()
            .parse()
            .unwrap_or_else(|_| panic!("`{value}` is not a number"));
        match what.trim() {
            "sizeof(struct Point)" => size = Some(value),
            "_Alignof(struct Point)" => align = Some(value),
            "offsetof(struct Point, x)" => x = Some(value),
            "offsetof(struct Point, y)" => y = Some(value),
            other => panic!("unexpected `{other}` in the layout of struct Point"),
        }
    }
    let get =
        |v: Option<usize>, what: &str| v.unwrap_or_else(|| panic!("the header has no {what}"));
    Layout {
        size: get(size, "sizeof"),
        align: get(align, "_Alignof"),
        x: get(x, "offsetof x"),
        y: get(y, "offsetof y"),
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=CIRKA_FFI_LIB_DIR");
    let dir = match env::var_os("CIRKA_FFI_LIB_DIR") {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => {
            panic!("set CIRKA_FFI_LIB_DIR to the directory of libdemo.a and demo.h (build.sh does)")
        }
    };
    let header_path = dir.join("demo.h");
    let archive = dir.join("libdemo.a");
    println!("cargo:rerun-if-changed={}", header_path.display());
    println!("cargo:rerun-if-changed={}", archive.display());
    assert!(archive.is_file(), "{} does not exist", archive.display());

    // The link order (docs/design/08-ffi.md §10.1): the Cirka archive, then
    // libm and libpthread. A C host also puts `-lm` before the archive, so
    // that the math functions of the Cirka code are libm's and not the weak
    // copies in the runtime's archive (BUG-0154). Stable Rust cannot keep a
    // library that nothing refers to yet (rustc links with `--as-needed`, and
    // the `-as-needed` modifier is nightly-only), so here they may be the
    // weak copies: the same functions to within an ulp, and the example
    // prints three decimals.
    println!("cargo:rustc-link-search=native={}", dir.display());
    println!("cargo:rustc-link-lib=static=demo");
    println!("cargo:rustc-link-lib=dylib=m");
    println!("cargo:rustc-link-lib=dylib=pthread");

    let header = fs::read_to_string(&header_path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", header_path.display()));
    let l = layout_of_point(&header);
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR")).join("layout.rs");
    let text = format!(
        "pub const HEADER_POINT_SIZE: usize = {};\n\
         pub const HEADER_POINT_ALIGN: usize = {};\n\
         pub const HEADER_POINT_X: usize = {};\n\
         pub const HEADER_POINT_Y: usize = {};\n",
        l.size, l.align, l.x, l.y
    );
    fs::write(&out, text).unwrap_or_else(|e| panic!("cannot write {}: {e}", out.display()));
}
