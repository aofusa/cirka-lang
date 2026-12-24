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
- CirkaLang の名前にない文字の名前 (項目 4・5 のレビューで見つけた): clang は C の識別子に `$` (GNU 拡張) と ASCII 以外の文字を
  許すが、`a$b : (x$y : CInt) -> IO CInt`・`struct T$u`・`E$A = 1`・`const K$1`・`café : (_été : CInt) -> …` のように
  そのまま書き、E1002「expected `:`, found `$`」・E1001「unexpected character `é`」。先頭の `_` の後が数字の名前
  (`struct _1abc`・`enum _2e { _3c }`・`typedef int _4t`・`#define _5K`) は、型・定数の名前が `1abc` などになり E1001
  「invalid number literal」。
- プリンタが作る名前と重なる C の名前 (項目 4・5 のレビューで見つけた): 構造体・共用体・列挙 `T` の構成子 `MkT` と同じ名前の
  型・定数・列挙定数 (`struct point` と `typedef int MkPoint`) は E1103「`MkPoint` is defined more than once」。関数ポインタの型
  `T` の `dyn_T`・`wrap_T` と同じ名前の C の関数 (`typedef int (*cb)(int)` と `int dyn_Cb(int)`) も E1103。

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

```c
int a$b(int x$y);
struct t$u { int f$g; };
int café(int été);
struct _1abc { int x; };
typedef int MkPoint;
struct point { int x; };
typedef int (*cb)(int);
int dyn_Cb(int x);
```

## 期待される動作

出力はどの C の名前と型でもコンパイルできる。予約語の名前のフィールド・引数は後ろに `_` を付け、その名前の関数は飛ばす
(注釈)。CirkaLang は可変長の関数型を書けないので、型の中の可変長の関数型は同じ ABI のコードのポインタ `FunPtr ()` にして
注釈を付ける。構造体のフィールドの名前は、ほかのフィールドともそのアクセサとも重ならない。CirkaLang の名前にない文字は
`_` にし、型・定数の名前は数字で始めない (その名前の関数は飛ばす)。プリンタが作る名前 (構造体・共用体・列挙の構成子
`MkT`、関数ポインタの型の `dyn_T`・`wrap_T`) は C の宣言の名前と重ならない。

## 原因

- `crates/cirka-bindgen/src/print_cirka.rs` の予約語の表に、v0.0.2 (`deriving`) と v0.0.4 (`decreasing`) で加わった予約語がない
  (字句解析器の予約語の一覧と比べる試験がなかった)。
- `Printer::ty` が型の中の関数型を extern の関数の宣言と同じ `sig` で書き、可変長なら `... -> ` を書く。
- フィールドの名前をフィールドごとに `field_name` で決め、同じ構造体のほかのフィールドとアクセサ (`S.f`・`S.set_f`・
  `S.ptr_f`、cirkalang-syntax の `cextern.rs`) と比べない。
- 名前の文字を確かめない: `lower_ident` は最初の文字だけを見、`field_name` と型の名前の `capitalized` (print_hs と共通) は
  C の名前の文字をそのまま使い、`capitalized` は先頭の `_` を除いて数字から始まる名前を作る。
- `Printer::new` は構成子 `MkT` (cextern.rs の `con_name`) を型・定数・列挙定数の名前空間に予約せず、`dyn_T`・`wrap_T` を
  C の関数の名前と比べない。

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
- 項目 4・5 のレビューの修正 (CirkaLang の名前にない文字): CirkaLang の名前にない文字 (`$`・ASCII 以外の文字) は `_` に
  する (`ascii_name`)。フィールド・引数は `f$g` → `f_g`、`été` → `_t_`、`é` → `__` (C の名前をそのまま使うフィールドが先に名前を
  取るのはこれまでどおり: `f$g`・`f_g` は `f_g_`・`f_g`)。型・定数・列挙定数は `upper_name` で、先頭の `_` を除いて先頭を
  大文字にし、数字で始まるなら `C_` を付け (`_1abc` → `C_1abc`)、何も残らなければ `Anon`。その名前の関数は飛ばす (注釈。
  `lower_ident` がすべての文字を見る)。試験: 単体テスト `names_outside_cirkalang`、新しい gen のケース `tests/bindgen/gen/names.h`
  (`.cirka`・`.v2.cirka`。aCHC の出力は同じ名前で壊れるので BUG-0087 に起票し、このケースは `// achc: BUG-0087` で `.hs` を
  作らない)。
- 項目 4・5 のレビューの修正 (プリンタが作る名前): 構造体・共用体・列挙は、その名前と構成子 `Mk<名前>` の両方が空いている名前に
  する (先に C の宣言が `MkPoint` を取れば `struct point` は `Point_`、後の宣言は `MkSize_` などに `_` を足す)。`dyn_T`・`wrap_T` は
  C の関数とほかの `dyn_`・`wrap_` と重ならないまで `_` を足す (C の関数は C の名前 (シンボル) のまま: `dyn_Cb` があれば
  `dyn_Cb_`)。試験: 単体テスト `made_names_miss_the_c_names`、`names.h` の後半。
- 項目 4・5 のレビューの修正の前の `cirka` の `names.h` の出力は、両構文で `cirka check --extern-items=all` が E1001・E1002
  (名前の文字)、E1103・E1108 (作る名前) で失敗し、修正の後は通る。`vulkan_core.h` から両構文で生成し直したモジュールは、
  修正の前とバイト単位で同じ (ヘッダのパスを書く 1 行目を除く。ホストの libclang 18)。ほかの gen の期待出力も変わらない。
- 試験: `bindgen_golden` の `keywords.h` (`.cirka`・`.hs`)、cirka-bindgen の単体テスト `field_names_are_unique`・
  `variadic_function_types_are_code_pointers`・`names_and_types`。`vulkan_core.h` から生成し直した `Vulkan/Sys.cirka` は
  バイト単位で同じ (ホストの libclang 18 で確かめた)。`features.h`・`extern.h` の生成結果も変わらない。
