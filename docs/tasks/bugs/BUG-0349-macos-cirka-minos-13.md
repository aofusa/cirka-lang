# BUG-0349: macOS の `cirka`・`achc` が macOS 13.0 を要求する (対象は 11.0)

- 状態: in-progress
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

- [x] 回帰テスト: `check-cross-artifacts.py` に、`cirka`・`achc` の各スライスとランタイムのオブジェクトの `minos` が 11.0 以下であることの検査を足す (自己試験つき)
- [x] 修正: 案 A (`ENV MACOSX_DEPLOYMENT_TARGET=11.0`) が効いた (CI 52966809694)。案: (A) ビルドで `MACOSX_DEPLOYMENT_TARGET=11.0` を設定し、cargo-zigbuild が zig に配備目標を渡すか、zig 0.16 が 11.0 を対象にできるかを確かめる。(B) `cirka`・`achc` を、利用者のプログラムと同じく clang と lld で Open SDK に対してリンクする (D3 の形、`-mmacos-version-min=11.0`。D5 で Open SDK がイメージに入る)
- [ ] 使う libSystem の記号が 11.0 にあることを、D3 の一覧 (`tests/macos/libsystem-symbols.txt`) と同じ考え方で確かめる
- [x] CI の `ci-cross: macos-runtime` で、`cirka`・`achc` の 2 つのスライスが minos 11.0 以下になる (CI 52966809694。Open SDK でも同じ)

## メモ

### 回帰の検査 (着手時に書いた)

`scripts/check-cross-artifacts.py` は、macOS の `cirka`・`achc` の各スライスと、`--runtime` のときの `rt/**/libcirka_rt.a` の各 Mach-O オブジェクトについて、最低の macOS (`LC_BUILD_VERSION` の `minos`、なければ `LC_VERSION_MIN_MACOSX` の version) を読む。11.0 (定数 `MACOS_FLOOR`、23 §5.4 とドライバの `--target=…-apple-macosx11.0.0` に合わせる。`tests/cross_build.rs` が一致を確かめる) より高いか、どちらの命令もなければ `FAIL` で、ファイル・スライスまたはメンバー・版を示す。`ok` の行は `minos 11.0` などを示す。`sdl3/`・`moltenvk/` (第三者の固定されたバイナリ) は `minos` を `ok` の行に出すだけで、失敗させない。自己試験 (`--self-test`) と `tests/cross_build.rs` に、11.0 (通る)・13.0 (失敗)・`LC_VERSION_MIN_MACOSX` 10.12 (通る)・命令なし (失敗) の場合を足した。

CI 52957202831 の成果物 (実行せず、読むだけ) に当てた結果:

```sh
python3 -I scripts/check-cross-artifacts.py macos <artifact directory> --runtime
```

```
FAIL <artifact directory>/cirka: the x86_64 slice asks for macOS 13.0, above the floor 11.0
FAIL <artifact directory>/achc: the x86_64 slice asks for macOS 13.0, above the floor 11.0
ok   <artifact directory>/rt/aarch64-apple-darwin/libcirka_rt.a: archive, ..., 379 Mach-O objects for arm64, minos 11.0
ok   <artifact directory>/rt/x86_64-apple-darwin/libcirka_rt.a: archive, ..., 284 Mach-O objects for x86_64, minos 10.12
ok   <artifact directory>/sdl3/...: ..., minos arm64 11.0, x86_64 10.13
ok   <artifact directory>/moltenvk/libMoltenVK.dylib: ..., minos 12.0
```

(`sdl3/` の x86_64 は 10.13、`moltenvk/` は 12.0 で、どちらも 11.0 以下か、第三者のバイナリで検査の対象外。MoltenVK の 12.0 は、`libMoltenVK.dylib` を使う macOS 11 の利用者には注意が要る: 別の項目として扱う。)

### 修正 A (効いた。CI 52966809694)

`docker/Dockerfile.macos` の段 `sdk` に `ENV MACOSX_DEPLOYMENT_TARGET=11.0` を足した (`cacher` と `builder` が同じ値で始まる)。わかったこと (イメージの recipe と、リポジトリの記録だけから。zig・cargo-zigbuild の資料はダウンロードしていない。**確信は中くらい**): zig は `MACOSX_DEPLOYMENT_TARGET` と `-mmacosx-version-min` を読む。ただし zig 0.16 の対象にできる最低の macOS は 13 かもしれず (既定の範囲が 13.0.0〜26.4 であることと合う)、その場合 11.0 は無視されるか、リンクが失敗する。cargo-zigbuild が環境変数を zig の `-target` に渡すかも確かめていない。→ CI 52966809694 で否定された: zig 0.16 は 11.0 を受け取り、cargo-zigbuild も環境変数を渡した (下の「CI の結果」)。

CI (`ci-cross: macos-runtime,macos-open-sdk`) で見ること: `check-macos.log` の `ok` の行が、`cirka`・`achc` の 2 つのスライスで `minos 11.0` (またはそれ以下)、ランタイムが `minos 11.0` と `10.12`、`FAIL` がないこと。`cacher` のログの `-platform_version macos` の行が `11.0.0` になること。

### 次の手 (A が通らないとき): 修正 B (A が効いたので使わない。記録として残す)

`cirka`・`achc` を、利用者のプログラムと同じく clang と lld で Open SDK に対してリンクする (`--target=<arm64|x86_64>-apple-macosx11.0.0 -fuse-ld=lld -isysroot <Open SDK>`、23 §5.9 の D3 の形)。cargo-zigbuild は各スライスの `.o`・`.a` を作るところまでにし (リンクしない)、リンクを `Dockerfile.macos` の段 `builder` の clang と lld に替え、2 つのスライスを `lipo` で 1 つにして署名する。使う libSystem の記号が 11.0 にあることは、`tests/macos/libsystem-symbols.txt` の一覧で確かめる。

### CI の結果 (52966809694、b399ab81。lint・misc と `ci-cross: macos-runtime,macos-open-sdk`)

- `cross (macos)` と `cross (macos, open SDK)` は成功。2 つの `check-macos.log` に `FAIL` はなく、`cirka`・`achc`・ランタイムの行は次のとおり (debug のランタイムも同じ版。数え方: CI の成果物 `cross-logs-macos`・`cross-logs-macos-open-sdk` の `check-macos.log` を grep した):

  ```
  ok   cirka: arm64, x86_64, arm64 signed, minos 11.0
  ok   achc: arm64, x86_64, arm64 signed, minos 11.0
  ok   rt/aarch64-apple-darwin/libcirka_rt.a: archive, 7416872 bytes, 379 Mach-O objects for arm64, minos 11.0
  ok   rt/x86_64-apple-darwin/libcirka_rt.a: archive, 7551680 bytes, 284 Mach-O objects for x86_64, minos 10.12 to 11.0
  ```

- `cacher` の段の zig のリンクの行は、2 つの SDK、2 つの CPU とも `zig ld -dynamic -platform_version macos 11.0.0 26.4 -dead_strip -e _main -o …` (前は `13.0.0`)。
- x86_64 のランタイムのオブジェクトは、前は 284 個すべて 10.12 で、いまは 10.12 から 11.0 まで。ランタイムのクレート自身のオブジェクトが 11.0 になり、前もってビルドされた標準ライブラリのオブジェクトが 10.12 のままと読める (推測。版ごとの個数は数えていない)。
- clippy は失敗した: `error: function `macho` is never used` (`tests/cross_build.rs:2189`)。試験を書き換えたとき、補助関数 `macho` の最後の呼び手がなくなっていた。47af04f8 で消した。clippy が落ちたので試験 (misc) は流れていない (skipped)。次の CI で確かめる。
- 同梱の MoltenVK 1.4.2 の minos 12.0 は、BUG-0350 として起票した。
