# BUG-0250: 型検査が、テストのブロックの閉じた計算を実行して、メモリを使い尽くす

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0325 (ダンジョン) の CI (games-1、fcab32a5) (2026-12-25)
- 関連: FEAT-0325, BUG-0214, BUG-0116, spec-v0.1.0.md §4.1 (燃料)

## 現象

`cirka lint` と `cirka test` が、ダンジョンのライブラリ (`apps/games-core/dungeon`) とその CUI (`.../dungeon/cui`) で、
CI のコンテナのメモリの上限 (マシンのメモリより 2 GiB 少ない、約 14 GiB。BUG-0214) に達して止められる (終了コード 137)。
同じ木の `cirka build` (テストのブロックを型検査しない) は通り、CUI の 21 のケースも動く。上限のなかった実行 (dungeon-1) では、
ダンジョンを始めて 26 秒でランナーごと落ちた。

`cirka lint` は、ファイルごとに `TestMode::Check` で名前解決し、型検査 (`elaborate_in`) する (`crates/cirkalang-lint/src/lib.rs`)。
差は、テストのブロックを型検査するかどうかだけである。

## 再現手順

ダンジョンのテストは、閉じた引数でゲームを動かす。たとえば CUI の

```
match step (startGame 1 5 False "heart") "ll" False { MkReply g out more => ... }
step (startGame 1 5 False "cell") (S.fromChars (map chr (fill 2500 120))) False
```

と、`Dungeon/Game.cirka` の「320 ターンで飢える」などのテスト。

```sh
cirka lint apps/games-core/dungeon      # メモリを使い尽くす
cirka build apps/games-core/dungeon/cui # 通る
```

## 期待される動作

型検査は、型が依存する所でだけ項を評価する。どの型も依存しない計算 (テストの閉じた引数でのゲームの実行) を型検査中に実行しない。
閉じた引数の呼び出しの検査の費用は、開いた引数の同じ呼び出しと変わらない。評価が要る所では、時間もメモリも燃料で抑えられ、
燃料が尽きれば E1220 になる。

## 原因 (推定の時点の記述。確かめた仕組みはメモ)

- `cirkalang-elab` の評価器 (`eval.rs`) の `case` は、大域の定義を頭に持つ被検査項を `whnf` で簡約する (`not (primEqInt 2 0)` のため)。
  `unfold` は定義の展開 1 回に燃料を 1 使い、燃料は定義ごとに 1,000,000 (spec §4.1)。
- `elab_let` は束縛の値を評価する。閉じた引数の呼び出しが場合分けに出会うと、定義の展開を燃料の限りまで続ける。
- 燃料は展開の回数だけを数え、評価が作る値 (配列・記録・文字列・閉包の環境の写し) の大きさを数えない。

## 修正

- [x] 回帰テストを追加
- [x] 修正

## メモ

- 診断の実行 diag-3 (燃料を 50,000 にした木) でも、ダンジョンのライブラリと CUI の `cirka lint`・`cirka test` はメモリの上限で止められ、
  E1220 は出なかった。燃料は膨張を抑えていない。
- 確かめた仕組み (コードを読んで。実行では確かめていない):
  - `Ev::case` は、被検査項が大域定義かプリミティブを頭に持てば、評価のどこでも `whnf` で簡約していた。だから、型が依存しない項を評価する所で
    閉じた引数の呼び出しの場合分けに出会うと、プログラムを走らせた。
  - 型が依存しない項を評価する所: 推敲器の `elab_let` (`let` の値)・`elab_case` (被検査項)・`?` の `r$try`。引数は依存型のときだけ評価する
    (`infer_app` の `term_mentions`)。TT Lint (デバッグビルドで推敲の後に必ず走る。CI のテストと apps のハーネスの `cirka`) は、すべての適用の引数と
    すべての `let` の値を評価する。`raii.rs` の終了処理の挿入も引数を評価する。検査器 (`cirkalang-check` の `walk.rs`、全域性の事実) は、
    すべての呼び出しの引数を NbE で評価し、`whnf` のたびに燃料を 10,000 に戻す。止まった場合分けの読み戻しは選択肢の本体を評価する。
  - ダンジョンで当たる所: `a && b` と `a || b` は推敲器が `if` にする (`short_circuit`)。`Dungeon/Game.cirka` のテスト「a new game is filled …」の
    `assert (n >= 1 && n <= 3) "monsters"` (`n = length (monstersOf g)`、`g = newGame 9 5 True`) と `assert (length (pickupsOf g) >= 3 && …)` で、
    TT Lint が `assert` の引数を評価すると、`n >= 1` の場合分けが `newGame` を走らせる。`cirka test` では検査器の歩きも同じ引数を評価する。
    名前解決は、テストを残すモードでは読み込んだ作業域のモジュールすべてのテストを残すので、CUI の `cirka lint` も `Dungeon.Game` のテストを推敲する。
  - 燃料が効かない理由: 要求された評価は名前呼び (call-by-name) で、値を共有せずに写す (`Val` の複製は深く、閉包は環境を写し、引数は評価されないまま
    渡る)。`putS g k v = withSlots g (setAt (slotsOf g) k v)` は `g` を 2 回使うので、展開 1 回ごとに値の大きさが倍になりうる。展開の回数が少なくても
    メモリは指数的に増える。この残りは BUG-0251 にした。
- 設計 (ADR-322): 展開 (`Ev::unfold`) の外の評価は、大域を頭に持つ被検査項の場合分けを簡約せずに止まったまま残す (`Ev::case_in_eval`)。展開の中
  (`Ev` の `demand` が 0 より大きい間) は以前と同じに簡約するので、型の計算は変わらない。止まった場合分けは、頭を展開した後に背骨の消去子と一緒に
  適用する (`prim_reduce` は場合分けの前までを引数にする)。洗練の探索 (`unalias`) と `sub` の別名の展開 (`aliased`) は、背骨に場合分けを持つ大域の
  中立値も展開する。公開の `Ev::case` (検査器の翻訳) は今までどおり簡約する。止まった場合分けの環境は `Rc` で共有する (`let` の連なりで倍々に
  ならないように)。選ばなかった案: どこでも遅延 (展開の中の共有と燃料の使い方が変わる)、`let` の値だけ遅延 (引数の中が残る)、別の小さな予算での
  投機的な簡約 (予算の内でもメモリが指数的に増えうる)。
- 変更したファイル: `crates/cirkalang-elab/src/eval.rs` (`demand`・`case_in_eval`・`select`・`unfold`・`prim_reduce`・`unalias`・`aliased`・`has_case`)、
  `crates/cirkalang-elab/src/tt.rs` (`Elim::Case` の環境を `Rc<Env>` に)、`crates/cirkalang-check/src/measure.rs` と `crates/cirkalang-elab/src/tests.rs`
  (その型の変更)、spec-v0.1.0.md §4.1、12-cirkalang.md §4、00-overview.md (ADR-322)。
- テスト:
  - `cirkalang-elab` の `closed_calls_are_not_run_by_the_checker`: 10^7 回の繰り返しを閉じた引数で `let`・`case` の被検査項・`if` の条件
    (`main` と他の定義) に書いて受け付け、その本体の評価が燃料を使わないこと、`whnf` が止まった場合分けを簡約することを確かめる。修正の前は
    `let` の値の評価が繰り返しを走らせた (E1220)。
  - `cirkalang-elab` の `closed_computations_in_types_are_computed`: 約 2,000 回の展開が要る閉じた計算に依存する型 (型の関数と、型の中の `if`) が
    検査でき、型の中の閉じた `if` が選ぶ洗練に印が付き、終わらない計算の型が E1220 になる。
  - `tests/cirkalang/test/v2/closed_calls.cirka` (`cirka test`、v2 だけ): 10^7 回の繰り返しと 10^6 要素のリストを、テストと `main` の `let`・`match`・
    `if`・`&&` に閉じた引数で書く。期待出力は手で書いた。`cirka fmt` の書式は手で合わせたので、違えば書式の bless が要る。

- 診断の実行 diag-4 (修正の前、デバッグビルドの `cirka`): ダンジョンの `cirka lint`・`cirka test` は 1,231 項目すべての推敲を 0.2〜0.9 秒で終え、
  どの項目も燃料を使わず、RSS は最大 26 MB だった。`run()` の最後の段階の印の後でメモリの上限で止められた。膨張は推敲の後 (TT Lint か検査器の
  歩き) で、上の推定と合う。
- 第 2 回 (独立したレビューの指摘): 第 1 回の修正は完全性を落としていた。一つの変数の上で止まった二つの場合分けを `unify_spines` は選択肢を
  展開せずに読み戻して構造で比べるので、選択肢の中の閉じた `if` が止まったまま残り、`if b then (if primEqInt 1 1 then 5 else 6) else 0` と
  `if b then 5 else 0` が等しくなくなった (E1200)。同じ形が、メタ変数の解の読み戻し (`rename`)、`whnf_folded` (`rewrite`・`with`)、
  `Ev::precondition` (閉じた `if` が選ぶ前提条件がメタになり E1210) にもあった。
  - 修正: `Ev::select_stuck` (閉じた呼び出しの上で止まった場合分けを、呼び出しを `whnf` して要求のもとで選ぶ。以前の評価が作った値と同じ)。
    `unify_spines` は選択肢を要求のもとで `Unfold::Conv` (止まった場合分けを選ぶ読み戻し) で読み戻す。`solve` の `rename` は要求のもとで、
    止まった場合分けを選んでから読み戻す。`whnf_folded` は最初に選ぶ (`normalize_folded` は要求のもとで読み戻す)。`precondition` は定義域を選ぶ。
  - 比べない読み戻し (`quote` による表示・`refinement_difference` などの診断の形・`folded_key`) は止まった形を見せうる。等価性には効かない。
  - テスト: `cirkalang-elab` の `stuck_matches_compare_by_their_selected_alternatives` (`prf`・型に直接書いた場合・閉じた `&&`・落とされる
    選択肢に変数がある場合・閉じた `if` が選ぶ前提条件) と `folded_normal_forms_select_stuck_closed_matches`、
    `tests/cirkalang/run/v010/closed_match_conversion.cirka` (v2。期待出力は手で書いた)。
- 第 3 回 (続くレビューの指摘): 第 2 回の `Unfold::Conv` は、同じ閉じた呼び出しの上で止まった二つの場合分け (`unify_shallow` の頭が同じ枝から
  `unify_spines` に来る) の選択肢を両方とも要求のもとで評価し、選ばれない選択肢まで評価した (以前は評価しなかった。E1220 かメモリの増加)。
  - 修正: `Ev::unify` は、同じ大域を頭に持ち背骨に場合分けがある二つの値を、先に `Ev::select_closed` (呼び出しが簡約できるときだけ選ぶ) で選んで
    比べる。選択肢を比べるのは、変数の上で止まった場合分け (プリミティブが変数の上で止まったものを含む) だけになった。`rename`・`Unfold::Conv`・
    `whnf_folded` の読み戻しは各節点で先に選ぶので、閉じた場合分けの選ばれない選択肢は評価しない。
  - テスト: `cirkalang-elab` の `unselected_alternatives_are_not_evaluated` (選ばれない選択肢が `sumN` を 2^32 に適用するもの、終わらないもの。
    どちらも E1220 にならない) と `meta_solutions_select_stuck_closed_matches` (束縛 `x` の外の暗黙の `n` が `MkPair 5 0` に解ける)。
- 第 4 回 (CI run 51848822726 の失敗): ダンジョンの `cirka lint`・`cirka test` は終わるようになった。残った失敗の原因:
  - `stuck_matches_compare_by_their_selected_alternatives` は、テストが誤っていた。`limit` の型の `if` の `else ()` は、場合分けの選択肢として
    推論され、`()` は値 (`MkUnit`) になる (`False` の選択肢が先なので場合分けの型が `Unit` になり、E1200 二つと、`use` の E1210)。`else Unit` にした。
    第 3 回の `select_closed` は関係しない。
  - run/v006/impl_value_expr.cirka の ICE (低水準化の「変数でないものの場合分け」): インスタンスの変数 `many n : Int` の解 `2 + 5` は、`+` の
    インスタンスがまだ分からない間はメタ変数の上で止まる (BUG-0026)。zonk がその解を読み戻すとき、`force` がメタ変数の解 (インスタンスの大域)
    に場合分けを適用し、展開の外なので止まったまま、`case` が大域の上でプログラムに入った。修正: `Ev::quote` (zonk、推論の解、推敲器の読み戻し、
    検査器の表示と鍵、TT Lint と低水準化の型) を、止まった場合分けを選ぶ要求のもとの読み戻し (`Unfold::Conv`) にした。値をプログラムの項に
    読み戻す道はすべて `Ev::quote` か `rename` (第 2 回で選ぶようにした) を通る。
  - 診断の文面: `Ev::quote` が選ぶので、検査器の `show` も以前と同じく閉じた条件を評価した形 (`False`、`65536 <= 65535`、`3 < 3`) を示す。
    late_values・groups・index の期待出力は変えていない (第 3 回までの CI では、評価しない形が出ていた)。
  - テスト: `closed_calls_are_not_run_by_the_checker` に `Ev::quote` の確認を足し、`programs_have_no_matches_on_closed_calls` (impl_value_expr の
    プログラムの `Main` の定義に、変数でないものの場合分けがない) を加えた。
- 第 5 回 (第 4 回のレビューの指摘、健全性): 検査器の鍵 (`measure.rs` の不透明な値・呼び出し・記録・代わりの変数の表) は `Ev::quote` で読み戻して
  いたので、第 4 回から選ぶ読み戻しが検査器の残りの燃料を使い、燃料 0 では止まった閉じた場合分けがどれも `Error` になって、別々の値が同じ鍵と
  同じ SMT の項になった (`need (id1 (if spin 200000 == 0 then 1 else 1) - id1 (if 1 == 2 then 5 else 0))` で `x - x == 0` が証明された)。
  - 修正 (二重に): (a) 鍵は燃料を使わない構造の読み戻し `Ev::quote_structural` で作る (`Tr::key`、`Ev::folded_key` も)。(b) 読み戻しが `Error` を
    含む値には鍵がない: 不透明な値は毎回新しい未知数、呼び出しの訳は再利用せず、記録は重複を除かず、代わりの変数を作らない。
  - 鍵で引く表を探した: 検査器は `measure.rs` の `opaque`・`calls`・`records`・`stand_ins`・`run_time` だけで、どれも `Tr::key` を通る。推敲器は
    関数ポインタの型の検査の `passed`・`passed_at` (`folded_key`、構造の読み戻しにした) と、型の循環の `data_key` (`normalize`。燃料が尽きると
    `out_of_fuel` で E1220 になり、そのときは記録しないので健全)。`refine.rs` の `show` は表示だけで、選ぶ読み戻しのまま。
  - `normalize`・`normalize_folded` の読み戻しの前提条件の定義域も `Unfold::Conv` (書かれたまま、止まった閉じた場合分けは選ぶ) にした。
  - テスト: `cirkalang-check` の `values_with_errors_share_no_smt_term`、`tests/cirkalang/verify/fail/out_of_fuel_keys.cirka` (v2。期待出力は
    bless で作る)。
- 第 6 回 (CI run 51856581740、第 5 回で検証できなくなった 4 件: record_views・sample_parser・string_views): 第 5 回の (b) は鍵の読み戻しに
  `Error` がどこかにあれば鍵なしにしたが、検査器が作る射影 (`measure.rs` の `projection`。欄の読み出しを、戻りの型と欄の型が `Error` の場合分け
  として作る) は必ず `Error` を持つ。欄を含む値 (`width w` の展開、`length v`、`index src pos` の `src` の欄) はどれも鍵を失い、出現ごとに新しい
  未知数になって、不変条件の仮定・代わりの変数・同じ呼び出しの共有が効かなかった。
  - 修正: `Tr::key` は、値の位置 (注釈を除く所) に `Error` があるときだけ鍵なしにする (`error_in_value`)。読み戻しは構造のまま (燃料を使わず決定的)。
    健全性: 鍵の等しい二つの項は注釈も等しいので、別々の値を同じ項にしない。
  - テスト: `cirkalang-check` の `fields_share_their_smt_terms` (定義を通した欄と直接の欄、同じ呼び出しの二つの出現が一つの項になる)。
    verify/fail の `out_of_fuel_keys.cirka` の期待出力は、verify の pass が通ってから bless で作る。
- 2026-12-25 完了: 6 回目 (d6151bbe・657816e5・add2d51d) を含む GitHub CI run 51861611810 (Phase 3 の候補 3、`ci-mode: bless`、シャード unit・cirkalang-run・cirkalang-rest・apps) で、verify の pass 25 件・fail 35 件 (`out_of_fuel_keys` を含む。期待出力はこの実行の bless で作り、値の `1 - 0` が証明されないことを確かめた)・cirkalang-run 150 件・guide 97 件・単体テストがすべて成功した。燃料が尽きたときに診断の式に `<error>` と出るのは表示だけの問題で、健全性には関わらない。
