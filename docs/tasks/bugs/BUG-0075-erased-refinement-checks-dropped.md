# BUG-0075: `--contracts=check` が消去される引数の洗練を W0507 で「実行時に検査する」と言いながら検査しない

- 状態: todo
- 重大度: major
- 発見箇所: FEAT-0305 (v2 の `requires` を関数全体の事前条件にする調査)
- 関連: FEAT-0305, FEAT-0233, FEAT-0234

## 現象

多重度 0 の仮引数の部分集合型 (legacy の `requires` が最後の明示的な仮引数を洗練し、それが消去される仮引数のとき・v2 の
`erased n : refined(k : Int | k > 0)`) を示せないと、`--contracts=check` は W0507 (「checked at run time」) を出すが、
実行時には検査しない。印 `primRefine` は消去される引数の中で `checkContract` に置き換わり、引数ごと lowering で消える。
違反しても止まらず、関数の本体はその洗練を仮定したまま実行される (本体が洗練で証明した除算・添字の検査の除去は、検査なしに
実行される)。

```text
$ cirka run --contracts=check Main.cirka
warning[W0507]: checked at run time: cannot verify the refinement `a > 0`
 --> Main.cirka:8:18
  |
8 | useIt a = pick a Z
  |                  ^ in `Main.useIt`
-3
```

(`useIt (0 - 3)` は `a > 0` に違反するので、「contract violated in `Main.useIt`」で止まるはず。)

型の中・`let 0` の値など、消去される位置の値の洗練も同じく検査ごと落ちる (`RefineSite::erased`)。

v2 の `requires` (FEAT-0305、12-cirkalang.md §9.1 の設計判断 25) は、証明の引数が消去されるので適用の前の正格な `let` で
検査する (`--contracts=check` で検査が落ちない)。呼び出し側の消去される変数を使う検査は E0501 にした。

## 再現手順

```cirka
module Main

pick : (x : Int) -> (0 n : Nat) -> Int
  requires x > 0
pick x n = x

useIt : Int -> Int
useIt a = pick a Z

main : IO ()
main = printInt (useIt (0 - 3))
```

v2 (`cirka run --syntax=v2 --contracts=check`。`3` を出力する):

```cirka
fn half(erased n : refined(k : Int | k > 0), x : Int) -> Int { x }

fn useIt(a : Int) -> Int { half a 3 }

fn main() -> IO () { do { printInt (useIt (0 - 3)) } }
```

```sh
cirka run --contracts=check Main.cirka
```

## 期待される動作

W0507 を出した義務は実行時に検査する。述語が実行時の値だけを使うなら (上の 2 つ)、v2 の `requires` と同じく消去される
引数の外 (適用の前) で検査する。述語が消去される値を使って検査できないなら、`check` でも E0501 にする (W0507 で検査すると
言わない)。

## 原因

`cirkalang-check` の `refine::check` は、`RefineSite::erased` の印 (消去される引数・位置) を、示せなければほかの印と同じく
W0507 にして `unproved` に入れる (実行時に使えない消去される変数の E0501 は、消去されない印だけに出す)。`refine::insert` は
印を `checkContract` に置き換えるが、消去される引数の中なので lowering が引数ごと捨てる。

## 修正

- [ ] 回帰テストを追加 (legacy と v2。`--contracts=check` で止まること・E0501)
- [ ] 修正

案: 消去される引数の印は、適用の前の正格な `let` に検査を出す (v2 の事前条件の `refine::insert` と同じ。印の値は消去されるので
`checkContract {a} p msg v` の値を引数の代わりに使えない)。述語が消去される値を使えば E0501 (FEAT-0305 で加えた
「cannot be checked at run time: it uses the erased `m`」)。型の中など消去される位置の印は、検査できないので E0501 か、
W0507 の文言を変える。

## メモ

- FEAT-0305 の調査で、legacy の `requires` (最後の明示的な仮引数の洗練) が最後の仮引数が消去される関数で検査を失うことの
  一部として見つけた。v2 の `requires` を関数全体の事前条件にした理由の一つ (ADR-156)。
