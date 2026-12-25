# FEAT-0317: セルフホストコンパイラの LLVM IR の生成・リンク・自分自身のコンパイル (Phase 3A-2c)

- 状態: todo
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0316, FEAT-1040
- 設計: [17-selfhost.md](../../design/17-selfhost.md) (FEAT-0314 で作る)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3A の 4 番目。MIR から LLVM IR のテキストを出し、clang でランタイムとリンクする。`selfhost/` 自身をコンパイルできる最小のコアを完成させる。

## 作業内容

- [ ] `codegen.cirka`: LLVM IR (`.ll`) の生成とリンクの呼び出し
- [ ] `build` / `run` / `emit-ll`
- [ ] Stage 1 (Stage 0 がビルドしたセルフホスト) で `selfhost/` をコンパイルする

## 受け入れ条件

- [ ] 共通のテスト (`tests/cirkalang/run/` のうちセルフホストの範囲) で、Stage 0 と Stage 1 の出力・終了コードが一致し、リーク 0
- [ ] Stage 1 が `selfhost/` をコンパイルでき、できた Stage 2 が同じテストを通る
- [ ] `cirka fmt --check` と `cirka lint` が通る
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ


