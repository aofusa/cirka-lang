# BUG-0348: CPR の worker に、使わない正格な束縛 (`Lazy#` の箱とサンク) が残る

- 状態: done
- 重大度: minor (性能。main にもある。`bench/lazy-nth` の `mapS` で、1 要素ごとに割り当て 2 つと解放 2 つが無駄になる)
- 発見箇所: BUG-0347 の調査。callgrind の関数ごとの数 52864992728 (base は main + BUG-0346 の e40a422b)、最適化後の Core 52839650145 (main)、MIR 52868881866 (BUG-0344 の木)
- 関連: BUG-0347, BUG-0344

## 現象

- `bench/lazy-nth` の `Main.mapS` の CPR の worker (main では `Main.mapS$w$c`) は、1,000,001 回の呼び出しで `cirka_alloc` を 3,000,003 回、`cirka_free_object` を 1,000,001 回呼ぶ。
- 3 つの割り当てのうち 2 つ (`Lazy#` の箱と、その中のサンク `thk3`) は使われない。箱はすぐに drop され、`thk3` は一度も評価されない (`thk3` の入口は呼ばれない)。
- 最適化後の Core (main。間を略す):

  ```
  (let! (t~4029 (Lazy (Main.Stream b)) (con Lazy# ((Main.Stream b)) (case u~5030 ...)))
    (con UTup2 (b (Main.Stream b)) t~4027 (case u~5030 ...)))
  ```

  `t~4029` は本体で使われない。UTup2 の 2 つ目の欄は、`t~4029` の中身と同じ計算 (`case u~5030 ...`) で、こちらは別のサンク (`thk4`) になる。
- MIR (BUG-0344 の木の `Main.mapS$w$c$w`。main の `Main.mapS$w$c` も同じ形):

  ```
  let thk%4 = mkthunk Main.mapS$w$c$w$thk3(x1%1, f)
  let con%5 = alloc Lazy.Lazy#(thk%4)
  drop con%5
  let thk%6 = mkthunk Main.mapS$w$c$w$thk4(x1%1, f)
  ```

## 再現手順

`bench/lazy-nth` の最適化後の Core (`core_text`) か MIR (`Stage::MirOpt`) を出し、`Main.mapS` の worker を見る。割り当ての数は、callgrind の出力の `calls=` の行で数える。

## 期待される動作

- 使われない正格な束縛で、右辺の評価が止まらず副作用もない値 (構築子の適用で、欄がアトムか遅延の計算のもの) は消す。
- CPR が結果の構築子の欄を返り値に移すとき、元の構築子の束縛を残さない。
- `bench/lazy-nth` の `mapS` の worker の割り当てが 1 回 (UTup2 の欄のサンク) になる。

## 原因 (見込み。確かめていない)

- CPR (`f$c`) の後、結果の `Main.Cons h t~4029` の `t~4029` (`Lazy#` の箱) を返り値の UTup2 に開くとき、箱の中身の計算を写して UTup2 の欄にする。元の `let! t~4029` は使われなくなるが、正格な束縛なので消されない。
- 調べる場所: `crates/cirka-core/src/opt` (CPR、使われない束縛の削除、strictify の `let!`)。

## 修正

- [x] 原因を確かめる (どのパスが `let!` を作り、どのパスが残すか。Core の診断のスナップショットで追う)
- [x] 使われない正格な束縛で、右辺が評価の止まらない値のものを消す (または CPR で元の束縛を残さない)
- [x] 試験: Core の形 (使われない `let!` の箱が消える。`crates/cirka-core/src/tests.rs` の `opt_removes_dead_strict_box_of_a_suspended_field`、
  正格なフィールド・線形の変数・unboxed の型のフィールドでは残る `opt_keeps_dead_strict_box_of_a_strict_field`・`opt_keeps_dead_strict_box_of_a_suspended_linear_variable`・`opt_keeps_dead_strict_box_of_an_unboxed_field`)
- [x] 試験: `bench/lazy-nth` の割り当ての数 (`tests/cirkalang/run/v010/lazy_nth_allocs.cirka`。bench の 2 つのループを 1000 要素で、`-- max-allocs: 10000`)
- [x] 全体の実行・IR の門・速さの比較 (全体の実行 52978687467、IR の門 52989605734 を main の 52999171401 と比べた、速さの比較 52991310521。下のメモ)

## メモ

- 2026-12-31: 起票。回数は、callgrind の出力 (`--dump-instr=no --dump-line=no`) の `calls=` の行を、呼び元と呼び先の組ごとに足したもの。
- 2026-12-31: 原因。CirkaLang の正格な引数 (`let! t~4029 = mapLazy (mapS f) t`) が、インライン化で `let! t~4029 = Lazy# (…)` になる
  (snap-02 の worker/wrapper の回)。CPR の回 (snap-03) で `cpr.rs` の `Tr::expr` がこの構築子を覚え、返却の `Cons h t~4029` を
  箱なしの組にするとき `leaves_of` が `t~4029` を写しに置き換えて `Lazy#` の中身を葉にするので、`let! t~4029` は使われずに残る。
  `Simp::total` は遅延のフィールドにアトムしか認めず (中身は `case`)、simplify が消さなかった。`from` の worker も同じ形。
- 2026-12-31: 修正。`Simp::total` が、構築が止めておくフィールド (正格でなく、unboxed でなく、箱の型。newtype・`UTup<n>`・線形の型の
  構築子を除く、`Simp::suspended_fields`) の任意の式を認める。Core → MIR はそのフィールドを値かサンクにするので、構築は何も評価しない。
  `uses_linear` などのガードはそのまま。正格フィールドの ANF (`let_lazy`) は先にサンクを作らないよう元の規則 (`Simp::cheap`)。
  規則と健全性は 06-ir.md §1.3 の不要束縛の除去に書いた。
- 2026-12-31: 独立のレビュー: 規則は健全 (反例なし)、試験の確かめ方が誤り (印字は `data` と `extern` の宣言を常に含むので、`Lazy#` と `extern mk` の文字列では消えたかどうかが分からない)。構築子 `con Lazy#` と呼び出し `(extern mk x` で確かめるように直し、unboxed の型のフィールドの試験を足した。insta のスナップショットはない。`tests/core` と `tests/mir` は標準出力と割り当ての上限 (`opt-max-allocs`) を比べるので、割り当てが減っても変わらない。
- 2026-12-31: 割り当ての数 (実行時の `cirka-stats:` の `allocs`。上限 0 の `-- max-allocs:` で落とし、試験の誤りの文に出た数を読んだ。どちらもデバッグのランタイムの行 `[debug] allocs = Some(N)`): `lazy_nth_allocs` は直しの前 (00114621 の上、CI 52932995477) が 15015、直しの後 (54e15bb9 の上、CI 52934624007) が 9009。差の 6006 は、worker の呼び出し 3003 回 (1 つめのループの `from` 1001 回、2 つめのループの `from` と `mapS` 1001 回ずつ) に 2 つずつ (箱とサンク)。上限 10000 は、9009 と、`mapS` だけが箱を残したときの 11011 のほぼ中間。測った 2 つのコミットは診断用の枝にだけあり、main には入れない。
- 2026-12-31: CI と統合。3c070f9e (main 08ce5b51 の直系) で、次のとおり。
  - **全体の実行 52978687467 は緑。** 試した木 a7e5333d は 3c070f9e の木と同じ。数の違いは 2 つだけ: 新しい試験 `lazy_nth_allocs` が実行・書式の 2 つ・targets の 4 か所で数えられたことと、`cirka_core` の単体の 4 つ。
  - **IR の門 52989605734 を、main 08ce5b51 の IR の門 52999171401 と比べた。** 共通の 1033 のうち、変わったのは 5 つ:
    - `bench/lazy-nth`: 127107 → 110494 B、サンク 4 → 2
    - `lazy_stream`: 221559 → 176301 B、サンク 10 → 5 (`#debug` は 139313 → 119627 B、10 → 5)
    - `drop_spec_nested_fields`: 120760 → 114939 B、サンク 2 → 1 (`#debug` は 88666 → 86698 B、2 → 1)
    - 大きさとサンクがともに増えたものは 0。新しいのは `lazy_nth_allocs` の 2 つ。
  - **速さの比較 52991310521 (base 08ce5b51) は印が 0。**
    - 実時間の幾何平均は 0.977、命令数の幾何平均は 0.9795。
    - `lazy-nth` は 1,317 → 686 ms (0.521)、命令数は 0.602。
  - **macos-open-sdk 52994357981 は緑。**
  - レビューの条件 (変わるのは前と同じ 3 つのプログラムだけで、大きさとサンクが増えた版が 0、速さの印が 0、macos-open-sdk が緑) をすべて満たしたので、2026-12-31 16:59 UTC に main を 3c070f9e へ早送りした。
