# BUG-0193: 深い `case` の鎖や、関数を要素に持つ長いリストで、Core から MIR への変換が 2 乗の仕事をする

- 状態: in-progress
- 重大度: minor
- 発見箇所: BUG-0129 の調査 (コードを読んで見つけた。未計測)
- 関連: BUG-0069, BUG-0129

## 現象

`case` が入れ子になった Core (`else if` を n 段つないだ `if` など) で、`cirka-mir` の `lower.rs` と `cirka-core` の `ww.rs` が
段ごとに深さに比例する仕事をする。読んで見つけた場所:

- `Lowerer::case` は、切り替えのある `case` の選択肢ごとに `Env` を写す (`env.clone()`)。`Env` には外側の段の `case` の
  束縛子と欄の変数が入っているので、k 段目の写しは約 k 要素。`join_case` と `catch` も同じように写す。
- 値の位置の `case` は、合流のブロックに前任があるかを `Function::predecessors()` で調べる。これは関数のすべてのブロックを
  歩くので、段ごとにそれまでのブロックの数の仕事になる。
- `ww::whnf_results` の `RetWalk::ret` も、`case` の選択肢ごとに集合を写す (戻り値が unboxed のタプルの関数だけ)。
- 正格の `let!` の鎖の中で関数 (ラムダ) やサンクを作るとき、`Lowerer::lifted_env` (`lambda_closure`・`thunk` から) が、
  `let_` が外側の段の `h`・`t` を足していった 1 つの `Env` をすべて歩く。要素が関数のリストのリテラル
  (`[\x => x + 1, …]` を 20,000 要素) で、k 段目は約 2k 要素を見る。写すのは `Known` の要素だけなので、時間だけが
  2 乗になる (BUG-0129 の独立レビューで見つけた)。

## 再現手順

`else if` を n 段つないだ `if` (BUG-0069 の計測の入力) を `cirka check --time-passes` で検査し、「Core to MIR」の時間を
n を 2 倍にして比べる。推敲と Core への変換が先に長くかかる (BUG-0069 の「残り」) ので、`cirka-mir` の単体テストで
Core を直接組んで数えるほうが早い。

## 期待される動作

Core から MIR への変換が、式の大きさにほぼ比例する時間とメモリで終わる。

## 原因

上の 3 か所。`Env` の写しは、選択肢の中で変数を `force` したときの書き換え (`whnf` の `env.get_mut`) を外に漏らさない
ためにある。写さずに済ますには、選択肢を出るときに足した束縛と書き換えを戻す記録が要る (BUG-0129 の `CallWalk` と同じ考え)。
`predecessors()` は、合流のブロックへ飛ぶ枝を数えれば済む。

## 修正

- [ ] 回帰テストを追加 (深い `case` の鎖と、要素が関数のリストのリテラルの仕事を数えるテスト。BUG-0129 の `lower_program_counted` を使う)
- [ ] 修正

## メモ

- BUG-0129 で `Lowerer::work` に `case`・`join_case`・`catch` の `Env` の写しを数えるようにした。
