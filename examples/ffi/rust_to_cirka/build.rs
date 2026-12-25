//! Links the CirkaLang library that build.sh made (the static archive, or the
//! shared object: `CIRKA_FFI_LINK`), and turns the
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

/// How the program links the library: the static archive or the shared
/// object (`CIRKA_FFI_LINK`, which build.sh sets).
enum Link {
    Static,
    Shared,
}

fn link_kind() -> Link {
    match env::var("CIRKA_FFI_LINK").as_deref() {
        Ok("static") => Link::Static,
        Ok("shared") | Err(_) => Link::Shared,
        Ok(other) => panic!("CIRKA_FFI_LINK is `{other}`; use `static` or `shared`"),
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=CIRKA_FFI_LIB_DIR");
    println!("cargo:rerun-if-env-changed=CIRKA_FFI_LINK");
    let dir = match env::var_os("CIRKA_FFI_LIB_DIR") {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => {
            panic!(
                "set CIRKA_FFI_LIB_DIR to the directory of libdemo.a, libdemo.so and demo.h \
                 (build.sh does)"
            )
        }
    };
    let header_path = dir.join("demo.h");
    println!("cargo:rerun-if-changed={}", header_path.display());
    println!("cargo:rustc-link-search=native={}", dir.display());
    match link_kind() {
        Link::Static => {
            // The static archive (docs/design/08-ffi.md §10.1): one object
            // whose only global definitions are the runtime's C API and the
            // exports, so the runtime's `rust_begin_unwind` and
            // `rust_eh_personality` stay out of the link (BUG-0195). It
            // leaves libm, libpthread and libc to the program, which names
            // them after the archive.
            let lib = dir.join("libdemo.a");
            println!("cargo:rerun-if-changed={}", lib.display());
            assert!(lib.is_file(), "{} does not exist", lib.display());
            println!("cargo:rustc-link-lib=static=demo");
            println!("cargo:rustc-link-lib=dylib=m");
            println!("cargo:rustc-link-lib=dylib=pthread");
        }
        Link::Shared => {
            // The shared object exports the runtime's C API and the exports
            // only; it brings libm and libpthread itself. The rpath lets
            // the program find it where build.sh put it.
            let lib = dir.join("libdemo.so");
            println!("cargo:rerun-if-changed={}", lib.display());
            assert!(lib.is_file(), "{} does not exist", lib.display());
            println!("cargo:rustc-link-lib=dylib=demo");
            println!("cargo:rustc-link-arg=-Wl,-rpath,{}", dir.display());
        }
    }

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
