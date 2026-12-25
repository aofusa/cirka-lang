# FEAT-0321: Vim 風のテキストエディタ `cirka-vim` (`apps/editor/`) (Phase 3B-2)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0326
- 設計: [18-apps.md](../../design/18-apps.md)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3B のアプリ。モードを持つ端末のテキストエディタ。バッファは一意な配列と所有権を活かしたギャップバッファかピーステーブルにする。

## 作業内容

- [x] ノーマル・挿入・コマンドのモード: `h` `j` `k` `l`・`i` `a` `o`・`dd` `yy` `p`・`u`・`:w` `:q` `:wq`・`/` の検索
- [x] バッファ (ギャップバッファかピーステーブル) とアンドゥ
- [x] 端末の raw モード (`extern "C"` の termios) と画面の描画
- [x] ヘッドレス (キーの列を入力に与える) の実行

## 受け入れ条件

- [x] ヘッドレスの統合テストが CI で通り、リーク 0
- [x] `cirka fmt --check` と `cirka lint` が通る
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

- 設計は [18-apps.md](../../design/18-apps.md) §4 と ADR-304〜306。モジュールは `Gap`・`Model`・`Undo`・`Motion`・`Keys`・`Screen`・`Term`・`Main` (`apps/editor/src/`)。
- バッファは線形な `Gap` (`Unique (UArray Int)` のギャップバッファ)。純粋な `Keys.step` が `Gap` と非線形の状態 `Ed` を受け取って返し、ファイルへの書き込みは `Ed` の要求 (`ReqWrite`) として `Main` のループが行う。取り消しは変更ごとの逆の操作の群の積み。
- ヘッドレスは標準入力が端末でないとき (または `--headless`) に入り、キーは標準入力のバイト (Esc `0x1b`、Enter `0x0d`/`0x0a`、Backspace `0x7f`/`0x08`)。`--size=列x行`・`--dump-screen` で最後の画面を平文で出す。ケースは 110 (`tests/cases/`)。
- **ビルドは未確認**: この単位は手元でビルドもテストもしていない (GitHub CI が初回)。受け入れ条件の 3 つ (CI のケースとリーク 0・`cirka fmt --check`/`lint`・`scripts/ci.sh`) は CI の結果で確かめる。`cirka fmt --check` は書式の細部 (長い行の折り返しなど) で落ちる見込みなので、bless のパッチで直す。
- 期待の出力 (`.stdout`・`.files/`) はすべて、`Keys`・`Motion`・`Screen` の規則を写した Python のモデルで作った手書きで、実行結果からは作っていない。CI で食い違えば、まず実装とモデルのどちらが誤りかを見てから bless する。
- 限界は 18-apps.md §4.7 (バイト単位・矢印キーなし・やり直しなし・Linux の端末だけ ほか)。
- 修正の 1 回目 (独立したレビュー): 矢印・Delete・PgUp を読み飛ばす、行を先に消す、数と `p` の上限とループ化、`Gddu` のカーソル、`2d3d`・`:x`・`w!`・標準出力が端末でないとき・長いキー列のケース。
- 修正の 2 回目: キーワード `total` を名前に使っていた (Motion.gotoLine) のを直した。取り消しの位置は削除の記録に持つ。レジスタの末尾の改行は `reverse` による。
- 2026-12-25: Phase 3 の統合の候補 (BUG-0213・0214・0220 の修正と、エディタ・チェスとソリティア・シェルと電卓) の GitHub CI の全体の実行で CI の項目を確かめ、feat/phase3 に統合した。
