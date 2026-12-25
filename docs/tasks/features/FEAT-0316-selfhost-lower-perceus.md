# FEAT-0316: セルフホストコンパイラの Core・MIR への降下と Perceus (Phase 3A-2b)

- 状態: todo
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0315
- 設計: [17-selfhost.md](../../design/17-selfhost.md) (FEAT-0314 で作る)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3A の 3 番目。型付きの木を、17-selfhost.md の Core と MIR に降ろし、Perceus で dup / drop を入れる。
MIR には検証器を用意し、各パスの後に走らせる (AGENTS.md §8)。

## 作業内容

- [ ] `lower.cirka`: Core・MIR への降下 (パターン照合のコンパイルを含む)
- [ ] Perceus: dup / drop の挿入。リークがないことの根拠を設計書に書く
- [ ] MIR の検証器と `emit-mir`

## 受け入れ条件

- [ ] MIR の出力と検証器のテストが CI で通り、リーク 0
- [ ] `cirka fmt --check` と `cirka lint` が通る
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ


