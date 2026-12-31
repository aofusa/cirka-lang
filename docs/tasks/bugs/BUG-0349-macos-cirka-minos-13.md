# BUG-0349: macOS の `cirka`・`achc` が macOS 13.0 を要求する (対象は 11.0)

- 状態: todo
- 重大度: major
- 発見箇所: FEAT-0354 (D5) の CI 52957202831 (`ci-cross: macos-runtime,macos-open-sdk`)
- 関連: FEAT-0352, FEAT-0353, FEAT-0354, FEAT-0347

## 現象

`docker/Dockerfile.macos` が作る macOS の `cirka` と `achc` (universal2) は、2 つの CPU (x86_64・arm64) のスライスのどれも、`LC_BUILD_VERSION` が `minos 13.0.0`・`sdk 26.4.0` である。配布の対象の下限は `macosx11.0.0` (23 §5.4。利用者のプログラムは、D3 の試験で minos 11.0)。macOS 11・12 で `cirka` が起動するかは確かめていない (少なくとも、宣言した下限が対象と食い違う)。

- ベースの SDK (`bundled`) でも Open SDK (`open`) でも同じで、D5 の前からある。
- ランタイム (`rt/*/libcirka_rt.a`) のオブジェクトは、arm64 が `minos 11.0.0` (379 個)、x86_64 が `VERSION_MIN_MACOSX 10.12.0` (284 個) で、問題ない。
- `scripts/check-cross-artifacts.py` は `minos` を確かめないので、CI は通っていた。

数え方: CI の成果物 `cross-macos` と `cross-macos-open-sdk` の `cirka`・`achc` を、Python で fat の Mach-O として読み、スライスごとにロードコマンドを読んだ (実行はしていない)。ランタイムは `ar` のメンバーごとに同じく読んだ。

## 再現手順

```sh
scripts/build-cross.sh macos --runtime --out out/macos
# out/macos/cirka の各スライスの LC_BUILD_VERSION の minos を読む (llvm-objdump --macho --private-headers など)
```

## 期待される動作

`cirka`・`achc` の各スライスの `minos` が 11.0 以下で、`check-cross-artifacts.py` がそれを確かめる。

## 原因

zig が自分の既定でリンクしている。`cacher` の段の zig のリンクの行 (`ZIG_VERBOSE_LINK=1`) は `zig ld -dynamic -platform_version macos 13.0.0 26.4 …` で、配備目標も SDK の場所 (`-syslibroot`・`-L`・`-F`) も渡っていない。zig 0.16.0 の既定の範囲が 13.0.0〜26.4 で、libSystem の stub も zig 自身のもの (`sdk 26.4.0`) を使っていると読める (推測。zig の資料では確かめていない)。

## 修正

- [ ] 回帰テスト: `check-cross-artifacts.py` に、`cirka`・`achc` の各スライスとランタイムのオブジェクトの `minos` が 11.0 以下であることの検査を足す (自己試験つき)
- [ ] 修正。案: (A) ビルドで `MACOSX_DEPLOYMENT_TARGET=11.0` を設定し、cargo-zigbuild が zig に配備目標を渡すか、zig 0.16 が 11.0 を対象にできるかを確かめる。(B) `cirka`・`achc` を、利用者のプログラムと同じく clang と lld で Open SDK に対してリンクする (D3 の形、`-mmacos-version-min=11.0`。D5 で Open SDK がイメージに入る)
- [ ] 使う libSystem の記号が 11.0 にあることを、D3 の一覧 (`tests/macos/libsystem-symbols.txt`) と同じ考え方で確かめる
- [ ] CI の `ci-cross: macos-runtime` で、`cirka`・`achc` の 2 つのスライスが minos 11.0 以下になる

## メモ
