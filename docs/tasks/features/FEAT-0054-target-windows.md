# FEAT-0054: Windows ターゲットへの移植

- 状態: in-progress
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P2
- 依存: FEAT-0052, FEAT-0045
- 設計: [15-gpu-and-remote.md](../../design/15-gpu-and-remote.md)

## 概要

PE/COFF 出力 (x86_64-pc-windows-msvc) とランタイムの Win32 移植。アンワインドは当面 abort。ツールチェーンは Docker でクロスビルドし (cargo-xwin、`+crt-static`)、遠隔ホストには実行ファイルを置く (ADR-252)。

## 作業内容

- [ ] ターゲットの切り替えとリンク — P2C-2
- [ ] VirtualAlloc・スレッド・コンソール I/O・スタックサイズ — P2C-2 の 2 回目
- [x] コンパイラ (`cirka`・`achc`) が Windows でビルドでき、`--version`・`check`・`run --interp` が動くように、Unix 専用のコードを整理する (ADR-253、P2C-3)
- [x] `docker/Dockerfile.windows` (cargo-xwin、`+crt-static`)・`scripts/build-cross.sh`・`scripts/check-cross-artifacts.py` (P2C-3)
- [x] CI のクロスビルドのジョブ (制御行 `ci-cross`、ADR-254、P2C-3)
- [ ] 遠隔でのテスト実行 — P2C-4 (`scripts/remote.sh`)

## 受け入れ条件

- [ ] 遠隔の Windows で run テストの主要部が通る
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

### P2C-3: クロスビルド (ADR-252〜254)

- ビルドの方法を改めた。Windows ホストにはクロスビルドした `cirka.exe`・`achc.exe` を置く (ホストに clang も Rust も要らない)。理由は [15-gpu-and-remote.md](../../design/15-gpu-and-remote.md) §3.2。
- `+crt-static` で C ランタイムを静的にリンクし、`VCRUNTIME140.dll` に依存しない。`scripts/check-cross-artifacts.py` が import の表を見て確かめる。
- `docker/Dockerfile.windows` のランタイムのステージ (`cirka_rt.lib`) は `BUILD_RUNTIME=0` で無効にしてある。P2C-2 の 2 回目の後、`scripts/build-cross.sh windows --runtime` で有効にし、フラグ (`RUNTIME_RUSTFLAGS`) を合わせる。
- Windows で動かないもの (実行時に「対応していない」と報告する): インタプリタの C 関数の呼び出しと OS 層 (ディレクトリ・作業ディレクトリ・ホスト名・子プロセス、BUG-0165)、`bindgen` の libclang。ネイティブの実行ファイルは、ランタイムの移植と、clang のあるホストでのリンクが要る (ホストに clang がない)。
- CI の結果 (実行 51682607236): クロスビルドは通り、`cirka.exe`・`achc.exe` は x86-64 のコンソールの PE で、C ランタイムの DLL を import しない。リンクの LNK4099 の警告は `/ignore:4099` で消す。
- **ランタイムのライブラリは、CI でまだビルドも検査もしない** (`--runtime` を付けない)。P2C-2 の 2 回目 (macOS は 2a、Windows は 2b) でランタイムの移植が入ってから有効にする。

