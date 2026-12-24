# BUG-0085: extern の構造体のフィールドの未定義の型が、同じ所に 5 回報告される

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0306 (項目 4 の設計の調査)
- 関連: FEAT-0306, FEAT-0250

## 現象

extern のブロックの構造体のフィールドの型に定義されていない名前を書くと、同じ E1101 が同じ位置に 5 回出る
(legacy と v2 の両方)。

```text
error[E1101]: `Foo` is not defined
 --> Main.cirka:7:9
  |
7 |     a : Foo
  |         ^^^ not in scope
error[E1101]: `Foo` is not defined
 --> Main.cirka:7:9
  |
7 |     a : Foo
  |         ^^^ not in scope
(同じものがあと 3 回)
```

## 再現手順

```cirka
module Main

import Foreign

extern "C" where
  struct S where
    a : Foo

main : IO ()
main = pure ()
```

```sh
cirka check Main.cirka
```

v2 の `extern "C" { struct S { a : Foo; } }` (`cirka check --syntax=v2`) も同じ。

## 期待される動作

E1101 を 1 回だけ報告する。

## 原因

extern の構造体は AST の上で展開され (`cirkalang-syntax` の `cextern.rs`)、フィールドの型が構築子と `S.a`・`S.set_a`・
`S.ptr_a` などの生成した宣言の型に写される。名前解決はそれぞれの写しを別々に解決し、同じ位置の同じ誤りを写しの数だけ報告する。

## 修正

- [x] 回帰テストを追加 (`tests/cirkalang/fail/type/extern_field_unknown.cirka` (legacy)、
  `tests/cirkalang/fail/resolve-v2/extern_field_unknown.cirka` (v2)、`cirka-diagnostics` の
  `dedup_keeps_the_first_of_identical_diagnostics`)
- [x] 修正 (FEAT-0306 の項目 2): `cirka` の `compile` と `compile_package` が、結果の診断から同じコード・主な位置・文言の
  ものを 1 つにまとめる (`cirka_diagnostics::dedup`。最初のものを順に残す)。推敲器が持っていた同じ処理もこの関数にした。

## メモ

- FEAT-0306 の項目 4 の調査で見つけて起票だけした。直すのは診断の強化の項目 2 (FEAT-0306) で、「1 つの誤りに 1 つの診断」の方針で扱う。
