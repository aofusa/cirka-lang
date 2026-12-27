# BUG-0271: MIR 検証器は、`jump` がまだ所有しているブロックの引数を定義し直すのを見逃す

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0316 のレビュー (自己ホストの MIR 検査器が写した Rust の規則、`crates/cirka-mir/src/verify.rs` の `Terminator::Jump`) (2026-12-25)
- 関連: FEAT-0316

## 現象

ループの本体が前の回のブロックの引数を消費しないまま次の回へ進んでも、検証器はそれを通す。前の回の参照はもう誰も `drop` できないので漏れる。

```
type Int { I = 0 { v: i64 } }
fn main() -> i64 {
entry:
  let a = alloc Int.I(3)
  jump head(a)
head(p: ptr):
  let x = proj p Int.I.v
  switch x { 0 => out, default => body }
body:
  let q = alloc Int.I(0)
  jump head(q)
out:
  drop p
  ret 0
}
```

`body` の `jump head(q)` の時点で `p` はまだ所有されているが、検証器は誤りを出さない。

重大度を minor にしたのは、見逃すのは検査だけで、テストした実行では実行テストのリーク検査 (`CIRKA_LEAK_CHECK=1`) が本当の漏れを見つけるからである。

## 再現手順

上の MIR を `cirka_mir::verify::verify_module` にかける。誤りが 0 個で返る。

## 期待される動作

`jump` が引数を消費した後に、行き先のブロックの引数がまだ所有されていれば誤りにする:

```
error[M0100]: in function `main`, block `body`: `jump head` redefines `p` while it is still owned (it could never be dropped)
```

数えない値 (i64・f64・IO トークン・静的オブジェクト) は対象外にする。

## 原因

`Terminator::Jump` は引数を消費 (`self.args`) した後、状態を写して行き先の引数ごとに `self.define` を呼ぶ。`define` は前の回から残った引数の所有の数を、黙って 1 に上書きする。

合流の検査 (`join`) は所有の数を辺ごとに比べるが、ブロックの引数はどの辺でも定義し直されて数が 1 になるので、違いが見えない。`tailcall` や `ret` は `check_all_consumed` で残りを調べるが、`jump` には、定義し直す引数についての同じ検査がなかった。

## 修正

- [x] 回帰テストを追加
- [x] 修正

## メモ

- 修正: `Terminator::Jump` で、引数を消費した後、`define` の前に、行き先の引数ごとに状態の数を見る。数が 1 以上なら上の誤りを出す。数えない値は `define` が数 0 で記録し、`consume` も静的オブジェクトの数を変えないので、そのまま対象外になる。
- 他の定義し直し: 命令の結果 (`let`・`let (..)`・`catch`) は、ブロックの入口に最初に届く経路がその変数を定義していないので、漏れた値が戻りの辺で数 1 になると、合流の比較 (`ownership of ... differs`) で見つかる。ブロックの引数を持てるのは `jump` の行き先だけ (`switch` の行き先は持たない) なので、検査は `jump` だけでよい。
- Stage 0 のパスへの影響: MIR に戻りの辺を作るのは手書きの MIR だけである。Core → MIR の変換 (`lower.rs`) の合流は前向きだけで、自己末尾呼び出しのループは LLVM バックエンドが検証の後で作る。`uniq.rs`・`bounds.rs` が足すブロックは引数を持たない。Perceus は生存解析で、行き先の引数を行き先の入口で生きていないものとして扱うので、ループの本体で死んだ古い引数を `jump` の前 (または `switch` の辺) で `drop` する。手書きの MIR (`tests/mir/`・各クレートのテスト・`bench/`) のループのブロックの引数は、整数、静的オブジェクト、または次の回へ渡すか先に `drop` するものだけだった。CI で確かめる。
- テスト:
  - `crates/cirka-mir/src/tests.rs`: `jump_must_not_redefine_an_owned_block_parameter` (上の例を新しい誤り 1 個で拒む。`dup` してから渡す場合も拒む)、`loops_that_consume_their_block_parameters_verify` (次の回へ渡す、先に `drop` する、i64 のループ、静的オブジェクトのループ)、`perceus_drops_the_old_block_parameter_of_a_loop` (RC のない上の例に Perceus をかけると検証を通り、インタプリタでリーク 0)。
  - `tests/mir/fail/jump_redefines_owned_param.mir`: 上の例と期待する誤り。
- 設計: `docs/design/06-ir.md` §2.3 に規則を書いた。既存の「owned 変数はすべての経路でちょうど 1 回消費される」の検査の抜けを埋めるもので、規則は変えないので ADR は足さない。
- CI: Phase 3 の候補 4 の全体の実行 (run 51865181920、2026-12-26) で、`mir-fail` 14 件 (この修正の 2 件を含む)・`cirka-mir` の単体試験を含む全体が通った。
