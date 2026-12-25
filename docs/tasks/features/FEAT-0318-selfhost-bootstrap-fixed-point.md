# FEAT-0318: ブートストラップ (`bootstrap/build.sh`)・Stage 2 と Stage 3 の固定点・Stage 0 と Stage 1 の性能比較 (Phase 3A-3)

- 状態: todo
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0317
- 設計: [17-selfhost.md](../../design/17-selfhost.md) (FEAT-0314 で作る)

## 概要

Phase 3 (Antigravity の指示書 `phase3-instructions.md`、2026-12-25) の 3A の 5 番目 (Wave 3)。`bootstrap/build.sh` で Stage 0 → Stage 1 → Stage 2 → Stage 3 を作り、Stage 2 と Stage 3 の生成する LLVM IR (またはバイナリ) が完全に一致すること (固定点) を CI で確かめる。
Stage 0 と Stage 1 のコンパイル時間と、`bench/` の代表の題材の実行時間を計測して記録する。

## 作業内容

- [ ] `bootstrap/build.sh`: 各段のビルドと固定点の比較
- [ ] 共通のテストを Stage 0 と Stage 1 で回し、出力・終了コード・リーク 0 が一致することを確かめる
- [ ] CI のジョブ (または既存のシャード) での実行
- [ ] Stage 0 / Stage 1 のコンパイル時間と生成コードの実行時間の計測

## 受け入れ条件

- [ ] CI で Stage 2 と Stage 3 の出力が完全に一致する
- [ ] 計測の結果をこのチケットに記録する
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ


