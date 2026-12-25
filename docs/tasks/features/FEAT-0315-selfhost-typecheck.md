# FEAT-0315: セルフホストコンパイラの型検査 (Phase 3A-2a)

- 状態: todo
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0314
- 設計: [17-selfhost.md](../../design/17-selfhost.md) (FEAT-0314 で作る)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3A の 2 番目。17-selfhost.md の型の範囲で、名前解決した木を型検査し、型付きの木にする。
まず自分自身の検査に要る範囲を作り、QTT・所有権・依存型は部分集合を段階的に広げる (広げた範囲を設計書に書く)。

## 作業内容

- [ ] `typecheck.cirka`: 型の推論と検査・位置付きの診断
- [ ] 17-selfhost.md の型の節と ADR

## 受け入れ条件

- [ ] 型の正常系と誤りのテストが CI で通り、リーク 0
- [ ] `selfhost/` の全ソースがセルフホストの型検査を通る
- [ ] `cirka fmt --check` と `cirka lint` が通る
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ


