# BUG-0084: `cirka bindgen` がコンパイルできない CirkaLang を出力する C の名前と型がある

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0306 (項目 4 の設計の調査。予約語の名前を集めたヘッダ `tests/bindgen/gen/keywords.h`)
- 関連: FEAT-0306, FEAT-0048, FEAT-0250

## 現象

次の C の宣言から `cirka bindgen` が出力するモジュールは、legacy の構文でもコンパイルできない
(`cirka check --extern-items=all`)。

- `deriving`・`decreasing` という名前のフィールド・引数・関数: `deriving : CInt` などをそのまま書き、
  E1002「expected the name of a field, found keyword `deriving`」「expected the name of a function, found keyword `deriving`」。
- 型の中の可変長の関数型 (可変長の関数へのポインタのフィールド・引数・`typedef`): `FunPtr (CInt -> ... -> IO CInt)` と書き、
  E1002「expected an expression, found `...`」(`...` は extern の関数の宣言の仮引数の並びにしか書けない)。
- 名前を変えたフィールドがほかのフィールドと重なる構造体: `struct clash { int type; int type_; }` は両方を `type_` にする。
  `struct clash { int x; int set_x; }` は、`x` のアクセサ `Clash.set_x` (`S.set_f`) とフィールド `set_x` の取り出し
  `Clash.set_x` が重なる。どちらも E1103 (同じ名前の定義)。

```text
  type Vfn = FunPtr (CInt -> ... -> IO CInt)

  struct Kw where
    deriving : CInt
    decreasing : CInt

  struct Clash where
    type_ : CInt
    type_ : CInt
    x : CInt
    set_x : CInt

  deriving : (x : CInt) -> IO CInt
```

## 再現手順

```c
typedef int (*vfn)(int, ...);
struct kw { int deriving; int decreasing; };
struct clash { int type; int type_; int x; int set_x; };
int deriving(int x);
int call_raw(int (*f)(int, ...), int x);
```

```sh
cirka bindgen --file='*/keywords.h' keywords.h -o Bindings.cirka
cirka check --extern-items=all Main.cirka   # Main は import Bindings だけのプログラム
```

## 期待される動作

出力はどの C の名前と型でもコンパイルできる。予約語の名前のフィールド・引数は後ろに `_` を付け、その名前の関数は飛ばす
(注釈)。CirkaLang は可変長の関数型を書けないので、型の中の可変長の関数型は同じ ABI のコードのポインタ `FunPtr ()` にして
注釈を付ける。構造体のフィールドの名前は、ほかのフィールドともそのアクセサとも重ならない。

## 原因

- `crates/cirka-bindgen/src/print_cirka.rs` の予約語の表に、v0.0.2 (`deriving`) と v0.0.4 (`decreasing`) で加わった予約語がない
  (字句解析器の予約語の一覧と比べる試験がなかった)。
- `Printer::ty` が型の中の関数型を extern の関数の宣言と同じ `sig` で書き、可変長なら `... -> ` を書く。
- フィールドの名前をフィールドごとに `field_name` で決め、同じ構造体のほかのフィールドとアクセサ (`S.f`・`S.set_f`・
  `S.ptr_f`、cirkalang-syntax の `cextern.rs`) と比べない。

## 修正

- [x] 回帰テストを追加 (`tests/bindgen/gen/keywords.h` の生成と `cirka check --extern-items=all`、プリンタの単体テスト)
- [x] 修正

## メモ

- `vulkan_core.h`・`math.h` と既存の生成の試験 (`features.h`・`extern.h`) はどれにも当たらない。
- 項目 4 (FEAT-0306) の v2 の出力は同じ仕組みで、v2 だけの予約語も避ける (ADR-160)。
- 修正: 予約語の表に `deriving`・`decreasing` を加え、字句解析器の `Kw::ALL` (cirkalang-syntax) のすべての予約語を持つことを
  `tests/bindgen.rs` の `bindgen_reserves_every_keyword` で確かめる。型の中の可変長の関数型は `FunPtr () {- a variadic function
  type -}` (`dyn_`・`wrap_` は以前から出さない)。フィールドの名前は `field_names` で決める (C の名前をそのまま使えるものが先に
  名前を取り、名前を変えるものは空いている名前まで `_` を足す: `type__`・`type_`、`x`・`set_x_`。共用体は名前どうしだけ)。
- 試験: `bindgen_golden` の `keywords.h` (`.cirka`・`.hs`)、cirka-bindgen の単体テスト `field_names_are_unique`・
  `variadic_function_types_are_code_pointers`・`names_and_types`。`vulkan_core.h` から生成し直した `Vulkan/Sys.cirka` は
  バイト単位で同じ (ホストの libclang 18 で確かめた)。`features.h`・`extern.h` の生成結果も変わらない。
