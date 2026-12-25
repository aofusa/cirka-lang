# BUG-0147: MIR の検証器が、合流で一部の経路だけが定義する数 0 の変数を通す

- 状態: done
- 重大度: major
- 発見箇所: FEAT-1035 (P2A-VM4) の 1 回目の変更 fb13df3 のレビュー (2026-12-24)
- 関連: FEAT-1035

## 現象

- MIR の所有権検証器 (`crates/cirka-mir/src/verify.rs` の合流の処理) は、ブロックに入る経路ごとの状態を、変数の数 (count) だけで比べる。
  ない変数は数 0 として読む (`unwrap_or(0)`)。
- そのため、数が 0 の変数 (整数などの値、静的なオブジェクト、`proj` で借りた値) を、合流の前の一部の経路だけで定義しても通る。
  ブロックの状態は最初に着いた経路が決めるので、その経路が定義していれば、合流の後で使っても `check_defined` も通る。
- 定義していない経路を通ると、未定義の値を読む。
  - 参照インタプリタは新しいフレームの 0 を読む。
  - ネイティブのコードは未定義の値 (LLVM の `undef` か前の値) を読みうる。
  - VM は FEAT-1035 で末尾呼び出しのフレームを使い回す。そこで、読みうる変数を解析で見つけて 0 に戻す (`bytecode::maybe_undefined`) ことで、インタプリタに合わせた。

## 再現手順

次の MIR は検証を通る。`n` が 0 の経路は `x` を定義しないまま `j` で読む。

```
extern fn cirka_write_i64(i64) -> void
fn f(n: i64, acc: i64) -> i64 {
entry:
  let c = prim eq(n, 0)
  switch c { 1 => skip, default => def }
def:
  let x = prim mul(n, 10)
  jump j
skip:
  jump j
j:
  let r = prim add(acc, x)
  let z = prim eq(n, 0)
  switch z { 1 => out, default => again }
out:
  ret r
again:
  let n1 = prim sub(n, 1)
  tailcall f(n1, r)
}
fn main() -> i64 {
entry:
  let a = call f(1, 0)
  let _ = extern cirka_write_i64(a)
  ret 0
}
```

`cirka-mir check` が通る。`proj` で借りた値を一部の経路だけで定義し、別の経路でそれを `proj` する形も通る。

同じ形がブロックの引数でも起きる。検証器は `switch` の腕の行き先にだけ「ブロックの引数を持たない」を確かめ (verify.rs の
`switch` の処理)、既定の行き先には確かめない。ブロックの引数を書くのは `jump` だけなので、`jump j(x0)` と、`j(x: i64)` を
既定の行き先にする `switch` の両方から入ると、`switch` の経路では `x` が定義されない。数が 0 (整数など) なら、合流の比較も通る。
VM の回帰テストは `vm.rs` の `switch_default_into_a_block_with_parameters`。

## 期待される動作

合流のすべての経路で定義される変数だけを、合流の後で使える。そうでない MIR は、変数の名前と合流のブロックを示す診断で拒む。

## 原因

合流の比較が数の写像の等しさだけで、定義されている変数の集合を比べない。ブロックの状態を最初の経路で決め、後の経路で狭めない。

## 修正

- [x] 回帰テストを追加 (上の MIR と、借りた値の形)
- [x] 修正 (合流で定義の集合の共通部分を取り、狭まったらブロックを処理し直す。または集合が違えば誤りにする。
      `switch` の既定の行き先にもブロックの引数を禁じる)

## メモ

- フロントエンドが下ろす MIR は let の有効範囲に従うので、この形を作らない。手で書いた MIR か、下ろし方の誤りでだけ起こる。
- VM の回帰テストは `vm.rs` の `tail_call_resets_maybe_undefined_variables`。
- 修正 (fix/bug-0147):
  - 合流の入口の状態を、入る経路の定義の集合の共通部分にした。ブロックは逆後順に処理し、状態が狭まったときだけ処理し直す
    (戻りの辺。普通のループでは狭まらないので 1 回で済む)。所有の数の比較は従来どおり。
  - 合流で落とした変数を使うと、``use of `x`, which is not defined on every path into block `j` (not on the path from block `skip`)``
    と、変数・合流のブロック・定義しない経路の前のブロックを示す。
  - `switch` の既定の行き先にもブロックの引数を禁じた。
  - テスト: `tests/mir/fail/partly_defined_{join,proj,loop,block_arg}.mir` (期待の stderr は bless で作る)、
    `crates/cirka-mir/src/tests.rs` の `partly_defined_variables_at_joins`・`fully_defined_variables_at_joins`・
    `switch_default_targets_have_no_parameters`。
  - VM の回帰テスト (`vm.rs` の 3 つと `bytecode.rs` の 1 つ) は、検証器が拒むことを確かめてから、これまでどおり実行する
    (`same_run_rejected`)。VM の `bytecode::maybe_undefined` は多重の防御として残す。
- CI: bless の実行 51711003116 (cargo 1207/0/8、ハーネス 2621/0/20)。新しい 4 つの期待の stderr と、`branch_mismatch.stderr` の
  2 つの文の順 (逆後順の処理で、合流の食い違いが先、それが起こすリークが後。文は変わらない) を取り込んだ。
- レビュー (2026-12-25、独立、読むだけ): 健全で、作業の列は止まり (状態は狭まるだけ)、フロントエンドが下ろす MIR を誤って拒む例は
  見つからなかった。`case` の選択肢はブロックの引数で合流し、Perceus の辺のブロックと `bounds`・`uniq` の `switch` の行き先は
  引数を取らない。残した細かい点 (直していない):
  - `verify.rs` の `switch` を訪れるたびに `f.predecessors()` を計算し直す (前からあった。処理し直しでその回数が増える)。
  - 診断のための `partial` の表が、辺ごとに写される。
