# FEAT-0352: 配布 D3: Linux から macOS へのリンク (Open SDK)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0346, FEAT-0345 (配布は 5A の後)
- 設計: [23-distribution.md](../../design/23-distribution.md) §5 (ADR-404)

## 概要

Linux の上で、Open SDK 11.3 (`dist/pins.toml` で固定) を使って macOS の 2 つの CPU 向けにリンクできるようにする。今は ADR-262 により、Linux から macOS へのリンクを誤りにしている。

## 作業内容

- [x] ドライバ: `clang --target=<arm64|x86_64>-apple-macosx11.0.0 -isysroot <sysroot>/macos/MacOSX11.3.sdk` と `ld64.lld` でのリンク (23 §5.9)。利用者が `SDKROOT` を与えたときは、それを使う (23 §5.7)
- [x] ADR-262 を改める (`00-overview.md`・`07-backend.md`)
- [x] 署名: arm64 の出力に要る ad-hoc の署名を、`ld64.lld` が付けるか、別に付けるかを決める (23 §5.7)
- [x] ランタイムが使う libSystem の記号の一覧を試験にする (23 §5.5)
- [x] 出力に SDK 由来のオブジェクトが入らない (stub だけにリンクする) ことの検査
- [ ] Open SDK が使えないときの代案 (23 §5.2: 自作の stub → `SDKROOT` → オブジェクトだけ) の用意

## 受け入れ条件

- [x] Linux の上で、macOS の 2 つの CPU 向けに、hello と例題がリンクできる (試験: `macos_arm64_programs_link_on_linux`・`macos_x86_64_programs_link_on_linux`。CI 52977674753)
- [ ] **アーカイブの `ld64.lld` (`lld` への記号リンク。llvm-mingw に `ld64.lld` はなく、Linux・macOS のアーカイブとクロスイメージが足す。23 §8.1・ADR-422) でリンクした macOS のプログラムが、D3 の検査 (この受け入れ条件の各項と、FEAT-0353 の実機の確認の前提) を通る。clang が `-fuse-ld=lld` で `ld64.lld` を見つけることもここで確かめる** (D1a では未確認)
- [x] 出力が参照する記号が試験の一覧に収まり、SDK のオブジェクトが入っていない (試験: `the_runtime_uses_only_listed_libsystem_symbols`・`the_libraries_import_only_listed_libsystem_symbols`・`the_listed_symbols_are_in_the_open_sdk_stub`・`the_link_map_shows_whether_sdk_objects_are_linked_in`。CI 52977674753)
- [x] `SDKROOT` を与えたとき、それが使われる (試験: `sdkroot_is_the_sdk_of_the_link_line`・`another_sdkroot_replaces_the_open_sdk`。CI 52977674753)
- [x] ADR-262 と設計書が改められている
- [x] テストを追加し `scripts/ci.sh` が通る (統合の木 08ce5b51 の全体の実行 52977674753)

## メモ

- 起票: 2026-12-28 (FEAT-0346 のレビューのあと)。配布の実装は Phase 5A の後に行う (11-roadmap §5.2)。
- 本物の Mac での確認は FEAT-0353 (D4) で行う。

### 実装のメモ (2026-12-31、`feat/p5-d3`。何も動かさずに書いた。CI が最初のビルド)

**したこと:**
- ドライバ (`Config::macos_sdk`、`Layout::macos_sdk`、`native::{macos_sdk_args, cfg_link_args}`、`pipeline::linkable`・`check_linkable`、`layout::check_target_parts`)。規則は 23 §5.7・07-backend.md §6: SDK は `SDKROOT`、なければ配置の `lib/cirka/sysroot/macos/MacOSX11.3.sdk`。macOS のターゲットは SDK があればホストによらずリンクできる。リンク行は `-isysroot <SDK>` と、Apple の clang でなければ `-fuse-ld=lld`。Mac で SDK がなければ今までのまま。Mac でなくて SDK がなければ、`SDKROOT` と配置の部品を名指す誤り (パニックしない)。hot/cold の回避策 (ADR-274) は Apple の clang だけで、変えていない。
- 固定: `dist/pins.toml` の `[open-sdk]` (23 §5.3 の値。URL は GitHub の配布物の URL の規則で組んだもので、まだ取得していない)。`Dockerfile` (開発・CI のイメージ) が取得してバイト数と SHA-256 を確かめ、展開して `CIRKA_OPEN_SDK_DIR` (`/opt/macos-open-sdk/MacOSX11.3.sdk`) を設定する。`.env.sample` に説明。
- 試験: `tests/macos_link.rs` (`misc` の区画。`scripts/ci-plan.py` の `misc` に `test macos_link` を足した。`ci.sh` の段階は変えていない)、`tests/macos/libsystem-symbols.txt`。古い ADR-262 の試験 (`cli.rs` の `other_targets_do_not_link_yet`、`tests/targets.rs`、`layout.rs`) は新しい規則に直した。
- 設計: ADR-262・ADR-404 の追記、07-backend.md、23 §1.1・§5.1・§5.7・§5.9・§5.10・§11・§14。

**CI が見せるべきこと (どれも未確認):**
1. イメージのビルドが通る: URL (タグ `c5f472a`) が取れ、バイト数と SHA-256 が合い、配布物に `usr/lib/libSystem.B.tbd` がある。ログの配布物の一覧に `LICENSES.md` があるか。
2. `macos_arm64_programs_link_on_linux`・`macos_x86_64_programs_link_on_linux` が通る: clang が `ld64.lld` を見つける、`-lm`・`-lpthread` が Open SDK で解決される (ないと `library not found for -lm`)、6 つのプログラムが通常の最適化でリンクできる (hot/cold の回避策が要らない)。
3. 記号の一覧: 漏れた記号があれば、2 つの試験 (`macos_*_programs_link_on_linux`、`the_runtime_uses_only_listed_libsystem_symbols`) がまとめて報告する。一覧に足す前に、macOS 11.0 にあるかを確かめる。
4. リンクの地図の形 (`# Object files:`、`[ n] path`) が想定どおりか。違えば `macos_link.rs` の `map_objects` を直す。
5. `LC_BUILD_VERSION` の minos が 11.0、arm64 に `LC_CODE_SIGNATURE`、読み込む dylib が `/usr/lib` の libSystem だけ。
6. `skipped:` の行が出ていないこと (`CIRKA_OPEN_SDK_DIR` がイメージにある。出れば `forbid` で区画が失敗する)。

**査読 1 の修正 (2026-12-31、何も動かさずに書いた):** 記号の一覧に `_bzero`・`___bzero` を足した (ほかの Darwin の libcall はランタイムが作らないことをソースで確かめ、理由を一覧に書いた)。出力の未定義の記号は `llvm-nm` を `-u` なしで読む。リンクの地図は `<SDK>/usr/lib/` の `.tbd` を 1 つ以上求め、ほかの SDK のファイルを拒む。`SDKROOT` の試験は壊れた stub の偽の SDK で、lld の誤りがそのパスを名指すことを見る。`ci.yml` の `forbid` に `CIRKA_OPEN_SDK_DIR is not set` を足した。Mac では `-fuse-ld=lld` を配置の clang のときだけ足す (`Config::clang_in_layout`、ADR-262)。

**最初の CI の結果 (2026-12-31、52942542496、9dc4183b。区画 lint・unit・misc。misc だけが失敗):**
- 上の「CI が見せるべきこと」の答え: (1) イメージのビルドが通った (配布物は 2667 個、SHA-256 が合った。`LICENSES.md` は `usr/share/licenses/open-sdk/` にある。ログの licence のパスは `Dockerfile` の `head -n 40` で先頭 40 行に切れている)。(2) 12 のリンク (2 つの CPU × 6 つのプログラム) が通った (`ld64.lld`、今の `-lm`・`-lpthread`、通常の最適化)。(4) リンクの地図の検査が通った。(5) minos 11.0、arm64 の署名、読み込む dylib が `/usr/lib/libSystem.B.dylib` だけ、が通った。(6) `skipped:` の行は 0。
- (3) 記号の一覧に漏れがあり、`macos_link` の 11 の試験のうち 3 つが失敗した (8 passed・3 failed): `macos_arm64_programs_link_on_linux` と `macos_x86_64_programs_link_on_linux` (`tests/macos_link.rs:682`、`std_fs.cirka leaves symbols undefined that tests/macos/libsystem-symbols.txt does not list: _getpid`)、`the_runtime_uses_only_listed_libsystem_symbols` (`:726`、arm64 は `___assert_rtn ___stack_chk_fail ___stack_chk_guard _sysctlbyname`、x86_64 は `___assert_rtn`)。
- 出どころ: `_getpid` は `Std.Process` の `extern "C"`。一覧はランタイムの宣言から作ったので、ライブラリが直接呼ぶ C の関数が抜けていた。ランタイムの 4 つは、アーカイブに入る Rust の compiler-builtins の C の部分 (compiler-rt) から来る: `int_util.o` (両方の CPU。`___compilerrt_abort_impl` を持ち、`___assert_rtn` を使う) と、arm64 の `aarch64.o` (`___init_cpu_features_resolver`・`___aarch64_cpu_features`・`___aarch64_have_lse_atomics` を持ち、`_sysctlbyname`・`___stack_chk_guard`・`___stack_chk_fail` を使う)。ホストにある同じ版 (1.99.1) のツールチェーンの、2 つの macOS のターゲットの rlib の Mach-O の記号表を読んで確かめた。

**その修正 (2026-12-31、何も動かさずに書いた):**
- 一覧に 17 の名前を足した: 上の 5 つと、ライブラリが使うほかの 12 (`Std.Os` の `getppid`・`getuid`・`geteuid`・`getgid`、`Std.Math` の `asinh`・`acosh`・`atanh`、Vulkan のライブラリの `fopen`・`fread`・`fwrite`・`ferror`・`fclose`)。11.0 については、下の Open SDK のヘッダの注記を読んだ (どれも注記なし。stack protector の 2 つはヘッダになく、stub にある。実機は D4)。`_getpid` は、最初の CI のリンクが両方の CPU で stub から解決していた。
- 試験を 4 つ足した (`tests/macos_link.rs`): `the_libraries_import_only_listed_libsystem_symbols` (`lib/cirkalang` のすべての `extern "C"` のうち、`link` がないか `c`・`m`・`pthread`・`dl` だけを `link` するものの関数が、`cirka_*` を除いて一覧にある。読めない形の `extern "C"` は誤り)、その読み方の単体の試験 (`the_libsystem_imports_of_a_source_are_read`)、`the_listed_symbols_are_in_the_open_sdk_stub` (一覧の名前がすべて、Open SDK の `usr/lib/libSystem.B.tbd` の語にある。その stub が、キーが `exports` だけの TBD v4 の文書 1 つであることも確かめる。SDK が要り、CI は skip を許さない)、stub の語の読み方の単体の試験 (`the_words_of_a_stub_are_its_names`)。
- 同じ読み方の規則を Python に写してリポジトリで数えた: `lib/cirkalang` の 54 ファイルから 48 の名前 (`cirka_*` を除く) を読み、一覧にないものは 0、単体の試験の入力の期待どおりの結果と 2 つの誤り。Rust の試験は CI が初めて動かす。
- **Open SDK を読んで確かめたこと:** 固定した配布物 (`dist/pins.toml` の URL、2,466,832 B、SHA-256 が固定と一致) を `docs/artifacts` に取り、Python の `tarfile` で、展開せずに中を読んだ。
  - stub: `usr/lib/libSystem.B.tbd` は TBD v4 の文書 1 つで、キーは `exports` だけ (CPU の組が 3 つ: x86_64・arm64・arm64e に共通の 3669、x86_64 だけの 318、arm64・arm64e だけの 1)。`usr/lib/system/` はない。一覧の 195 の名前はすべて、この `exports` にある (x86_64 だけのものは `$INODE64` の 5 つ)。よって `the_listed_symbols_are_in_the_open_sdk_stub` は通る見込みで、`undefineds` のような、名前があっても輸出でない節はない。
  - ヘッダ (`usr/include` のすべての `.h`。注釈と前処理の行を除いて文を分け、宣言の macOS の availability の注記を読んだ): 190 の名前が宣言され、35 に注記があり、どれも 10.12 以下 (pthread 10.4、`posix_spawn*` 10.5、`posix_spawn_file_actions_addinherit_np` 10.7、`_tlv_bootstrap` 10.10、`clock_gettime`・`getentropy` 10.12)。155 は注記なし。ヘッダにない 5 つは `___bzero`・`___stack_chk_fail`・`___stack_chk_guard`・`___chkstk_darwin`・`dyld_stub_binder`。ヘッダの注記で 10.12 より新しいものはない (注記のない 155 とヘッダにない 5 つは、実機で D4 が確かめる)。
  - 一覧の注記を、この結果に書き直した (`getentropy` と `_Unwind_*` と `___chkstk_darwin` の「未確認」を含む)。
- 設計: 23 §1.1 (Mac の上の規則。査読 1 の再査読が、§5.7 と比べて古いと指摘した行)、§5.5 (表の 2 行と、D4 から D3 に移した確認)・§5.6 (`LICENSES.md` の所在)・§5.10 (最初の CI の結果)・§14 (3・5・7・20)。

**この修正の独立レビュー (2026-12-31、読むだけの査読 1 体と、指摘ごとの反証 1 体ずつ):** 指摘 4 件。
- clippy の `manual_is_multiple_of` (2 回目の CI 52950562828 も同じ): `is_multiple_of` に直した (ec3659f7)。
- `extern` と `"C"` の間の空白が 1 つの空白でないと、そのブロックを黙って飛ばす。`= "wrapper"`・`= "dynamic"` (記号ではない) と `= "&sym"` (`sym` のアドレス。spec-v0.0.6.md §1.5) を、そのまま名前にする: 今の `lib/cirkalang` では起きない (反証の担当はこれを理由に退けた) が、黙って飛ばすことは検査を空にしうるので直した (空白を許し、`wrapper`・`dynamic` を飛ばし、`&` を外す。単体の試験に足した)。
- 「11.0 より新しい名前はない」は、ヘッダにない 5 つと注記のない 155 については言い過ぎ: 「ヘッダの注記で 10.12 より新しいものはない」に直し、残りは実機 (D4) とした。
- stub の試験の `usr/lib/system/*.tbd` は、固定した SDK にはない: その読み込みを除き、代わりに stub の形 (TBD v4 の文書 1 つで、`undefined`・`reexport` を含むキーがなく、`exports` がある) を試験が確かめるようにした (形の違う stub では、語を数える読み方が正しくないため)。試験の名前を `the_listed_symbols_are_in_the_open_sdk_stub` にした。
- 直した読み方は、同じ規則を Python に写して、リポジトリの `lib/cirkalang` (48 の名前、漏れ 0) と単体の試験の入力と、固定した SDK の stub (形の確認が通る) で確かめた。

**D4・D5 に残すこと:**
- D4 (FEAT-0353): 本物の Mac で動かす。ランタイムとプログラムが macOS 11.0 の実機で起動すること (記号が stub にあることは D3 の `the_listed_symbols_are_in_the_open_sdk_stub` が CI で確かめる。ヘッダの注記は D3 で読み、注記のあるものはどれも 10.12 以下だった)。ad-hoc 署名のプログラムが Mac で起動すること。配布物の木のハッシュの再現と `dist/open-sdk.files.sha256`。
- D5 (FEAT-0354): `docker/Dockerfile.macos` の SDK を Open SDK に替える。
- 代案 C (自作の stub) は作っていない。Open SDK が使えないと分かったときの作業。
- Mac のホストで、同梱の clang・lld・Open SDK (アーカイブ) を使うリンクは、配置の単位 (FEAT-0347) が試す。この単位は規則と引数までを試験した。
- 2026-12-31 受け入れ条件の 4 項目に印を付けた。根拠: 統合の木 08ce5b51 の全体の実行 52977674753 (緑、試した木は枝の木と同じ) の misc で、`macos_link` の 18 件がすべて通った (ログの `test <名前> ... ok` の行で、上の各項の試験を 1 つずつ確かめた)。残る 2 項目: Open SDK が使えないときの代案 (23 §5.2) と、アーカイブの `ld64.lld` でリンクしたプログラムの確認 (配置の FEAT-0347 と、実機の FEAT-0353 を待つ)。
