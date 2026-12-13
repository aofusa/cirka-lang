# BUG-0076: 種が型の変数の仮引数を多重度 ω にして型で使うと、Core Lint の内部エラーになる

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0305 (v2 の型変数の宣言のレビュー)
- 関連: FEAT-0305, FEAT-0306, BUG-0072

## 現象

関数の仮引数の種が型の変数 (`k`) で、多重度が ω (実行時に渡す) のとき、その変数を `Type` にして呼ぶと、型 (`Int` など) を
実行時の値として渡すことになり、型検査を通った後の Core Lint で内部エラーになる。legacy と v2 の両方の構文で起きる
(FEAT-0305 の前から。main の `cirka` でも同じ)。

```text
internal compiler error: Core Lint after lowering: Core Lint: in `Main.main`: unknown global `Prelude.Int`
  = note: this is a bug in the compiler; please report it with the input program
```

## 再現手順

legacy:

```cirka
module Main

h : (k : Type) -> (a : k) -> Int
h _ _ = 1

main : IO ()
main = printInt (h Type Int)
```

v2 (`--syntax=v2`):

```cirka
module Main;

data P(k : Type, a : k) { MkP; }

fn f[implicit k : Type, many a : k](p : P k a) -> Int { 1 }

fn main() -> IO () { printInt (f (MkP : P Type Int)) }
```

```sh
cirka build Main.cirka            # legacy
cirka build --syntax=v2 Main.cirka
```

`many a : k` を `implicit a : k` (関数の角括弧では多重度 0) にすると通る。

## 期待される動作

型は実行時に存在しないので、型を多重度 ω の仮引数に渡す適用を、ソース位置付きの診断で拒否する。FEAT-0305 で `impl` の変数に
加えた使う所の検査 (E1240「a type is passed at runtime」) と同じ扱いにし、内部エラーにしない。

## 原因

`cirkalang-elab` の関数の適用は、多重度 ω の仮引数に渡す値が型かどうかを検査しない (E1240 の検査があるのは、FEAT-0305 で
加えたインスタンスの変数の使う所と、宣言の所だけ)。種が型の変数のとき、宣言の所では種が分からないので検査できず、呼び出しで
`k` が `Type` になって初めて型を実行時に渡すことが分かる。Core への変換は型の引数をそのまま値として渡し、Core Lint が大域の
`Prelude.Int` を値として見つけられずに止まる。

## 修正

- [x] 回帰テストを追加 (legacy と v2 の両方。`tests/cirkalang/fail/` に置き、E1240 を期待する)
- [x] 修正 (FEAT-0306 の項目 1、ADR-159、12-cirkalang.md §9.1 の設計判断 28)

推敲器 (`cirkalang-elab` の `elab/runtime_types.rs`) は、多重度 0 でない仮引数に型を渡す適用を、適用の所で E1240「a type is
passed at runtime to `Main.h`」にする。明示的な引数は検査した後に、仮引数の型 (whnf) が種なら報告し、メタ変数なら定義の終わりに
もう一度見る。多重度 ω と宣言した暗黙の引数は、メタ変数が解けた定義の終わりに見る。引数の検査で誤りを報告したとき、型・消去
される値の中、型を値に持つ定義 (lowering が残さない) の本体では検査しない。注は「`Main.h` takes `a` at run time, and here `a`
is the type `Int`; types do not exist at runtime」、案内は構文によらない「make the parameter `a` of `Main.h` erased
(multiplicity 0), or do not pass a type here」(関数か仮引数の名が分からなければ一般的な案内)。

- 回帰テスト: `tests/cirkalang/fail/type/type_at_runtime.cirka` (legacy。`h Type Int`・`const 1 Int`・`[ty True]`・
  `xs : List Type` の `[Int]`)・`type_at_runtime_v2.cirka` (v2 の `[many a : k]`)、通るものの
  `tests/cirkalang/run/v010/types_at_compile_time.cirka` (`h Int 3` と、型を値に持つ定義の本体の `konst Type Int`)、推敲器の
  単体テスト `types_passed_at_runtime_are_reported`。

レビュー (FEAT-0306 の項目 1) で、実行時の `let` に型を束縛する所 (`let t = Int in 1`・`do` の `let`・型を返す関数の束縛) と
`case` で型を照合する所 (`case Int of _ => 1`) が、同じ内部エラー (「Core Lint after lowering: unknown global `Prelude.Int`」。
項目 1 の前から) のままだったので、書いた所で E1240 にした (2a603e0): 「a type is bound at runtime to `t`」(注「in code that
runs, `t` is bound to the type `Int`; types do not exist at runtime」、案内「make the binding of `t` erased (multiplicity 0), or
use the type only in types」) と「a type is matched at runtime」(案内「a type exists only at compile time: match on a value
instead」)。多重度 0 の `let`・型・消去される値の中と、型を値に持つ定義の本体は対象外。回帰テストは
`tests/cirkalang/fail/type/type_bound_at_runtime.cirka`。

案: 適用の推敲 (`infer_app` の明示的な引数の検査の後) で、仮引数の多重度が ω で、実引数の型 (正規化した型) が種 (`Type` など)
なら E1240 にする。インスタンスの使う所の検査 (`impl_sig` の後の E1240) と文言・案内をそろえる (「仮引数を `erased` にする」)。

## メモ

- BUG-0072 (`impl` の変数の種を `_` にすると ω になる) と同じ内部エラーの文言だが、こちらは利用者が明示した ω の関数の仮引数で、
  `impl` を通らない。
