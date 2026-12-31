# BUG-0350: 同梱の MoltenVK 1.4.2 が macOS 12.0 を要求する (配布の下限は 11.0)

- 状態: in-progress
- 重大度: minor
- 発見箇所: BUG-0349 の検査 (`scripts/check-cross-artifacts.py` の `ok` の行。CI 52957202831 の成果物)
- 関連: BUG-0349, FEAT-0354, FEAT-0347

## 現象

macOS の成果物に同梱する `moltenvk/libMoltenVK.dylib` (MoltenVK 1.4.2。`docker/Dockerfile.macos` の `MOLTENVK_VERSION`) は、x86_64・arm64 の 2 つのスライスとも minos 12.0 である。配布の下限 (23 §5.4) は macOS 11.0 で、`cirka`・`achc`・ランタイムは BUG-0349 で 11.0 になった。Vulkan を使うプログラム (MoltenVK を読み込む) が macOS 11 で動くかは確かめていない (少なくとも、同梱の部品が宣言する下限が、配布の下限と食い違う)。

数え方: `check-cross-artifacts.py` は第三者の dylib の `minos` を `ok` の行に表示するだけで、失敗させない (`ok   …/moltenvk/libMoltenVK.dylib: Mach-O dynamic library, x86_64 + arm64, install name @rpath/libMoltenVK.dylib, minos 12.0`)。CI の成果物を読んだだけで、実行はしていない。SDL3 は arm64 11.0・x86_64 10.13 で、下限の内側。

## 再現手順

```sh
scripts/build-cross.sh macos --runtime --out out/macos
python3 -I scripts/check-cross-artifacts.py macos out/macos --runtime   # moltenvk/ の行の minos
```

## 期待される動作

配布の文書に書いた下限と、同梱の部品が要求する版が食い違わない。

## 原因

MoltenVK 1.4.2 自体が macOS 12.0 を最低の版としてビルドされている。どの版から 12.0 になったかは確かめていない。

## 修正

- [ ] 案を決める (レビュー)。(A) Vulkan (MoltenVK) を使うプログラムの下限を 12.0 とし、23 §5.4 と GPU の設計書 (15・21 の MoltenVK の項) に書く。(B) 11.0 で動く MoltenVK の版に固定し直す (その版の機能・修正の差を確かめる)。推す案は (A): 新しい MoltenVK を保ち、GPU を使わないプログラムの下限 (11.0) は変わらない
- [ ] 回帰テスト: `check-cross-artifacts.py` が `moltenvk/` の minos を決めた下限と比べ、上がったら失敗する (自己試験つき)
- [ ] 修正 (決めた下限を文書に書く。(B) なら版を固定し直す)

## メモ
