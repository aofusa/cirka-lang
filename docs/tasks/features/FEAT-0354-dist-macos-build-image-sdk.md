# FEAT-0354: 配布 D5: ビルド用のイメージの macOS の SDK を Open SDK にする

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0346, FEAT-0345 (配布は 5A の後)
- 設計: [23-distribution.md](../../design/23-distribution.md) §5.8

## 概要

今の `docker/Dockerfile.macos` が使う `MacOSX11.3.sdk` (第三者の置き場から来た Apple の SDK) を、Open SDK 11.3 で置き換えられるかを確かめ、引数で切り替えられるようにする。公開する macOS の `cirka` も、できれば Open SDK で作るほうが、Windows で決めた方針 (Microsoft のファイルを使わない) と合う。そのため、**この確認は FEAT-0347 の前に行う**。検査が同じ結果になれば、公開する macOS の `cirka` とランタイムは Open SDK で作る。うまくいかないときは、公開を止める条件にはしない。理由をメモに書き、査読者に知らせる (公開する `cirka` は今の SDK で作る)。

## 作業内容

- [x] `docker/Dockerfile.macos` に SDK を選ぶ引数を足し、固定した Open SDK で `cirka` と macOS のランタイムをビルドする (CI 52957202831。統合の全体の実行 52977674753 の macos-open-sdk も緑)
- [x] `scripts/check-cross-artifacts.py` の検査が、今の SDK と同じ結果になるかを確かめる (CI 52957202831。`check-macos.log` がバイトごとに一致)
- [x] 同じなら、公開する macOS の `cirka` とランタイムを Open SDK で作るようにする (FEAT-0347 の macOS のアーカイブ)。CI の `ci-cross` の既定を替えるかは査読者と決める

## 受け入れ条件

- [x] 引数で、今の SDK と Open SDK を切り替えてビルドできる (CI 52957202831)
- [x] Open SDK でのビルドで、`check-cross-artifacts.py` が今と同じ結果になる (CI 52957202831。`check-macos.log` がバイトごとに一致) (CI の `ci-cross: macos`)。ならないときは、その理由がメモにあり、査読者に知らせてある
- [x] テストを追加し `scripts/ci.sh` が通る (D5 の試験は統合の全体の実行 52977674753 で、既定を `open` にした単位の試験は 52995231323 (lint・misc と、cross の macos・macos-bundled-sdk) で通った)

## メモ

- 起票: 2026-12-28 (FEAT-0346 のレビューのあと)。配布の実装は Phase 5A の後に行う (11-roadmap §5.2)。
- 実装: 2026-12-31 (`feat/p5-d5`、`feat/p5-d3` の 0e1d4cb9 から)。**何も動かさずに書いた** (この単位の環境にはビルドも Docker もテストもなかった)。設計は [23-distribution.md](../../design/23-distribution.md) §5.8、ADR-425。下の「未確認」は CI の最初の結果で確定し、確定したら 23 §5.8 とここを書き直す。
- **ベースの SDK へのビルドの道 (ファイルを読んで分かったこと):**
  - `docker/Dockerfile.macos` が SDK を名指すのは 1 か所だけ: `layout_check.c` の段 (`sdk="${SDKROOT:-}"`、なければ `/opt`・`/usr/local`・`/usr/share` の `MacOSX*.sdk` を探す、そして `clang --target=… -isysroot "$sdk" -x c -fsyntax-only -I/sdl3-inc`)。ほかの段は SDK の変数を設定しない。つまり **`SDKROOT` はベースのイメージ (`messense/cargo-zigbuild`) の環境変数** で、Dockerfile の `cargo zigbuild` (`cirka`・`achc`・`cacher` の小さなクレート) はそれを環境から受け取る。
  - ランタイムの静的ライブラリ (`-p cirka-runtime`) は SDK を読まない: `crates/cirka-runtime` に `build.rs` も C のファイルもなく、ワークスペースに外部のクレート (`cc` など) がなく、`cargo zigbuild` はコンパイルだけでリンクしない (Dockerfile の同じ段の注記)。`crates/achc/build.rs` は `git rev-parse` を呼ぶだけ。したがって SDK を読むのは、(a) zig のリンカ (`cirka`・`achc`・`cacher`)、(b) `layout_check.c` の clang、の 2 つ。
  - **読んでいない・分からないこと (未確認):** ベースのイメージが `SDKROOT` を実際にどの値に設定しているか (記憶では `/opt/MacOSX11.3.sdk`。Dockerfile の探索は、設定がなくても動くように書かれている)・cargo-zigbuild が `SDKROOT` から zig に何を渡すか (記憶では `-isysroot`・`-F`・`-L`・`-I` のいずれか)・**zig が libSystem の stub に SDK のものと zig 自身のもの (zig は macOS 向けの `libSystem.tbd` と libc のヘッダを同梱する) のどちらを使うか**。最後の点が重要で、zig が SDK を読まないなら、`cirka`・`achc` の比較は SDK の差を見ない。
  - そのため `bundled` でも `open` でも、ステージ `sdk` (環境変数・`MacOSX*.sdk`・`libSystem.B.tbd` の一覧・cargo-zigbuild と zig の版) と `cacher` (`ZIG_VERBOSE_LINK=1` の、SDK・sysroot・`.tbd` を含む行) が、これらをビルドのログに出す。
- **`open` の選択:** ベースの SDK を **取り除き**、同じ `SDKROOT` のパスに Open SDK を置く (環境変数を替える案は、`ENV` を条件で替えられないので採らなかった)。取り除くので、ベースの SDK を読む手順は失敗する。さらにステージ `sdk` が、(1) `SDKROOT` がディレクトリであること (2) 別の `MacOSX*.sdk`・`usr/lib/libSystem.B.tbd` が残っていないこと (3) 木の全ファイルが検証した配布物と同じ SHA-256 であること、を確かめ、`builder` が同じ (3) を `cargo zigbuild` の前と `layout_check.c` の前にもう一度確かめる。固定した値は Dockerfile に写さず、`build-cross.sh --sdk open` が `dist/pins.toml` から読んで渡す。
- **試験 (`tests/cross_build.rs`、`misc` の区画):** `the_macos_image_chooses_its_sdk_by_an_argument_and_has_two_modes` (引数の既定・3 つのステージ・2 つの形・固定の写しがないこと・ベースのダイジェストが変わらないこと)、`build_cross_passes_the_sdk_argument_and_the_pin` (偽の `docker` で、渡す値が `dist/pins.toml` と一致すること・`bundled` に固定の値が渡らないこと・windows と不正な値の拒否)、`ci_cross_macos_open_sdk_builds_with_the_open_sdk_beside_macos_runtime` (`scripts/ci-plan.py` の入力と出力・`all` に入らないこと・`macos-runtime` と並ぶこと・ワークフローの引数と成果物の名前)。既存の 3 つの試験 (ステージの名前の一覧と、SDL3・MoltenVK のステージの範囲) を新しいステージに合わせた。**`scripts/ci-plan.py` を変えたので、`misc` の区画を動かす。**
- **CI で確かめること (調整役への手順):**
  1. 1 つのコミットで `ci-cross: macos-runtime,macos-open-sdk` と `ci-shards: misc` を書く (`ci-plan.py` の変更の試験のため)。
  2. 2 つのジョブ (`cross (macos)` と `cross (macos, open SDK)`) が成功すること。`open` が止まったなら、ステージ `sdk` のログ (`SDKROOT=…`、`MacOSX*.sdk` の一覧、どの検査で止まったか) を読む。
  3. 検査の出力の比較: 成果物 `cross-logs-macos/check-macos.log` と `cross-logs-macos-open-sdk/check-macos.log` が `diff` で同じ (`ok` の行 12 本ほどで `FAIL` がない)。
  4. 成果物の比較: `cross-macos/rt/*/libcirka_rt.a`・`debug/libcirka_rt.a`・`sdl3/`・`moltenvk/` は SDK を読まないので `sha256sum` が **同じ**はず (違えばビルドが決定的でない)。`cirka`・`achc` は、同じならリンクが SDK の差を受けていない。違うなら両方に `llvm-objdump --macho --dylibs-used`・`--private-headers` (`LC_BUILD_VERSION` の `minos` が 11.0)・`llvm-nm -u` を当て、読み込む dylib (`/usr/lib/libSystem.B.dylib` だけ)・`minos`・未定義の記号 (`tests/macos/libsystem-symbols.txt` に収まる) が同じことを見る。
  5. ビルドのログ: `build-macos.log` の `macOS SDK:` の行 (`bundled`: ベースのもの。`open`: Open SDK、ベースのものは消えた)、`layout_check.c for aarch64-apple-darwin` と `x86_64-apple-darwin` の行が両方にあること、`cacher` の `what zig passes about the macOS SDK:` の下の行 (zig が SDK を読むかの答え。`WARNING:` の行なら、zig の出力に SDK を名指す行がなく、答えは出ていない)。
  6. 判定: 3 と 4 が同じなら、受け入れ条件の 2 つ目を満たす。公開する macOS の `cirka`・ランタイムの Open SDK への切り替え (`ci-cross` の既定を替えるか) は査読者と決める。**zig が SDK を読まないと 5 で分かったなら、4 の `cirka`・`achc` の一致は SDK の置き換えを確かめていない**ので、そのことをメモに書き、`layout_check.c` の結果だけを根拠にして、査読者に知らせる。
- **未確認 (CI まで):** 上の「読んでいない」の 3 点。Open SDK の `usr/include` に SDL3 のヘッダが要るもの (`TargetConditionals.h`・`AvailabilityMacros.h`・libc のヘッダ) がそろうか。ベースの `SDKROOT` が未設定のとき `open` は止まる (その場合は、ログを見て、置く場所を決めて直す)。`find / -xdev` の探索の時間 (数秒の見込み)。
- **独立レビュー (2026-12-31、読むだけの査読 1 体):** 判定 FIX-NEEDED (重大 0、主要 1、軽微 4)。
  - 主要: `cacher` の zig の出力は表示されないかもしれない (rustc はリンカの出力を lint `linker_messages` を通してだけ表示し、それが既定で allow なら捨てる)。確かめたこと: rust-toolchain.toml の版 (1.99.1) の `rustc -W help` では `linker-messages` は既定で warn、`linker-info` (情報だけと分かっている行) は allow。zig の行が後者に分けられると隠れるので、小さなクレートで両方を warn にした。SDK を名指す行がないときは `WARNING:` を出し、rustc が表示したリンカの出力の件数も出す (前は `|| true` で黙っていた)。CI の cross のジョブは層のキャッシュを使わないので、この段は毎回動く。
  - 軽微: `ci-plan.py` の説明に `sdk` を足した。`bundled` で変わることの記述を直した (層 2 つ・空の `/open-sdk-in`・`cacher` の出力の扱い)。`build-cross.sh` の usage に `--sdk` を足した。`ci.yml` の説明で `macos-open-sdk` を `macos-runtime` の後に移した。

**CI の結果 (52957202831、8f8ccd2e。`ci-cross: macos-runtime,macos-open-sdk` と lint・misc):** すべて緑。
- 2 つのジョブ: `cross (macos)` 11:34:15〜11:40:38 UTC、`cross (macos, open SDK)` 11:40:41〜11:47:22 UTC。misc は cross_build が passed 108・failed 0・ignored 0 (足した試験 3 つを含む)、macos_link が 15・0・0。misc の `skipped:` の行は、D5 の前からある Windows のリンクの試験の 1 行だけ。
- 手順 3: 2 つの `check-macos.log` はバイトごとに同じ (11 行、すべて `ok`)。
- 手順 4: 成果物は 91 ファイルずつで、名前が同じ。89 が SHA-256 で同じ (`sdl3/` 83・`rt/` 4・`moltenvk/` 2)。`cirka`・`achc` は大きさが同じで、違うのはスライスごとに LC_UUID の 16 バイト、N_OSO の stab の 2 バイト (n_value はオブジェクトの更新時刻で、2 つの値の差 406 秒は 2 つのビルドの時刻の差)、arm64 の署名の 64 バイト (その 2 か所を含む頁のハッシュ) だけ。SDK ではなく、ビルドの時刻による違い。
- 手順 5: `build-cross: macOS SDK:` の行は、`bundled` が「the base image's」、`open` が Open SDK (バイト数と SHA-256 つき)。ステージ `sdk` は、ベースの `SDKROOT=/opt/MacOSX11.3.sdk` (ディスクの上の SDK はそれだけ) を取り除き、同じパスに Open SDK を置いた。`layout_check.c` は 2 つの形で、2 つの CPU とも通った (Open SDK のヘッダで足りる)。
- 手順 5 の zig: `cacher` の zig のリンクの行は 2 つの形で同じ `zig ld -dynamic -platform_version macos 13.0.0 26.4 …` で、rustc が表示したリンカの出力は 2 件ずつ。SDK を指す引数 (`-syslibroot`・`-L`・`-F`・`.tbd`) はない。`cirka`・`achc` の `LC_BUILD_VERSION` も、2 つの形・2 つの CPU で `minos 13.0.0`・`sdk 26.4.0`。**zig は SDK を読まず、自分の stub と既定の版でリンクする。** よって手順 6 のとおり、`cirka`・`achc` の一致は SDK の置き換えを確かめていない。ビルドで SDK を読むのは `layout_check.c` だけで、それは Open SDK で通る。
- 数え方: 成果物を Python で読んだ (fat の Mach-O のロードコマンドと、スライスごとのバイトの比較。ランタイムは `ar` のメンバーごと)。実行はしていない。
- **見つけたこと:** `minos 13.0.0` は対象の 11.0 より高い。D5 の前からある (ベースの SDK でも同じ)。BUG-0349 に起票した。ランタイムのオブジェクトは、arm64 が minos 11.0.0 (379 個)、x86_64 が `VERSION_MIN_MACOSX` 10.12.0 (284 個) で、問題ない。
- ステージ `sdk` の `cargo zigbuild --version` は失敗していた (`unexpected argument '--version'`。zig の版 0.16.0 だけが出た)。`cargo-zigbuild --version` に直した。
- **判定:** 受け入れ条件の 1 つ目と 2 つ目を満たす。3 つ目 (`scripts/ci.sh`) は全体の実行で確かめる。**提案 (査読者が決める):** 公開するビルドの既定を `open` にする。出力は時刻のほかは同じで、ベースのイメージの出どころの分からない SDK を使わなくなる。

**既定を `open` にした (2026-12-31、査読の承認。`feat/p5-d5open`、ADR-427):** `scripts/build-cross.sh macos` は `--sdk` がなければ Open SDK で作る (`--sdk bundled` は比べ用)。`ci-cross: macos-open-sdk` は `macos-bundled-sdk` に替えた (別名なし。成果物 `cross-macos-bundled-sdk`、ログ `cross-logs-macos-bundled-sdk`)。`macos` と `macos-runtime` は Open SDK で作る。`docker/Dockerfile.macos` は変えていない (`ARG MACOS_SDK=bundled` もベースのイメージもそのまま)。試験 (`tests/cross_build.rs`) は書き換えたが、この単位ではビルドも試験も動かしていない (全体の実行で確かめる)。
- 査読の注記: **zig は SDK を読まないので、効くのは `layout_check.c` だけ** (上の CI の結果: zig のリンクの行に SDK 由来の引数がなく、`LC_BUILD_VERSION` が同じ)。公開する macOS の `cirka`・`achc` のバイト列は、SDK を替えても時刻のほかは変わらない。
- 2026-12-31: 閉じる。既定を `open` にした単位 (a59hox = 52995231323 は緑。試した木 ffa48de7 は 2df76be1 の木と同じ) を BUG-0348 の上に載せ直した。衝突はなく、変わる行は同じだった。レビューの判定 (5) により、17:00 UTC に main 5c147cbc へ入れた。
