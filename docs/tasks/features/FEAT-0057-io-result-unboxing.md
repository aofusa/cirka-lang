# FEAT-0057: IO の結果の unboxing (bind を通る値の箱を消す)

- 状態: done
- トラック: 共通基盤
- マイルストーン: M2
- 優先度: P2
- 依存: BUG-0011
- 設計: docs/design/06-ir.md §1.6

## 概要

BUG-0011 の修正で、IO (と `Borrow` などの newtype) のループは状態トークンを受け渡す直接の呼び出しになった。
しかし `x <- U.index a i` のように bind を通る `Double` / `Int` は箱 (`D#`) のまま受け渡され、
n-body の借用版は 1 ステップあたり約 190 回確保する (線形版は 0 回)。20 万ステップで 0.91 s 対 0.13 s。

## 作業内容

- [x] `f$io` の結果に CPR (worker/wrapper の構築子結果) を適用する。結果は `a` で、状態トークンの後ろに来る (FEAT-0065・0220 で済み)
- [x] bind の継続に渡る値が即座に `case` される場合に、箱を作らない (`let! x = … in case x of D# u`) (同上)
- [x] 計測して 06-ir.md §1.6 と bench-report を更新

## 受け入れ条件

- [x] n-body の借用版の確保がステップ数に比例しない (または大幅に減る)
- [x] `tests/achc/run/h3/borrow_loop.hs` の `max-allocs` を下げる
- [x] テストを追加し `scripts/ci.sh` が通る

## メモ

- 着手時に計測すると、目的はすでに満たされていた。BUG-0011 の後に残った bind を通る値の箱は、その後の最適化 (状態トークンの
  worker の newtype への一般化 FEAT-0220、CPR FEAT-0065・0081、評価済みの引数の判定 FEAT-0078 など) で消えている。どの変更で
  消えたかは二分探索していない。
- n-body の借用版 (`own.chs` のループを `borrowMut` と `Borrow` モナドで書いたもの、-O2) の確保は 1000 ステップでも 2000 ステップでも
  604 回 (線形な版と同じ。ステップ数によらない)。10 万ステップの命令数は 45,741,501 (線形な版 45,741,642)、500 万ステップの時間は
  1.16 s 対 1.18 s (順番を入れ替えると 1.31 s 対 1.19 s。揺れの中)。06-ir.md §1.6 と bench-report.md に記録した。
- `tests/achc/run/h3/borrow_loop.hs` は全体で 75 回の確保 (配列と出力だけ。BUG-0011 の後は 1 ステップ 6 回) で、`max-allocs` を
  100000 から 200 に下げた。
- 回帰テスト `tests/achc/run/zerocost/borrow.hs` と `borrow_hand.hs` (同じループを `borrowMut`/`Borrow` と、`U.read`/`U.write` の
  線形な受け渡しで書く。`same-cost-as` で確保・RC 操作・ステップ・大きさが手書き以下)。
