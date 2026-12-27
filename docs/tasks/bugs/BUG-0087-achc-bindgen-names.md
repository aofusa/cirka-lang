# BUG-0087: `achc bindgen` が `$`・ASCII 以外の文字・`_` の後の数字で始まる C の名前で、aCHC がコンパイルできない Haskell を出力する

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0306 (項目 4・5 のレビューの修正。BUG-0084 の CirkaLang の出力の修正を調べたとき)
- 関連: FEAT-0306, FEAT-0048, FEAT-0130, BUG-0084

## 現象

clang は C の識別子に `$` (GNU 拡張、既定で有効) と ASCII 以外の文字 (UTF-8) を許す。`achc bindgen` はそれらの名前を
そのまま Haskell の名前に使い、先頭の `_` を除いて型の名前にするので、出力を aCHC が読めない (CirkaLang の出力は BUG-0084 で直した)。

- `$`: `foreign import ccall "a$b" c_a$b :: …`・`data T$u = T$u { t$u_v :: CInt }`・`c_E$A :: E$num`・`c_K$1 :: CInt` などが
  E0102「expected `::`, found `$`」「expected a declaration, found `$`」。
- ASCII 以外の文字の関数: `foreign import ccall "café" c_café :: CInt -> IO CInt` が E0618「`café` is not a C function name」
  (型・フィールドの名前の ASCII 以外の文字、`s2_é` などは通る)。
- `_` の後が数字の名前: `struct _1abc`・`enum _2e`・`typedef int _4t` の型の名前が `1abc`・`2e`・`4t` になり、E0102
  「expected a type name, found `=`」。

## 再現手順

```c
int a$b(int x$y);
struct t$u { int v; };
enum e$num { E$A = 1 };
#define K$1 3
int café(int été);
struct _1abc { int x; };
```

```sh
achc bindgen --file='*/names.h' names.h -o Names.hs
achc check Main.hs   # Main は import Names だけのプログラム
```

`tests/bindgen/gen/names.h` (BUG-0084 の回帰テスト) がこれらの名前を持つ。

## 期待される動作

出力は aCHC がコンパイルできる。Haskell の名前にならない文字は `_` にし、型の名前が数字で始まらないようにする
(CirkaLang の出力と同じ、BUG-0084)。aCHC の FFI が呼べない名前 (`$`・ASCII 以外の文字) の関数は飛ばす (注釈)。

## 原因

`crates/cirka-bindgen/src/print_hs.rs` の `capitalized` (型の名前) と `c_<名前>`・`<型>_<フィールド>` (値の名前) が C の名前の
文字を確かめない。

## 修正

- [x] 回帰テストを追加 (期待出力 `names.hs` は CI の bless で作る) (`tests/bindgen/gen/names.h` の `// achc:` の行を外し、`CIRKA_BLESS=1` で `names.hs` を作る。
      `bindgen_golden` が `achc_accepts` で確かめる)
- [x] 修正

## メモ

- `tests/bindgen/gen/names.h` は `// achc: BUG-0087` の行を持ち、`bindgen_golden` はその aCHC の出力を書かず確かめない。
- 修正: `print_hs.rs` に `ascii_name` (名前にならない文字を `_`)・`type_name` (先頭の `_` を除き、数字で始まれば `C_`)・`callable_name`
  (aCHC の FFI が呼べる名前: ASCII の英数字と `_`、数字で始まらない) を加えた。値 (`c_<名前>`)・列挙定数・フィールドの名前も
  `ascii_name` を通す。重なる名前は既存の `fresh` が `'` を足す。呼べない名前の関数は注釈で飛ばす。
- 試験: 単体テスト `names_and_literals` に名前の対応を追加。`names.h` の `// achc:` の行を外した。`names.hs` は CI の `CIRKA_BLESS=1` で作り、
  `bindgen_golden` が `achc_accepts` で確かめる。
- レビューの修正: C の関数名が `dynamic`・`wrapper` のとき、`foreign import ccall "dynamic"` は実体の種類と読まれるので、`"static dynamic"` と
  書く (aCHC の `entity` が `static` を受け付ける)。`names.h` に `dynamic`・`wrapper` の関数と、名前が重なる宣言 (`E_A` と `E$A`、`K_1` と `K$1`、
  `C_1abc` と `_1abc`) を加えた。CirkaLang の出力は `fresh` で重なりを避け、`dynamic`・`wrapper` は予約語でない。`.cirka`・`.v2.cirka` の期待出力も bless で変わる。
- CI (2026-12-27):
  - run 52043962304 (9363e20a、bless、lint・unit・misc): `cargo fmt`・`cargo clippy`・単体テストが通る。bless の差分は
    `names.hs` (新規、166 行) と `names.cirka`・`names.v2.cirka` (各 11〜12 行の追加) だけで、8127b31a に入れた。この実行の
    `bindgen_v2_output_passes_fmt_check` の失敗は、bless の前の期待出力と比べたためで、次の実行で通る。
  - run 52049424914 (8127b31a、試験、misc の bindgen): 9 件すべて通る (`bindgen_golden` は `names.hs` を `achc_accepts` で確かめる。
    `bindgen_v2_output_passes_fmt_check`・`bindgen_v2_output_is_formatted` も通る)。
