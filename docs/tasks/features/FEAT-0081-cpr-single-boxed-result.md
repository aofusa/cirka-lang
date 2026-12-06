# FEAT-0081: 箱入りの値 1 つだけを返す積の結果の分解

- 状態: done
- トラック: 共通基盤
- マイルストーン: M2
- 優先度: P2
- 依存: FEAT-0065, FEAT-0220
- 設計: [16-performance.md](../../design/16-performance.md) §4、[06-ir.md](../../design/06-ir.md) §1.7

## 概要

構成した積の結果 (CPR、FEAT-0065) は、葉が 1 つで箱入りの型の結果を分解しない (遅延フィールドはサンクかもしれず、関数がサンクを返してはならないため)。
CirkaLang の借用 (FEAT-0220) で結果が `()` の計算 `Borrow a r ()` は、結果が `(状態, Ur ())` で葉が状態 1 つになるので、
末尾でない位置の呼び出しのたびに組と `Ur` を確保する (挿入ソートの外側のループで 1 回あたり 2 回)。

葉が評価済みと分かる場合 (`let!` の束縛子・case の束縛子・正格な引数) に限って、葉 1 つの結果も worker の戻り値にする。

## 作業内容

- [x] CPR の形の解析で、葉の式が評価済みかを持つ
- [x] 葉 1 つで箱入りでも、すべての戻りで評価済みなら分解する (評価済みでなければ `UTup1` で分解する)
- [x] 単体テストと実行テスト (確保の回数)

## 受け入れ条件

- [x] 結果が `()` の借用の計算を末尾でない位置で呼ぶループが確保しない
- [x] 全ベンチの出力が変わらず、時間が増えない
- [x] `scripts/ci.sh` が通る

## メモ

- 実装 (crates/cirka-core/src/cpr.rs): 形の葉を `Shape::Leaf(型, 評価済みか)` にした。返却を辿るときに評価済みと分かる変数を
  集める: 正格な `let`・`case` の束縛子・正格か unboxed のフィールドの束縛子 (`Spec::evaluated_binders`。箱なしの組のフィールドは
  unboxed のものだけ)・値 (`ww::is_value`) に束縛した遅延の `let`・すべての呼び出しが評価済みを渡す引数 (`ww::whnf_params`)。
  葉の式は、値 (cast を通して) か評価済みの変数なら評価済み。関数の結果そのもの (深さ 0) は評価済み。形の meet は論理積をとる。
- 葉が 1 つで箱の型の結果も分解する (`acceptable` の葉 1 つの制限を外した)。すべての返却で評価済みなら worker はそれをそのまま
  返し (wrapper は `let! r = f$c x̄ in K r`。呼び出し側の Core にも評価済みと分かる)、そうでなければ `UTup1` で返す
  (`Shape::tupled`。関数はサンクを返せないが、組のフィールドはサンクでよい)。概要の案 (評価済みの場合だけ) より広くした:
  CirkaLang の借用の状態は前の呼び出しの組から来るので Core には評価済みと分からず、案のままでは目的のループの確保が残る
  (`sink`・`outer` の worker は `UTup1 Bytes` を返す)。`UTup1` は確保せず、MIR では要素 1 つの組の返却 (LLVM の `{ ptr }`) になる。
- MIR: 要素 1 つの組の結果 (`-> (ptr)`、`let (x) = call`、`ret (x)`) を受け付ける (検証器とテキスト形式。コード生成と
  インタプリタは前から扱えた)。1 つの結果とは別の型として、末尾呼び出し・クロージャ・サンクの検査とコード生成の `musttail` で
  区別する (06-ir.md の MIR の節)。
- 確保 (`CIRKA_STATS`): `tests/cirkalang/run/v003/borrow_unit_loop.cirka` (挿入ソート。外側のループが結果 `()` の `sink` を
  末尾でない位置で呼ぶ) が 633 回 → 33 回 (`sink` の呼び出しごとの組と `Ur` がなくなった。`max-allocs: 100`)。Core の実行テスト
  `tests/core/run/cpr_single_leaf.core` (panic するサンクを `UTup1` で返して評価しない) は最適化の後 6 回 (前 28 回)。そのために
  Core の run テストに見出し `; opt-max-allocs: N` を足した (10-testing.md)。n-body の借用版と `h3/borrow_loop` は変わらない
  (前から反復ごとに確保しない。FEAT-0057)。
- テスト: 単体 `cpr_returns_an_evaluated_single_leaf`・`cpr_returns_a_lazy_single_leaf_in_a_tuple` (cirka-core)、`one_result_tuples`
  (cirka-mir)、MIR の実行 `tests/mir/run/one_result.mir` (サンクを要素にして返す・末尾呼び出し。インタプリタとネイティブ)、
  上の 2 つの実行テスト。
- ベンチ (`bench/` の 25 本を変更前 b931b03 のコンパイラと比べた。-O2、命令数は cachegrind): 22 本は最適化した Core と LLVM IR が
  変わらない。CirkaLang の n-body (`main.cirka`) と stencil (`main.cirka`) はコードが変わる (借用の worker の結果) が、出力は同じで
  命令数も変わらない (比 1.000000 と 0.999943)。ほかもすべて出力が同じで、命令数の比は 0.9995〜1.0003 (雑音)。
  `array-sort/plain.hs` は GHC 用 (`Data.Array.ST` がない) で前後ともビルドしない。
