# FEAT-0321: Vim 風のテキストエディタ `cirka-vim` (`apps/editor/`) (Phase 3B-2)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0326
- 設計: [18-apps.md](../../design/18-apps.md)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3B のアプリ。モードを持つ端末のテキストエディタ。バッファは一意な配列と所有権を活かしたギャップバッファかピーステーブルにする。

## 作業内容

- [ ] ノーマル・挿入・コマンドのモード: `h` `j` `k` `l`・`i` `a` `o`・`dd` `yy` `p`・`u`・`:w` `:q` `:wq`・`/` の検索
- [ ] バッファ (ギャップバッファかピーステーブル) とアンドゥ
- [ ] 端末の raw モード (`extern "C"` の termios) と画面の描画
- [ ] ヘッドレス (キーの列を入力に与える) の実行

## 受け入れ条件

- [ ] ヘッドレスの統合テストが CI で通り、リーク 0
- [ ] `cirka fmt --check` と `cirka lint` が通る
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ


