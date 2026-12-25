# FEAT-0053: macOS ターゲットへの移植

- 状態: in-progress
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P2
- 依存: FEAT-0052, FEAT-0045
- 設計: [15-gpu-and-remote.md](../../design/15-gpu-and-remote.md)

## 概要

Mach-O 出力とランタイムの POSIX 移植 (kqueue)。ツールチェーンは Docker でクロスビルドし (cargo-zigbuild、universal2)、遠隔ホストには実行ファイルを置く (ADR-252)。

## 作業内容

- [ ] ターゲットトリプルの切り替え (ホストの CPU に合わせる) — P2C-2
- [ ] ランタイムの OS 抽象化層 — P2C-2 の 2 回目
- [ ] kqueue — P2C-2 の 2 回目
- [x] コンパイラ (`cirka`・`achc`) が macOS (x86_64・arm64) でビルドでき、`--version`・`check`・`run --interp` が動くように、Unix 専用のコードを整理する (ADR-253、P2C-3)
- [x] `docker/Dockerfile.macos` (cargo-zigbuild、universal2)・`scripts/build-cross.sh`・`scripts/check-cross-artifacts.py` (P2C-3)
- [x] CI のクロスビルドのジョブ (制御行 `ci-cross`、ADR-254、P2C-3)
- [ ] 遠隔でのテスト実行 — P2C-4 (`scripts/remote.sh`)

## 受け入れ条件

- [ ] 遠隔の macOS で run テストの主要部が通る
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

### P2C-3: クロスビルド (ADR-252〜254)

- ビルドの方法を改めた。macOS ホストでネイティブにビルドせず、Docker で cargo-zigbuild を使って universal2 の `cirka`・`achc` を作る。ホストには実行ファイルと、`scripts/remote.sh` が同期した `lib/` を置く。理由と代わりの手段は [15-gpu-and-remote.md](../../design/15-gpu-and-remote.md) §3.2。
- `docker/Dockerfile.macos` のランタイムのステージ (`libcirka_rt.a`) は `BUILD_RUNTIME=0` で無効にしてある。P2C-2 の 2 回目 (ランタイムの移植) の後、`scripts/build-cross.sh macos --runtime` で有効にし、フラグ (`RUNTIME_RUSTFLAGS`) を `scripts/build-runtime.sh` に合わせる。
- 標準ライブラリの場所は、ビルドしたソースの場所がなければ、実行ファイルと現在のディレクトリの祖先から `lib/cirkalang`・`lib/cirka-base` を探す (`cirka_driver::config::dir_in_checkout`)。`CIRKA_LIB_DIR`・`ACHC_LIB_DIR` で指定もできる。
- macOS で動かないもの: arm64 のインタプリタの C 関数の呼び出し (BUG-0166)。インタプリタの OS 層は macOS の値に直したが、動かして確かめていない部分が残る (BUG-0169)。ランタイムの移植が終わるまで、ネイティブの実行ファイル (`run`・`build`) も動かない。
- CI の結果 (実行 51682607236): クロスビルドは通り、`cirka`・`achc` は fat の Mach-O (arm64・x86_64)。arm64 のスライスは Zig のリンカが ad hoc に署名する。`scripts/check-cross-artifacts.py` は arm64 のスライスの `LC_CODE_SIGNATURE` を要求する。
- **ランタイムのライブラリは、CI でまだビルドも検査もしない** (`--runtime` を付けない)。P2C-2 の 2 回目 (macOS は 2a、Windows は 2b) でランタイムの移植が入ってから有効にする。

