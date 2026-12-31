# BUG-0350: 同梱の MoltenVK 1.4.2 が macOS 12.0 を要求する (配布の下限は 11.0)

- 状態: done
- 重大度: minor
- 発見箇所: BUG-0349 の検査 (`scripts/check-cross-artifacts.py` の `ok` の行。CI 52957202831 の成果物)
- 関連: BUG-0349, FEAT-0354, FEAT-0347

## 現象

macOS の成果物に同梱する `moltenvk/libMoltenVK.dylib` (MoltenVK 1.4.2。`docker/Dockerfile.macos` の `MOLTENVK_VERSION`) は、x86_64・arm64 の 2 つのスライスとも minos 12.0 である。配布の下限 (23 §5.4) は macOS 11.0 で、`cirka`・`achc`・ランタイムは BUG-0349 で 11.0 になった。Vulkan を使うプログラム (MoltenVK を読み込む) が macOS 11 で動くかは確かめていない (少なくとも、同梱の部品が宣言する下限が、配布の下限と食い違う)。

数え方 (修正前): `check-cross-artifacts.py` は第三者の dylib の `minos` を `ok` の行に表示するだけで、失敗させない (`ok   …/moltenvk/libMoltenVK.dylib: Mach-O dynamic library, x86_64 + arm64, install name @rpath/libMoltenVK.dylib, minos 12.0`)。CI の成果物を読んだだけで、実行はしていない。SDL3 は arm64 11.0・x86_64 10.13 で、下限の内側。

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

- [x] 案を決める (レビュー)。(A) Vulkan (MoltenVK) を使うプログラムの下限を 12.0 とし、23 §5.4 と GPU の設計書 (15・21 の MoltenVK の項) に書く。(B) 11.0 で動く MoltenVK の版に固定し直す (その版の機能・修正の差を確かめる)。推す案は (A): 新しい MoltenVK を保ち、GPU を使わないプログラムの下限 (11.0) は変わらない
- [x] 回帰テスト: `check-cross-artifacts.py` が `moltenvk/` の minos を決めた下限と比べ、上がったら失敗する (自己試験つき)
- [x] 修正 (決めた下限を文書に書く。(B) なら版を固定し直す)

## メモ

- 決定 (2026-12-31 のレビュー): 案 (A)。MoltenVK 1.4.2 を保ち、Vulkan (MoltenVK) を使うプログラムの下限を macOS 12.0 とする。GPU を使わないプログラムと `cirka`・`achc`・ランタイムの下限は 11.0 のまま。
- 変えたもの: `scripts/check-cross-artifacts.py` に `MOLTENVK_FLOOR = "12.0.0"` を足し、`min_os_problem` が下限を引数に取るようにした (既定は `MACOS_FLOOR`)。`check_moltenvk_dylib` は各スライスの `minos` が 12.0 より高いか宣言がなければ失敗する。`ok` の行の `minos …` は残る。レビューの依頼より少し広く、`check_sdl3_dylib` も SDL3 の `minos` を 11.0 (`MACOS_FLOOR`) と比べる (今の SDL3 は arm64 11.0・x86_64 10.13 で通る。新しい SDL3 が下限を黙って上げるのを止める)。23 §5.4・15 の `moltenvk/` の項・21 §8.2 に下限を書いた。
- 試験: `tests/cross_build.rs` の Mach-O の fixture (`dylib_slice_min`・`moltenvk_binary_min`・`sdl3_binary_min`) が `minos` を宣言できるようにし、`the_checker_keeps_moltenvk_within_its_macos_floor` (12.0 は通り `minos 12.0` を表示、13.0・12.0.1 は版と下限 12.0 を名指して失敗、宣言なしは失敗、11.0・10.13 は通る) と `the_checker_keeps_sdl3_within_the_macos_floor` (arm64 11.0 と x86_64 10.13 は通る、12.0 と宣言なしは失敗) を足した。既存の fixture の MoltenVK は 12.0、SDL3 は arm64 11.0・x86_64 10.13 と実物に合わせた。`--self-test` にも両方の下限の比べ方を足した。
- 確かめ方: この単位ではビルドもテストも動かしていない。`python3 -I -B scripts/check-cross-artifacts.py --self-test` は通った (`ok   self-test`)。`tests/cross_build.rs` は `cargo fmt` だけで、実行は CI で確かめる。実機の macOS 11 で MoltenVK が読み込めるかは確かめていない (下限を 12.0 と文書に書いた)。
- **確かめ (2026-12-31):** CI 53008583727 (`fix/p5-b0350` f0886740。試した木 = 枝の木) が全ジョブ緑。実物の成果物での checker の行: `moltenvk/libMoltenVK.dylib` は x86_64 + arm64 で `minos 12.0` (下限 12.0 の内側で ok)、`sdl3/libSDL3.dylib` と `sdl3/SDL3.framework/Versions/A/SDL3` は `minos arm64 11.0, x86_64 10.13` (下限 11.0 の内側で ok)。main には、統合の枝 `integ/p5-bugs` の全体の実行 53017457055 (全ジョブ緑。cross は windows-tests・macos-runtime・macos-bundled-sdk) を経て、282b01be で入った。実機の macOS 11・12 で MoltenVK が読み込めるかは D4 (FEAT-0353) の残り。
