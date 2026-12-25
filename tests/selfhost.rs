//! The library of the selfhost compiler (FEAT-0314, docs/design/17-selfhost.md
//! §2): `selfhost/lib/Prelude.names` is the list of the real Prelude's public
//! names, and the modules of `selfhost/lib/` only define names that the real
//! library defines too.

use cirka_diagnostics::FileId;
use cirka_testkit::repo_root;
use cirkalang_syntax::ast::{DeclKind, Module};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The public names a module defines: functions, primitives, types,
/// constructors, traits and their methods.
fn public_names(m: &Module) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for d in &m.decls {
        if d.private {
            continue;
        }
        match &d.kind {
            DeclKind::Sig { names, .. } => {
                out.extend(names.iter().map(|(n, _)| n.clone()));
            }
            DeclKind::Prim { name, .. } => {
                out.insert(name.clone());
            }
            DeclKind::Data(data) => {
                out.insert(data.name.clone());
                out.extend(
                    data.cons
                        .iter()
                        .filter(|c| !c.private)
                        .map(|c| c.name.clone()),
                );
            }
            DeclKind::Trait(t) => {
                out.insert(t.name.clone());
                for item in &t.items {
                    if let DeclKind::Sig { names, .. } = &item.kind {
                        out.extend(names.iter().map(|(n, _)| n.clone()));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Parses the v2 module at `path`; any syntax error fails the test.
fn parse(path: &Path) -> Module {
    let src = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let (m, errs) = cirkalang_syntax::parse_v2(FileId(0), &src);
    let messages: Vec<&str> = errs.iter().map(|d| d.message.as_str()).collect();
    assert!(
        errs.is_empty(),
        "{} has syntax errors: {messages:?}",
        path.display()
    );
    m
}

#[test]
fn prelude_names_is_the_list_of_the_real_prelude() {
    let root = repo_root();
    let real = public_names(&parse(&root.join("lib/cirkalang/core/Prelude.cirka")));
    let file = root.join("selfhost/lib/Prelude.names");
    let text = std::fs::read_to_string(&file).unwrap();
    let listed: Vec<&str> = text.lines().collect();
    let listed_set: BTreeSet<String> = listed.iter().map(|s| s.to_string()).collect();
    let missing: Vec<&String> = real.difference(&listed_set).collect();
    let gone: Vec<&String> = listed_set.difference(&real).collect();
    assert!(
        missing.is_empty() && gone.is_empty(),
        "selfhost/lib/Prelude.names is out of date with lib/cirkalang/core/Prelude.cirka: \
         names to add: {missing:?}; names to remove: {gone:?}"
    );
    // One name per line, in the order of the bytes, each once, so that a
    // change of the Prelude is a small diff.
    let ordered: Vec<&str> = real.iter().map(String::as_str).collect();
    assert_eq!(
        listed, ordered,
        "Prelude.names must be sorted, without duplicates"
    );
}

/// The `.cirka` files under `dir`, in sorted order.
fn cirka_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            cirka_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "cirka") {
            out.push(p);
        }
    }
}

/// The module of the real library that `lib/<rel>` is the subset of.
fn real_counterpart(rel: &Path) -> PathBuf {
    let root = repo_root().join("lib/cirkalang");
    if rel.starts_with("Std") {
        root.join("std").join(rel)
    } else {
        root.join("core").join(rel)
    }
}

#[test]
fn selfhost_library_reads_with_the_real_parser_and_defines_real_names() {
    let lib = repo_root().join("selfhost/lib");
    let mut files = Vec::new();
    cirka_files(&lib, &mut files);
    assert!(
        files.len() >= 6,
        "the library of the selfhost compiler is missing: {files:?}"
    );
    for file in files {
        let rel = file.strip_prefix(&lib).unwrap();
        let ours = public_names(&parse(&file));
        let real = public_names(&parse(&real_counterpart(rel)));
        let extra: Vec<&String> = ours.difference(&real).collect();
        assert!(
            extra.is_empty(),
            "{} defines public names that the real module does not: {extra:?}",
            rel.display()
        );
    }
}
