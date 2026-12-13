//! Hints for names that other languages use (FEAT-0306, ADR-162): when a
//! name like these is not defined, the help names what CirkaLang writes
//! instead. A name that the program defines never gets here.

/// The hint for the undefined name `n`: the help, and the replacement of
/// the name when it is exact.
pub(crate) fn foreign_name(n: &str) -> Option<(String, Option<&'static str>)> {
    let did_you_mean =
        |t: &'static str, exact: bool| Some((format!("did you mean `{t}`?"), exact.then_some(t)));
    match n {
        "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "long" | "short" => Some((
            "did you mean `Int`? (`Int` is the 64-bit integer)".into(),
            Some("Int"),
        )),
        "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "unsigned" => did_you_mean("UInt", true),
        "f32" | "f64" | "double" => did_you_mean("Float", true),
        "str" => did_you_mean("String", true),
        "Vec" | "Vector" | "ArrayList" => Some((
            "did you mean `List`? (`Data.Array` has arrays)".into(),
            None,
        )),
        "Option" => did_you_mean("Maybe", false),
        "true" => did_you_mean("True", true),
        "false" => did_you_mean("False", true),
        "None" | "null" | "nil" | "NULL" | "undefined" => did_you_mean("Nothing", false),
        "Some" => did_you_mean("Just", true),
        "println" | "print_string" | "puts" => did_you_mean("putStrLn", false),
        "len" => did_you_mean("length", false),
        "return" => Some((
            "there is no `return`: the value of a block is its last expression; drop `return` (in `do`, use `pure`)"
                .into(),
            None,
        )),
        "mut" => Some(("values are immutable: drop `mut`".into(), Some(""))),
        "!=" => Some(("inequality is `/=`: `x /= 0`".into(), Some("/="))),
        "+=" | "-=" | "*=" => Some((
            "bindings are immutable: bind a new name, `let x2 = x + 1;`".into(),
            None,
        )),
        "&" => Some((
            "values are passed as they are (`length xs`); to lend a value, `borrow xs as b { … }`"
                .into(),
            Some(""),
        )),
        "//" => Some(("if this is a comment, it starts with `--`".into(), None)),
        _ => None,
    }
}
