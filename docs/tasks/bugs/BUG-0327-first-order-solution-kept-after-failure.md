# BUG-0327: 一次近似の単一化が失敗しても、その中で付けたメタ変数の解が残る (領域の逃げの注記が出ない)

- 状態: todo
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

- [ ] 再現の試験: `withGpu` の逃げを引数のある関数の中に置いた fail の試験 (注記が出ること) と、引数のない形
- [ ] 一次近似が失敗したら、その中で付けた解 (prune で作った分も) を戻す。`first_order` と `sub_flex` の両方
- [ ] 単一化の失敗をエラーにしない呼び出しを確かめる: `elab.rs` の結果を捨てる所 (2026-12-27 の時点で 3465 行あたり)、
  `coerce.rs` (701 行あたり)、`traits.rs` (831 行あたり)。TT Lint は debug のビルドでしか走らないので、release での守りには数えない
- [ ] `tests/cirkalang/fail/vulkan/gui_sound_escape.stderr` を手書きの形 (`VkIO s _` と注記・help) に戻す

## メモ

- 2026-12-27: P4-4e の bless の実行 (52132229022) で見つけ、レビューがコードを読んで原因を絞った。P4-4 と main への統合の条件にはしない。
