# FEAT-0351: 配布 D2: mingw-w64 (UCRT) での Windows 向けのリンク

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0346, FEAT-0345 (配布は 5A の後)
- 設計: [23-distribution.md](../../design/23-distribution.md) §1.3・§3・§4 (ADR-403)

## 概要

Windows 向けの既定のリンクを、Microsoft の CRT と SDK を使わない mingw-w64 (UCRT) にする (23 §4.1。Visual Studio のビルドツールの条件が配布に合わないため)。公開する `cirka.exe` とランタイムも、Microsoft の CRT なしで作る。今の `CIRKA_WINDOWS_SDK_DIR` (msvc の形) は残す。

## 作業内容

- [x] **最初の小さな試し (本体の前に):** 23 §4.2 の 2 つの形を、hello と標準ライブラリの例題で試す。 (CI 52939103214 と遠隔の実行。下のメモの 2026-12-31 の結果)
  - (i) `windows-gnu`: triple `x86_64-pc-windows-gnu` を足し、UCRT 版の mingw-w64 のライブラリにリンクする。
  - (ii) msvc の IR・オブジェクト・ABI のまま、リンクするライブラリと起動のコードだけを mingw-w64 のものに替える。
  - 見ること: TLS (`_tls_index`、エミュレーションになるか)、`__chkstk` と `___chkstk_ms`、例外の巻き戻しの personality、`memcpy` などの出どころ、BUG-0028 の順序 (`-lmingwex -lucrt` をランタイムの前に)、FFI の C の補助のファイルのヘッダ。
- [x] **試しの結果をメモに書き、(i) か (ii) かを査読者と決めてから、本体に進む** (2026-12-31 に (ii) に決まった。ADR-426)
- [ ] 選んだ形のリンク (ドライバ) と、ランタイムのビルド。windows-gnu のリンクは `native.rs` の `MINGW_CONFIG_ARGS` (mingw の設定が与えていた引数)・sysroot・`-fuse-ld=lld` を明示して渡し、`check_target_parts` を呼ぶ。部品の確認 (`pipeline::link` の呼び出し) は、`find_runtime` が見つけるものを「ある」と数えるよう直す (今は休眠)。`CIRKA_WINDOWS_SDK_DIR` があれば、今の msvc の形を使う
- [x] `cirka.exe` を Rust の `x86_64-pc-windows-gnullvm` で作る (gnullvm の `std` が入るか、ビルドが通るか) (試しのステージ `gnullvm` でビルドできた。import 表は下のメモ)
- [ ] import 表: 利用者のプログラムは 23 §4.2 の許す一覧。`cirka.exe` 自身の許す一覧は、gnullvm で作ったものの import 表を測って別に決める。`libunwind` は静的に入れるのを第一の案とし、できないときは `libunwind.dll` とそのライセンスの文を同梱する
- [ ] 入れる mingw-w64 の部品 (23 §4.5) を、ファイルとメンバーごとに、固定したリリースのソースの著作権表示で調べる。Cephes の FIXME の部分と LGPL の部分が入るかを確かめ、入るなら 23 §4.5 のとおり扱う。結果を `share/licenses/mingw-w64/` の表示とメモに書く
- [ ] `scripts/check-cross-artifacts.py` に mingw の形の検査 (import 表、Microsoft の CRT のオブジェクトがないこと) を足す

## 受け入れ条件

- [x] 最初の試しの結果と、査読者と決めた形 ((i) か (ii)) と、その理由がメモにある (下のメモと ADR-426)
- [ ] Linux の上で、Microsoft のファイルなしに、Windows 向けの hello と例題がリンクでき、Windows の上で動く (CI の Windows の試験、または遠隔の手順)
- [x] **同梱の `ld.lld` の MinGW モードでリンクした Windows のプログラムが、Windows の上で動く** (D1a は静的な確認だけだったので、ここで動かして確かめる。Windows のアーカイブには `ld64.lld` も `lld-link.exe` もなく、リンカは `ld.lld.exe` だけ。23 §8.1・ADR-422。CI の Windows の試験、または遠隔の手順) (試しの (i)・(ii) の 60 件ずつを遠隔の Windows で流し、すべて通った)
- [ ] 出力の import 表が 23 §4.2 の許す一覧に収まり、`VCRUNTIME*`・`MSVCP*`・`msvcrt.dll` などがない (試験)
- [ ] `cirka.exe` (gnullvm) がビルドでき、その import 表が測って決めた一覧に収まる
- [ ] ランタイムと出力に Microsoft の CRT のオブジェクトがない (試験)
- [ ] 入れる mingw-w64 の部品のファイルごとのライセンスが、メモと `share/licenses/mingw-w64/` にあり、Cephes・LGPL の扱いが決まっている
- [ ] リンクと起動のコードが替わるので、今 Windows で流している試験の **全部** (ランタイムの試験、スレッド・例外・TLS・数学関数を使うものを含む) を、新しい形で遠隔の手順 (`scripts/remote.sh`) で流し、msvc の形の結果と比べる。違いがあれば、その理由をメモに書く
- [ ] `CIRKA_WINDOWS_SDK_DIR` の msvc の形が、今までどおり動く
- [ ] (ii) を選んだときは、既存のプログラムの IR が変わらない (IR の門)
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 起票: 2026-12-28 (FEAT-0346 のレビューのあと)。配布の実装は Phase 5A の後に行う (11-roadmap §5.2)。
- CI の Windows のビルド (cargo-xwin) の切り替えは、この単位の後の FEAT-0355 (D6) で扱う。
- 2026-12-31 最初の試しの準備 (CI で作るところまで。ここでは何もビルドも実行もしていない):
  - **作り方:** `ci-cross: windows-mingw-trial` (`all` に入らない) が `docker/Dockerfile.windows-mingw-trial` を `scripts/build-cross.sh windows-mingw-trial` でビルドし、成果物 `cross-windows-mingw-trial` (`mingw-trial/`) を保存する。どのステージも `ubuntu:24.04` から始め、cargo-xwin のイメージ・xwin のキャッシュ・MSVC の CRT・Windows SDK を継がず、写さず、マウントしない。C の側は `dist/pins.toml` の `[llvm-mingw]` (UCRT、URL・大きさ・SHA-256 を取得の直後に確かめる) だけ。ほかの Windows のファイルは rustup の各 triple の `rust-std` だけ。
  - **ランタイム:** (ii) の `cirka_rt.lib` (msvc) も SDK のないステージで作る。`no_std` の staticlib は rustc がリンカを呼ばず、CRT の `/DEFAULTLIB` も書かない (23 §1.3) ので、SDK は要らない見込み (CI のビルドが通れば確かめられる。アーカイブの `.drectve` は `facts/rt-msvc.directives.txt`)。(i) のランタイムは `x86_64-pc-windows-gnullvm` で作る (rustup に gnullvm の `std` がないときだけ `-gnu` にし、`facts/tools.txt` に書く)。ランタイムのソースには `target_env`・`crt-static` の `cfg` がない (grep) ので、`+crt-static` は msvc の今の旗をそのまま渡すだけで、中身には効かない。
  - **(i) の IR:** ドライバに triple を足さず、試しの中で msvc の IR の `target triple` の行だけを `x86_64-w64-windows-gnu` に替える (`facts/i/retarget.diff` がその 1 行だけの差であることを示す)。理由: コード生成が target から読むのは `os` (Windows)・`c_abi` (Win64)・`data_model` (LLP64)・`format` (COFF)・データレイアウト (`m:w` で msvc と同じ文字列) で、windows-gnu の表の行を足しても、どれも msvc の行と同じ値になる。よって、本物の (i) の IR との差は triple の行だけ。triple で変わるのは LLVM のバックエンド (同じ IR を clang が `--target=x86_64-w64-mingw32` で翻訳する段) で、試しでもそのまま起きる: スタックの検査 (`___chkstk_ms`。msvc は `__chkstk`)、外部のデータへの `.refptr` の間接参照と auto-import (dllimport は生成しない)、`_fltused` を出さないこと、TLS (`thread_local` の既定のモデル。mingw の clang は既定でエミュレーションにしない見込みで、`facts/*/origins.tsv` の `_tls_index`・`__emutls_*` で確かめる)。記号の名前 (x86-64 の COFF は下線を付けない) と `long double` (CirkaLang の IR に `x86_fp80` はない) は差にならない。personality は、Windows では `catch` と `--unwind` を `check_target` が断るので、どちらの形の IR にも着地パッドがない。したがって、この試しの結果は (i) の問いにそのまま答える。ドライバの側 (`check_target_parts`・`MINGW_CONFIG_ARGS` の受け渡し) は本体の作業で試す。
  - **リンク行:** どちらも llvm-mingw の clang を `--no-default-config --target=x86_64-w64-mingw32 -rtlib=compiler-rt -unwindlib=libunwind -stdlib=libc++ -fuse-ld=lld --sysroot=<llvm-mingw>/x86_64-w64-mingw32` で呼び、`-lmingwex -lucrt <ランタイム> -lkernel32 -lbcrypt -Wl,--gc-sections -Wl,--subsystem,console -Wl,--Map=…` (BUG-0028 の順序)。(i) は IR を `-O3 -mllvm -force-ordered-reductions` (`cirka build` の既定) で翻訳してリンクする。(ii) は `cirka build --target=x86_64-pc-windows-msvc --emit=obj` の `.obj` と `cirka_rt.lib` をリンクする。(ii) の 1 回目が失敗したら、`__chkstk` (`___chkstk_ms` への jmp) と `_fltused` の弱い定義を足して 2 回目を試し、どちらで通ったかを `facts/ii/status.tsv` に書く (両方とも MSVC の CRT だけが定義する記号で、msvc のコードが参照しうる)。
  - **CI が示すべきこと (`facts/summary.txt`・`summary-i.txt`・`summary-ii.txt`):** (1) import 表の DLL と、23 §4.2 の一覧での判定 (許す・拒む・要判断。`libunwind.dll` が出れば要判断)。(2) `memcpy`・`memset` などの出どころ (UCRT の DLL か `libmingwex.a` か compiler-builtins か)。(3) `__chkstk`/`___chkstk_ms` の出どころと、(ii) で shim が要ったか。ランタイム自身の定義は `facts/rt-*.defines.txt`、未定義の記号は `rt-*.undefined.txt`。(4) TLS: `_tls_index`・`_tls_used` の出どころ (`libmingw32.a` の tlssup の見込み)、`__emutls_*` の有無、最初のプログラムの TLS ディレクトリ (`*.tls.txt`)。(5) 巻き戻しと personality: `_Unwind_*`・`__gxx_personality_seh0`・`__C_specific_handler` が入るか (入らない見込み)。(6) 数学関数 (`v006_libm_link` など) が UCRT か `libmingwex.a` から来て、ランタイムの compiler-builtins から来ないこと (BUG-0028。`facts/*/link-line.txt` が実際の順序。clang のコマンドと、`clang -###` の ld.lld の行の両方を書く)。地図の全体は fib・threads・libm_link の 6 つだけ `facts/*/maps/*.map.gz` に残す。
  - **cirka.exe (23 §4.4、任意):** 同じイメージのステージ `gnullvm` で `cargo build --target x86_64-pc-windows-gnullvm -p cirka` (リンカは llvm-mingw の `x86_64-w64-mingw32-clang`) とランタイムの単体テストを作る。失敗してもビルドは止めず、`facts/gnullvm/status.txt` とログに書く。import 表は `facts/gnullvm/cirka.exe.imports.txt`。単体テストは `bin-i/runtime-*.exe` と `manifest-units-i.tsv`。
  - **Windows での実行 (遠隔の手順):** 成果物の `mingw-trial/` を tar にして送り、`scripts/win-run-tests.ps1` を `-BinDir bin-i -Manifest manifest-i.tsv`・`-BinDir bin-ii -Manifest manifest-ii.tsv`・`-BinDir bin-i -Manifest manifest-units-i.tsv` で動かす (マニフェストは形ごとで、その形でリンクできたものだけを載せる。結果は `results-bin-i-manifest-i/`・`results-bin-ii-manifest-ii/`・`results-bin-i-manifest-units-i/`)。今の msvc の形 (`ci-cross: windows-tests` の `tests-win/`) の結果と比べる。
  - **残る問い:** (a) mingw の `-lunwind` が `libunwind.dll.a` を選んで、利用者のプログラムや `cirka.exe` が `libunwind.dll` を import するか (するなら `-static` か `-l:libunwind.a` を本体で決める)。(b) (ii) で msvc のオブジェクトの `.drectve` (`/DEFAULTLIB:libcmt`・`oldnames` があれば) を lld の MinGW モードが黙って無視するか (見つからない既定のライブラリは無視される見込み)。(c) (ii) の mingw の `crt2.o` (`__main`・`.ctors`・疑似再配置) と msvc のオブジェクトの組み合わせが実行時に動くか (Windows での実行で確かめる)。(d) FFI の C の補助のファイルのヘッダ (23 §4.2) は、この試しの範囲外 (一覧に C の補助を使うプログラムはない)。
- 2026-12-31 最初の試しのレビューの修正 (ここでも何もビルドも実行もしていない): (1) 試しのスクリプトのステージ内の入力 (`LLVM_MINGW`・`RT_MSVC`・`RT_GNU`・`RT_GNU_TRIPLE`・`GNULLVM_DIR`) を `.env.sample` にコメントアウトで載せた。(2) import 表に llvm-mingw の DLL (`libunwind.dll` など) があれば、その実行ファイルの隣 (`bin-i/`・`bin-ii/`・`gnullvm/`) に写し、`facts/shipped-dlls.tsv` に書く。import 自体は事実として残る。(3) `facts/*/link-line.txt` に clang のコマンドと `clang -###` の ld.lld の行を書く。(4) マニフェストを形ごとに `manifest-i.tsv`・`manifest-ii.tsv` に分け、その形でリンクできたものだけを載せた (Windows のコマンドは `-BinDir bin-i -Manifest manifest-i.tsv` など)。(5) 未定義の記号の一覧からアーカイブのメンバーの見出しの行を除いた。(6) `gnullvm/cirka.exe` は import 表を読むためだけにあり、動かさないことをスクリプトの先頭と `docker/README.md` に書いた。
- 2026-12-31 最初の試しの結果。CI 52939103214 (`feat/p5-d2` ae87b785) の成果物 `cross-windows-mingw-trial` の `facts/` (CI が `llvm-readobj` とリンクの地図から作ったもの) と、遠隔の Windows での実行 (`scripts/remote.sh` で main の追跡されたファイルを sync し、この枝の `win-run-tests.ps1` を `_remote/in/` に置いて流した):
  - **リンク:** (i) は 60 件 (30 のプログラム × release・debug のランタイム) すべて通った。(ii) も 60 件通ったが、60 件すべてが最初のリンクで `__chkstk` と `_fltused` が未定義で失敗し、2 つの弱い記号の小さな shim (`__chkstk` は `jmp ___chkstk_ms`、`_fltused` は `.long 0x9875`) を足した 2 回目で通った。ほかの誤りはない (警告は `-stdlib=libc++` が使われないことだけ)。
  - **Windows での実行:** 同じ 60 件を、今の main の msvc の形 (52919347029 の `cross-windows-tests` から同じ名前・同じ期待値の 60 件を選んだ一覧) と並べて流した: msvc 60 passed、(i) 60 passed、(ii) 60 passed (どれも 0 failed・0 skipped)。(i) のランタイムの単体試験 (gnullvm、`--test-threads=1`): 110 passed・0 failed・4 ignored (`/tmp` に書く試験は `cfg(unix)` で Windows のビルドに入らない)。
  - **import 表 (利用者のプログラム):** どちらの形も `api-ms-win-crt-*` (environment・heap・locale・math・private・runtime・stdio・string。2 件は filesystem も) と `KERNEL32.dll` だけで、23 §4.2 の一覧ですべて許す。拒むもの・要判断のものはない。`libunwind.dll` は利用者のプログラムには出ない。
  - **TLS:** どちらも `libmingw32.a` の `tlssup.o` が `_tls_index`・`_tls_used`・`__xl_a`・`__xl_z` を持つ (TLS ディレクトリあり)。`__emutls` はどちらにもない。
  - **`__chkstk`:** (i) は `___chkstk_ms` をランタイム (Rust の compiler-builtins) から取る。(ii) は msvc の IR が `__chkstk` を呼ぶので上の shim が要り、`___chkstk_ms` は compiler-rt の builtins (`chkstk.S.obj`) から来る。重複はない。
  - **personality:** (i) にはない。(ii) では `v002_std_env` (release・debug) だけが `__CxxFrameHandler3` を `api-ms-win-crt-private-l1-1-0.dll` (UCRT) から import する (msvc の Rust の `core` の後始末から来る見込み。確かめていない)。一覧では許す。
  - **`memcpy` など:** `memcpy`・`memmove`・`memcmp` は `api-ms-win-crt-private`、`memset`・`strlen` は `api-ms-win-crt-string` から (どちらの形も UCRT)。
  - **BUG-0028 の順序:** 数学関数 (`cbrt`・`expm1`・`fma`・`hypot`・`log`・`round`・`tanh`) は、どちらの形も `api-ms-win-crt-math` から来る (ランタイムの弱い定義より C ライブラリが先)。
  - **`.drectve`:** プログラムの msvc のオブジェクトにも msvc のランタイムにも指示はない (gnu のランタイムは `-exclude-symbols:` だけ)。
  - **cirka.exe (gnullvm):** ビルドできた (96,305,664 B)。import は `api-ms-win-core-synch-l1-2-0`・`api-ms-win-crt-*`・`bcrypt`・`bcryptprimitives`・`KERNEL32`・`ntdll`・`libunwind.dll`。`libunwind.dll` は動的に入る (23 §4.2 の第一の案は静的)。
  - **残る問いの答え:** (a) `libunwind.dll` は利用者のプログラムには出ず、Rust の `std` を使うもの (cirka.exe・ランタイムの単体試験) だけに出る。(b) msvc のオブジェクトの `.drectve` は空。(c) mingw の `crt2.o` と msvc のオブジェクトの組み合わせは、上の 60 件で動いた。(d) FFI の C のヘッダは、試しの範囲外のまま。
  - **形の提案 (レビューで決める):** 23 §4.2 の決まり「(ii) が動けば (ii)」に当たるので、(ii) を提案する。根拠: 60 件すべてが Windows で msvc と同じ結果、IR と `cirka_rt.lib` が変わらない (IR の門と今の試験がそのまま使える)、import 表が一覧に収まる。(ii) の本体で要るもの: shim (自前の 2 つの記号) を同梱する、`__CxxFrameHandler3` を UCRT から取ることが起こる条件を確かめる、`cirka.exe` の `libunwind` を静的にする。
- 2026-12-31 (本体の単位 1: ドライバのリンク。ここでも何もビルドも実行もしていない。試験は CI が流す): 査読が (ii) を選んだ (ADR-426。23 §4.2)。**ドライバ:** `CIRKA_WINDOWS_SDK_DIR` がなければ mingw の形、あれば今の msvc の形 (コマンド行は変えない)。mingw の形は同梱の clang の 3 回の呼び出し (`native::mingw_link_commands`): (1) `<opt> --no-default-config --target=x86_64-pc-windows-msvc -Wno-override-module -c out.ll -o out.obj`、(2) shim (`MINGW_SHIM`。弱い `__chkstk` が `___chkstk_ms` へ飛ぶ・弱い `_fltused`) を `shim.s` に書いて `--no-default-config --target=x86_64-w64-mingw32 -c`、(3) `--no-default-config --target=x86_64-w64-mingw32` `MINGW_CONFIG_ARGS` `--sysroot=<prefix>/lib/cirka/sysroot/x86_64-w64-mingw32` `out.obj -lmingwex -lucrt <cirka_rt.lib> -lkernel32 -lbcrypt <FFI> shim.o -Wl,--gc-sections -Wl,--subsystem,console -o <exe>`。shim は定数でリンクのたびに組み立て、`cirka_rt.lib` には入れない (msvc の形がその弱い `__chkstk` を取ってしまうため)。sysroot は配置だけ (`Config::mingw_sysroot`。環境変数なし)。ない部品は誤り (欠けた部品と、`CIRKA_WINDOWS_SDK_DIR` が msvc の形を選ぶこと) で、3 回のどれかの失敗は何回目かを言う。部品の確認 (`layout::check_target_parts`): `x86_64-pc-windows-msvc` は変数なしでランタイム・sysroot・`ld.lld`、変数ありでランタイムだけ。`x86_64-pc-windows-gnu` の場所取りは消した。`pipeline::link` の確認は、`find_runtime_in` が見つけるランタイム (`CIRKA_RUNTIME_DIR` か配置) を「ある」と数える (休眠をやめた)。`pipeline::linkable` は sysroot があれば Windows をリンクできるとする。**試験 (CI が流す):** `native.rs` に 3 本のコマンド行 (順序を含む)・shim・sysroot の誤り、`layout.rs` に部品の確認 (変数あり・なし、誤りの文)、`pipeline.rs` に `CIRKA_RUNTIME_DIR` のランタイムの数え方。msvc の形の既存の試験は変えていない。**残る (後の単位):** 本物の Windows のプログラムをこの形でリンクする CI のジョブと `check-cross-artifacts.py` の検査 (単位 2)、`cirka.exe` の `libunwind` の静的化 (単位 3)、部品のライセンス (単位 4)、Windows の試験の全部の比較と IR の門 (単位 5)、`__CxxFrameHandler3` が出る条件の確認。**clang のリソースディレクトリ (23 §8.1):** (ii) も `___chkstk_ms` を `libclang_rt.builtins-x86_64.a` から取るが、D1 の配置の閉包は道具と共有ライブラリだけで `libexec/llvm/lib/clang/23/lib/windows/` を持たない。リリースのワークフロー (FEAT-0347) の未決の項目として 23 に書いた。**気づいたこと:** Windows のホストで `CIRKA_WINDOWS_SDK_DIR` なしに msvc の triple でビルドしていた (Visual Studio の clang の探し方) 利用者は、今は mingw の形になり、sysroot がなければ誤りになる (誤りが `CIRKA_WINDOWS_SDK_DIR` を案内する)。
