# BUG-0327: 一次近似の単一化が失敗しても、その中で付けたメタ変数の解が残る (領域の逃げの注記が出ない)

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0335 (P4-4c の試験 `tests/cirkalang/fail/vulkan/gui_sound_escape`、CI の実行 52132229022)
- 関連: FEAT-0335, 21-gui-input-audio.md §5.5, spec-v0.0.3.md §2.1・§3.1

## 現象

`withWindowAudio` に渡す関数が、ウィンドウのリージョン `s` に属する `Sound s` を結果にすると、E1200 で拒まれる (正しい)。
ただし期待の型が `VkIO s (Sound a)` と表示され、`withGpu` の逃げ (`tests/cirkalang/fail/vulkan/escape`) と違って、
「リージョン `s` は束縛の中にしかない」という注記と help が出ない。`a` は外側の関数の仮引数 `lin a : G.Audio` で、`Sound a` は
種の合わない型である。

```
error[E1200]: type mismatch
   = note: expected `VkIO s (Sound a)`
   = note:    found `VkIO s (Sound s)`
```

手書きの期待出力 (`VkIO s _` と注記・help) は一度も実際に比べられていなかった。P4-4e の bless の実行で実際の出力に
置き換えたので、この票を直したら手書きの形に戻す。

## 再現手順

`tests/cirkalang/fail/vulkan/gui_sound_escape.cirka` をそのまま `cirka check` する。見込み (レビューのコードの読み。まだ実行で
確かめていない): `escape.cirka` の `withGpu` の逃げを、引数が 1 つある関数の中に置くと同じことが起き、引数のない `main` の中なら
注記が出る。

## 期待される動作

期待の型は `VkIO s _` のまま (解の付かないメタ変数) で、領域の逃げの注記と help が出る (`escaping_region`、elab.rs)。

## 原因

(レビューの読み。修正の作業で確かめる) 文脈で束縛されているのは `lin a` だけ (`b`・`o` は `let`) なので、`withWindowAudio` の
結果のメタ変数は `?r a` の形になる。`?r a =? Sound s` は、`s` が `?r` の範囲の外にあるので solve が正しく断る。そのあとの
一次近似 (`eval.rs` の `first_order`、部分型の道では `sub_flex`) が `?r := Sound` を先に付け、続く `a =? s` で失敗する。
失敗しても `?r` の解が戻されないので、`?r a` が `Sound a` と表示され、期待の型がメタ変数でなくなって `escaping_region` が
働かない。`main` の文脈には束縛された変数がなく spine が空なので、一次近似に入らず注記が出る。

失敗はそのまま E1200 になり、解いた後の型も比べ直されるので、逃げが受け入れられる道は見つかっていない (健全性の問題ではない
見込み)。ただ、種の合わない解が残るので、正しいプログラムを誤って拒む恐れはある。1 の再現が読みと違えば major に戻す。

## 修正

- [x] 再現の試験: `withGpu` の逃げを引数のある関数の中に置いた fail の試験 (注記が出ること) と、引数のない形
- [x] 一次近似が失敗したら、その中で付けた解 (prune で作った分も) を戻す。`first_order` と `sub_flex` の両方
- [x] 単一化の失敗をエラーにしない呼び出しを確かめる: `elab.rs` の結果を捨てる所 (2026-12-27 の時点で 3465 行あたり)、
  `coerce.rs` (701 行あたり)、`traits.rs` (831 行あたり)。TT Lint は debug のビルドでしか走らないので、release での守りには数えない
- [x] `tests/cirkalang/fail/vulkan/gui_sound_escape.stderr` を手書きの形 (`VkIO s _` と注記・help) に戻す
- [x] 直し直し (CI の run 52174976087 の結果): 一次近似が失敗した後の診断が main より情報を失わないこと。
  `borrow_escape`・`refined_function_in_data` の `.stderr` は main から 1 行も変えない。`escape_arg`・`gui_sound_escape` は手書きの形、
  `escape_no_arg` は今の形で、bless なしで通る。ほかの `.stderr` と、IR (CI の run 52143691910 と全部同じ) も変わらない

## メモ

- 2026-12-27: P4-4e の bless の実行 (52132229022) で見つけ、レビューがコードを読んで原因を絞った。P4-4 と main への統合の条件にはしない。
- 2026-12-27 (修正): コードを読んで原因の読みを確かめた。`?r a =? Sound s` は `rename` が `s` を範囲の外として断り (`Err(Meta)`)、
  `first_order` (部分型の道では `sub_flex`) が `?r := Sound` を付けてから `a =? s` で失敗し、解が残っていた。ほかの道が解を残す所は
  見つからず、残った解で誤ったプログラムが通る道もない (失敗はそのまま E1200 になる)。重大度は minor のまま。
  - 再現の見込みは一つだけ違った。`escape.cirka` の逃げ (`Buffer s CFloat`) は、関数の中でも一次近似の最初の段 (`?r =? Buffer s`) で
    何も解かずに失敗するので、注記が出る。最後の引数がリージョンの型 (`Gpu s`・`Sound s`) で起きるので、再現の試験
    (`fail/vulkan/escape_arg`・`escape_no_arg`) は `Gpu s` を逃がす。
- 修正: メタ変数の表 (`Metas`) に取り消しの記録 (trail) を持たせた。`Metas::trial` の中で、解の設定・prune で作ったメタ変数
  (`pruned_from`)・基の型だけの印 (`base_only`・`base_marked`) を、置き換えた値とともに記録する。中が失敗すると、記録を新しい順に戻し、
  中で作ったメタ変数を表から除く (表の長さを始めの長さに戻す)。成功すると、いちばん外の trial で記録を捨てる。記録は trial の中でだけ取るので、
  trial の外の書き込みは以前と同じ費用。trial で包むのは `first_order` の 2 段、`sub_flex` の一次近似の段、`solve` の `rename`
  (prune の後で範囲や出現の検査に失敗したとき、prune を戻す)。成功する段の費用は、印 (記録の長さと表の長さを読む) と、中の書き込みごとの記録 1 つ。
- 結果を捨てる呼び出し (行は 2026-12-27 の時点):
  - `elab.rs` 3465 行 (`let _ = self.ev().unify(cx.lvl(), &exp, &r)`): 期待の型を引数の検査の前に伝える手がかりで、部分的な解に頼らない。
    一次近似以外の部分的な解は以前のまま残る。一次近似の解は戻るが、あとの `sub_or_err` が同じ比較をし直し、成り立つなら頭を解く。
  - `elab/coerce.rs` 701 行 (`ev.unify(lvl, &ep, &ap).is_ok()`): 述語が同じでなければ印 (`refine_plan`) を置くだけで、部分的な解に頼らない。
  - `elab/traits.rs` 831 行 (`improve_effects` の `unify(e, f).is_ok()`): 成功したときだけ `true` を返し、失敗したら次の目標に移る。
    部分的な解に頼らない。
- 期待出力: `gui_sound_escape.stderr` を c6024e9d の手書きの形に戻した。`escape_arg`・`escape_no_arg` の期待出力も手書き。
  この機械ではビルドしないので、修正後の実際の出力とは CI で比べる。設計: 12-cirkalang.md §4.1 に一次近似の失敗で戻すことを書いた
  (文書にした規則は変えないので ADR は要らない)。
- 2026-12-27: 全体の CI の run 52174976087 (06b0a93a) で、cirkalang-run の `cirkalang_type_errors` が 4 本落ちた (206 passed、4 failed)。
  ほかのジョブ (fmt・clippy・build・unit・cirkalang-rest) は通った。差 (+ が実際、- が期待):
  - `fail/vulkan/escape_arg`: `+ expected `VkIO s (_ n)`` / `- expected `VkIO s _``。逃げの注記と help は期待どおり出た。
  - `fail/vulkan/gui_sound_escape`: `+ expected `VkIO s (_ a)`` / `- expected `VkIO s _``。注記と help は出た。
  - `fail/type/borrow_escape` (この修正は触っていない、main の期待出力): `+ found `_ r a (Ref (Unique (UArray Int)) r)`` /
    `- found `Borrow (Unique (UArray Int)) r (Ref (Unique (UArray Int)) r)``。
  - `fail/refine/refined_function_in_data` (同じく main の期待出力。`fn k() -> IO (Int -> Int) { pure (divNZ 10) }`): found が
    `_ (refined(d : Int | d /= 0) -> Int)` になり、`(unfolded)` の 2 行が増え、refinement だけが違うことを教える注記と help が消えた。
  - `escape_no_arg` は通った。
  原因はこの修正そのもの: 一次近似が失敗すると頭の解 (`?f := IO` など) も戻すので、エラーの型が解の付かないメタ変数で表示され、
  文脈の変数の spine (`_ n`・`_ r a`) も出る。refinement の注記の判定 (`refinement_difference`) は、頭がメタ変数だと働かない。
  4 本目は前からある診断の後退なので、bless はせず、この修正を Phase 4 の batch 3b から外した (レビューの合意、2026-12-27)。
  状態を in-progress に戻した。Phase 4 の条件にはしない (minor)。直し直しの条件は上の箱。
- 2026-12-27 (直し直し): 判定は今の修正のまま (失敗した一次近似の段は戻す) にして、E1200 の文面だけを main と同じ情報に戻した。
  - `sub_or_err` は、`solve_pending`・`default_literals` の後でも比べ方が失敗し、E1200 を出すと決まってから、一度だけ比べ直す。
    比べ直しは `Ev::as_kept` の中で行う。その中では失敗した trial も変更を残す (BUG-0327 より前の単一化と同じ)。終わると、中の変更
    (解・`base_only`・`base_marked`・`pruned_from`・作ったメタ変数) を全部戻し、燃料・`out_of_fuel`・`out_of_stack` も元に戻す。
    `as_kept` は trial の一つに数えるので、中で trial の深さが 0 に戻って記録が捨てられることはない。成功するプログラムは比べ直さない。
  - 文面 (期待の型・見つかった型・`(unfolded)`・前提条件・refinement・基の型・能力・同じ表示・定義前の関数の注記) は比べ直した表で作る。
    比べ直しが成功した場合、燃料か stack が切れた場合、二つの型が同じに表示される場合は、戻した後の表で作る (判定は変えない。E1220 も出さない)。
  - 領域の逃げ (`escaping_region`) は戻した後の表で決める。そのときの期待の型も戻した後の表で出し、変数だけに適用された解の付かない
    メタ変数を `_` だけにする (`hide_meta_spines`。逃げの注記を出すときの期待の型だけ。ほかの `(_ c)` などは変えない)。
  - `fail_metas` は比べ直しの外で、戻した後の表の型に対して呼ぶ (比べ直しの中で読んだ型を渡すと、解の付いた `?r` が残って別の誤りになる)。
  - 見込みの文面: `escape_arg`・`gui_sound_escape` は手書きの形 (`VkIO s _` と注記・help)、`borrow_escape` は main の
    `Borrow (Unique (UArray Int)) r (Ref (Unique (UArray Int)) r)`、`refined_function_in_data` は main の `IO (refined(d : Int | d /= 0) -> Int)` と
    refinement の注記・help (`(unfolded)` なし)。成功するプログラムのメタ変数の表は変わらないので IR も変わらない見込み。
  - 単体の試験 (`tests.rs`): `as_kept_leaves_no_trace` (メタ変数の表・印・燃料・切れの印・trail・trial の深さが前後で同じ。trial の中でも)、
    `meta_spines_of_variables_are_hidden`、`an_escape_in_a_function_with_a_parameter_is_explained` (`Data.Region` の逃げ。注記の行を
    文字どおり比べ、誤りが 1 つだけ)、`a_failed_first_order_head_is_shown` (`pure (divNZ 10)`)。
  - 一次近似の失敗を表示するほかの所: `elab.rs` の依存パターンの単一化 (`Unif::Stuck` の「definitionally equal でない」) は、添字の型を
    失敗の後の表で出す。比べるのは添字の値で、失敗した段の頭の解は文面の助けにならないので変えない。`main` の型の E1200 は書かれた型を出す。
    `traits.rs` の制約の解の ICE は内部の誤り。ほかの `unify(..).is_ok()` は文面を出さない。`coerce_or_err` は `sub_or_err` で報告する。
  - 設計: 12-cirkalang.md §4.1 に文面の作り方を書いた (文書にした判定の規則は変えないので ADR は要らない)。
  - 比べ直しが成功する場合・二つの型が同じに表示される場合・燃料か stack が切れる場合に、そうするプログラムは見つかっていない。
    `elab.rs` の `a_mismatch_is_shown_from_the_store_as_it_is_after_a_replay_fault` は、試験だけの `ReplayFault` で比べ直しをそうして
    (燃料と stack の切れは `Ev::tick`・`Ev::stopped_by_stack` が残す形)、文面が戻した後の表の型 (`_ Int`) になり、誤りは E1200 の 1 つだけ
    (E1220・E1010 なし)、燃料・`out_of_fuel`・`out_of_stack`・メタ変数の数が故障のない場合と同じで、`?f` は `fail_metas` で失敗の印に
    なることを確かめる。故障のない場合は比べ直しの型 (`Pair Int Int`) になる。
  - 比べ直しの中で注記を作るのに使う燃料は、後で元に戻る (以前は実際の燃料から引かれていた)。燃料が尽きかけた定義では、その後の
    診断が変わりうるが、試験の中にそういうものは見込んでいない (レビューで受け入れた)。
  - 記録を通らずに `sol` を書く所は、比べ直しの中から届かない: `fail_metas` は比べ直しの外で呼ぶ。`elab.rs` のラムダの本体が
    誤りだったときの書き込み (2026-12-27 の時点で 3868 行あたり) は式の精緻化の中だけ。`traits.rs` の制約の解の書き込み (478–525 行
    あたり) は `solve_pending` と未解決の制約の報告の中だけ。比べ直しの中で走るのは `Ev::sub` と、読むだけの表示・注記の関数
    (`show`・`show_unfolded`・`precondition_differs`・`refinement_difference`・`base_only_note`・`capability_of`・
    `function_not_defined_yet`・注記と help を作る関数) だけである。`Metas::as_kept` の説明に、中で `sol` を直接書かないことを書いた。
- 2026-12-28: 直し直しの CI。全体に近い実行 (run 52204584697、f2cf577e。lint・unit・cirkalang-run・cirkalang-rest・misc) がすべて通った。`cirkalang-type-fail` は 210 passed・0 failed。`.stderr` の変更は `escape_arg`・`escape_no_arg`・`gui_sound_escape` の 3 つだけで、どれも手書き (bless なし)。`borrow_escape`・`refined_function_in_data` は main と同じ。
  - IR のゲート (run 52201343965) は、Phase 4 の最終のコードの IR (P1、run 52185357536、c3eb9d1f) と全部同じだった (944 行、skip 6 つ、IRHASH-TOTAL も同じ)。比べる基準は、条件に書いた run 52143691910 の代わりに、Phase 4 の最終のコードにした。
  - その後、Phase 4 の終わりの main (ad483be8) をマージした (8e0c1c2e、衝突なし)。main との差は、このチケットの 11 ファイルだけ。
