# BUG-0327: 一次近似の単一化が失敗しても、その中で付けたメタ変数の解が残る (領域の逃げの注記が出ない)

- 状態: in-progress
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
- [ ] 直し直し (CI の run 52174976087 の結果): 一次近似が失敗した後の診断が main より情報を失わないこと。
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
