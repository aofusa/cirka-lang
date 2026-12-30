# FEAT-0350: 配布 D1: インストール後の配置の探し方と LLVM の道具

- 状態: todo
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0346, FEAT-0345 (配布は 5A の後)
- 設計: [23-distribution.md](../../design/23-distribution.md) §1.4・§7・§8.1・§8.2・§8.3 (ADR-405・406)

## 概要

配布のアーカイブとイメージ (FEAT-0347・0348) の `cirka` が、環境変数なしに、自分の位置から道具・共有ライブラリ・ランタイム・z3・sysroot を見つけるようにする (23 §8.2 の配置)。あわせて、llvm-mingw の配布物から要る LLVM の道具を取り出せるか、`lld-link`・`ld64.lld` の役を `ld.lld` から得られるかを確かめる (23 §8.1)。

## 作業内容

- [x] **最初の確認 (本体の前に)。結果をメモに書く:**
  - llvm-mingw の固定したリリースの Linux・Windows・macOS の配布物から、clang・`ld.lld`・`llvm-ar` などと、それらが動的に要る共有ライブラリ (閉包) を取り出せるか。
  - `lld-link` と `ld64.lld` が配布物にないとき (strip-llvm.sh が消す)、`ld.lld` (または `lld`) を別の名前で呼んで、同じ働きが得られるか。
  - z3 の macOS の公式の配布物が CPU ごとに分かれているとき、`macos-universal` にどう入れるか (`lipo` で 1 つにまとめるか、2 つ置いて実行時に選ぶか)。
- [x] 探し方 (23 §8.2): `<bin>/../libexec/llvm/bin/` の道具、`<bin>/../libexec/z3[.exe]`、`<bin>/../lib/cirka/rt/<triple>/`、`<bin>/../lib/cirka/sysroot/`。環境変数 (`CIRKA_CLANG`・`CIRKA_Z3` など) があれば、それを先にする (今の開発の使い方を変えない)
- [x] LLVM の主版の確認: 見つけた clang の主版が、`cirka` が出す IR の版と合わなければ、何が合わないかを書いた誤りにする
- [x] clang を `--no-default-config` で呼び、llvm-mingw の `<triple>-clang.cfg` が Linux・macOS 向けのリンクに混ざらないようにする。compiler-rt の builtins が要るかも確かめる
- [x] 部品がないときの誤り (FEAT-0348 と共同): 対象の OS のランタイム・sysroot・リンカが見つからないとき、欠けた部品を名指しし、クロスイメージか Linux のアーカイブを使うよう伝える (アーカイブで部品が欠けたときにも通じる文面)
- [x] 新しい環境変数があれば `.env.sample` に足す

## 受け入れ条件

- [x] 一時ディレクトリに 23 §8.2 の配置を作った試験で、環境変数なしに、道具・ランタイム・z3・sysroot が見つかる。環境変数があれば、それが先になる
- [x] 主版の違う clang を指したとき、パニックせず、版の違いを書いた誤りになる (試験)
- [x] Linux・macOS 向けのリンクの行に、mingw の設定 (`*.cfg`) が入らない (試験)
- [x] 部品がないときの誤りが、欠けた部品を名指しし、軽いイメージとアーカイブの両方で通じる文面である (試験)
- [x] 最初の確認の結果 (道具と共有ライブラリの閉包、`lld-link`・`ld64.lld` の代わり、z3 の macOS の入れ方) がメモにある
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 起票: 2026-12-28 (FEAT-0346 のレビューのあと)。配布の実装は Phase 5A の後に行う (11-roadmap §5.2)。
- 2026-12-30 (D1a、最初の確認。調査だけで、ビルドも実行もしていない): ダウンロードしたファイルは一つも実行していない (`ldd`・`--version` も使わない)。`tar`/`unzip`・`readelf`・`objdump -p`・`nm`・`strings`・`file` と、ファイルを引数にとる `python3 -I` の構文解析 (Mach-O) だけを使った。固定は `dist/pins.toml`。
- 2026-12-30 (D1a) llvm-mingw のリリース: LLVM 23.1.8 は **`20261215`** (最新。23.1.x の最後)。UCRT 版の Linux x86_64 (`ubuntu-22.04-x86_64.tar.xz`、84,086,044 B)・Windows x86_64 (`x86_64.zip`、190,743,735 B)・macOS universal (`macos-universal.tar.xz`、125,039,136 B) を取った。SHA-256 は自分で計算し、GitHub がリリースの資産に示す digest と 3 つとも一致した (リリースにチェックサムのファイルはない)。展開後は Linux 621 MB・macOS 765 MB・Windows 738 MB (うち `x86_64-w64-mingw32` の sysroot が約 70 MB、`lib/clang` が約 41 MB)。
- 2026-12-30 (D1a) 道具と共有ライブラリの閉包 (`cirka` が呼ぶのは clang・`llvm-ar`・`llvm-nm`・`llvm-objcopy`・リンカ。`opt`・`llc` は試験の `verify_ir` だけで、どの配布物にも入っていない)。5 つの道具の和集合:
  - **Linux**: `clang` (→ `clang-23`)・`ld.lld` (→ `lld`)・`lld-link` (→ `lld`)・`llvm-ar`・`llvm-nm`・`llvm-objcopy` すべてある。ELF の `DT_NEEDED` を配布物の中でたどると、中身は `clang-23`・`lld`・`llvm-ar`・`llvm-nm`・`llvm-objcopy` と共有ライブラリ 2 つ (`libLLVM.so.23.1` 78.1 MiB・`libclang-cpp.so.23.1` 52.9 MiB) の 7 ファイル、**計 137.1 MiB**。`RUNPATH` は `$ORIGIN/../lib` なので、`libexec/llvm/{bin,lib}` の配置のまま動く見込み。配布物の外 (システム) に要るのは `libc.so.6`・`libm.so.6`・`ld-linux-x86-64.so.2` (最大 `GLIBC_2.34`)、`libstdc++.so.6` (最大 `GLIBCXX_3.4.30`・`CXXABI_1.3.13` = GCC 12 以降)、`libgcc_s.so.1`、**`libz.so.1`・`libzstd.so.1`** (配布物には入っていない)。
  - **macOS (universal)**: 同じ道具がある (`ld64.lld` はなし。次の項)。Mach-O の `LC_LOAD_DYLIB` で 7 ファイル (`libLLVM.23.1.dylib` 141.9 MiB・`libclang-cpp.23.1.dylib` 92.6 MiB は 2 つの CPU の分を含む)、**計 245.6 MiB**。`LC_RPATH` は `@loader_path/../lib`。どのファイルも x86_64 (最低 10.13) と arm64 (最低 11.0) の 2 スライスで、2 スライスの依存は同じ。システムに要るのは `libSystem.B`・`libc++.1`・`libz.1`・`libxml2.2`・`libedit.3`・CoreFoundation・CoreServices (どれも macOS にある)。
  - **Windows (x86_64)**: `clang.exe` は 13 KB の薄い呼び出し役 (`clang-target-wrapper`。文字列に `clang-23`・`-target` があり、記号リンク版のスクリプト `clang-target-wrapper.sh` からの推定では、`-target x86_64-w64-mingw32` を前に足して `clang-23.exe` を呼ぶ。あとから `--target=` を渡せば上書きされるはずで、未確認)、本体は `clang-23.exe`。`ld.lld.exe`・`llvm-ar.exe`・`llvm-nm.exe`・`llvm-objcopy.exe` がある。**`lld-link.exe` も `lld.exe` もない** (リンカは `ld.lld.exe` だけ)。PE の import の閉包は 9 ファイル (`clang.exe` の呼び出し役を数えない。配るのは `clang.exe` を含めて 10 ファイル。`libLLVM-23.dll` 74.1 MiB・`libclang-cpp.dll` 47.3 MiB・`libc++.dll`・`libunwind.dll` が同じ `bin/` に要る)、**`clang.exe` を含めて計 128.9 MiB**。システムは KERNEL32・ADVAPI32・ntdll・ole32・SHELL32・WS2_32・VERSION (clang だけ) と UCRT の `api-ms-win-crt-*` (Windows 10 以降の標準。それ以前は更新プログラム)。
  - X86 と AArch64 の対象があることを、`clang --print-targets` を動かさずに、Linux の `libLLVM.so` の動的記号 (`LLVMInitializeX86TargetInfo`・`LLVMInitializeAArch64TargetInfo`) で確かめた。macOS は文字列だけ。Windows は未確認 (同じリリースなので同じ見込み)。
- 2026-12-30 (D1a) `lld-link` と `ld64.lld` (静的な証拠だけ): **`ld64.lld` はどの配布物にもない。`lld-link` は Linux と macOS では `lld` への記号リンクとして**あるが (設計の「`strip-llvm.sh` が消す」は 20261215 では当たらない)、**Windows にはない**。`ld.lld` は Linux・macOS で `lld` への記号リンク、Windows では 5.2 MB の `ld.lld.exe` そのもの。Linux の `lld` の動的記号に `lld::elf::link`・`lld::coff::link`・`lld::macho::link`・`lld::mingw::link`・`lld::wasm::link` の 5 つの入口があり (`nm -D`)、`lld_main` もある。3 つの `lld`/`ld.lld.exe` の文字列に、呼び名で動作を替える `ld.lld`・`ld64.lld`・`lld-link`・`wasm-ld`、`darwin`・`gnu`・`link`・`wasm` の名前、`-flavor` のエラー文 (`missing arg value for '-flavor'`・`Unknown flavor:`)、「Invoke ld.lld (Unix), ld64.lld (macOS), lld-link (Windows), wasm-ld ... instead」がある。macOS と Windows の実行ファイルは記号が削られているので、COFF・Mach-O の入口の記号そのものは Linux でだけ見えた。**結論 (静的な証拠): `lld` を別の名前 (`ld64.lld`・`lld-link`) で置く (記号リンク・コピー) か `-flavor darwin|link` を付ければ、同じ 1 つのリンカの別の働きになる。** clang は macOS 向けに `-fuse-ld=lld` で `ld64.lld` を探す (clang の仕組みによる知識で、ここでは未確認) ので、配布物の側で `libexec/llvm/bin/ld64.lld` (→ `lld`) を置くのがよい。Windows は `lld-link.exe` が要るなら `ld.lld.exe` のコピーを置く (mingw 向けなら `ld.lld` のままでよい)。動かした確認は D2・D3 の受け入れ条件 (決定 (a))。
- 2026-12-30 (D1a) compiler-rt の builtins: Linux と macOS の配布物の `lib/clang/23/lib/` には **`windows/` だけ** (`libclang_rt.builtins-{x86_64,i386,aarch64,arm}.a` と asan・ubsan・profile など)。**Linux 向け・macOS 向けの builtins はどちらにもない** (Windows の配布物にだけ `linux/libclang_rt.builtins-x86_64.a` と crtbegin/crtend がある)。23 §8.1 の見込み (Linux は `libgcc`、macOS は libSystem、同梱しない) と合う。Windows x86_64 の `libclang_rt.builtins-x86_64.a` (256,660 B) は `___chkstk_ms`・`__udivti3`・`__umodti3` を定義している (`nm`)。mingw の設定ファイル `<triple>.cfg` は `bin/` に置かれ、`x86_64-w64-windows-gnu.cfg` などは `-rtlib=compiler-rt -unwindlib=libunwind -stdlib=libc++ -fuse-ld=lld` を足す。Linux・macOS 向けには `--no-default-config` を付ける方針のまま。
- 2026-12-30 (D1a) z3 の macOS と版: 開発用イメージの z3 は 4.8.12 (Ubuntu 24.04 のパッケージ。BUG-0040 などの記録とも合う)。**公式の 4.8.12 には macOS arm64 の配布物がない** (`x64-osx-10.15.7` だけ。arm64 は 4.8.16 から、CPU ごとの別の zip)。4.8.12 の Linux (`x64-glibc-2.31`、`z3` は 30.3 MB (4.8.12 の値) で自己完結、`GLIBC_2.29`・`GLIBCXX_3.4.26` まで。2.35 以下なので 22.04 のビルドは不要)・Windows (`x64-win`) はある。**4.8.16 は 4 つとも (arm64・x64 の macOS、Linux、Windows) そろい、4.8.12 に最も近い** (4.8.13〜4.8.15 は arm64 がない)。4.8.17 (最後の 4.8.x) も 4 つそろい、Linux の `z3` は 30.7 MB で同じく `GLIBC_2.29` まで (22.04 のビルドは不要)。以下の macOS・Windows の数字は 4.8.17 のファイルの実測で、4.8.16 は大きさ (アーカイブ) だけ確かめた。macOS の `z3` は `libSystem`・`libc++` だけに依存し、`libz3.dylib` は要らない (arm64 22.2 MB・x64 23.6 MB、どちらも最低 11.0。arm64 は ad-hoc の署名つき、x64 は署名なし)。Windows の `z3.exe` (4.8.17 は 16.3 MB、4.8.12 は 16.0 MB) は `MSVCP140.dll`・`VCRUNTIME140.dll`・`VCRUNTIME140_1.dll` と UCRT に依存し、zip にその 3 つの DLL (合計約 0.7 MB。4.8.12 の値で、4.8.17 も近い大きさ) が入っている。**推奨: 版は 4.8.16 (`[z3-4.8.16]`。23 §8.3 の「最も近い版」。`rlimit` の数え方が版で変わりうるため)。4.8.17 (`[z3-complete]`) は代案。macOS は `lipo` で 1 つの universal の `libexec/z3` にまとめる** (理由: `macos-universal` は `cirka` も 1 つで、実行時に CPU を見て選ぶ分岐をドライバに入れずに済む。大きさは 2 つ置いても同じ約 46 MB。署名はスライスごとに残る)。`lipo` は Linux のイメージにある `llvm-lipo` を使う (llvm-mingw の配布物には入っていないので、アーカイブを作るイメージに要る。**要確認**)。4.8.12 のままなら macOS arm64 の z3 がないので、Rosetta 頼みか自前のビルドになる。4.8.12 と 4.8.16 (または 4.8.17) で `rlimit` の数え方が同じかは未確認 (FEAT-0347 が配る z3 で証明の試験を全部流す)。開発用イメージを 4.8.17 にそろえるかは、コーディネータが決める。
- 2026-12-30 (D1a) 設計 (23 §8) に影響する見つけたこと: (1) `ld64.lld` はなく、`lld-link` は Windows にない (上)。macOS 向けに置く `ld64.lld` と Windows の `lld-link.exe` の要否を §8.1・§8.2 に。(2) Linux の道具が動く下限は、glibc は 2.34 だが **`libstdc++` が GCC 12 相当 (`GLIBCXX_3.4.30`)** で、RHEL 9 (2.34・GCC 11) は動かない。`libz.so.1`・`libzstd.so.1` はシステムに要る (§6.1)。(3) z3 は 4.8.12 では macOS arm64 がない (上)。(4) Windows の z3 は Microsoft の VC++ ランタイムの DLL を同梱しており、§3 の z3 は MIT だけの行にこの再配布の条件がない。(5) Windows の配布物には `lld-link.exe`・`lld.exe`・`opt`・`llc` がなく、`clang.exe` は呼び出し役 (本体は `clang-23.exe`)。(6) アーカイブの大きさの目安: 道具の閉包だけで Linux 137 MiB・macOS 246 MiB・Windows 129 MiB (z3 を除く)。
- 2026-12-30 (D1a のあと、コーディネータの決定): `ld64.lld` を `lld` への記号リンクとして足す (Windows のアーカイブには要らない。確認は FEAT-0351・FEAT-0352 の受け入れ条件)。Linux のアーカイブの要件は glibc 2.34 以降・`GLIBCXX_3.4.30`・`libz`・`libzstd` (RHEL 9 は含まない)。Windows の z3 は公式の配布物を使わず llvm-mingw でビルドし、失敗したら z3 なし。z3 は 4.8.16 で、macOS は `llvm-lipo` の universal。Windows の `clang.exe` は呼び出し役で、`clang-23.exe` と両方を同梱する。ADR-422 と 23 §3・§6.1・§8.1・§8.3・§10.5・§14、FEAT-0347 に反映した。
- 2026-12-30 (D1b、コードのみ。ビルドも試験の実行もしていない。CI が確かめる): 探し方は新しい `crates/cirka-driver/src/layout.rs` (`Layout::at(<bin>)`・`Config::from_lookup_in`・`check_target_parts`・`use_installed_solver`)、ランタイムは `native.rs` の `find_runtime_in`・`find_pic_runtime_in`、z3 は `cirka-smt` の `set_default_program` と `cache.rs`、主版は `native.rs` の `check_llvm_version` と定数 `cirka_codegen_llvm::CIRKA_LLVM_VERSION`、`--no-default-config` は `clang_target_args` と `unix_link_args`、部品の誤りは `pipeline::link`。試験: `layout.rs` の `finds_the_installed_layout`・`an_empty_layout_changes_nothing`・`names_the_missing_parts_of_a_target`・`other_targets_are_not_checked`、`native.rs` の `a_clang_of_another_major_version_is_an_error`・`reads_the_major_version_of_clang`・`no_command_line_reads_a_default_configuration`、`config.rs` の `llvm_version_matches_env_sample`。新しい環境変数はない。windows-gnu のリンクの行はまだコンパイラにない (FEAT-0351) ので、mingw の設定が与えていた引数は定数 `MINGW_CONFIG_ARGS` に名前だけ置いた。Apple の clang は主版の確認の対象外 (版の数字が Apple 独自)。
