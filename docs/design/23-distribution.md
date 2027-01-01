# 23. 配布 (Release のアーカイブと Docker イメージ)

`cirkalang-v*` のタグを push すると GitHub の Release に OS ごとの `cirka` のアーカイブを付け、同じ成果物から作った Docker イメージを GHCR に置く。
利用者がすぐに試せることが目的である。イメージは 2 つ: **軽いイメージ** (cirka のコンパイラだけ。linux 向けにコンパイルして、できた実行ファイルをコンテナの中で動かせる) と、**クロスイメージ** (1 つで linux・windows・macos 向けにビルドできる。大きい)。
設計は FEAT-0346、Release のワークフローは FEAT-0347、イメージは FEAT-0348。設計判断は [00-overview.md](00-overview.md) の ADR-401〜ADR-409。

この文書は設計だけで、何も公開しない。公開は、配布の単位がレビューを通り、試験と検査が通り、所有者が許したタグが push されたときに限る (§10.6)。

## 1. 今の状態 (調べたこと)

### 1.1 リンク

`cirka` は LLVM IR をテキストで書き、外部の道具で機械語にしてリンクする (07-backend.md §4、`crates/cirka-driver/src/native.rs`)。

- 呼ぶ道具は `Config` の `clang` (`CIRKA_CLANG`)・`opt`・`llc`・`ar`・`objcopy`・`nm` と、SMT の `z3` (`CIRKA_Z3`)。
  - 実行ファイルは `clang` 1 つでコンパイルとリンクをする。`opt`・`llc` はテストと診断だけ。ライブラリ (`staticlib`・`cdylib`) は `llvm-ar`・`llvm-nm`・`llvm-objcopy` も使う。
  - `bindgen` は共有ライブラリの libclang を読み込む (`CIRKA_LIBCLANG`)。
- 生成した IR は **clang と同じ LLVM の版でなければ読めない** (ADR-110、`CIRKA_LLVM_VERSION`。今は 23)。利用者の PATH の古い clang は使えない。配布が clang を含める最大の理由である。
- Linux (`x86_64-unknown-linux-gnu`): `clang -O3 out.ll -lm libcirka_rt.a -lm -lpthread -Wl,--gc-sections`。システムの glibc と、clang が GCC の導入先から見つける `crtbeginS.o`・`libgcc` を使う。
  - **配置の clang のときだけ `-fuse-ld=lld` を足す** (FEAT-0347 R3。実行ファイル・`cdylib`・`staticlib` の再配置可能なリンク (`ld -r`) のすべて、`links_with_layout_lld`)。配置は `libexec/llvm/bin/ld.lld` を持ち (§8.1、`check_target_parts` が求める)、clang が選ぶシステムの `ld` (binutils) に頼らずにリンクできる。`CIRKA_CLANG` で指した clang や PATH の clang には足さない (今までの引数のまま)。macOS の規則 (`macos_uses_lld`、§5.7) と Windows の形は変わらない。システムの glibc・`crtbeginS.o`・`libgcc` は、どちらの場合も使う。
- macOS: `clang --target=<arm64|x86_64>-apple-macosx11.0.0 … -Wl,-dead_strip`。Mac の上では、`SDKROOT` も同梱の SDK もなければ今までどおり clang の既定の SDK とリンカでリンクし、あれば `-isysroot` を足す。`-fuse-ld=lld` は、Mac では配置の clang のときだけ足す (§5.7)。**Linux からは、macOS の SDK (`SDKROOT`、または配置の Open SDK) があればリンクでき (`-isysroot`・`-fuse-ld=lld`。D3 = FEAT-0352、§5.9)、なければ誤り** (`pipeline::check_linkable`、ADR-262)。
- Windows (`x86_64-pc-windows-msvc`): Linux の上で `clang -fuse-ld=lld` (lld-link) が、静的な CRT (`libcmt`・`libvcruntime`・`libucrt`) と kernel32・bcrypt の import ライブラリにリンクする。`CIRKA_WINDOWS_SDK_DIR` (xwin の配置) がなければ誤り (ADR-283、07-backend.md §4.2)。

### 1.2 クロスビルド (今の CI)

- `cirka`・`achc` の Windows 版は `docker/Dockerfile.windows` (cargo-xwin)、macOS 版は `docker/Dockerfile.macos` (cargo-zigbuild、universal2) で作る。`scripts/build-cross.sh` が `docker build --target artifact` と `docker cp` で取り出し、`scripts/check-cross-artifacts.py` が PE・Mach-O のヘッダ、import 表、コード署名を検査する。CI では `ci-cross:` の制御行があるときだけ動く (10-testing.md §6.3、ADR-252〜254、ADR-284、ADR-286)。
- `--runtime` で、ランタイム (`rt/x86_64-pc-windows-msvc/cirka_rt.lib`、`rt/<mac の triple>/libcirka_rt.a`。release と debug) も作る。`--tests` で Windows のテストの実行ファイル `tests-win/` を作る。
- **Microsoft の CRT と Windows SDK は xwin が `/xwin-cache` に取得する。今の CI は xwin を使い、その条件は §3 の最初の行のとおり、配布には向かない。成果物には SDK を入れない。** (配布のための Windows のビルドは §4 の別の仕組みにする。) macOS の SDK (`MacOSX11.3.sdk`) はベースイメージ `messense/cargo-zigbuild` に入っていて、zig のリンカが libSystem の stub を読むのに使う。これも成果物に入れない。どちらの Dockerfile にも、その旨が書いてある。
- SDL3 (zlib ライセンス) と MoltenVK (Apache-2.0) は、サイズと SHA-256 を固定して取得し、成果物の `sdl3/`・`moltenvk/` に入れている (Mac の GUI の試験のため)。
- 通常の CI は `ci/**` ブランチの push だけで動く。タグを契機にするワークフローは今はない。

### 1.3 ランタイムが Windows の CRT から何を使うか

`cirka-runtime` は `no_std` の staticlib で、CRT の `/DEFAULTLIB` を書かない (07-backend.md §4.2)。ただし `sys/windows.rs` は **UCRT の関数を手で宣言して呼ぶ**。

- UCRT: `_read`・`_write`・`_close`・`_fstat64`・`_wstat64`・`_wunlink`・`_wmkdir`・`_wrmdir`・`_pipe`・`_open_osfhandle`・`_get_osfhandle`・`_setmode`・`_errno`・`_set_invalid_parameter_handler`・`memset` など。
- Win32: `kernel32` と `bcrypt` (`#[link]`)。
- 入口は CRT の `mainCRTStartup` で、ランタイムの C の `main` を呼ぶ。プログラムはランタイムが `CreateThread` で作る自分のスレッド (既定 512 MiB の予約) で走るので、PE のスタックの予約 (1 MiB) は効かない。
- これらの UCRT の関数はどれも `ucrtbase.dll` が輸出する。**静的な CRT (`libucrt.lib`) である必要はなく、Windows 10・11 に標準の UCRT の DLL にリンクしてもよい。**
- ランタイムは `+crt-static` で作る (`cfg(target_feature = "crt-static")`)。mingw-w64 で使うときの扱いは D2 が洗い出す (§4.3)。

### 1.4 ファイルの探し方

| もの | 今の探し方 | 配布のとき |
|------|-----------|-----------|
| 標準ライブラリ | `CIRKA_LIB_DIR` → `<cirka のある場所>/../lib/cirkalang` (`core/Prelude.cirka` があれば) → ソースの木 → チェックアウト (`crates/cirka/src/lib.rs` の `lib_dir`) | **そのまま使える** (インストール後の配置が既にある) |
| ランタイム | `CIRKA_RUNTIME_DIR` (`libcirka_rt.a`、`debug/`、`pic/`、`pic-debug/`、`tsan/`。Windows は `<triple>/cirka_rt.lib`) → 実行ファイルの祖先の `target/rt/release/libcirka_rt.a` → ソースの木 | **インストール後の配置の探し方がない。D1 で足す** |
| clang など | `CIRKA_CLANG` など (既定は PATH の `clang`・`llvm-ar`…) | **配置の探し方がない。D1 で足す** |
| bindgen の clang (リソースディレクトリ) | `CIRKA_CLANG` → PATH の `clang-<CIRKA_LLVM_VERSION>` | **`CIRKA_CLANG` → 配置の `<bin>/../libexec/llvm/bin/clang` → PATH** (FEAT-0347 R3)。libclang はアーカイブに入れないので (§8.3)、配置に従うのはリソースディレクトリの clang だけ。ドライバの `Layout` と同じ規則を `cirka-bindgen` の `Env::from_lookup_in` に繰り返す (ドライバに依存するとコード生成器も付いてくる) |
| z3 | `CIRKA_Z3` (なければ検証しない) | D1 で足す |
| Windows のライブラリ | `CIRKA_WINDOWS_SDK_DIR` (msvc の形。利用者が自分の SDK を持つとき) | これは **残す**。D2 が、同梱の mingw-w64 のライブラリ (`lib/cirka/sysroot/x86_64-w64-mingw32/`) の探し方を足す (§4) |

目標は、**環境変数なしで** アーカイブを展開した場所とイメージの中で動くこと。順番は「環境変数 → インストール後の配置 → 今までの探し方」とし、今までの動きは変えない。

### 1.5 バイナリに埋め込まれるパス

`lib_dir` は `env!("CARGO_MANIFEST_DIR")` を使うので、ビルドした場所のパスが `cirka` に入る。クロスビルドは Docker の `/app` (Windows・macOS の `docker/Dockerfile.windows*`・`Dockerfile.macos`) か `/work` (Linux の `docker/Dockerfile.linux`、FEAT-0347 R4) で行うので、入るのは `/app/...`・`/work/...` と cargo の `/usr/local/cargo/...` だけである。
公開の前の検査 (§10.5) は、`/app/` と `/work/` を既知の許す接頭辞とし、`/home/`・`/Users/`・`C:\Users\` を拒む。

## 2. 方針 (ADR-401)

- **同じ成果物。** `cirka`・標準ライブラリ・ランタイムは 1 回だけビルドし、アーカイブとイメージが同じものを取る。試験したものが公開される。
- **今の Rust の `cirka` で作る。** Phase 7 が終わるまでの配布は今のコンパイラ (Stage 0) のビルドで、次のタグの前に出す。Phase 7 の最後に中身がセルフホストのビルドに替わる (§12)。
- **Microsoft と Apple のファイルは配らない。** CRT・Windows SDK・Apple の SDK は、アーカイブにもイメージの層にも入れない。Windows は mingw-w64 (UCRT) でリンクし、利用者の受諾も取得も要らない (§4)。macOS は、出どころと各ファイルのライセンスが文書にある Open SDK (osxcross-open-sdk) を、コミットと SHA-256 で固定して同梱する (§5)。
- **保守的に選ぶ。** 再配布してよいか不明なものは入れず、利用者が自分で用意する形 (または最後のリンクをその OS でする形) にし、目標 (イメージですぐ試せること) に何が足りなくなるかを書く。
- **公開は最後の最後。** 配布の単位のレビュー・試験・公開の前の検査と、所有者が許したタグの push がそろったときだけ公開する (§10)。

## 3. ライセンスの調査

一次の資料を、**2026-12-28 に** 読んだ。読めなかったものと、読んでも決められなかったものは「不明」と書く。「不明」を「問題ない」と読み替えない。

| 対象 | 読んだ URL (2026-12-28) | 読めたこと | 状態 |
|------|--------------------------|-----------|------|
| Visual Studio のビルドツールのライセンス (xwin が受諾を求める文書) | `https://go.microsoft.com/fwlink/?LinkId=2086102` → `https://visualstudio.microsoft.com/license-terms/mlt031519/` のページ (リンクされた docx `VS_2019_DiagnosticBuildTools_ENU.1033-2-1.docx`、SHA-256 `03c90f7595dd03827e3944af29c5647598a8ce3ef0c97d3e1f99342f73a786b1`)。**docx は私は読めず、査読者が 2026-12-28 に読んだ** | 査読者の記録による: 「Visual Studio Community・Professional・Enterprise と **併せてだけ** 使い、アプリを開発・試験する」。ビルドの機器では「そのソフトで開発したアプリを **コンパイル・ビルド・検証するためだけ**」に、自分が所有する・自分のために Azure に置かれた・自分に専用の機器で使う。してはならないこと: 「ソフトを **共有・公開・貸与しない**」「自分のアプリに **組み込んで他人に使わせない**」 | 査読者の読み (法的な判断ではない): 条件は Visual Studio と併せて使う前提で、Visual Studio を持たない人がすぐに試すことに合わない。静的な CRT を含む `cirka.exe` を公開してよい根拠も、この文書にはない。**よって Windows の既定は mingw-w64 にする** (§4)。xwin の同梱・取得の流れは作らない |
| Windows SDK の使用許諾 | `https://www.nuget.org/packages/Microsoft.Windows.SDK.BuildTools.MSIX/1.3.20250314.1/License` (「MICROSOFT WINDOWS SOFTWARE DEVELOPMENT KIT (SDK) FOR WINDOWS 10」、EULAID:WIN10SDK.RTM.AUG_2018。NuGet に載る版であり、xwin が取る版そのものではない) | 1.a「自分の機器に何部でもインストールして使ってよい。目的は、Microsoft の OS で動くプログラムを設計・開発・テストすること」。再配布してよいのは `REDIST.TXT` の一覧のコードで、`.lib` は「自分のプログラムとリンクした結果」だけ。「Microsoft の OS 以外で動かすために配布してはならない」。クロスコンパイルに触れる条文も、Windows 以外のホストを禁じる条文も **見つからなかった** | `.lib` を単体のファイルとして成果物・イメージの層に入れることは **できない**。**配布物は Microsoft のファイルを使わない** ので、この文書の設計には効かない。利用者が自分の SDK を `CIRKA_WINDOWS_SDK_DIR` で使うのは、その利用者の契約である |
| xwin | `https://github.com/Jake-Shadle/xwin` (README、`src/main.rs`、`src/manifest.rs`、リリース API) | xwin 自体は MIT または Apache-2.0。受諾は `--accept-license` または `XWIN_ACCEPT_LICENSE=1`。受諾していなければ、上のビルドツールのライセンスの URL を標準入力に尋ねる | **配布には使わない** (同梱も、利用者の側での取得もしない)。今の CI は使っている。CI をやめられるかは別の単位 (D6、§4.6) |
| macOS: osxcross-open-sdk | `https://github.com/tpoechtrager/osxcross-open-sdk` の `README.md`・`docs/SOURCES.md` (全 178 466 バイトのうち先頭の 100 000 文字だけ)・`docs/BUILDING.md`・`docs/FEATURES.md`、ファイルの一覧、リリース API (リリース `c5f472a`、2026-12-23)、`SHA256SUMS` | 「Apple の SDK にも製品にも由来するものを含まず、公開のコンテナイメージでも配れる」(作者の言明。本物の SDK は試験だけに使い、元にしない)。元は Apple の公開ソース (apple-oss-distributions のタグ)・LLVM・Swift・xz・自分で書いた 0BSD のファイル。libSystem の stub は、ヘッダの宣言を候補にし、プロジェクトのソースが名指すものだけを残す生成器の出力。一部は手で足され、各々に出どころが書かれ、「生成器が選んだ」値もある。READMEは「stub にある関数がある macOS にはなく、起動で止まりうる」と書く。ライセンスは §5.6。11.3 の full は 2 466 832 バイト、SHA-256 は `a9b04233…e038` | **作者の言明であり、私たちは確かめていない。** SOURCES.md の説明は読めたが、**stub のファイルそのものを開いての突き合わせはしていない** (ダウンロードしないという条件のため。D4 が配布物を開いて確かめる)。SOURCES.md の後半 (フレームワークの節) は読めていない。**不明**: `LICENSES.md` の所在、stub と SOURCES.md の一致、Apple のものを含まないこと |
| APSL 2.0 | `https://opensource.apple.com/apsl/` (Version 2.0、2003-08-06。2007-01 の注記は社名と年だけの変更) | §5.6 の条項 (要約を読んだ。条項の番号は原文と突き合わせていない) | 実装のとき原文を読み直す。私たちの義務の範囲は **不明** |
| macOS: zig の `libSystem.tbd` | `https://raw.githubusercontent.com/ziglang/zig/master/lib/libc/darwin/libSystem.tbd` (348 607 バイト。先頭の 100 000 文字だけ読んだ)、`https://raw.githubusercontent.com/ziglang/zig/master/LICENSE`、`https://ziglang.org/learn/overview/` | zig の LICENSE は MIT で、`lib/` に別の条件があるとは書いていない。`.tbd` の先頭に由来もライセンスの文もない。中身は `current-version: 1359.40.3` と 6 つの targets を持つ libSystem の stub で、形も数も Apple の SDK のものに見える。由来を書いたコミットは読めなかった | **由来は不明。使わない** (ADR-404) |
| macOS: Apple の SDK の使用許諾 | Apple の条文そのものは **読めていない**。二次の資料 (Apple の開発者フォーラム、osxcross・xmac・tinygo の説明) は「SDK は再配布しない」とする | — | **不明**。Apple の SDK も、そこから写したファイルも **再配布しない** |
| macOS の関数の availability | `spawn.h` (xnu・Libc の公開ソースの写し)、`time.h` (Libc-1353.41.1)、開発者の報告 (`clock_gettime` が 10.12 から) | §5.5 | Apple のドキュメントのページは読めていない |
| lld の Mach-O の署名 | `https://reviews.llvm.org/D97994` とコミットの記録の検索結果 | arm64 の Mach-O はアドホックの署名がないと OS が拒む。lld は arm64 のバイナリに既定で署名する (`-adhoc_codesign`、`-no_adhoc_codesign`) | 動作は **要確認** (D3 の試験と実機) |
| llvm-mingw | `https://github.com/mstorsjo/llvm-mingw` (README、`LICENSE.txt`、リリース `20261215` の API)。ビルドのスクリプト (`build-llvm.sh`・`strip-llvm.sh`) の既定は **査読者が読んだ** | 作りは ISC。道具は主に LLVM の Apache-2.0 (LLVM の例外付き)。LLVM 23.1.8。配布物 (圧縮): Linux x86_64 約 84 MB (Ubuntu 22.04 で作ったもの)、Linux aarch64 約 78 MB、macOS universal 約 125 MB、Windows x86_64 約 191 MB。査読者の読み: `build-llvm.sh` の既定は `LINK_DYLIB=ON` なので、道具は `libLLVM` などの共有ライブラリに動的にリンクされる。`strip-llvm.sh` は `lld-link` を消し、`ld64.lld` などを削る。**D1a が 20261215 の配布物を静的に調べた結果 (2026-12-30、FEAT-0350 のメモ): `lld-link` は Linux・macOS では `lld` への記号リンクとしてあり、Windows には `lld-link.exe` も `lld.exe` もなく、`ld64.lld` はどの配布物にもない** | LLVM の道具と mingw-w64 の部品の出所として使ってよい。**道具は静的ではなく、共有ライブラリも一緒に要る。`ld64.lld` は配布物にないので、`lld` への記号リンクを自分で足す** (§8.1。決定は ADR-422)。含める部品のライセンス文は元のソースから集める (§8.4) |
| LLVM 公式 | `https://api.github.com/repos/llvm/llvm-project/releases/latest` (`llvmorg-23.1.8`) | 見えた配布物は `LLVM-23.1.8-Linux-X64.tar.xz` (約 2.0 GB) など全部入りの大きなものだけ。macOS・Windows (x86_64) の小さな配布物は見つからなかった (一覧は不完全かもしれない) | Apache-2.0 + LLVM の例外。大きさのため丸ごとは使わない (§8.1) |
| mingw-w64 (Windows の既定。§4) | `https://raw.githubusercontent.com/mingw-w64/mingw-w64/master/COPYING.MinGW-w64-runtime/COPYING.MinGW-w64-runtime.txt` | BSD 風 (GPL と両立するとされる)・ISC・MIT 風・BSD 2 条項・gdtoa・Sun の数学ライブラリなどの混在。バイナリの再配布は、著作権表示と条件を付属の文書に載せれば許される。**Cephes の一部は条件が確認されていない (FIXME の注記)**。**ヘッダと IDL の一部は Wine 由来の LGPL 2.1 以降** | **ファイル単位で調べる** (§4.5)。ヘッダは入れない (LGPL の部分を避ける)。入れる `.a` のメンバー (`libmingwex.a` の数学関数など) に Cephes 由来のものがあるか、`libuuid` のような Wine 由来のものが入るかは、D2 の単位 4 が調べた (§4.5。2026-12-31): 入れる 14 ファイルの 7,423 メンバーに **Cephes が 10 (`libmingwex.a`)、LGPL・Wine 由来が 0**、表示のないものが多数。**レビューの決定 (2026-12-31): Cephes の 10 メンバーは配る `libmingwex.a` から抜く。表示のないものは ZPL 2.1 と読む。必要な表示の文を足す** (§4.5) |
| SDL3 (zlib)・MoltenVK (Apache-2.0) | 今の `docker/Dockerfile.macos`・`Dockerfile.windows` の記述 | 再配布できるライセンスと書いてある | 入れない (§9.5) |
| z3 (公式の配布物) | — (一般に知られる MIT)。**D1a が Windows の公式の配布物 (4.8.12・4.8.17) の中身を静的に見た (2026-12-30、FEAT-0350 のメモ)** | Linux・macOS の配布物は固定して入れ、`LICENSE.txt` を `share/licenses/z3/` に置く (§8.3)。**Windows の公式の配布物は、`z3.exe` が `msvcp140.dll`・`vcruntime140.dll`・`vcruntime140_1.dll` (Microsoft の C++ ランタイム) に依存し、zip にその 3 つの DLL が入っている** | **Windows のアーカイブは公式の配布物を使わない。** §2・この節の方針 (Microsoft の CRT をアーカイブにもイメージにも入れない) が、この 3 つの DLL を除く。代わりに、クロスイメージの上で llvm-mingw (UCRT。libc++ は静的にリンク) を使って z3 4.8.16 をソースからビルドして入れる (FEAT-0347)。ビルドが失敗したら、Windows のアーカイブは **z3 なしで出す** (検証を使うと、§7 の誤りが z3 と `CIRKA_Z3` を名指す。公開は止めない)。SBOM に載せる (§9.6) |

## 4. Windows: mingw-w64 (UCRT) でリンクする (ADR-403)

### 4.1 方針

- **既定は mingw-w64 (UCRT)。** 理由は §3 の最初の行: Microsoft のビルドツールの条件は Visual Studio と併せて使う前提で、共有・公開・組み込みを禁じる。xwin の取得も、`cirka.exe` に静的な CRT を含めて公開することも、根拠がない。
- 受諾の印・xwin の同梱・取得の流れは **作らない**。配布物のどこにも Microsoft のファイルを入れず、受諾も網も要らない。したがって、**linux・windows・macos の 3 つの OS 向けのビルドを、すべて `--network none` で試験できる**。
- 今の `CIRKA_WINDOWS_SDK_DIR` (msvc の形、ADR-283) は **残す**。自分の SDK を持つ利用者は `x86_64-pc-windows-msvc` を今までどおり使える。
- 公開する `cirka.exe` とランタイムも、Microsoft の CRT なしで作る (§4.4)。

### 4.2 D2: 2 つの形を小さく試し、選ぶ

ランタイムは `no_std` で、使うのは UCRT と Win32 だけ (§1.3)。UCRT の関数はどれも `ucrtbase.dll` が持つ。次の 2 つを小さく試す。

| 形 | 内容 | 長所 | 短所・見るところ |
|----|------|------|-----------------|
| (i) `windows-gnu` | triple `x86_64-pc-windows-gnu` (clang の `--target=x86_64-w64-mingw32`) を足し、UCRT 版の mingw-w64 のライブラリにリンクする。ランタイムはこの triple で作り直す | 普通の mingw の形 | triple と試験が増える。`long double` が 80 ビット。IR が変わる |
| (ii) msvc の IR・オブジェクト・ABI のまま | **リンクするライブラリと起動のコードだけを mingw-w64 のものに替える** | IR が変わらない (今の IR の門・試験がそのまま使える)。ランタイムも `cirka_rt.lib` のまま | mingw の起動コード (`crt2.o`) は GNU 流の約束 (`.refptr`・`__main`・`.ctors`) を持つので、msvc の triple のオブジェクトと混ぜて動くかを確かめる |

**(ii) が動けば (ii)、動かなければ (i)** を選ぶ。選ぶ前に D2 が見ること:

- **TLS:** `_tls_index` と、スレッドのブロックの降ろし方。clang が mingw で TLS をエミュレーションにするか。
- **`__chkstk`:** msvc は `__chkstk`、mingw は `___chkstk_ms`。どちらが compiler-rt の builtins から来るか。ランタイム (Rust の compiler-builtins) と重複しないか。
- **例外の巻き戻しの personality:** 私たちの例外の仕組み (ADR-282 のフックのファイバーを含む)。`uwtable` を付けていない (BUG-0159) ことと、mingw の巻き戻しの表の扱い。
- **`memcpy` などの出どころ:** UCRT・mingw の `libmingwex`・compiler-builtins のどれから来るか。
- **BUG-0028 の順序:** ランタイムのアーカイブの弱い数学関数が、C ライブラリのものより前に取られない順序 (UCRT・`-lmingwex` を、ランタイムの前に置く)。
- **FFI の C の補助のファイルのヘッダ:** FFI で使う C ヘッダの扱い (`cirka bindgen` が読む `long`・`long double` など)。mingw のヘッダは入れない (§4.5) ので、どう扱うかを決める。
- **ターゲットの名前 (決まった: (ii)。下):** (i) なら `x86_64-pc-windows-gnu`。(ii) なら今の `x86_64-pc-windows-msvc` のままで、`CIRKA_WINDOWS_SDK_DIR` がなければ同梱の mingw-w64 を使い、あれば今の msvc の形で自分の SDK を使う。イメージの使い方 (§9.3) の `--target` は、D2 が選んだ名前になる。
- import 表 (**利用者のプログラム**、つまり cirka が作る `.exe` のもの): `api-ms-win-crt-*`・`ucrtbase.dll`・`KERNEL32.dll`・`bcrypt.dll` は許し、それ以外は拒んで名指す。拒む例: `VCRUNTIME*`・`MSVCP*`・`msvcrt.dll`・`ucrtbased.dll` (Microsoft の CRT)、`libunwind*`・`libc++*`・`libgcc_s_*`・`libwinpthread-*`・`libstdc++-*` (llvm-mingw・GCC の DLL)、`api-ms-win-core-*`・`ntdll.dll` (利用者のプログラムは使わない。これらは `cirka.exe` の Rust の `std` が使う)。今の「`api-ms-win-crt-*` がない」を、この形に改める。UCRT は Windows 10 以降に標準である。
- **`cirka.exe` 自身の import 表は、別に決める。** `cirka.exe` は Rust の `std` を使うので、上の一覧のほかの Windows の DLL (`ntdll`・`ws2_32` など。どれが要るかは測る) も要る。D2 が、gnullvm で作った `cirka.exe` の import 表を測り、`cirka.exe` 用の許す一覧を決める。`libunwind` は **静的に入れるのを第一の案** とし、できないときは `libunwind.dll` とそのライセンスの文 (Apache-2.0 と LLVM の例外) を同梱する。

**選んだ形: (ii) (2026-12-31 の査読。ADR-426)。** 最初の試し (FEAT-0351 のメモ。CI 52939103214 と遠隔の Windows) の結果が、上の決まり「(ii) が動けば (ii)」に当たった。
- (ii) の 60 件 (30 のプログラム × release・debug のランタイム) が、Windows の上で msvc の形と同じ結果になった。IR と `cirka_rt.lib` は変わらないので、IR の門と今の試験がそのまま使える。
- import 表は、どちらの形も `api-ms-win-crt-*` と `KERNEL32.dll` だけで、上の一覧に収まった。`libunwind.dll` は利用者のプログラムには出ない。
- `__chkstk` と `_fltused` は msvc のコードが参照し、Microsoft の CRT だけが定義する。小さな shim (弱い 2 つの記号。`__chkstk` は mingw の `___chkstk_ms` へ飛ぶ) で足りる。
- TLS は `libmingw32.a` の `tlssup.o` が `_tls_index`・`_tls_used` を持ち、エミュレーションにならない。`memcpy` などと数学関数は UCRT から来て、BUG-0028 の順序が効く。

(ii) の本体 (D2 の単位 1) の決まり:
- **ターゲットの名前は `x86_64-pc-windows-msvc` のまま。** `CIRKA_WINDOWS_SDK_DIR` があれば今の msvc の形 (07-backend.md §4.2。コマンド行は変えない)、なければ mingw の形 (§4.3)。mingw の sysroot は配置の `lib/cirka/sysroot/x86_64-w64-mingw32` だけで、環境変数は足さない (`Config::mingw_sysroot`)。部品の確認 (§7) は、mingw の形ではビルドの種類 (release・debug) のランタイムと sysroot と `ld.lld` を求め、msvc の形では何も求めない (ランタイムがなければ、今までどおり `windows_runtime_path` の誤りが `CIRKA_RUNTIME_DIR` と `scripts/build-cross.sh windows --runtime` を言う)。`x86_64-pc-windows-gnu` は作らない。**Windows のホストでも同じ:** 以前は `CIRKA_WINDOWS_SDK_DIR` なしで msvc の形 (clang が Visual Studio を自分で探す) でリンクしていたが、今は mingw の形になり、msvc の形には Windows のホストでも `CIRKA_WINDOWS_SDK_DIR` が要る。これは決まり (ADR-426) で、代わりの道 (フォールバック) は作らない。
- **shim は `cirka` に同梱する:** 別のファイルではなく、ドライバの定数 (`native::MINGW_SHIM`) として持ち、リンクのたびに組み立てる (同梱するファイルも探すファイルも増えない)。`cirka_rt.lib` には **入れない**: msvc の形は `cirka_rt.lib` を Microsoft の CRT より前に置くので、その弱い `__chkstk` が取られ、`___chkstk_ms` がない msvc の形で壊れる。
- **単位 2 (CI のジョブと検査。FEAT-0351):** `ci-cross: windows-mingw` ([10-testing.md](10-testing.md) §6.3) が、この形で本物のプログラムをリンクする。`docker/Dockerfile.windows-mingw` は、試しのステージ `tool`・`llvm-mingw`・`rust` (固定した llvm-mingw の大きさと SHA-256 を取得の直後に確かめる。LLVM の主版は開発用イメージのものと同じで、ドライバが比べる) に、**インストール後の配置** を作るステージ (`scripts/build-mingw-layout.sh`、§8.1。sysroot は §4.5 の 13 ファイルだけで、単位 4b から `libmingwex.a` は Cephes の 10 メンバーを抜いたもの) と、LLVM のない素の `ubuntu:24.04` でリンクするステージ (`scripts/build-win-tests-mingw.sh`) を足す。後者は `libstdc++6`・`zlib1g`・`libzstd1` (D1a の道具が要るシステムのもの) だけを入れ、配置の `clang --version` と `ld.lld --version` を動かしてから、`CIRKA_CLANG`・`CIRKA_RUNTIME_DIR`・`CIRKA_WINDOWS_SDK_DIR` を外して、配置の `bin/cirka build --target=x86_64-pc-windows-msvc --runtime=<kind>` で 30 本 × 2 のランタイム = 60 件をリンクする (どの代わりの道も誤りになり、合格にならない)。成果物 `tests-win/` は msvc の形と同じ形と名前。検査は `check-cross-artifacts.py windows-mingw DIR --list tests/cirkalang/windows-smoke.txt`: 利用者のプログラムの import 表が上の一覧に収まること、`KERNEL32.dll` と `api-ms-win-crt-*` を 1 つ以上 import すること (msvc の形が紛れ込むのを見つける)、`__CxxFrameHandler3` が `api-ms-win-crt-private-l1-1-0.dll` からだけ来ること、`__chkstk`・`___chkstk_ms` を import しないこと、`.dll` がないこと、件数の一致 (マニフェスト・`bin/*.exe`・一覧の 2 倍)。TLS のディレクトリの有無は注記。
- **単位 3b (mingw の組を msvc の組と同じ 379 件にする。FEAT-0351):** 単位 2 の `windows-mingw` は 30 本のスモークのプログラム × 2 = 60 件だけだったが、査読の条件は「今 Windows で流している試験の **全部** を新しい形で流して比べる」ことなので、組は msvc の `windows-tests` (`scripts/build-win-tests.sh`) と同じ名前を持つ。内訳は、スモーク 60 件、各ゲームの CUI のアプリ (7 本 × release・debug の 2 つ、ケースの行 318)、ランタイムの単体試験 `runtime-cirka_rt` (1 件)。CUI のアプリは `apps/games-core/*/cui` を見つけて、スモークと同じ `cirka build` の引数 (配置の `cirka`、SDK なし) で 2 回ずつ作り、`scripts/win-cui-manifest.sh` でケースの行を書く (`build-win-tests.sh` と同じ繰り返し)。`link` ステージには `apps/games-core` と `scripts/win-cui-manifest.sh` だけを足し、標準ライブラリは配置のもの。**`runtime-cirka_rt` は mingw の組では gnullvm で作る。** 理由は 2 つ。(1) msvc の組のものは cargo が Microsoft の CRT でリンクする (`cargo xwin test`) — Rust の `x86_64-pc-windows-msvc` の `std` がそれを要るので、この形 (Microsoft のファイルなし) では作れず、ドライバのリンクの形も `std` を持つテストの実行ファイルには届かない。(2) mingw の組が確かめたいのは、この形が利用者のプログラムに与える CRT (mingw-w64 の CRT・`libmingwex`・UCRT) の上で、ランタイムのコードが同じ試験を通ること。`cirka-runtime` は `target_env` のコードも `build.rs` も持たないので、同じソースの道を通る。ステージ `compilers` が、`cirka.exe`・`achc.exe` と同じリンカと `RUSTFLAGS` (`+crt-static`・`strip=debuginfo`) で `cargo test --no-run --release --locked -p cirka-runtime --target x86_64-pc-windows-gnullvm` を流し、実行ファイルを `/rt-tests` に置く (`/out` は 2 つのコンパイラだけのまま)。`link` ステージが `COPY --from=compilers /rt-tests` で受け取り、スクリプトが環境変数 `RUNTIME_TESTS` から読んで `bin/runtime-<stem>.exe` (引数 `--test-threads=1`) にする。そのためステージの順は `compilers` が `link` の前になった (`rust` に依存しないので、BuildKit は Linux の `cirka` と配置を作る間に Windows のコンパイラを作れる)。検査 (`check-cross-artifacts.py windows-mingw`) は種類ごとに数える: プログラムは一覧の 2 倍の実行ファイルと行、CUI は `CUI_GAMES` の全部のゲームに 2 つの実行ファイル、ランタイムは `runtime-*.exe` が 1 つ以上で行つき。プログラムと CUI のアプリは利用者のプログラムの import の規則、`runtime-*.exe` は `std` を持つ Rust のプログラムなので `cirka.exe` と同じコンパイラの規則 (§4.4 の一覧・`libunwind.dll` なし・`.debug*` のセクションなし) に `USERENV.dll` を足したもので見る (msvc の組の同じ試験が、ここから `GetUserProfileDirectoryW` (`std::env::home_dir`) を import する。ランタイムのコードは呼ばないので、`std` か libtest から届く。コンパイラは import しない)。マニフェストの実行ファイルの列は `bin/<file>.exe` そのもの (`win-run-tests.ps1` は `tests-win` からの相対で読む) で、行の名前はビルドのスクリプトが付けるもの (プログラムとランタイムは実行ファイルの名前、CUI は `<実行ファイル>-<ケース>`)。cargo の出力は `--message-format=json-render-diagnostics` で取るので、コンパイルの誤りはログに出る。
- 残る単位: 単位 3 = `cirka.exe` と `achc.exe` (gnullvm、`libunwind` を静的に。§4.4。CI 53013135637 で作れ、Windows 11 で `--version` が動いた)、単位 3b = 上、単位 4 = 入れる部品のファイルごとのライセンス (§4.5。調べと 4 つの問いはレビューが決めた。同梱の形を決定に合わせる単位 4b を実装した)、単位 5 = 今 Windows で流している試験の全部を msvc の形と比べる (単位 3b で組に入れた CUI のアプリとランタイムの単体試験を含む。GUI のサンプル (`gui/`) は窓を開くので、どちらの組のマニフェストにもなく、比べない)。
- **`__CxxFrameHandler3` (2026-12-31 に確かめた。FEAT-0351 のメモ):** プログラムが import するのは、事前ビルド済みの `core` と `compiler_builtins` の 16 関数 (巻き戻しで異常終了させる終了ガード) のどれかをリンクするときだけで、今は `Std.Time.now` / `monotonic` (`cirka_clock_ns` → `__divti3`) とそれを使う `Std.Net.Http` / `Std.Net.Tls`。実行はされない。**決め: UCRT (`api-ms-win-crt-private`) から取るままにする** (上の一覧が許し、Windows の試しで `v002_std_env` が動いた)。`Std.Time` を使うプログラムは単位 5 が確かめる。

### 4.3 リンク行

```
clang -O3 --target=x86_64-w64-mingw32 -fuse-ld=lld --sysroot=<sysroot>/x86_64-w64-mingw32 \
    -Wno-override-module out.ll -lmingwex -lucrt libcirka_rt.a -lkernel32 -lbcrypt <FFI の引数> \
    -Wl,--gc-sections -Wl,--subsystem,console -o a.exe
```

上の行は (i) のもの (採らなかった形)。**(ii) の mingw の形 (ADR-426。`native::mingw_link_commands`) は、同梱の clang の 3 回の呼び出し**で、どれも `--no-default-config` から始まる。作業のディレクトリ (`<work>`) に `out.obj`・`shim.s`・`shim.o` を置く。

```
# 1. オブジェクト: msvc の形と同じコード生成 (msvc の triple のまま)
clang -O3 -mllvm -force-ordered-reductions --no-default-config --target=x86_64-pc-windows-msvc \
    -Wno-override-module -c out.ll -o <work>/out.obj
# 2. shim: MINGW_SHIM を shim.s に書き、リンクのたびに組み立てる
clang --no-default-config --target=x86_64-w64-mingw32 -c <work>/shim.s -o <work>/shim.o
# 3. リンク
clang --no-default-config --target=x86_64-w64-mingw32 -rtlib=compiler-rt -unwindlib=libunwind \
    -stdlib=libc++ -fuse-ld=lld --sysroot=<prefix>/lib/cirka/sysroot/x86_64-w64-mingw32 \
    <work>/out.obj -lmingwex -lucrt <rt>/x86_64-pc-windows-msvc/cirka_rt.lib -lkernel32 -lbcrypt \
    -Wl,--disable-runtime-pseudo-reloc <FFI の引数> <work>/shim.o -Wl,--gc-sections -Wl,--subsystem,console -o a.exe
```

- `-lmingwex -lucrt` は `cirka_rt.lib` より前 (BUG-0028)。shim は、弱い記号なので、システムのライブラリのあとでよい。
- **`-Wl,--disable-runtime-pseudo-reloc` (BUG-0352、ADR-429):** 自動 import が要る疑似再配置は、リンクの誤りになる (`automatic dllimport of Y in X requires pseudo relocations`。`llvmorg-23.1.8` の `lld/COFF/Writer.cpp` の 2434〜2441 行。オプションは `lld/MinGW/Options.td` の 69 行)。**FFI の引数より前** に置くので、利用者が FFI の引数に書いた `-Wl,--enable-runtime-pseudo-reloc` が後に来て勝つ (lld の MinGW のドライバは、この対を `args.hasFlag(OPT_enable_runtime_pseudo_reloc, OPT_disable_runtime_pseudo_reloc, true)` で読み (`lld/MinGW/Driver.cpp` の 420〜424 行)、`ArgList::hasFlag` は「両方あれば最後のものが勝つ」(`llvm/include/llvm/Option/ArgList.h` の `hasFlag` のコメント))。この旗は、安全な 64 ビットの疑似再配置も断るので、参照が安全だと分かっている利用者のための抜け道である。誤りの文に "requires pseudo relocations" があるとき、ドライバは助けの 1 行を足す (`native::pseudo_reloc_help`: UCRT が DATA でしか出さない関数 (`lgamma`・`lgammaf`) や `__declspec(dllimport)` のない DLL のデータの参照で、`__declspec(dllimport)` を付けるか定義をリンクする。安全と分かっている参照は `-Wl,--enable-runtime-pseudo-reloc`)。
- msvc の形の `/libpath:`・`/nodefaultlib:`・`-llibcmt` などは出ない。FFI の引数は msvc の形と同じ規則 (`windows_ffi_args`) で、Linux の `-lm`・`-lpthread`・`-ldl`・`-lc` を落とす。
- sysroot がなければ、誤りは欠けた部品と、`CIRKA_WINDOWS_SDK_DIR` が msvc の形を選ぶことを言う (パニックしない)。3 回のどれかが失敗したら、誤りは何回目かを言う。
ランタイムの `cfg(target_feature = "crt-static")` の使われ方は、D2 が洗い出す。

### 4.4 公開する `cirka.exe`・`achc.exe` とランタイム

- **ランタイム** は、Microsoft の CRT を含まない: `no_std` で CRT の `/DEFAULTLIB` を書かず (§1.3)、(i)・(ii) のどちらでも Microsoft のライブラリのオブジェクトを取り込まない。公開の前の検査 (§10.5) が、`.lib`・`.a` のメンバーに Microsoft の CRT のオブジェクトがないことを見る。
- **`cirka.exe` と `achc.exe`** は、Rust の `x86_64-pc-windows-gnullvm` (llvm-mingw の clang をリンカにする) で作り、UCRT の DLL にリンクする。今の xwin による msvc のもの (静的な CRT を含む) は公開しない。gnullvm の `std` が rustup で入ることと、ビルドが通ることは、最初の試しで確かめた (`cirka.exe` がビルドでき、96,305,664 バイト)。作り方 (D2 の単位 3。`docker/Dockerfile.windows-mingw` のステージ `compilers`):
  - **ターゲットと依存:** `rustup target add x86_64-pc-windows-gnullvm` で入れ、`x86_64-pc-windows-gnu` への代わりの道はない (gnullvm の `std` がなければビルドが失敗する)。`cargo build --release --locked --target x86_64-pc-windows-gnullvm -p cirka -p achc`。msvc のビルド (`docker/Dockerfile.windows`) と同じソース・同じ `--locked`・機能と引数の追加なし。ステージは `tool` から始まり、ランタイムや配置を作るステージに依存しない (BuildKit が同時に作れる)。
  - **リンカ:** llvm-mingw の `x86_64-w64-mingw32-clang` (`CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER`。`bin` を `PATH` に置く)。Microsoft のファイルは使わない。
  - **`+crt-static`:** `-C target-feature=+crt-static` を渡す (msvc のビルドも同じ旗)。固定した Rust (1.99.1) の `library/unwind/src/lib.rs` は、この target (`target_os = "windows"`・`target_env = "gnu"`・`target_abi = "llvm"`) の `unwind` を、`crt-static` のときは `kind = "static"`・`modifiers = "-bundle"` で、そうでないときは種類なしでリンクする。種類なしだと `libunwind.dll.a` が選ばれ、最初の試しの `cirka.exe` は `libunwind.dll` を import した。rustc は crt-static の実行ファイルに `-static` もリンカへ渡す。これで `libunwind` は静的に入り、DLL の同梱 (とそのライセンスの文) は要らない。
  - **`-C strip=debuginfo`:** リリースのプロファイルは `debug = 1` で、MinGW 流の PE は DWARF をファイルの中に持つ (最初の試しの gnullvm の `cirka.exe` は 96,305,664 バイト、msvc のものは 7,601,152 バイトで、後者のデバッグ情報は別の PDB に出る)。公開する `.exe` に DWARF を入れないため、リンカにデバッグ情報を捨てさせる。
- **import 表の許す一覧 (`cirka.exe` と `achc.exe`。利用者のプログラムの一覧 (§4.2) とは別):** `KERNEL32.dll`・`ntdll.dll`・`bcrypt.dll`・`bcryptprimitives.dll`・`api-ms-win-core-synch-l1-2-0.dll`・`ucrtbase.dll`、と `api-ms-win-crt-` で始まる名前 (UCRT の転送 DLL)。出どころ: 最初の試しで測った gnullvm の `cirka.exe` の import 表から `libunwind.dll` を除いたもの (`api-ms-win-core-synch-l1-2-0`・`api-ms-win-crt-*`・`bcrypt`・`bcryptprimitives`・`KERNEL32`・`ntdll`) に、§4.2 の UCRT の名前 (`ucrtbase.dll`) を足した。`achc.exe` はまだ測っていない。CI の最初の実行で一覧にない DLL が出たら、調整役が決める (先に名前を足さない)。それぞれ `KERNEL32.dll` と `api-ms-win-crt-*` を 1 つ以上 import しなければならない (msvc のビルドは `+crt-static` で `api-ms-win-crt-*` を import しないので、この規則で 2 つの形を見分ける)。
- **検査 (`scripts/check-cross-artifacts.py windows-mingw DIR`、成果物 `cross-windows-mingw`):** `DIR/cirka.exe`・`DIR/achc.exe` の両方があること (どちらかがなければ失敗)、x86-64 の PE32+ のコンソールであること、import した DLL (大文字小文字を区別しない) がすべて上の一覧にあること (ないものは名指して失敗にする。例: `libunwind.dll`・`libc++.dll`・`libwinpthread-1.dll`・`VCRUNTIME*`・`MSVCP*`・`msvcrt.dll`・`ucrtbased.dll`・`USER32.dll`)、**DWARF がないこと** (`.debug` で始まる名前のセクション、または `/` と数字の長い名前のセクション (lld は 8 バイトより長い名前、たとえば `.debug_info` をこう書く) があれば失敗。行は文字列表から引けた名前も書くので、デバッグ以外の長い名前が出たときは調整役が決める)、`DIR` の直下に `*.dll` がないこと (`tests-win/` は別に調べる)。`ok` の行は、ファイルの大きさと DLL の数を書く。Windows の上で動かすことは、この単位に含まれない (CI のあとに調整役が遠隔で確かめる)。
- **リンクの地図 (D2 の単位 4b の部分 2。条件 ア。`docker/Dockerfile.windows-mingw` のステージ `maps`):** `cirka.exe`・`achc.exe` は llvm-mingw の `libmingwex.a` (Cephes の 10 メンバーが残るもの) に静的にリンクするので、配る sysroot (§4.5。10 メンバーを抜いたもの) と違い、メンバーが入るかどうかは地図で見る。ステージ `maps` は `FROM compilers` で、`cargo rustc --release --locked --target x86_64-pc-windows-gnullvm -p cirka --bin cirka --message-format=json-render-diagnostics -- -C link-arg=-Wl,--Map=/maps/cirka.map >/maps/cirka.cargo.json` と、`achc` の同じ行を流す (試しの地図と同じ `--Map` の旗。lld の MinGW のドライバが COFF の形の地図に直す)。`cargo rustc` は追加の引数を最後のクレートだけに渡すので、`compilers` が作った依存は使い回され (同じ `RUSTFLAGS`・同じ目標のディレクトリ)、リンクは同じ入力に `--Map` だけを足したものになる。このステージが作り直す実行ファイルは配らない: 成果物の `cirka.exe`・`achc.exe` は `compilers` の `/out` のままである。地図 `/maps/{cirka,achc}.map` は成果物に入り、`build-cross.sh windows-mingw` が `DIR/maps/` に写し、ワークフローのアップロード (`cross-windows-mingw`。`tests-win/` を除いた出力ディレクトリ全体) にそのまま入る。**検査 (`check-cross-artifacts.py windows-mingw`):** 地図ごとに、なければ・空なら失敗、lld の地図 (1 行目が `Address  Size     Align Out     In      Symbol`) で MinGW のリンク (入力に `…/crt2.o` がある) でなければ失敗、`In` の列の先頭が `dist/mingw-w64-removed-members.txt` の名前のメンバーなら失敗 (lld の COFF の地図ではアーカイブのメンバーは、アーカイブの名前なしにメンバーの名前だけで出る。例 `lib64_libmingwex_a-mingw_cfguard_support.o:(.text)`。ふつうのオブジェクトはパスで出る)。`libmingwex.a` のメンバーが 1 つもない地図も失敗にする (何も見えないため)。`ok` の行は、`lib64_libmingwex_a-*.o` のメンバーの数 (重複なし) を書き、どれも一覧にないことを言う。一覧はリポジトリから、ルートからの相対パスで読む (macOS の検査の一覧と同じ。空行と `#` の行は無視)。地図は大きいので 1 行ずつ読む。**cargo のメッセージ (`maps/{cirka,achc}.cargo.json`):** `cargo rustc -p cirka` は `cirka` だけについて機能を解決するが、ステージ `compilers` は `-p cirka -p achc` を一緒に作る。共有する依存に 2 つが別の機能を立てると、cargo は `maps` でその依存を作り直し、地図は配る `cirka.exe` のリンクの地図ではなくなる。そこで、`cargo rustc` の 2 行はどちらも `--message-format=json-render-diagnostics` を付け、標準出力 (cargo の JSON のメッセージ。診断は標準エラーに残る) を `/maps/cirka.cargo.json`・`/maps/achc.cargo.json` に **リダイレクト** で書く (パイプにしない。この `RUN` のシェルは `/bin/sh` で `pipefail` がなく、`set -eux` が `cargo` の失敗で止まるようにする)。検査は、名前ごとに、地図の検査に加えて次を見る: ファイルがない・空・空でない行が JSON のオブジェクトでないなら失敗。`reason` が `compiler-artifact` のメッセージ (cargo はユニットごとに 1 つ、`fresh` が true か false かで書く) がなければ失敗。`fresh` が false のメッセージが実行ファイル自身 (`target.name` が名前で `target.kind` に `bin`) 以外なら失敗し、最初の数個を `target.name` と `package_id` で名指す。実行ファイルのメッセージがない、または `fresh` が true なら失敗 (リンクし直されておらず、地図はこの実行のものではない)。`ok` の行は、実行ファイルだけが作り直されたことと、ほかのユニットで fresh だったものの数を書く (例 `cargo rebuilt only the binary cirka, 312 other units fresh`)。1 行ずつ `json` で読み、ほかの上限は置かない。 **`achc` のビルドスクリプト:** この検査の最初の CI (53032913470) は、`achc` のライブラリが作り直されたことを見つけた。`crates/achc/build.rs` が `../../.git/HEAD`・`../../.git/refs` を見張っていたが、イメージの木には `.git` がない (`.dockerignore`)。見張るパスがないと cargo はスクリプトを毎回流し直し、その `rustc-env` を受けるパッケージのライブラリも作り直す (worktree でも `.git` はファイルなので同じだった)。今のスクリプトは、git が動くときだけ git が示すパス (`git rev-parse --git-path HEAD`・`--git-path refs`。worktree では自分の HEAD と共有の refs) を見張り、動かなければ何も見張らない (`ACHC_COMMIT` は `unknown`。Docker の中の版の文字列は BUG-0351)。検査は緩めていない。`maps/` はディレクトリごと成果物・出力ディレクトリ・アップロードに入るので、運ぶ側は変えていない。
- **クロスビルドの `achc` の `--version` (BUG-0351):** `achc --version` は `aCHC <コミット>` を出す (aCHC には版を付けない: ADR-024)。Docker のビルドは `.dockerignore` が `.git/` を除くので、`crates/achc/build.rs` の `git rev-parse` は失敗し、以前は `aCHC unknown` を出した (D2 の単位 5 の Windows 11 での起動で見つかった)。**ビルドがコミットを渡す:** `build.rs` は環境変数 `CIRKA_COMMIT` を先に読み (空なら未設定として扱う。`cargo:rerun-if-env-changed=CIRKA_COMMIT`)、なければ git、なければ `unknown` とする。`scripts/build-cross.sh` が `git rev-parse --short HEAD` を `--build-arg CIRKA_COMMIT=` で全ての系に渡し (git が失敗すれば空で渡す。ビルドは止めない)、`docker/Dockerfile.{windows,windows-mingw,macos}` の `achc` を作るステージが `ARG CIRKA_COMMIT=` を受ける。`ARG` は **その cargo のビルドの `RUN` の直前** に置く (値が変わると、そのステージの後ろの `RUN` のキャッシュが外れる。コミットはビルドごとに変わるので、道具・ダウンロードの層は見ない)。`windows-mingw` のステージ `maps` も同じ `ARG` を受ける: 値が違えば `build.rs` が走り直し、`achc` のライブラリが作り直される (上のメッセージの検査が落ちる)。CI のコミットは、キューが作った枝のコミットと同じ木の別のハッシュである。それでよい: 検査は、同じビルドの `commit.txt` と比べる。**検査:** `build-cross.sh` は渡したコミットを `DIR/commit.txt` に書き、`check-cross-artifacts.py` が (`windows`・`windows-mingw`・`macos` の両方の形で) `achc` のバイト列にそのコミットが入っていることを見る (`ok` の行は `commit.txt: achc.exe holds the commit <コミット>`)。`commit.txt` がない、または空なら失敗にする。`commit.txt` はワークフローのアップロード (出力ディレクトリ全体) に入る。`achc` はアーカイブに入らない (§8.3) ので、配布のワークフロー (FEAT-0347) の版の確認 (§10) は `cirka --version` だけを見る。
- 以前の「リンクの結果の `cirka.exe` の再配布が許されるか」の不明は、**これで消える** (Microsoft のファイルを使わないため)。

### 4.5 mingw-w64 の部品とライセンス (ファイルごと)

D2 の単位 4 の結果 (2026-12-31)。**何も実行していない**: 固定した llvm-mingw 20261215 の配布物・固定した mingw-w64 のソース (コミット `6bbf64ca…`、llvm-mingw の `build-mingw-w64.sh` の `MINGW_W64_VERSION`)・最初の試しの成果物 (CI 52939103214 の `facts/ii/`) を、メモリの中で読んだだけである (入力の SHA-256 と数え方は FEAT-0351 のメモ)。**2026-12-31 に、レビューが下の 4 つの問いを決め (「レビューの決定」。技術的な判断で、法的な助言ではない)、単位 4b が配置を決定に合わせた。** 表と数は調べのときのもの (元の `libmingwex.a` と 14 ファイル) で、配るものは決定 1 で `libmingwex.a` の 10 メンバーが減る。

- **方針 (単位 4 の前から決めてあったこと):** ファイルごとに調べる。入れる各 `.a` を `ar` でメンバーに分け、各メンバーの元のソースの著作権表示を、固定したリリースの mingw-w64 のソースで読み、`share/licenses/mingw-w64/` に必要な表示と条件を置く。見るもの: (1) §3 の Cephes の FIXME の部分が `libmingwex.a` のメンバーに入るか、(2) Wine 由来 (LGPL 2.1 以降) のものが入るか (IDL・GUID の `libuuid` など)、(3) import ライブラリの元の `.def` のライセンス。ヘッダは入れない。
- **Cephes や LGPL のメンバーが入ると分かったとき:** そのメンバーを含む `.a` は入れず、(a) 該当の関数を compiler-builtins か UCRT のものに替えられるか調べる、(b) 替えられなければ、その部品を配布から外し、利用者が自分で mingw-w64 を用意する (`CIRKA_WINDOWS_SDK_DIR` と同じ扱い) とする。LGPL の部分を入れる場合は、LGPL の条件 (ライセンスの写し・ソースの入手先・差し替えの余地) を満たす案を別に書く。Cephes は決定 1 で (a') になった (下)。
- **入れるファイル (14 個、元の大きさで 4,291,537 バイト)。** 最初の試しのリンク行 (`clang -###` の `ld.lld` の行) が開く入力と、`-l` が選ぶファイルから決めた。以前の候補の一覧 (この節の旧版) は照合だけに使った。sysroot の `lib/` (配置では `lib/cirka/sysroot/x86_64-w64-mingw32/lib/`) の 13 個と、clang のリソースディレクトリの 1 個:

  | ファイル | バイト | 入れる理由 |
  |----------|--------|------------|
  | `crt2.o` | 19,073 | lld の最初の入力 (起動のコード)。 |
  | `crtbegin.o`・`crtend.o` | 628・628 | 2 番目と最後の入力。 |
  | `libmingw32.a` | 128,694 | clang が暗黙に渡す `-lmingw32` (起動・TLS・疑似再配置)。 |
  | `libmingwex.a` | 1,865,228 (元の大きさ。配るものは Cephes の 10 メンバーを抜く。決定 1) | ドライバの `-lmingwex` (BUG-0028 の順序で `-lucrt` と並べる)。 |
  | `libucrt.a` | 833,218 | ドライバの `-lucrt` (UCRT の import と、静的に入る補助の関数)。 |
  | `libmoldname.a` | 926 | clang が暗黙に渡す `-lmoldname` (メンバーは 1 つ)。 |
  | `libkernel32.a`・`libbcrypt.a` | 577,358・16,244 | ドライバの `WINDOWS_SYSTEM_LIBS` (`-lkernel32 -lbcrypt`。`native.rs`)。 |
  | `libadvapi32.a`・`libshell32.a`・`libuser32.a` | 200,914・92,214・207,984 | clang が暗黙に渡す `-ladvapi32 -lshell32 -luser32`。試しの 60 件はどれも使わない (import 表に出ない) が、ファイルがないと lld が `unable to find library` で失敗する。 |
  | `libunwind.a` | 91,768 | clang が `-unwindlib=libunwind` で渡す `-lunwind`。下の項。 |
  | `libclang_rt.builtins-x86_64.a` | 256,660 | リンク行が絶対パスで渡す (`___chkstk_ms`)。sysroot ではなく clang のリソースディレクトリ (`lib/clang/23/lib/windows/`。配置では `libexec/llvm/lib/clang/23/lib/windows/`、§8.1)。 |

- **`-lunwind` の解決。** `-Bdynamic` のとき lld は、各 `-L` の中で `lib<name>.dll.a`、なければ `lib<name>.a` の順に探す (単位 4 の指示の読み。lld のソースはこの調べの入力になく、確かめていない)。sysroot の `lib/` には `libunwind.dll.a` (8,588 B。`libunwind.dll` の import ライブラリ、35 記号) と `libunwind.a` (91,768 B。9 メンバー) の両方があり、両方入れると `-lunwind` は `libunwind.dll.a` を選ぶ (最初の試しの `cirka.exe` が `libunwind.dll` を import したのはこれ)。**`libunwind.a` だけを入れ、`libunwind.dll.a` は入れない。** すると `-lunwind` は静的な `libunwind.a` に解決され、`libunwind.dll` の同梱とそのライセンスの文は要らない。利用者のプログラムは `_Unwind_*` を参照せず (試しの 60 件で `libunwind.dll` は出なかった)、ファイルが要るのは、ないと `-lunwind` が見つからずリンクが失敗するからである。
- **入れないもの:** `include/` (ヘッダ)、ほかの import ライブラリ (以前の候補にあった `libws2_32.a` を含む。リンク行にも、ドライバが渡す引数にもない)、`libc++`・`libc++abi`・`libwinpthread`・`libunwind.dll.a`、`bin/` の DLL、`libmsvcrt.a`・`libucrtbase.a` などリンク行が名指さない `.a`。**配置の sysroot (`lib/cirka/sysroot/x86_64-w64-mingw32/`) は、上の 13 個 (`lib/` の中) だけ**で、`scripts/build-mingw-layout.sh` が過不足を検査する (`include/`・`bin/`・`share/`・`libunwind.dll.a` があれば失敗する。単位 4b。レビューの条件)。builtins の 1 個は clang のリソースディレクトリに置く (§8.1)。
- **標準ライブラリの FFI (`native.rs` の `windows_ffi_args`・`WINDOWS_*`、`lib/cirkalang/` の `extern "C" link`):** ドライバは `-lkernel32 -lbcrypt` (上の表にある) と、利用者のプログラムが `link` に書いた名前を `-l<name>` で渡す (`windows_ffi_args` は `-lm`・`-lpthread`・`-ldl`・`-lc` だけを除く)。標準ライブラリの `link` は、`m` (`Std.Math`。除かれる)、`ssl`・`crypto` (`Std.Net.Tls`)、`SDL3` (`Gui.Sdl.Sys`)、`openblas`・`lapacke` (`Linalg`)、`vulkan` (`Vulkan.Sys`) で、どれも mingw-w64 の import ライブラリではない (利用者が用意する第三者のライブラリ)。Winsock は未対応 (`cirka-runtime/src/sys/windows.rs`、FEAT-1043) なので `ws2_32` は要らない。**よって、FFI のために足すファイルはない。** (`Std.*` に `link` 句のない `extern "C"` があり、その関数が上の 14 個のどれにもなければ、リンクが失敗する。ここでは全部をリンクして確かめてはいない。)

**メンバーとクラスの数** (14 ファイルの 7,423 メンバー。短い import オブジェクト = 先頭が `00 00 FF FF` のもの、がそのうち 6,310。`.def` から作られる): 各 `.a` を `ar` として読み (GNU の長い名前・`/` と `//` の表)、COFF の `.file` の記録とメンバーの名前から、`mingw-w64-crt/Makefile.am` の `lib64_<lib>_a_SOURCES` に展開して元のソースを引いた (引けなかったメンバーは 0)。ソースの先頭のコメントを次のように分けた:

| ファイル | メンバー | import | public-domain | mingw-w64 (ZPL 2.1) | BSD・ISC・gdtoa・Marshall | LLVM | **Cephes** | LGPL | **不明** (ソースに表示なし) | **不明** (`.def` に表示なし) |
|----------|---------:|-------:|-------:|-------:|-------:|-------:|-------:|-------:|-------:|-------:|
| `crt2.o`・`crtbegin.o`・`crtend.o` | 3 | 0 | 3 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `libmingw32.a` | 32 | 0 | 31 | 0 | 0 | 0 | 0 | 0 | 1 | 0 |
| `libmingwex.a` | 318 | 0 | 164 | 73 | 41 | 0 | **10** | 0 | 30 | 0 |
| `libmoldname.a` | 1 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 1 | 0 |
| `libucrt.a` | 2,795 | 2,331 | 70 | 0 | 0 | 0 | 0 | 0 | 1 | 2,724 |
| `libunwind.a` | 9 | 0 | 0 | 0 | 0 | 9 | 0 | 0 | 0 | 0 |
| `libkernel32.a` | 1,767 | 1,669 | 34 | 0 | 0 | 0 | 0 | 0 | 61 | 1,672 |
| `libbcrypt.a` | 67 | 64 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 67 |
| `libadvapi32.a` | 882 | 879 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 882 |
| `libshell32.a` | 390 | 386 | 0 | 0 | 0 | 0 | 0 | 0 | 1 | 389 |
| `libuser32.a` | 984 | 981 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 984 |
| `libclang_rt.builtins-x86_64.a` | 175 | 0 | 0 | 0 | 0 | 175 | 0 | 0 | 0 | 0 |
| 計 | 7,423 | 6,310 | 302 | 73 | 41 | 184 | **10** | **0** | **95** | **6,718** |

- 「BSD・ISC・gdtoa・Marshall」の 41 は `libmingwex.a` の次のもの: gdtoa (Lucent・David M. Gay) 21、Keith Marshall の `printf` 族 18 (`pformat` と `wpformat` は gdtoa の条件も引く。「制限なしの自由なソフト」。うち 9 は `mingw_fwprintf`・`mingw_wprintf`・`mingw_vfwprintf`・`mingw_vwprintf`・`mingw_swprintf`・`mingw_snwprintf`・`mingw_vswprintf`・`mingw_vsnwprintf`・`mingw_wpformat` の幅広文字の包みで、自分の先頭は public-domain だが `#include "mingw_fprintf.c"` などで Marshall のソースを取り込むので、コンパイルされたコードは Marshall のものである)、getopt (ISC + NetBSD の BSD) 1、`strtok_r` (Softweyr LLC + カリフォルニア大学の BSD 3 条項) 1。「mingw-w64 (ZPL 2.1)」の 73 のうち 7 (`fpclassifyl`・`hypotf`・`signbitl`・`ftw*` の 4) は自分の文を持たず、`DISCLAIMER` (ZPL 2.1 の文) を名指す。LLVM は `libunwind.a` と builtins で、元のソースはこの調べの入力にない (配布物の `LICENSE.TXT` = Apache-2.0 + LLVM の例外と、古い UIUC/NCSA の文。§8.4 の LLVM の文)。
- 「不明 (`.def` に表示なし)」は、import ライブラリのメンバー (短い import オブジェクト 6,310 と、`.idata` の 3 つ組・`==` の別名のメンバー) で、元の `.def` が 20 個 (`kernel32.def.in`・`bcrypt.def`・`advapi32.def.in`・`shell32.def`・`user32.def.in` と `api-ms-win-crt-*` の 15 個。`lib-common/`) 。**どの `.def` にも著作権の表示も条件もない** (輸出する名前の一覧と `LIBRARY`)。import の全記号は `.def` の行と一致した (不一致 0)。`.def` は入れない。Wine 由来 (LGPL) の記述は、この 20 個にも入れる全ソースにもない。
- 「不明 (ソースに表示なし)」の 95 は、表示のない小さなソース: `libmingw32.a` の `cinitexe.c`、`libmingwex.a` の `misc/` の 13 (`feenableexcept`・`fedisableexcept`・`fegetexcept`・`mempcpy`・`wmempcpy`・`mingw_mbwc_convert`・`mingw_usleep`・`mingw_wcstod`・`mingw_wcstof`・`mkstemp`・`mkdtemp`・`strsafe` など) と `stdio/` の `asprintf` 族・`mingw_*scanf` 族・`truncate*`・`mingw_ftruncate64` (計 30)、`libmoldname.a` の `_libm_dummy` (`Makefile.am` が 1 行を書いて作る)、`libucrt.a` の `_huge.c`、`libkernel32.a` の `intrincs/*.c` 61 (`#include <intrin.h>` の 3〜4 行)、`libshell32.a` の `libsrc/shell32.c`。木のルートの `COPYING` は「`Public Domain`・BSD・LGPL と目立つ表示のある部分を除き、ZPL 2.1」と書くので、表示のないものはこれに入る読みがあるが、**ファイルが自分でそう書いてはいない**。**決定 2 で、ZPL 2.1 と読むことにした** (下)。
- **分類の規則 (査読 1 で直した)。** メンバーのクラスは、そのソース自身の先頭と、そのソースが引用符で `#include` する `.c` (などのソース) の先頭を、木の中で再帰して合わせたもの。ヘッダ (`.h`) は、自分の表示を持つコードを運ぶ場合だけ数える (`cephes_mconf.h` は今までどおり)。ZPL 2.1 の表示を持つが、宣言とマクロだけ (関数の本体 0) のヘッダは数えなかった: `mingw_sformat.h`・`mingw_swformat.h` (`mingw_vfscanf`・`mingw_vsscanf`・`mingw_vfwscanf`・`mingw_vswscanf` が含む。この 4 つは各 12 行の包みで、自身に表示がなく不明のまま。実装の `__mingw_sformat`・`__mingw_swformat` は、ZPL の `mingw_sformat.c`・`mingw_swformat.c` のメンバーにある)、`complex_internal.h` (`hypotf` が含む)、`math/DFP/dfp_internal.h` (`mingw_pformat` が含む)。これで変わったメンバーは 11 だけ: `mingw_fwprintf`・`mingw_wprintf`・`mingw_vfwprintf`・`mingw_vwprintf`・`mingw_swprintf`・`mingw_snwprintf`・`mingw_vswprintf`・`mingw_vsnwprintf` は public-domain → Marshall、`mingw_wpformat` は public-domain → Marshall + gdtoa、`wdirent` (`dirent.c` を取り込む) と `__mingw_fix_wstat_fallback_fd` (`__mingw_fix_stat_fallback_fd.c` を取り込む) は 不明 → public-domain。ほかの取り込み (`ftw32`・`ftw64` など → `ftw.c`、`udllargc`・`udll_argv`・`ucrtexewin`・`mingw_dll_ctors_dtors`) は、クラスが変わらなかった。
- **先頭が public-domain でも、由来を書くソース。** `delayimp` (「Microsoft の `delayhlp.cpp` から派生した。それは自由に変更・派生してよい」)、`tlsthrd` (Kai Tietz が書き、「Mumit Khan が作った版にもとづく」)、NetBSD 由来の `tdelete`・`tfind`・`tsearch`・`twalk` (`$NetBSD$` の行つき。「SVID を読んで書き、コードは読んでいない。Totally public domain」)、`dirent` (Matt J. Weinstein の `DIRLIB.C` から派生し、「1989-01-01 に public domain にした」という注記を引き、Jeremy Bettis・Colin Peters が改めた)、`math/x86` の `asinl`・`logbl`・`copysignl` (J.T. Conklin (NetBSD) が書き、「Public domain」。long double への変更は Danny Smith または Ulrich Drepper)。どれもソースの先頭は public-domain で、分類はそのとおりにした。元の作者の文が足りるかは、査読者が決める。
- **探した範囲。** Cephes と LGPL の印の探索は `mingw-w64-crt` の中だけ。オブジェクトが `mingw-w64-headers` から取り込むもの (ヘッダには Wine 由来の LGPL のものがある) は、単位 4 では調べず、単位 4b の条件 イで調べた (下)。

**問題のメンバー (Cephes・LGPL・不明)。**

- **LGPL・Wine 由来: 7,423 メンバーに 0。** 読んだ `mingw-w64-crt/` の `.c`・`.S`・`.h`・`.def`・`.in`・`.inc` の 4,218 ファイルのうち、`Wine`・`Lesser General Public`・`LGPL` に当たるのは `libsrc/dloadhelper.c` (`libdloadhelper.a`。入れない) だけである。ヘッダと IDL (Wine 由来) は入れない。
- **Cephes: `libmingwex.a` に 10 メンバー。** どれも先頭に「著作権なし・Public Domain」の文を持つが、中身は Cephes (Moshier): `cbrtl`・`coshl`・`erfl` (`erfcl` も)・`hypotl`・`lgamma`・`lgammaf`・`lgammal`・`sinhl`・`tanhl`・`tgammal` (`math/*.c`。`cephes_mconf.h` を取り込み、これは `Copyright 1984, 1987, 1988, 1992 by Stephen L. Moshier` を持つ。`erfl.c` は `Copyright 1984, 1995 by Stephen L. Moshier`、`hypotl.c` は Cephes の `cabsl` の通知を引く)。mingw-w64 自身が `COPYING.MinGW-w64-runtime.txt` に「FIXME: Cephes math lib … 条件は曖昧で、許可を得るのがよい」と書いており、**条件は確認されていない**。Cephes の表示を持つ `cbrt.c`・`cbrtf.c`・`tgamma.c`・`tgammaf.c` は、`Makefile.am` の msvcrt 用の一覧 (`src_msvcrt_common`) にだけあり、入れる `.a` にはない。**決定 1: この 10 メンバーは配る `libmingwex.a` から抜く** (下)。
  - **リンクされるか。** 最初の試しの 6 つのリンクの地図 (`v001_fib`・`v005_threads`・`v006_libm_link`、release と debug) で、地図に出るアーカイブのメンバーは 6 つとも同じ 28 個 (`crt2.o`・`crtbegin.o`・`crtend.o`、`libmingw32.a` 12、`libmingwex.a` 5、`libucrt.a` 7、builtins の `chkstk.S.obj`) で、**Cephes のメンバーは 0**。不明 (表示なし) は 1 (`libmingw32.a` の `cinitexe`。起動の表。6 つとも)。`.def` 由来のメンバーは地図に出ないが、60 件すべての import 表が `KERNEL32.dll` と `api-ms-win-crt-*` を持つので、`libkernel32.a`・`libucrt.a` の import は全部で使われ、`libbcrypt.a`・`libadvapi32.a`・`libshell32.a`・`libuser32.a` は 60 件のどれでも使われない。
  - **原理的に届くか。** Cephes の 10 メンバーが定義する 15 の記号 (`cbrtl`・`coshl`・`erfl`・`erfcl`・`hypotl`・`lgamma`・`__lgamma_r`・`lgammaf`・`__lgammaf_r`・`lgammal`・`__lgammal_r`・`sinhl`・`tanhl`・`tgammal`・`__tgammal_r`) と、表示のないソースのメンバーが定義する記号を合わせた 237 の記号のどれも、(1) ランタイムの `.a` が参照する未定義の記号 (`rt-*.undefined.txt`)、(2) 生成コードの未定義の記号 (測れたのは `v001_adt` だけ)、(3) `lib/cirkalang/` の `extern "C"` の関数名 (`Std.Math` は倍精度の `sin`〜`fmax`・`hypot`・`cbrt` で、`lgamma`・`erf`・`*l` を持たない) に現れない。コード生成が出す LLVM の組み込み関数 (`sqrt`・`floor`・`ceil`・`trunc`・`fabs`・`memmove` など) の名前も、237 の記号にない。**よって試しの 60 件に届く道は見つからず、届くのは利用者の FFI が `lgamma`・`erfl` などを名指したときだけ** (リンク行は `-lmingwex` を `-lucrt` より前に置くので、`lgamma`・`lgammaf` を参照すると、UCRT の `api-ms-win-crt-math` の `.def` にも行がある (`DATA` つき) のに、`libmingwex.a` の Cephes のものが先に選ばれる)。ただし、この確認は記号の突き合わせで、60 件全部のリンクの地図ではない。
- **表示のないもの: 上の 95 + 20 個の `.def`** (どのファイルがどれを持つかは上の表)。**決定 2 で ZPL 2.1 と読む** (下)。ファイル全体の状態 (決定のあと): `crt2.o`・`crtbegin.o`・`crtend.o` は public-domain (確定)。`libmingwex.a` は、Cephes の 10 を抜いたので、public-domain・ZPL 2.1・BSD 系 (`strtok_r`・getopt・gdtoa・Marshall)・表示のない 30 (ZPL 2.1 と読む)。`libmingw32.a`・`libmoldname.a`・`libucrt.a`・`libkernel32.a`・`libshell32.a` は表示のないソースを含み、`libbcrypt.a`・`libadvapi32.a`・`libuser32.a` は `.def` に表示がない (`libucrt.a`・`libkernel32.a`・`libshell32.a` は `.def` もそう): どれも ZPL 2.1 と読む。`libunwind.a`・builtins は LLVM (決定 4。メンバーごとの SPDX の行の確認は公開前)。

**入れる表示の文。** (査読 1 の再分類で、足りない文は増えなかった。下を見よ。) `dist/licenses/mingw-w64/` に、固定したソースの木のルートの文を 1 バイトも変えずに写した: `COPYING.MinGW-w64-runtime.txt` (木の `COPYING.MinGW-w64-runtime/`。`share/licenses/mingw-w64/` に置く文。木の `COPYING.MinGW-w64.txt` が「バイナリのためには、これを写せ」と書く)、`DISCLAIMER` (ZPL 2.1 の文。上の 7 メンバーが名指す)、`DISCLAIMER.PD` (public-domain のメンバーが名指す)。llvm-mingw の sysroot の `share/mingw32/COPYING.MinGW-w64-runtime.txt` は、この木のものと SHA-256 が同じである (`1db8da07…`)。`COPYING.MinGW-w64-runtime.txt` が **載せていない**条件: `libmingwex.a` の `strtok_r` (Softweyr LLC (1998) とカリフォルニア大学 (1988, 1993) の BSD 3 条項。文は `stdio/strtok_r.c` の先頭にだけある)。getopt (Todd C. Miller の ISC と NetBSD の BSD)・gdtoa (Lucent・David M. Gay。`pformat`・`wpformat` が引く Lucent の文 (1997・1999・2001) も同じ条件) は、この文書の中にある (`gdtoa` の節)。**Keith Marshall の `printf` 族 18 の文は、この文書にも木の通知のファイル (`COPYING*`・`DISCLAIMER*`) のどれにもなく、各ソースの先頭にだけある** (「制限なしの自由なソフト・保証なし・作者は責任を負わない」。著作権表示を載せる義務を書かない)。この 2 つの文は決定 3 で足した (下)。

**レビューの決定 (2026-12-31。技術的な判断で、法的な助言ではない。単位 4b が実装した)。**

1. **`libmingwex.a` の Cephes の 10 メンバー: (a') 抜く。** 10 メンバー (`dist/mingw-w64-removed-members.txt` が名前の一覧。`lib64_libmingwex_a-<名前>.o` の `cbrtl`・`coshl`・`erfl`・`hypotl`・`lgamma`・`lgammaf`・`lgammal`・`sinhl`・`tanhl`・`tgammal`) を llvm-mingw の `llvm-ar d` で抜き、ほかのメンバーは変えない。`scripts/build-mingw-layout.sh` は、抜けたメンバーがちょうどこの 10 であること、残るメンバーが元とバイト単位で同じであること (メンバーの名前が一意であることを先に確かめる)、残るメンバーのうち抜いたメンバーが定義する記号を参照するものが、次の 7 とちょうど一致すること、残るメンバーがその記号を定義しないことを、llvm-mingw の `llvm-ar`・`llvm-nm` で確かめ、違えば失敗する。**「何も失わない」ではない:** 残る `cabsl`・`ccosl`・`clogl`・`clog10l`・`csinl`・`csqrtl`・`ctanl` (long double の複素数関数) が、抜いた `hypotl`・`coshl`・`sinhl` を参照する。したがって、利用者の FFI の C のライブラリがこの 7 つの関数か、抜いた `*l` の関数を使うと、リンクできない。残る double・float の関数はどれも抜いた記号を参照しない。**`lgamma`・`lgammaf` も、ふつうの呼び出しでは失ったものとして扱う** (単位 4b の査読で確かめた): 配る `libucrt.a` の `lgamma`・`lgammaf` は DATA の import で、`__imp_lgamma`・`__imp_lgammaf` だけがあり、呼び出しのサンク (`lgamma` という記号) がない (固定した `libucrt.a` を読んだ。同じ DLL の `cosh`・`hypot`・`sinh`・`tgamma` は CODE)。mingw-w64 の `mingw-w64-crt/lib-common/ucrtbase-common.def.in` の 2440〜2443 行目が、「UCRT の lgamma は `signgam` を設定しないので、libmingwex の版を優先する」として DATA にしている。抜いたあと、`__declspec(dllimport)` のない呼び出しは、lld の自動 import (呼び出しの 32 ビットの実行時の疑似再配置) でしか解決しない。起動のコード (`mingw-w64-crt/crt/pseudo-reloc.c` の 520 行目) は、値が 32 ビットに入らないとき (DLL が 2 GB より遠いとき) `out of range` を報告して止める。`dllimport` を付けた宣言なら `__imp_` を直接使うので、この道を通らない。**リンクはこれを利用者に隠さない (BUG-0352、ADR-429)。** lld は、この参照を「狭すぎて、メモリの配置によっては実行時に失敗しうる」と警告する (`llvmorg-23.1.8` の `lld/COFF/Chunks.cpp` の 699〜702 行)。以前のドライバは、成功したリンクの標準エラーを捨てていたので、この警告も見えなかった。今は次の 2 つ。**(A)** Windows のリンクの clang の実行 (mingw の形の 3 回、msvc の形の 1 回) が成功して標準エラーが空でないとき、その 1 行ごとに **警告の診断** を出す (`the Windows link (mingw form, run 3 of 3, linking) said: <行>`。ソースの範囲なし。終了コードは変えない。`--error-format=json` でも同じ)。失敗した実行は今までどおり誤り。Linux と macOS のリンクは変えない (この 2 つも成功したリンクの警告を捨てる。別の直しの候補)。**(B)** mingw の形は `-Wl,--disable-runtime-pseudo-reloc` を FFI の引数の前に置く (§4.3)。疑似再配置が要るリンクは lld が誤りにする (`automatic dllimport of <記号> in <ファイル> requires pseudo relocations`。`lld/COFF/Writer.cpp` の 2434〜2441 行)。ドライバはそのとき助けの 1 行を足す。安全な 64 ビットの疑似再配置も断られるので、参照が安全と分かっている利用者は、FFI の引数に `-Wl,--enable-runtime-pseudo-reloc` を書ける (後にあるので勝つ。§4.3)。このとき (A) が lld の警告を見せる。CI の `windows-mingw` は、`lgamma` を `dllimport` なしで呼ぶ C のファイル (`tests/cirkalang/windows-link/`) で、(B) の誤りと、許したときの (A) の警告を確かめる (`scripts/check-mingw-pseudo-reloc.sh`)。以上は、CI の結果が出るまで、ソースを読んだだけで、試していない。ほかはどれもソースを読んだだけで、試していない。CirkaLang の標準ライブラリ・ランタイムは、抜いた記号をどれも呼ばない (上の「原理的に届くか」)。このことは、アーカイブに付ける変更の通知 (`dist/licenses/mingw-w64/CHANGE-NOTICE-libmingwex.a.txt`。ZPL 2.1 が、変えたファイルに変更と日付の通知を付けるよう求める) にも書く。7 のメンバーの集合はスクリプトの `EXPECTED_REFERRERS` にあり、llvm-mingw の固定を変えたときは調べ直す。
   *手元で調べ直した値 (単位 4b、固定した llvm-mingw 20261215 の `libmingwex.a` をメモリで読んだ):* 318 メンバー (名前は一意)。10 メンバーが定義する記号は `cbrtl`・`coshl`・`erfl`・`erfcl`・`hypotl`・`lgamma`・`__lgamma_r`・`lgammaf`・`__lgammaf_r`・`lgammal`・`__lgammal_r`・`sinhl`・`tanhl`・`tgammal`・`__tgammal_r` (と、3 つの `lgamma*` が持つ `.refptr.signgam`。メンバー自身のスタブで、ほかが使う記号ではない)。これを未定義の記号に持つほかのメンバーは、上の 7 だけ (`cabsl`・`clogl`・`clog10l`・`csqrtl` は `hypotl`、`ccosl`・`csinl`・`ctanl` は `coshl` と `sinhl`)。残るメンバーでこれらの記号を定義するものはない。レビューの記録と一致した。
2. **表示のないメンバー (95) と 20 個の `.def`: ZPL 2.1 と読む。** 主な根拠は、ソースの木のルートの `COPYING` (「`Public Domain`・BSD・LGPL と目立つ表示のある部分を除き、ZPL 2.1」)。副次の根拠は、`COPYING.MinGW-w64-runtime.txt` の「Overall copyright notice」の節 (mingw-w64 プロジェクトの著作権表示と ZPL 2.1 の条件。バイナリのためにこの文書を写すよう木が書く)。数は上のとおり変えない。
3. **`strtok_r` の BSD 3 条項の文 (必須) と Keith Marshall の文を足す。** `dist/licenses/mingw-w64/` に、固定した mingw-w64 の木 (`mingw-w64-6bbf64ca…`) の次のソースの先頭のコメントを、1 バイトも変えずに写した (`head -n`): `mingw-w64-crt/stdio/strtok_r.c` の 1〜33 行目 (Softweyr LLC と カリフォルニア大学の BSD 3 条項) を `head-of-stdio-strtok_r.c.txt` に、`mingw-w64-crt/stdio/mingw_pformat.c` の 1〜52 行目 (Keith Marshall の「制限なしの自由なソフト・保証なし・責任を負わない」の文と、David M. Gay の Lucent の文) を `head-of-stdio-mingw_pformat.c.txt` に。Marshall の文は `mingw_fprintf.c` など 9 つのソース (`fprintf`・`pformat`・`printf`・`snprintf`・`sprintf`・`vfprintf`・`vprintf`・`vsnprintf`・`vsprintf`) の先頭にある同じ文で (段落が一致することを確かめた)、ほかの 9 つ (幅広文字の 8 つの包みと `mingw_wpformat`) は `#include` でこれらを取り込む。
4. **LLVM の文を足す。** `dist/licenses/llvm-project/libunwind/LICENSE.TXT` と `dist/licenses/llvm-project/compiler-rt/LICENSE.TXT` を、llvm-project のタグ `llvmorg-23.1.8` (llvm-mingw 20261215 の `build-llvm.sh` の `LLVM_VERSION`) から、調整役が取ったものを 1 バイトも変えずに写した (SHA-256: `libunwind` は `b5efebcaca80879234098e52d1725e6d9eb8fb96a19fce625d39184b705f7b6d`、`compiler-rt` は `1a8f1058753f1ba890de984e48f0242a3a5c29a6a8f2ed9fd813f36985387e8d`)。同じタグの `llvm/LICENSE.TXT` は llvm-mingw の root の `LICENSE.TXT` とバイト単位で同じだった。**公開の前に** (FEAT-0347)、配る `libunwind.a`・`libclang_rt.builtins-x86_64.a` の各メンバーの元のソースの SPDX の行を、固定した llvm-project (`llvmorg-23.1.8`) で確かめる。
5. **(条件) sysroot は 13 ファイルだけ。** 上の「入れないもの」のとおり、スクリプトが過不足を検査し、`libunwind.dll.a` がないことを確かめる。

文を `share/licenses/` に置くのは FEAT-0347 (§8.4)。配置の組み立てには足さない。

- **`cirka.exe`・`achc.exe` (gnullvm。単位 3) の追従。** 同じ `.a` のメンバーを静的に取り込む。**単位 4 の時点では地図がなく、どのメンバーが入るかは言えなかった。** インストール済みの Rust のソース (rustc 1.99.1、`rust-src` は `library/` だけ。`compiler/rustc_target` の `windows_gnullvm` の定義は入っていない) から読めるのは次だけ: `library/unwind/src/lib.rs` が `crt-static` のとき `unwind` を静的に (§4.4)。`library/windows_link/src/lib.rs` が `raw-dylib` を使わないとき `kernel32` を、空の `extern` で `ntdll`・`userenv`・`ws2_32`・`dbghelp` を (`advapi32` は Windows 7 向けだけ) リンクする。`std` は `bcryptprimitives` と `api-ms-win-core-synch-l1-2-0` を `raw-dylib` で import する。`libc` の `msvcrt`・`libcmt` は msvc だけ。gnullvm の既定のリンク引数 (`-lmingw32` など) は `rustc_target` にあり、入っていない。clang がリンカなので、上の `-lmingw32 … -lkernel32` の暗黙の引数は同じに付く。**追従の単位 (単位 4b の部分 2):** `compilers` の後のステージ `maps` が `cirka`・`achc` を地図つきでリンクし直し (§4.4。配る 2 つは `compilers` のもの)、その地図を成果物に入れて、それで `libmingw32.a`・`libmingwex.a`・`libucrt.a`・`libunwind.a`・builtins のどのメンバーが `cirka.exe`・`achc.exe` に入るかを数える (結果は下の「条件 ア」)。**地図が示すべきこと:** (1) `libmingwex.a` のメンバーに Cephes (上の 10) があるか、(2) 表示なしのメンバー (95) が入るか、(3) `ntdll`・`userenv`・`ws2_32`・`dbghelp` の import ライブラリ (上の 14 個にない) が入るか、(4) `libunwind.a` が静的に入るか。(3) があれば、そのファイルは `cirka.exe` のためで、利用者のプログラム用の 14 個には足さない。 **Cephes が 0 であることの検査は §4.4。地図の (1)〜(4) の数えは下の「条件 ア」。**

- **`cirka.exe`・`achc.exe` の地図 (条件 ア。単位 4b。CI 53028208510 の成果物 `cross-windows-mingw` の `maps/`。試した木は `29b02fc6` と同じ):** 2 つの地図 (`cirka.map` 11,410,581 バイト・入力の行 34,677、`achc.map` 8,650,707 バイト・25,785) の `In` の列のアーカイブのメンバーを、単位 4 のメンバーの一覧と名前で突き合わせて数えた。2 つが取り込むメンバーは同じ 38 個: `crt2.o`・`crtbegin.o`・`crtend.o`、`libmingw32.a` 12、`libmingwex.a` 11、`libucrt.a` 7、`libunwind.a` 5。builtins (`libclang_rt.builtins-x86_64.a`) からは 0 で、`___chkstk_ms` は Rust の `compiler_builtins` から入る。試しのプログラムの 28 個 (上の「リンクされるか」) と比べると、builtins の `chkstk.S.obj` がなく、`libmingwex.a` の 6 (gdtoa の `dmisc`・`gdtoa`・`gmisc`・`misc` と、`mingw_fprintf`・`mingw_pformat`) と `libunwind.a` の 5 が多い。
  - (1) **Cephes: 0。** `libmingwex.a` の 11 は、上の 6 と public-domain の 5 (`CRT_fp10`・`__mingw_setusermatherr`・`guard_dispatch`・`loadcfg`・`mingw_cfguard_support`)。§4.4 の検査の `ok` の行も、2 つとも 11 メンバーでどれも抜く 10 ではないと言う。2 つは抜く前の `libmingwex.a` にリンクするが、Cephes のメンバーは取り込まない。
  - (2) **表示のないメンバー (95): 1 つ。** `libmingw32.a` の `cinitexe.o` (`crt/cinitexe.c`。試しのプログラムにも入る)。決定 2 の読みで ZPL 2.1。
  - (3) **import ライブラリ: 地図には出ない。** lld の地図はセクションのチャンクだけを書き (`lld/COFF/LLDMapFile.cpp` の 116〜118 行、`llvmorg-23.1.8`)、短い形の import のメンバーから lld が作る thunk と import の表はセクションのチャンクではない。2 つの地図の `In` の列に、`.idata` も DLL の名前も 0。PE の import 表 (§4.4 の検査の `ok` の行) では、2 つとも 15 の DLL を import し、`ntdll.dll` はあり (`libntdll.a` から来たか rustc の `raw-dylib` から来たかは、地図からは分からない)、`userenv.dll`・`ws2_32.dll`・`dbghelp.dll` はない。`cirka.exe`・`achc.exe` はイメージの中で llvm-mingw の sysroot でリンクするので、これらの import ライブラリは利用者のプログラム用の 14 個には足さない。
  - (4) **`libunwind.a` は静的に入る。** 5 メンバー (`libunwind.cpp.obj`・`Unwind-seh.cpp.obj`・`UnwindLevel1.c.obj`・`UnwindLevel1-gcc-ext.c.obj`・`UnwindRegistersSave.S.obj`)。import 表に libunwind の DLL はない。
  - **文:** 入るメンバーの種類 (public-domain・ZPL 2.1 の読み・gdtoa・Keith Marshall・LLVM) の文は、どれも上の `dist/licenses/` にある (gdtoa は `COPYING.MinGW-w64-runtime.txt` の gdtoa の節、Keith Marshall と gdtoa は `head-of-stdio-mingw_pformat.c.txt`、LLVM は `llvm-project/libunwind/LICENSE.TXT`)。足す文はない。
  - **数え方:** 調整役が、地図を 1 行ずつ読み (`In` の列が空でない行の、最後の `:(` の前の名前)、メンバーの一覧の名前 (アーカイブの名前なし) と突き合わせた。同じ数えを試しの地図 `v005_threads` にかけると、上の 28 個と同じになった。
- **ヘッダの LGPL の調べ (条件 イ。単位 4b。読んだだけで、ビルドも前処理もしていない):** 入れる mingw-w64 の 12 ファイルのコンパイル済みメンバー 521 (ほかの 408 は `.def` から作る import の記述子で、ヘッダに届かない) のソースから、`#include` を `#if` を無視してすべて辿った (過大評価)。探す場所は `mingw-w64-crt/include`・`mingw-w64-headers/crt`・`mingw-w64-headers/include`・`mingw-w64-headers/ddk/include`・`mingw-w64-crt/def-include` の順 (`*.h.in` は `.in` を外した名前)。届くファイルは 820 で、うちヘッダは 229。解決できなかった 12 の名前は、コンパイラ付属 (`emmintrin.h` など) と他の環境用 (`sys/cygwin.h` など)。
  - **届く 820 ファイルに、LGPL の文 (`Lesser General Public`・`Library General Public`・`LGPL`) を持つものは 0** (ヘッダと IDL の木全体では 304 ファイルが持つ)。`Wine` の語を持つのは 2 つだけ: `crt/corecrt_stdio_config.h` (39 行。Public Domain の表示に「Wine project の一部」とある。宣言 2 とマクロ 12) と `crt/_mingw.h.in` (Public Domain の表示。マクロの定義の行末の `/* Wine uses this variant */` が 4 行)。届くメンバーは 466 (前者は 138 で、後者の部分集合)。
  - この 2 つのヘッダが宣言する記号を定義するメンバーは 3 (`libmingw32.a` の `mingw_custom` の `__mingw_get_crt_info`、`libucrt.a` の `ucrt___local_stdio_printf_options` と `ucrt___local_stdio_scanf_options`。後の 2 つの `.data` の初期値 `0x24`・`0x02` はヘッダのマクロの値) で、本体はどれも Public Domain の表示の `.c` にある。**ヘッダから来る関数の本体・データ (インラインの本体・`DEFINE_GUID`・`INITGUID`) を持つメンバーは 0。**
  - LGPL の IDL (`msxml.idl`) から WIDL が作った `include/msxml.h` (自身に表示はない) には 76 メンバーが届く (`windows.h` → `ole2.h` → `objbase.h` → `urlmon.h` → `msxml.h`) が、このヘッダにしかない識別子 1,391 個のどれも、メンバーのバイト列 (DWARF を含む) に現れない。`INITGUID` を定義するソースは `libshell32.a` の `shell32.c` だけで、その 19 の GUID は `.c` 自身に書かれている。
  - 参考 (LGPL ではない): `crt/stdarg.h` は GCC の GPL 2 以降と「GCC でコンパイルしたとき」の例外の文を持ち、届く集合に入る。中身は型とマクロだけで、どれもコンパイラの組み込み (`__builtin_va_*`) に展開される (関数の本体・データの定義はない)。実際のビルドで clang 付属の `stdarg.h` が先に選ばれるかは調べていない。
  - 調べの担当とは別に、調整役が、届く 820 ファイルを固定の tar から読み直し、LGPL・`Wine` の印を持つのが上の 2 つだけであることを確かめた。

### 4.6 CI の xwin (別の単位)

今の CI の Windows のビルド (`docker/Dockerfile.windows`、cargo-xwin) も、同じ Visual Studio のビルドツールの条件の下で使っている (§3)。これは配布の設計とは別に、**D2 のあとの別の単位 (D6)** として、CI の Windows のビルドも mingw-w64 に切り替えられるかを調べる。D6 までは今の CI を変えない。公開物に CI で取った SDK のファイルが入らないことは、今までどおり §9.7 と §10.5 が確かめる。

### 4.7 Windows のアーカイブ

Windows のアーカイブは Windows 向けのビルドだけを約束する (§8.3)。mingw-w64 のライブラリ・`ld.lld` (windows-gnu のリンクは clang が `ld.lld` を MinGW モードで呼ぶ。`lld-link`・`ld64.lld` は要らない)・`clang` を持つ。Windows ホストでも既定は mingw の形で、Visual Studio は要らない (§4.2)。Microsoft の CRT と Windows SDK でリンクしたい利用者は、`CIRKA_WINDOWS_SDK_DIR` に xwin の配置 (`crt/lib/<arch>`・`sdk/lib/um/<arch>`・`sdk/lib/ucrt/<arch>`) を置くと msvc の形になる (07-backend.md §4.2)。開発用のプロンプトの `LIB` は読まず、Visual Studio を探す代わりの道 (フォールバック) もない (ADR-426)。

## 5. macOS: Open SDK で Linux からリンクする (ADR-404)

### 5.1 今の仕組みと、真似られないところ

- 今の Mac 向けの `cirka`・ランタイムは cargo-zigbuild で作る。リンカは zig で、リンクに要る libSystem の stub は **アップストリームの Dockerfile が第三者の GitHub の置き場から取った `MacOSX11.3.sdk`** (`docker/Dockerfile.macos` の注記) から読む。**公開するイメージはこの部分を真似られない。**
- ドライバは macOS へのリンクをその Mac の上でだけ許していた (ADR-262)。**D3 (FEAT-0352) が、SDK (`SDKROOT` か配置の Open SDK) があればどのホストからもリンクできるようにした** (§5.9)。

### 5.2 選択肢と採用

| 案 | 内容 | 長所 | 短所 |
|----|------|------|------|
| A (採用) | **osxcross-open-sdk** (`https://github.com/tpoechtrager/osxcross-open-sdk`) の SDK を、コミットと SHA-256 で固定して同梱する。ドライバが `clang --target=… -isysroot <SDK> -fuse-ld=lld` を渡す | 出どころ (`docs/SOURCES.md`) とファイルごとのライセンスが文書にある。libSystem の stub のほか、フレームワークのリンク用 stub と CoreFoundation などのヘッダがある。小さい (11.3 の full で約 2.4 MB) | 公開から約 1 か月で、使う人が少ない。「Apple のものを含まない」は作者の言明。stub の一部の関数が古い macOS にない (§5.5)。APSL 2.0 の条件 (§5.6) |
| B | zig の `libSystem.tbd` | 手間が少ない | **由来とライセンスが不明** (§3)。使わない |
| C | 同じ形の `libSystem.tbd` を自分で生成する (私たちのビルドの成果物の `nm -u` から) | Apple のファイルも Open SDK も要らない | 一覧にない libSystem の関数は使えない。**自作の stub が Apple の条件に触れないかは不明** (§3) |
| D | 利用者が自分の SDK を `SDKROOT` で渡す | 法的に最も安全 | イメージだけで試せるという目標を失う |
| E | オブジェクトまでを作り、最後のリンクを Mac で行う | Apple のものが要らない | 1 コマンドで終わらない |

**採用は A。** B は由来が不明な間は使わない。**A が使えないと分かったときの代案は C、次に D・E の順。** D (`SDKROOT`) は A とも併用できる (§5.7)。
**OSXCross 本体は使わない。** 本体のコンパイラのラッパーは GPL-2.0、cctools・ld64 は APSL 2.0 で、今のドライバは clang を直接呼ぶ。`--target`・`-isysroot`・`-fuse-ld=lld` を渡すだけで足りる見込みで、D3 の試験で確かめる (**要確認**)。

### 5.3 固定と再現

- **固定:** リリース `c5f472a` (2026-12-23、コミット `c5f472a028b79d4e581631e7e65318e825786183`、同日の `SHA256SUMS` つき)。使う配布物は `MacOSX11.3-open-sdk-c5f472a.tar.xz` (2 466 832 バイト、SHA-256 `a9b04233059a7b96444553fd5c96095a20fc40a651eebd4351da6d4e4b71e038`)。URL・バイト数・SHA-256・コミットを `dist/pins.toml` に書く。
- **作者のリポジトリの固定は、コミットのみで、ファイルのチェックサムではない** (`docs/BUILDING.md`): ビルドは固定したタグから約 450 MB を clone し、動いたタグを検出する。Swift の追加分にはチェックサムがない。配布物の tar.xz は tar と xz の版で変わりうる。
- **再現 (D4 の単位 1、FEAT-0353):** 固定した配布物の木の一覧を 2 つ、リポジトリに置いた。どちらもコメントを書けない形式なので、ここに説明する。
  - **`dist/open-sdk.files.sha256`:** 木 (配布物の `MacOSX11.3.sdk/`) の通常ファイル 2 254 個。`(cd MacOSX11.3.sdk && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum)` が出す形そのまま (`<小文字の 16 進 64 桁>  ./<パス>`、パスのバイト順、LF、最後も LF) で、`sha256sum -c` が読め、別の段の一覧と `diff` で比べられる。
  - **`dist/open-sdk.symlinks`:** 同じ木の記号リンク 111 個。1 行に `./<パス> -> <リンクの文字列>` (保存された文字列で、解決しない)。同じバイト順。
  - **作り方:** 配布物の SHA-256 が `dist/pins.toml` のものと一致することを確かめてから、Python の `tarfile` でメモリの上だけで読む (ディスクに展開しない)。通常ファイルの SHA-256 を `hashlib` で計算し、記号リンクは `linkname` を書く。パスに `\`・改行がないこと (sha256sum がエスケープしない) と、パスの重複・UTF-8 でない名前がないことを確かめた。固定を変えたときは、新しい配布物から同じ方法で 2 つを作り直し、この節の数と試験の定数 (`SDK_FILE_COUNT`・`SDK_LINK_COUNT`) を更新する。
  - **数 (配布物の全 2 667 メンバー):** 通常ファイル 2 254、記号リンク 111、ディレクトリ 302 (ルートの `MacOSX11.3.sdk/` を含む。どのメンバーの親でもない空のものが 2 つ: `usr/share/licenses/open-sdk/libiconv`・`ncurses`、§5.6)。ハードリンク 0、ほかの種類 0。絶対パスの対象 0、木の外や存在しない先を指すリンク 0 (リンクを連鎖して解決して確かめた)。空白を含むファイル名 11 (ライセンス文)。
  - **試験 (`tests/macos_link.rs`):** `the_open_sdk_lists_are_well_formed` (SDK なし) が形と数を、`the_open_sdk_tree_is_the_tree_of_the_lists` (`CIRKA_OPEN_SDK_DIR` が要る。CI で動く) が、イメージで `tar` が展開した木が一覧と同じこと (`sha256sum -c`、通常ファイルの集合、記号リンクとその対象) を確かめる。`tarfile` と `tar` という別の 2 つの展開が、同じ通常ファイル (内容) と同じ記号リンクになる、という確認である。ディレクトリと権限は比べない (ディレクトリ 302 のうち 300 は一覧のファイルかリンクを含み、残る 2 つは上の空のもの)。`sha256sum` には `--strict` を付け、読めない行を飛ばさずに失敗させる。
  - **作者のビルドとの比較はしない:** `make-open-sdk.sh --tree-hash` と比べる命令は文書になく、ビルドには約 450 MB の取得が要る。固定した SHA-256 と、この一覧を根拠にする。
- 取得は CI で、固定した SHA-256 を確かめてから使う (イメージのビルドは、固定したファイルしか取らない)。

### 5.4 どの版の SDK か

**11.3 (full) を選ぶ。**
- 最低の配備目標が 10.9 で、私たちの対象 (`macosx11.0.0`、arm64 は 11.0 以上) を覆う。26.0・26.5 も最低が 11.0 で覆うが、**新しい SDK ほど、古い macOS にない関数が stub に載り、起動のときに「symbol not found」で止まりうる** (§5.5)。11.3 なら、載る関数は macOS 11.3 までに存在したものに限られ、最低の 11.0 との差が小さい。
- 今の `docker/Dockerfile.macos` のベースイメージが持つ `MacOSX11.3.sdk` と **同じ版** なので、ビルド用のイメージでも置き換えられる (§5.8)。
- **公開する macOS の `cirka`・`achc`・ランタイムの配備目標 (最低の macOS) も 11.0 とする** (BUG-0349)。`Dockerfile.macos` の `MACOSX_DEPLOYMENT_TARGET=11.0` で指定し、`scripts/check-cross-artifacts.py` が各スライス・各オブジェクトの `minos` (または `LC_VERSION_MIN_MACOSX`) を読み、11.0 より高いか宣言がなければ失敗する。zig の既定のままでは 13.0 になっていた。設定すると、zig 0.16 は `-platform_version macos 11.0.0` でリンクし、2 つの SDK のどちらでも `cirka`・`achc` の各スライスが minos 11.0 になった (CI 52966809694)。使う libSystem の記号が 11.0 にあることの検査は §5.5。同梱する第三者の dylib の `minos` は、CI 52957202831 の成果物で、SDL3 は arm64 11.0・x86_64 10.13、**MoltenVK 1.4.2 は 12.0** (x86_64・arm64 とも)。**下限の 11.0 は、`cirka`・`achc`・ランタイムと、GPU を使わないプログラムの下限である。MoltenVK (Vulkan。Mac の GPU) を読み込むプログラムの下限は、MoltenVK 1.4.2 の最低の 12.0 とする** (BUG-0350。2026-12-31 のレビューの決定。新しい MoltenVK を保ち、11.0 で動く古い版には固定し直さない)。macOS 11 で MoltenVK が読み込めるかは確かめていない。`check-cross-artifacts.py` は同梱の 2 つの dylib をそれぞれの下限と比べる: `moltenvk/libMoltenVK.dylib` の各スライスは 12.0 (`MOLTENVK_FLOOR`) より高いか宣言がなければ失敗し、`sdl3/` の SDL3 は 11.0 (`MACOS_FLOOR`。GUI のプログラムが読み込むので、配布の下限のまま) より高いか宣言がなければ失敗する (新しい版の部品が下限を黙って上げないため。SDL3 の x86_64 の 10.13 は下限の内側)。`ok` の行は `minos …` を表示する。
- x86_64 と arm64 の両方がある (配布物の一覧)。full は約 2.4 MB で、core (約 1.4 MB) にはフレームワークのリンク用 stub がない。
- CoreFoundation のヘッダは 2018 年のもので、新しい関数は手で宣言が要る (README)。Foundation・AppKit のヘッダはない。これらを使う GUI は対象外 (§9.5)。

### 5.5 ランタイムが macOS で使う記号と、11.0 での存在

README は「stub にある関数が、ある macOS にはなく、起動で止まりうる」と警告する。ランタイムのソースの `extern` 宣言 (`sys/posix.rs`・`sys/macos.rs`・`os.rs`・`io.rs`・`net.rs`・`evloop.rs`・`bytes.rs`・`dense/abi.rs`・`exception.rs`) から、macOS で使う記号を拾った。D3 の最初の CI (52942542496) で、ほかに 2 つの出どころが分かった: ライブラリ (`lib/cirkalang`) の `extern "C"` (標準ライブラリと Vulkan のライブラリが、C のライブラリと libm を直接呼ぶ) と、ランタイムのアーカイブに入る compiler-rt の C の部分 (表の「ライブラリ」と「compiler-rt」の行)。

| 種類 | 記号 | 11.0 での存在 |
|------|------|--------------|
| メモリ | `malloc`・`calloc`・`realloc`・`free`・`mmap`・`munmap`・`madvise`・`mprotect`・`memset`・`memchr`・`memcmp` | 古い (10.x) |
| ファイルとディレクトリ | `open`・`close`・`read`・`write`・`unlink`・`rename`・`mkdir`・`rmdir`・`chdir`・`getcwd`・`dup`・`dup2`・`pipe`・`fcntl`・`isatty`・`fstat`・`stat`・`lstat`・`opendir`・`readdir`・`closedir` (x86_64 は `…$INODE64`) | 古い。`$INODE64` は x86_64 の 10.6 以降の記号 |
| 時刻・乱数 | `clock_gettime` | **10.12 から** (ヘッダの availability と、10.12 の SDK での弱いリンクの報告による)。11.0 にある |
| 時刻・乱数 | `getentropy` | **10.12 から** (Open SDK 11.3 の `sys/random.h` の `__OSX_AVAILABLE(10.12)`。D3 で読んだ)。11.0 にある |
| スレッド | `pthread_create`・`pthread_join`・`pthread_self`・`pthread_kill`・`pthread_sigmask`・`pthread_attr_*`・`pthread_mutex_*`・`pthread_cond_*`・`sched_yield` | 古い |
| シグナル | `sigaction`・`sigaltstack`・`sigpending`・`sigwait`・`raise`・`kill`・`alarm`・`waitpid`・`fork` | 古い |
| ソケット | `socket`・`bind`・`listen`・`accept`・`connect`・`shutdown`・`getsockname`・`getsockopt`・`setsockopt`・`send`・`sendto`・`recvfrom`・`socketpair`・`getaddrinfo`・`freeaddrinfo`・`gethostname`・`inet_ntop`・`inet_pton` | 古い |
| イベント | `kqueue`・`kevent`・`poll` | 古い (10.3 以降) |
| プロセス | `posix_spawn*` (`_adddup2`・`_addopen`・`attr_*`)、`posix_spawn_file_actions_addinherit_np` | `posix_spawn*` は古い。`addinherit_np` は xnu の `spawn.h` の availability で **10.7 から** |
| その他 | `getenv`・`_exit`・`abort`・`sysconf`・`getrlimit`・`setrlimit`・`__error`・`_NSGetEnviron` | 古い |
| 数学 | `sinf`・`cosf`・`powf`・`sqrtf`、IR が使う libm 一式 (`floor`・`fma`・`cbrt` など) | 古い (libSystem が持つ) |
| 巻き戻し | `_Unwind_GetLanguageSpecificData`・`_Unwind_GetIPInfo`・`_Unwind_GetRegionStart`・`_Unwind_SetGR`・`_Unwind_SetIP` (と、`--unwind` のコードが使う `_Unwind_RaiseException` など) | libSystem が libunwind を再輸出する。Open SDK 11.3 の stub にあり、その `unwind.h` は availability なしで宣言する (D3 で確かめた) |
| ライブラリ | `getpid`・`getppid`・`getuid`・`geteuid`・`getgid` (`Std.Process`・`Std.Os`)、`asinh`・`acosh`・`atanh` (`Std.Math`)、`fopen`・`fread`・`fwrite`・`ferror`・`fclose` (Vulkan のライブラリの stdio) | 古い |
| compiler-rt (ランタイムのアーカイブ) | `__assert_rtn` (`int_util.o`、両方の CPU。`__compilerrt_abort_impl` が呼ぶ)、`__stack_chk_fail`・`__stack_chk_guard`・`sysctlbyname` (`aarch64.o`、arm64。CPU の機能の検出) | 古い |
| テストだけ | `pthread_getattr_np`・`pthread_attr_getstack` (`exception.rs` の Linux の試験) | macOS にはない。macOS で使われないことを cfg で確かめる (**不明**: 今は確かめきれていない) |

- 根拠の限界: Apple のドキュメントのページは読めず、`spawn.h`・`time.h` の availability の記述と、報告の記述から読んだ。表で「古い」と書いたものは、BSD の定番で 10.x にあるという一般の知識によるもので、**1 つずつの availability は確かめていない**。Open SDK の stub 自体 (ダウンロードが要る) も読んでいない。 **D3 で読み直した (2026-12-31。固定した Open SDK 11.3 の配布物を、SHA-256 を確かめて読んだ。FEAT-0352):** 一覧の 195 の名前はすべて stub (`usr/lib/libSystem.B.tbd`。文書は 1 つで、キーは `exports` だけ。`usr/lib/system/` はない) にある。190 は `usr/include` で宣言され、そのうち 35 に macOS の availability があり、どれも 10.12 以下 (pthread が 10.4、`posix_spawn*` が 10.5、`posix_spawn_file_actions_addinherit_np` が 10.7、`_tlv_bootstrap` が 10.10、`clock_gettime`・`getentropy` が 10.12)、155 には注記がない。どのヘッダにもない 5 つ (`__bzero`・`__stack_chk_fail`・`__stack_chk_guard`・`__chkstk_darwin`・`dyld_stub_binder`) は、コンパイラとリンカが使う名前。よって **ヘッダの注記で 10.12 より新しいものはない**。注記のない 155 とヘッダにない 5 つが 11.0 にあることは、Open SDK のヘッダ (Apple の公開ソースから作られたもの) に注記がないことと一般の知識による。実機で確かめるのは D4。
- よって **確定していないことを、D4 (実機で動かす単位) が確かめる**: (1) ランタイムの記号の一覧を `nm -u` で作る、(2) その全部が Open SDK の `libSystem.B.tbd` にあること、(3) macOS 11.0 以降の実機で hello・例題・ランタイムの試験が起動すること。**CI のイメージに Open SDK が入ったので、(1)・(2) は D3 の試験が確かめる**: `the_runtime_uses_only_listed_libsystem_symbols` がランタイムの未定義の記号を一覧と比べ、`the_listed_symbols_are_in_the_open_sdk_stub` が、一覧の名前がすべて stub (`usr/lib/libSystem.B.tbd`。固定した SDK では、キーが `exports` だけの TBD v4 の文書 1 つで、試験はこの形も確かめる) にあることを確かめる。stub は 11.3 のもので、CPU も区別しない。11.0 については、D3 がヘッダの注記を一度読んだ (上の「根拠の限界」。注記のあるものはどれも 10.12 以下)。名前を足すときは、そのつどヘッダで確かめる。実機での確認と (3) は D4 に残る。
- ランタイムとライブラリが使う libSystem の記号を一覧にして保つ試験を、D3 が持つ (記号が増えたら、availability を確かめる)。ライブラリの分は、`lib/cirkalang` のすべての `extern "C"` のうち、`link` がないか、libSystem が持つもの (`c`・`m`・`pthread`・`dl`) だけを `link` するものを読む試験 (`the_libraries_import_only_listed_libsystem_symbols`) が確かめる。試験がリンクする 6 つのプログラムが使わない関数も、これで一覧に入る。
- **公開する `cirka`・`achc` (macOS) の分は別の一覧 `tests/macos/compiler-libsystem-symbols.txt` が持つ** (BUG-0349): 各スライスが読み込む dylib は `/usr/lib/libSystem.B.dylib` だけで、シンボルテーブルの未定義の外部記号 (`LC_DYSYMTAB` の `iundefsym` から `nundefsym` 個) がこの一覧にあること、を `scripts/check-cross-artifacts.py` が成果物で確かめ (外の dylib・一覧にない名前・`LC_SYMTAB`/`LC_DYSYMTAB` のないスライスは失敗)、`tests/macos_link.rs` が形と、名前が Open SDK の stub にあることを確かめる。一覧に足すのは、ヘッダの availability が 11.0 より新しくなく stub にあると確かめてからで、検査が落ちたからではない。結果 (2026-12-31。CI 52966809694 の `cirka`・`achc` の 4 つのスライスと、固定した Open SDK 11.3 を、実行せずに読んだ): 4 つのスライスの未定義の外部記号は 199 (x86_64)・202 (arm64) で `cirka`・`achc` とも同じ数、和集合は **211 の名前** (109 は D3 の一覧にもある)。**211 すべてが stub にある。** `usr/include` のヘッダは 208 を宣言し、そのうち 74 に macOS の availability があって、72 は 10.12 以下、残る 2 つ `preadv`・`pwritev` (`sys/uio.h`) が `macos(10.16)` (`ios(14.0)` と並ぶ。macOS 11.0 と同じ版) で、11.0 より新しいものと「使えない」の注記はない。どのヘッダにもないのは 3 つ (`__bzero`・`__availability_version_check`・`dyld_stub_binder`)。dyld の bind (`LC_DYLD_INFO_ONLY`。chained fixups ではない) が名指すのは 146 (スライスごとに `cirka` 137・`achc` 135。weak はない) で、**65 の名前はどのスライスにも bind されず** (`_preadv`・`_pwritev`・`__availability_version_check` を含む)、起動のときに dyld が探さない。macOS 11.0 そのものにすべての名前があることは、実機の D4 (FEAT-0353) が確かめる。

### 5.6 ライセンスと APSL 2.0 の条件

- SDK の中身のライセンス (READMEより): 生成器・`data/`・`tests/` は GPL-2.0-only (配布物には入らない)。Open SDK 用に書かれたファイルは 0BSD。ほかは各プロジェクトのライセンスのままで、**多くは APSL 2.0**、ほかに Apache-2.0 (LLVM の例外)・BSD・MIT・zlib・パブリックドメインがある。各 SDK は `usr/share/licenses/open-sdk/` にライセンス文を持つ。README は「事実の記述であり、法的な助言ではない」と書く。
- **ファイルごとのライセンスの一覧 `LICENSES.md`** は README が挙げるが、リポジトリの上でも `docs/` でも見つけられなかった (**不明**。SDK の中にあるのかもしれない。実装のときに配布物を開いて確かめる)。**答え (D3 の CI のイメージのビルドのログ、52942542496):** 配布物の `usr/share/licenses/open-sdk/LICENSES.md` にある。ログが見せたのは、名前に `licen[cs]e` を含むパスの先頭 40 行 (`Dockerfile` が `head -n 40` で切る) で、ほかに木の上の `README.LICENSE.txt`、プロジェクトごとのディレクトリの `APPLE_LICENSE` (14 個)、IOGraphics の `APPLE_LICENSE-1.1` (APSL 1.1)、LLVM の libc++・libc++abi の `LICENSE.TXT`、ヘッダの注記 2 つがある。ファイルの名前に空白と括弧を含むものがある (例: `APPLE_LICENSE (APSL 2.0, from xnu)`)。中身と全体の数は、写すとき (FEAT-0347) に読む。
- **ライセンス文のない部品 (D4 の単位 1 で配布物を読んで見つけた):** 配布物の `LICENSES.md` は、libiconv (`libiconv-59`。BSD のファイルの注記・citrus。挙げるファイルは `iconv.h`・`libcharset.h`・`localcharset.h`・`libiconv.2.tbd`) と ncurses (`ncurses-57`。MIT 系 (X11) の ncurses のライセンス。`curses.h`・`ncurses.h`・`term.h`・`panel.h`・`form.h`・`menu.h` ほかと、ncurses・panel・form・menu の tbd) に「no license text found」と書き、`usr/share/licenses/open-sdk/libiconv/`・`ncurses/` は空のディレクトリである。SDK を同梱するなら、この 2 つのライセンス文を別に用意して `share/licenses/open-sdk/` に足す (下の義務の 1 のとおり SDK の木は変えず、同梱のライセンスの側で足す。取り方は FEAT-0347 で決める)。
- **APSL 2.0 の配布の条件** (`https://opensource.apple.com/apsl/` の本文を 2026-12-28 に読んだ。**条項の番号は、読んだ要約と原文で食い違いうるので、実装のときに原文を読み直す**):
  - 「Covered Code」(オリジナルのコードと変更) を「Externally Deploy」(配る・提供する) するとき: ソースコードの複製ごとに **ライセンスの写しを付ける** (2.1(b))。
  - 変更したファイルには、**変更の注記と日付** と Exhibit A の通知を付ける (2.2(b))。
  - 変更のソースコードを、配った相手に、または公開して、**使えるようにし、最後に配ってから 12 か月か配っている間のどちらか長い間** 保つ (2.2(c))。
  - **オブジェクトコードや実行形式だけを配るとき**、ソースがこのライセンスのもとで入手できること・入手の方法を、コードと文書に目立つ形で書く (2.3)。
  - 条件を守らないと、30 日で直さなければライセンスが終わる (12.1(a))。
- **私たちの義務 (案):**
  1. 同梱する SDK の木は **変更しない** (固定した配布物のまま)。ライセンス文 (`usr/share/licenses/open-sdk/` と、リポジトリの `LICENSE`) を `share/licenses/open-sdk/` に写す。
  2. `share/licenses/open-sdk/SOURCE-OFFER.txt` に、**ソースの入手先** を書く: 作者のリポジトリ (コミット `c5f472a028b7…`)、SDK 自身の記録 (`OpenSDK.json`) が挙げる Apple の公開ソース (`github.com/apple-oss-distributions/*` のタグ)、LLVM・Swift・xz のタグ。**配布を続ける間と、最後の配布から 12 か月、これらの入手先が使えることを確かめる** (使えなくなったら、私たちがソースの写しを置く)。
  3. 私たちが作る実行ファイル (`cirka`・ランタイム) は APSL のコードを含まない。ただし **リンクした利用者のプログラムに、SDK の APSL のオブジェクトが入るかは確かめていない**: SOURCES.md は起動のオブジェクト (`crt1.10.6.o` など。APSL 1.1・2.0) を挙げるが、配備目標が 10.8 以上なら通常は使われない。D3 が、出力の実行ファイルに SDK 由来のオブジェクトが入らないことを `nm` で確かめる (**要確認**)。入るなら、2.3 の通知を README に書く。
  4. **どこまでが私たちの義務かは不明** (法務に聞く)。
- **GPL**: 生成器 (GPL-2.0-only) は配らない。配るのは出力の木だけで、Open SDK 用に書かれたファイルは 0BSD。

- **R7a で足した文。** SDK の `LICENSES.md` は libiconv (libiconv-59) の行を「BSD (file notices; citrus)」「no license text found」とするが、SDK の `iconv.h`・`libcharset.h`・`localcharset.h` の頭には GNU Library GPL (2 以降) の注記がある。そこで libiconv-59 の `COPYING.LIB` と、3 つのヘッダの頭の注記 (最初のコメント) を `dist/licenses/open-sdk/libiconv/` に取り込んだ。ncurses (ncurses-57) には COPYING がなく、ライセンスはソースの頭の X11 形式の注記なので、`ncurses/include/curses.h.in` の頭の注記を `dist/licenses/open-sdk/ncurses/` に取り込んだ。生成器のリポジトリの `LICENSE` (GPL-2.0-only) は `dist/licenses/open-sdk/LICENSE`。何を足したかは英語の `dist/licenses/open-sdk/ADDED.txt` が書く。
- **ソースの申し出。** APSL 2.0 §2.3 (上の要約) に合わせ、`scripts/dist-source-offer.py` が `dist/licenses/open-sdk/SOURCE-OFFER.txt` を作る (コミットする。試験 `the_source_offer_is_the_output_of_its_script` が出力と比べる)。入力は `pins.toml` の `[open-sdk]`、`dist/open-sdk.projects.toml`、Cargo.toml の `repository` である。**生成器の repository は、`pins.toml` の `release_url` から `/releases/tag/<release>` を除いたもの** (`url` がその下にあることも確かめる。文に書き写さない)。表の `sdk_release` が `pins.toml` の `[open-sdk]` の `release` と違えば、表の名前を挙げて拒む (試験 `the_source_offer_takes_the_generator_from_the_pins_and_checks_the_table`)。`dist/open-sdk.projects.toml` は **私たちの形の、事実だけの表** である: `sdk_release`、`[[git]]` (プロジェクトごとに `name`・`tag`・`commit`・`repository`。名前の大文字小文字を区別しない順に並べる)、`[sqlite]` (`version`・`url`・`sha256`)、`[opengl-registry]` (`repository`・`file`)。`[[git]]` の 56 件は SDK 自身の記録 `OpenSDK.json` (0BSD) のプロジェクトで、Apple の 53 件 (`apple-oss-distributions`) と llvm-project・swift-corelibs-foundation・xz である。コミットは、各 `repository` のタグを `git ls-remote` で読んだ (annotated tag は peel した) もので、`OpenSDK.json` のコミットと一致する。sqlite の SHA-256 は sqlite.org からの取得物で確かめた。developer_cmds と Librpcsvc は載せない: SDK の `LICENSES.md` (ファイルごとにプロジェクトを挙げる) も `OpenSDK.json` も、SDK のファイルの元としてこの 2 つを挙げない (developer_cmds は出荷しないビルド道具 unifdef、`rpcsvc/` のヘッダは Libinfo から来る)。生成器のマニフェストはリポジトリにない (GPL-2.0-only で、リポジトリは公開であり、履歴は消せないので、入れない。§8.4。表は、その写しも、コメントも、並びも、出どころの列も持たない)。文は、SDK と生成器の場所 (リポジトリとコミット)、各ソースの場所 (Apple のプロジェクトは `repository` のうち `https://github.com/apple-oss-distributions/` の下にあるもので、名前・タグ・コミット・`<repository>/tree/<tag>`。導入の文が、この一覧は SDK 自身の記録であり、各コミットはタグが指すものだと言う)、LLVM (llvmorg-16.0.6、コミット `7cbf1a2591520c2491aa35339f227775f4d3adf6`)、swift-corelibs-foundation (swift-6.4.3-RELEASE、コミット `8ddfb630bbb581f71fba5960a821dbbd9215a70e`)、OpenGL Registry (Khronos の `gl.xml`、Apache-2.0。`LICENSES.md` の 65 行目が、OpenGL.framework の `gl.h`・`gl3.h`・`glext.h`・`gl3ext.h`・`gltypes.h` と `OpenGL.tbd` の名前の元だと言う。SDK はその版もコミットも記録していないので、そう書く)、xz (タグ・コミット・木の URL)、sqlite (版・アーカイブの URL・SHA-256) を書き、配布の間と最後の配布から少なくとも 12 か月はそこで入手でき、入手できなくなったらリポジトリの issue で求めれば提供すること、アーカイブの SDK の木が変更されていないことを書く。LLVM・swift-corelibs-foundation・xz・sqlite・OpenGL Registry の値は、スクリプトに定数として持たず表から読む。**表の `[[git]]` の各件は、文に書かれるか、拒まれるかのどちらかで、黙って落ちることはない** (一覧に載るのに文に出ない項目があると、文を出力と比べる試験にも見えないので): `apple-oss-distributions` の下の件は `repository` がちょうど `https://github.com/apple-oss-distributions/<name>` で、その外にあってよいのは llvm-project・swift-corelibs-foundation・xz の 3 件だけで、その `repository` の最後の成分は件の名前と同じでなければならない (この 3 件が `apple-oss-distributions` の下にあれば拒む。文では別の項として書くので)、どちらでもない件は名前を挙げて拒む。`repository` は `https://github.com/<owner>/<name>` で、`<owner>` と `<name>` は `[A-Za-z0-9._-]` だけの 1 成分、`.` と `..` は拒む。`[opengl-registry]` の `repository` も同じ形で、`file` は同じ成分の相対パス (空の成分・`.`・`..`・先頭の `/` は拒む)。`--out` に書けないときも、名前を挙げて終了コード 2 で拒む (試験 `the_offer_refuses_a_table_that_is_not_in_its_form`、`the_offer_refuses_an_out_file_that_cannot_be_written`)。事実の記述であり、法的な助言ではない。
- アーカイブの `share/licenses/open-sdk/` には、SDK の `usr/share/licenses/open-sdk/` と `README.LICENSE.txt` をそのまま入れ、上の文を足す (足すファイルが SDK のものを置き換えるなら失敗)。この組み込みは R7a で済み (`dist-archive.py` の `add_open_sdk_licences`。コミット `ddca74a1`)、公開前の検査 (§10.5 の 6) が SDK の木の各ファイルの写しを求める。

### 5.7 利用者の SDK と署名

- フレームワークが要るプログラムなどは、利用者が **`SDKROOT`** に自分の SDK を渡せる。ドライバは `SDKROOT` があれば `-isysroot` に使い、なければ同梱の Open SDK を使う。新しい環境変数は作らない。
- arm64 のアドホックの署名は、lld が arm64 で既定で行う (§3)。`check-cross-artifacts.py` が `LC_CODE_SIGNATURE` を検査する。
- **ドライバの規則 (D3、FEAT-0352。`Config::macos_sdk`・`native::cfg_link_args`、07-backend.md §6):** SDK は `SDKROOT` (空は未設定)、なければ `<bin>/../lib/cirka/sysroot/macos/MacOSX11.3.sdk`。macOS のターゲットは SDK があればホストによらずリンクできる。**Mac でないホストで SDK がなければ**、リンクの前に `cannot link for target `…` without a macOS SDK` (`SDKROOT` と配置の部品を名指す) で止まる。`SDKROOT` がディレクトリでなければ、それを名指す。**Mac のホストで、そのホストのターゲット**: `SDKROOT` も同梱の SDK もなければ今までのまま (Apple の clang の既定の SDK とリンカ)。あれば `-isysroot` を足す。**`-fuse-ld=lld` は、Mac でないホストではいつも足し、Mac では配置の clang (`CIRKA_CLANG` がなく `libexec/llvm/bin/clang` を使うとき、`Config::clang_in_layout`。アーカイブはその隣に `ld64.lld` を入れる) のときだけ足す** (`native::macos_uses_lld`)。Mac で `CIRKA_CLANG` や `PATH` から来た clang (Xcode・Homebrew のもの) は、`SDKROOT` があってもシステムのリンカのままにする: Homebrew の LLVM は lld を別の formula で入れ、Mac では `SDKROOT` がよく設定されているので、lld のない利用者のリンクを壊さないため (FEAT-0352 の査読)。
- 隔離の属性・署名・公証は §5.9。

### 5.8 ビルド用のイメージの SDK も置き換えられるか

`docker/Dockerfile.macos` のベースイメージ (`messense/cargo-zigbuild`) が持つ `MacOSX11.3.sdk` は第三者の置き場から来たもので、由来が不明である。同じ 11.3 の Open SDK で置き換えられる可能性がある (**要確認**): `SDKROOT` を Open SDK に向けて `cargo zigbuild` を動かし、`cirka`・`achc`・ランタイムのビルドと `layout_check.c` (SDL3 のヘッダの配置の検査。libc のヘッダを SDK から読む) が通り、`check-cross-artifacts.py` の検査が同じ結果になるかを確かめる。通れば、`cirka` 自身のビルドにも出どころの不明な SDK が残らない。これは **別の単位 (D5、FEAT-0354)** とし、今の Dockerfile のステージは変えずに、Open SDK を使う引数を足す形にする。**D5 の確認は公開の前 (FEAT-0347 の前) に行う。** 検査が同じ結果になれば、公開する macOS の `cirka` とランタイムは Open SDK で作る (Windows で Microsoft のファイルを使わないことにした方針と合わせる)。うまくいかないときは公開を止める条件にせず、理由を書いて査読者に知らせ、今の SDK で作る。

**実装 (D5、FEAT-0354、ADR-425。2026-12-31 に、何も動かさずに書いた。下の「確認」は CI の最初の結果で確定する):**

- **引数:** `docker/Dockerfile.macos` の `ARG MACOS_SDK=bundled|open` (イメージの既定は `bundled` のまま。ベースのイメージとそのダイジェストは変えない。スクリプトがいつも値を渡し、引数なしの直接の `docker build` も今のまま動く)。`scripts/build-cross.sh macos` が付ける。**スクリプトの既定は `open` (下の「既定」)、`--sdk bundled` はベースの SDK との比べ用。**
- **`open` の仕組み:** (1) ステージ `open-sdk` (Ubuntu 24.04) が `dist/pins.toml` の `[open-sdk.macos-universal]` の URL を取り、バイト数と SHA-256 を展開の前に確かめ、`usr/lib/libSystem.B.tbd` のある木を取り出して、全ファイルの SHA-256 の一覧を作る。(2) ステージ `sdk` (`FROM tool-builder`。`cacher` と `builder` はここから始まる) が、**ベースのイメージの SDK を `MacOSX*.sdk` ごと取り除き、ベースが `SDKROOT` で指す同じパスに Open SDK を置く**。パスが同じなので、cargo-zigbuild・zig・`layout_check.c` の `clang -isysroot "$SDKROOT"` のどれにも新しい変数を渡さずに済む。(3) 続けて **失敗にする条件**: `SDKROOT` が未設定かディレクトリでない (ベースが別の方法で SDK に届くなら、推測せずに止まる)・別の `MacOSX*.sdk` か `usr/lib/libSystem.B.tbd` がディスクに残る・`SDKROOT` の木のどれかのファイルが検証した配布物と違う。(4) `builder` は、コンパイルの前と `layout_check.c` の前に、同じ木の検査をもう一度行う。**ベースの層には古いファイルが残るが、ビルドの手順はそれを開けない** (見えるファイルシステムから消してある)。こうして、ベースの SDK を黙って読むことはできない。`bundled` は、ベースの SDK を変えず、見えるものを表示するだけである。
- **固定の値の置き場:** URL・バイト数・SHA-256 は Dockerfile に書かない (引数の既定は空で、`open` は空なら止まる)。`build-cross.sh` が `dist/pins.toml` から読んで `OPEN_SDK_URL`・`OPEN_SDK_SIZE`・`OPEN_SDK_SHA256` として渡す。試験 (`tests/cross_build.rs`) が、渡す値が `dist/pins.toml` と一致すること、Dockerfile に写しがないことを確かめる。
- **ステージの数 (最初の案との違い):** 最初の案は「今の Dockerfile のステージは変えずに引数を足す」だったが、`ENV` は条件で変えられないので、ステージ `open-sdk` と `sdk` を足し、`cacher` と `builder` を `sdk` から始めるようにした (`bundled` でもビルドの出力は変わらないはずだが、イメージは少し変わる: `sdk` の層 (環境変数と、`find / -xdev` で探した SDK の一覧を表示する `RUN`)・`builder` の層 (使う SDK を表示する `RUN`)・イメージに残る空の `/open-sdk-in`。`cacher` は cargo の出力をファイルに送り、失敗したときだけその末尾を表示し、成功したときは zig の出力の抜粋か、ないときの `WARNING:` の行を表示する)。
- **CI:** `ci-cross: macos-bundled-sdk` (`all` に入らない)。`macos-runtime` と同じビルド (`--runtime`) と同じ `check-cross-artifacts.py macos --runtime` を、ベースのイメージの SDK (`--sdk bundled`) で行い、比べるためだけに使う。成果物は `cross-macos-bundled-sdk`、ログは `cross-logs-macos-bundled-sdk`。`macos` と `macos-runtime` は Open SDK で作る (下の「既定」)。`macos-runtime` と並べても置き換えない (10-testing.md §6.3)。最初の実装 (D5 の最初の単位) の値は `macos-open-sdk` (Open SDK の方を名前に持っていた) で、下の「CI の比べ方」の結果はその名前で得た。別名は残さない。
- **ベースの SDK への道 (読んで分かること):** ビルドが SDK を読むのは、(a) zig のリンカ (`cirka`・`achc`・`cacher` の小さなクレート。システムのライブラリの stub)、(b) `layout_check.c` の `clang -isysroot` (libc のヘッダ。Dockerfile にこれ以外に SDK を名指す行はない) の 2 つである。ランタイムのクレートには C のファイルも `build.rs` もなく、外部のクレートもないので、ランタイムの静的ライブラリのビルドは SDK を読まない (コンパイルだけでリンクしない)。`SDKROOT` の設定は Dockerfile の側になく、**ベースのイメージの環境変数である (Dockerfile の `${SDKROOT:-}` と、見つからないときの `/opt` などの探索がそれを前提にしている)**。
- **確認 (CI の結果で確定。ステージ `sdk` と `cacher` のログに出る):**
  1. ベースの `SDKROOT` の値と、ディスクの上の `MacOSX*.sdk`・`libSystem.B.tbd` の一覧 (ステージ `sdk` の最初の出力)。`SDKROOT` が未設定なら `open` は止まり、ログがそれを示す。**確かめた (CI 52957202831):** `SDKROOT=/opt/MacOSX11.3.sdk` で、ディスクの上の SDK と `libSystem.B.tbd` はそれぞれ 1 つ。`open` はそれを取り除き、同じパスに Open SDK を置いた。zig は 0.16.0 (cargo-zigbuild の版は、版を問う行の誤りで出なかった。直した)。
  2. cargo-zigbuild が `SDKROOT` から zig に何を渡すか (`-isysroot`・`-F`・`-L`・`-I` のどれか) と、zig が libSystem の stub に **SDK のものと zig 自身のもののどちらを使うか**: `cacher` のログの `what zig passes about the macOS SDK:` の下の行 (`ZIG_VERBOSE_LINK=1`)。zig は rustc のリンカとして動くので、その出力は rustc の lint `linker_messages` (rust-toolchain.toml の版 1.99.1 では既定で warn) と `linker_info` (既定で allow。情報だけと分かっている行) を通ってだけ表示される。`cacher` の小さなクレートは両方を warn にし、表示された件数と、SDK を名指す行がないときの `WARNING:` の行を出す (CI の cross のジョブは層のキャッシュを使わないので、この段は毎回動く)。**zig が自分の `libSystem.tbd` を使い、SDK を読まないなら、成果物の比較は SDK の差を見ていない** (`cirka`・`achc` が同じバイト列になるだけ)。そのときは、`layout_check.c` が Open SDK のヘッダで通るかだけが SDK についての答えになる。**確かめた (CI 52957202831): zig は SDK を読まない。** `cacher` の zig のリンクの行は 2 つの形で同じ `zig ld -dynamic -platform_version macos 13.0.0 26.4 …` で、SDK を指す引数 (`-syslibroot`・`-L`・`-F`・`.tbd`) がない (rustc が表示したリンカの出力は 2 件ずつ)。`cirka`・`achc` の 2 つの CPU の `LC_BUILD_VERSION` も、2 つの形で `minos 13.0.0`・`sdk 26.4.0` (zig 自身の stub と既定の版)。**`minos 13.0.0` は対象の 11.0 より高い (D5 の前から。BUG-0349)。**
  3. Open SDK のヘッダで `layout_check.c` が通るか (SDL3 のヘッダが `TargetConditionals.h`・`AvailabilityMacros.h` と libc のヘッダを読む。Open SDK にこれらがあるかは未確認)。**確かめた (CI 52957202831): 2 つの形で、2 つの CPU とも通った。**
  4. `check-cross-artifacts.py macos --runtime` の出力が `macos-runtime` と同じか。**確かめた (CI 52957202831): 同じ (`check-macos.log` の 11 行がバイトごとに一致)。**
- **CI の比べ方:** 1 つのコミットで `ci-cross: macos-runtime,macos-open-sdk` (と、`ci-shards: misc` で試験の変更を確かめる)。(1) 2 つのジョブが成功すること。(2) `cross-logs-macos/check-macos.log` と `cross-logs-macos-open-sdk/check-macos.log` が `diff` で同じ (`ok` の行と `FAIL` のなさ)。(3) 成果物の中: `rt/*/libcirka_rt.a`・`sdl3/`・`moltenvk/` は SDK を読まないので **バイト列が同じ**はず (違えば、ビルドが決定的でないか、SDK が入っている)。`cirka`・`achc` が同じバイト列なら、リンクは SDK の差を受けなかった (2 の、zig が SDK を読まない場合)。違うなら `llvm-objdump --macho --dylibs-used`・`--private-headers` (`LC_BUILD_VERSION` の `minos`)・`llvm-nm -u` (未定義の記号が `tests/macos/libsystem-symbols.txt` の一覧に収まる) を両方に当てて、読み込む dylib・最低の macOS の版・未定義の記号が同じことを確かめる。(4) 2 つのビルドのログの `macOS SDK:` の行 (`bundled`: ベースのもの、`open`: Open SDK で、ベースのは消えた)。同じなら、公開する macOS の `cirka`・ランタイムは Open SDK で作る (FEAT-0347)。違う、または `open` が失敗するなら、理由を FEAT-0354 のメモに書いて査読者に知らせ、今の SDK で作る (公開は止めない)。**結果 (CI 52957202831):** 91 ファイルのうち 89 が SHA-256 で同じ (`sdl3/` 83・`rt/` 4・`moltenvk/` 2)。`cirka`・`achc` は大きさが同じで、違いはスライスごとに LC_UUID (16 バイト)・N_OSO の stab の 2 バイト (オブジェクトの更新時刻。2 つの値の差 406 秒は、2 つのビルドの時刻の差)・arm64 の署名の 64 バイト (その 2 か所の頁のハッシュ) だけ。違いはビルドの時刻によるもので、SDK によるものではない (zig が SDK を読まないので、この一致は置き換えを確かめていない。上の 2)。

- **既定 (2026-12-31 の査読で承認。ADR-427):** `scripts/build-cross.sh macos` は `--sdk` がなければ **Open SDK** (`open`) で作る (`dist/pins.toml` の固定の値を、`--sdk open` と同じように渡す)。`bundled` は、ベースのイメージの SDK との比べ用に残し、CI では `ci-cross: macos-bundled-sdk` だけが使う。公開する macOS の `cirka` とランタイム (FEAT-0347) も、このスクリプトの既定で Open SDK で作る予定 (FEAT-0347 の作業で配線する)。根拠は d5-a の実行 (CI 52957202831) の結果: 91 ファイルのうち 89 が SHA-256 で同じで、`cirka`・`achc` の違いはビルドの時刻による LC_UUID・N_OSO と arm64 の署名だけ (上の「結果」)、`check-macos.log` の 11 行はバイトごとに同じ、`layout_check.c` は Open SDK で 2 つの形・2 つの CPU とも通った。**ただし zig は SDK を読まない** (zig のリンクの行に SDK 由来の `-syslibroot`・`-L`・`-F`・`.tbd` がなく、`LC_BUILD_VERSION` は 2 つの形で同じ `minos 13.0.0`・`sdk 26.4.0`) ので、この切り替えが成果物に届くのは **`layout_check.c` (libc と SDL3 のヘッダの配置の検査) だけ** である。それでも、出どころの分からない SDK をビルドの道から外す効果はある。

### 5.9 リンク行 (案)

```
clang -O3 --target=<arm64|x86_64>-apple-macosx11.0.0 -fuse-ld=lld -Wno-override-module out.ll \
    -lm libcirka_rt.a <FFI の引数> -lm -lpthread -Wl,-dead_strip \
    -isysroot <SDKROOT または同梱の Open SDK> -o a.out
```

- `ld64.lld` は `-dead_strip` を受ける。`-lm`・`-lpthread` は libSystem に解決される。`Target::llvm_triple` は今のまま。
- `musttail` を壊す hot/cold の分割 (ADR-274、BUG-0172) は Apple の clang だけの動きなので、clang 23 + lld の組には要らない見込み。**ドライバは `-Xclang -fno-split-cold-code` を Apple の clang にだけ足す (D3 は変えていない)。** 上流の clang 23 が既定でこの分割をしないことは、D3 の試験が 6 つのプログラム (`musttail` を使う例題を含む) を 2 つの CPU 向けに通常の最適化でリンクできることで確かめる (CI の結果で確定)。
- `-fuse-ld=lld` は Mac でないホストではいつも付く。Mac の上では配置の clang のときだけ付き (§5.7)、`CIRKA_CLANG` や `PATH` の clang はシステムのリンカのまま。
- Mac の上のアーカイブも同じ SDK と lld で動く (Xcode が要らない。アーカイブの clang は配置の clang なので lld を使う)。ダウンロードしたファイルの隔離の属性は、README に解除の方法 (`xattr -d com.apple.quarantine`) と、署名・公証をしていないことを書く (**要確認**: 所有者の Apple の開発者アカウントで取るかどうか)。Windows の SmartScreen も同じ。

### 5.10 D3 (FEAT-0352) の実装と、CI で確かめること

実装は 2026-12-31 に、**何も動かさずに** 書いた (この単位の環境にはビルドもテストもなかった)。下の「確認」は、CI の最初の結果で確定する。確定した結果は、ここと FEAT-0352 に書き直す。**最初の CI (52942542496、`feat/p5-d3` 9dc4183b) の結果を、各項に太字で書いた。** イメージのビルドは通った (配布物は 2667 個で、SHA-256 が合った)。`skipped:` の行は出ず、12 のリンク (2 つの CPU × 6 つのプログラム) で、minos 11.0・読み込む dylib (`/usr/lib/libSystem.B.dylib` だけ)・リンクの地図の検査が通った。

- **実装:** リンクの規則は §5.7 の「ドライバの規則」、リンク行は §5.9 と 07-backend.md §6。固定は `dist/pins.toml` の `[open-sdk]`。CI のイメージ (`Dockerfile`) は、固定した配布物を取り、バイト数と SHA-256 を確かめてから展開し、`usr/lib/libSystem.B.tbd` のある木を `/opt/macos-open-sdk/MacOSX11.3.sdk` に置いて、環境変数 `CIRKA_OPEN_SDK_DIR` で指す (`.env.sample`)。イメージのビルドのログに、配布物の一覧の先頭と、`licen[cs]e` を含むパスが出る (**`LICENSES.md` が配布物にあるかは、このログで読む。まだ読んでいない**)。
- **試験 (`tests/macos_link.rs`、`misc` の区画):** 6 つの既存のプログラム (`strings`・`fib`・`adt`・`std_fs`・`threads`・`net_tcp`) を、2 つの CPU 向けに `cirka build --target=…` でリンクする。ランタイムは、`scripts/build-runtime.sh --target <triple>` が作る静的ライブラリ (リンクは要らず、SDK も要らない) を、試験が必要なときに作って使う (`scripts/build-cross.sh macos --runtime` の成果物を使う代わりに、試験のイメージの中で作るほうが簡単なため)。出力ごとに、(1) Mach-O のヘッダと load command を自前で読み、CPU・`MH_EXECUTE`・macOS 11.0 (`LC_BUILD_VERSION`)・libSystem だけを読み込むこと・arm64 の `LC_CODE_SIGNATURE` を確かめ、(2) `llvm-nm` の未定義 (`U`) の記号が `tests/macos/libsystem-symbols.txt` の一覧に収まることを確かめ (`-u` は付けない。Mach-O では `-u` が `U` の列のない名前だけを出すため) (新しい記号は、macOS 11.0 にあるかを確かめるよう促す誤りになる)、(3) `-Wl,-map` で lld が書くリンクの地図の `# Object files:` を読み、SDK の木のファイルが `<SDK>/usr/lib/` の `.tbd` だけで、少なくとも 1 つあること (`crt1*.o` のようなオブジェクトや `.a`・フレームワークが入らないこと) を確かめる。lld は開いたパスで書くので、`-lm`・`-lpthread`・`-lSystem` の `libm.tbd`・`libpthread.tbd`・`libSystem.tbd` (`libSystem.B.tbd` への記号リンク) の名前になりうる。どの名前かは問わず、`/usr/lib/libSystem.B.dylib` を読み込むことは load command で確かめる。一覧には、LLVM が Darwin で 0 の memset の代わりに呼ぶ `bzero` (arm64)・`__bzero` (x86_64) を入れた。ほかの Darwin の libcall (`memset_pattern16`・`__sincos_stret`・`__exp10`・SSE4.1 のない x86_64 の丸めの関数) はランタイムが作らないことをソースで確かめ、入れていない (理由は一覧のファイルに書いた)。ランタイムの静的ライブラリ全体の未定義の記号 (`-dead_strip` で消える部分を含む) も、同じ一覧と比べる。`SDKROOT` は、偽の clang が記録する引数で、`-isysroot` に使われること・SDK がないとき `SDKROOT` を名指す誤りになること・`SDKROOT` がディレクトリでないときそれを名指すことを確かめる (SDK は要らず、いつも動く)。実際の SDK がある環境では、`usr/lib` の stub (`libSystem.tbd`・`libm.tbd`・`libpthread.tbd`) を壊れたファイルにした偽の SDK を `SDKROOT` に与え、lld の誤りがその stub のパスを名指すこと (`SDKROOT` が使われ、Open SDK が使われないこと) も確かめる。固定と Dockerfile の値が一致することも確かめる。**イメージに `CIRKA_OPEN_SDK_DIR` がなければ、実際の SDK を使う試験は `skipped:` の行を出して飛ばす。CI の試験のジョブは、この行 (`CIRKA_OPEN_SDK_DIR is not set`) を `forbid` の型で禁じる (`.github/workflows/ci.yml`。試験 `ci_forbids_the_skip_without_the_sdk` が確かめる)**。
- **確認 (CI の結果で確定):**
  1. **clang が `-fuse-ld=lld` で `ld64.lld` を見つける (§14 の 20):** 開発用イメージの `lld-23` パッケージは `ld64.lld` を `/usr/lib/llvm-23/bin` に置き、clang は自分の置き場所と `PATH` から探す。上のリンクの試験が通れば確かめられる。アーカイブの `libexec/llvm/bin/ld64.lld` (`lld` への記号リンク) は、FEAT-0347 が同じ試験で確かめる。**確かめた: 12 のリンクが通った。**
  2. **署名 (§14 の 7):** arm64 の出力の `LC_CODE_SIGNATURE` を試験が読む。Mac で起動できるかは D4。**確かめた: arm64 の 6 つの出力にあった。**
  3. **hot/cold の分割:** 上流の clang 23 に回避策は要らない見込み。上のリンクが通常の最適化で通れば確かめられる。**確かめた: 回避策なしで 12 のリンクが通った。**
  4. **`-lm`・`-lpthread`:** 行は今のまま (BUG-0028 のため、`-lm` はランタイムの前にある)。Open SDK に `libm.tbd`・`libpthread.tbd` があるかは **未確認**。ないとリンクが `library not found for -lm` で失敗し、その場合は `-lSystem` を使う形に直す。**確かめた: 今の行のままでリンクが通った (Open SDK が解決する)。**
  5. **記号の一覧:** 一覧は、ランタイムの `extern "C"` 宣言と clang・lld が足す記号から、静的に作った。**一覧に漏れがあれば、最初の CI の試験が漏れた記号を全部まとめて報告する**。一覧のものが 11.0 にあるか・Open SDK の stub にあるかは D4 (§5.5)。**結果: 漏れは `_getpid` (`std_fs`、両方の CPU) と、ランタイムの arm64 の `___assert_rtn`・`___stack_chk_fail`・`___stack_chk_guard`・`_sysctlbyname`、x86_64 の `___assert_rtn` だった。出どころはライブラリの `extern "C"` と compiler-rt で、ライブラリが使うほかの 12 の関数と合わせて足した (§5.5 の表)。ライブラリの `extern "C"` を読む試験と、一覧の全部が stub にあることの試験を足したので、stub にあるかは D3 の試験が確かめる。11.0 については、D3 で Open SDK のヘッダの注記を読んだ (注記のある 35 はどれも 10.12 以下。§5.5)。実機は D4。**
- **代案 (§5.2):** D (利用者の `SDKROOT`) は動く。E (オブジェクトまで) は `--emit=obj` が既にある。C (自分で作る stub) は **作っていない**: Open SDK が使えないと分かったときの作業として残る (D4 の結果を見て)。

## 6. Linux: glibc

2 つの下限がある。**配布した道具そのもの (`cirka`・clang・lld) が動く下限** と、**それが作る実行ファイルが動く下限** である。

### 6.1 配布した `cirka`・clang・lld が動く下限

- 24.04 (glibc 2.39) の上でビルドした `cirka` は、古い配布で起動しない。llvm-mingw の Linux の配布物は Ubuntu 22.04 で作られている (§3) ので、その中の clang・lld が要る glibc は、D1a が ELF の記号で測ると最大 `GLIBC_2.34` で、`libstdc++` は `GLIBCXX_3.4.30` (GCC 12 以降) を要る (FEAT-0350 のメモ)。
- **選ぶ: Linux のアーカイブが動く下限を、glibc 2.34 以降・`libstdc++` に `GLIBCXX_3.4.30` と `CXXABI_1.3.13` (どちらも GCC 12 以降)・システムの `libz.so.1` と `libzstd.so.1` にする** (D1a)。`libz`・`libzstd` は配布物に入っていないので、README に書く。対象は Ubuntu 22.04 以降、Debian 12 以降、Fedora 36 以降。**RHEL 9 は含まない** (glibc は 2.34 だが、`libstdc++` が GCC 11 のもの)。`libstdc++` は同梱しない。GCC のランタイムライブラリ例外により同梱は許されうるので、必要になったら再検討できる。理由: 道具の側が要るので、それより下げるには LLVM を自分でビルドしなければならず (§8.1 の C)、費用が大きい。
- そのため、**Linux の `cirka`・ランタイムは Ubuntu 22.04 の上でビルドする**。`docker/Dockerfile.linux` (§9.1) は、24.04 の開発用のイメージではなく `ubuntu:22.04` (digest で固定) を基にし、Rust (`rust-toolchain.toml` の版を同じ手順で固定) を入れる。**LLVM は入れない** (`cirka` のビルドに要らない。clang を動かすのは、利用者のプログラムをコンパイルするときだけである)。最後のイメージも同じ 22.04。musl の静的なリンクは選ばない: `bindgen` が libclang を動的に読み込むことと、clang・lld が glibc に動的にリンクされていることによる。
- **試験:** (1) `dist-scan.py` が、アーカイブとイメージのすべての ELF の `GLIBC_2.x` の最大を調べ、**2.34 を超えれば失敗にする** (上限は下限の 2.34 と同じ。22.04 の glibc は 2.35 なので、22.04 でビルドした `cirka` とランタイムが `GLIBC_2.35` の記号を使う可能性は未測定である。FEAT-0347 が `cirka`・ランタイムの実測の最大を測り、2.35 が出たら、**測った記号と理由を書いて**、上限を `cirka`・ランタイムだけ 2.35 に緩めるか、2.34 に収まるようにビルドを直すかを決める。緩めるときは、アーカイブの下限の表明 (上の「選ぶ」) を、その値に合わせて書き直す)。あわせて `GLIBCXX_3.4.x` の最大が 3.4.30 を、`CXXABI_1.3.x` の最大が 1.3.13 (GCC 12 の `libstdc++`) を超えないことも調べる。読むのは必要とする版 (`.gnu.version_r` の項目) だけで、ファイルが自分で定義する版は数えない。数の版でない名前 (`GLIBC_ABI_DT_RELR` は glibc 2.36 以降を要る。lld の `-z pack-relative-relocs` が足す。`GLIBC_PRIVATE`・`GLIBC_ABI_*`・`CXXABI_TM_1`・`CXXABI_FLOAT128` など、`GLIBC_`・`GLIBCXX_`・`CXXABI_` で始まるもの) は、名前を挙げて失敗にする (数の最大だけ見ると、`GLIBC_2.34` の隣の `GLIBC_ABI_DT_RELR` が通ってしまう)。他のライブラリの名前 (`libgcc_s` の `GCC_*` など) は下限を課さない (§10.5 の 6b)。(2) 下限の配布 (`ubuntu:22.04` と `debian:12`) のコンテナの上で、アーカイブを展開し、`cirka --version` と hello のビルドと実行が通る。

**作ったとおり (FEAT-0347 R4、`docker/Dockerfile.linux`、`scripts/build-cross.sh linux`、`ci-cross: linux`)。**

- **ステージ:** `tool` (`ubuntu:22.04` を、Docker Hub が 2027-01-01 に返したイメージの索引の digest で固定。amd64 のイメージは 2026-12-14 のもの。`gcc`・`libc6-dev`・`curl`・`ca-certificates` と、`RUST_CHANNEL` (`rust-toolchain.toml`) の Rust を固定して確かめる)、`build`、`artifact` (`FROM scratch`)。`build` は `/work` にソースを置き、`CARGO_HOME=/usr/local/cargo` にするので、バイナリに入るビルドのパスは `/work/` と `/usr/local/cargo/` だけで、§10.5 の検査 3 が拒まない。
- **作るもの:** `cargo build --release --locked -p cirka` (リリースのプロファイルの `debug = 1` は、配るファイルから `strip=debuginfo` で捨てる。記号の表は残す)。ランタイムは `x86_64-unknown-linux-gnu` の 4 つの flavour (release・debug・pic・pic-debug。tsan は開発用なので作らない) で、旗はドライバのビルドと `scripts/build-runtime.sh` と同じ (`-C relocation-model=pie`、pic は `-C relocation-model=pic --cfg cirka_lib`、debug は `--features debug-rt`)。
- **成果物 (§8.2 の配置):** `bin/cirka` と `lib/cirka/rt/x86_64-unknown-linux-gnu/{libcirka_rt.a,debug/,pic/,pic-debug/}`。`achc` は作らない (`build-cross.sh linux` は `--runtime`・`--tests`・`--sdk` を取らない。ランタイムは常に作る)。
- **測る:** `ci-cross: linux` (上限 60 分、`all` に入らない) が `scripts/check-cross-artifacts.py linux` を動かす。`bin/cirka` が x86-64 の ELF の実行ファイル、4 つのランタイムが x86-64 の ELF のオブジェクトの `ar` の書庫であることを見て、`dist-scan.py` の読み取り (`Readelf.needs`・`elf_shape_problem`。写さずパスで読み込む) で `GLIBC_2.x`・`GLIBCXX_3.4.x`・`CXXABI_1.3.x` の最大 (と、情報として `GCC_` の最大) を **出力し**、2.34・3.4.30・1.3.13 を超えれば、また数の版でない名前があれば失敗にする (`readelf` がなければ失敗。`readelf` の出力が認識できないとき (見出しの欠落・`Cnt:` と `Name:` の数の不一致・見出しの項目数と `File:` の数の不一致) も失敗で、§10.5 の 6b と同じ読み取りである)。**`cirka` の実測の最大は、R4 の最初の CI の実行で測る。** 2.35 が出たときの記号 (失敗の行に出る)・理由と、緩めるか直すかの決定は、FEAT-0347 のメモに書き、この節の下限の表明を書き直す。

### 6.2 出力が動く下限

- イメージのリンクは 22.04 の glibc (2.35) とそのヘッダ・`libc.so` に対して行う。出力が参照する記号の版が、動く下限を決める。
- 見込み: `pthread_*`・`__libc_start_main` などが `GLIBC_2.34` なので、**出力は glibc 2.34 以降で動く** (**要確認**: FEAT-0348 が `objdump -T` で hello の出力の `GLIBC_2.x` の最大を測り、その値を試験の定数にする。超えたら落ちる)。
- さらに古い環境のための道 (`-static`・古い glibc の sysroot) は、今回は入れない。
- Linux のアーカイブは、利用者のシステムの glibc の開発ファイル (`libc6-dev` など) と GCC の導入先 (`crtbeginS.o`・`libgcc`。clang が探す) を使う。ない環境では clang のドライバが誤りを出す。README に `apt install build-essential` 相当を書く。

## 7. 外部の道具が足りないとき

- clang がない (PATH にも同梱にもない): 誤りで止め、`CIRKA_CLANG` と配置を案内する。
- clang の版が `CIRKA_LLVM_VERSION` と違う: **古い clang は IR を読めない** ので、リンクの前に `clang --version` の主版を確かめ、違えば誤りにする (D1)。今は読めずに clang の診断が出る。
- **ターゲットの部品がない** (軽いイメージで windows・macos 向けを求めた。または、Windows・macOS のアーカイブで、自分の OS 以外を求めた): リンクの失敗にせず、リンクの前に誤りにする。D1 が、ターゲットごとに要る部品 (ランタイム・sysroot・リンカ) の有無を確かめ、ない部品を名指す。文言は、イメージにもアーカイブにも合う形にする:
  `error: target `x86_64-pc-windows-msvc` needs parts that this installation does not contain: lib/cirka/rt/x86_64-pc-windows-msvc/cirka_rt.lib (or CIRKA_RUNTIME_DIR, the rt/ of scripts/build-cross.sh windows --runtime), lib/cirka/sysroot/x86_64-w64-mingw32 (or CIRKA_WINDOWS_SDK_DIR, the MSVC CRT and Windows SDK libraries, which selects the msvc form instead). This is the light image or an archive for another OS; use the cross image (cirka:cross) or the Linux archive to build for this target.`
  (部品の名前は実際に欠けているものを並べる。「cross image」と「Linux archive」の案内は、約束する 2 つの配布物 (§8.3) を指す。)
- z3 がない: 今のとおり、検証を使うプログラムは誤り (または検証を飛ばす設定) になる。誤りは z3 と `CIRKA_Z3` を名指す。z3 なしで出す Windows のアーカイブ (§3・§8.3。ビルドが失敗したとき) も同じ誤りになる。
- libclang がない: `bindgen` だけが誤りになる。

## 8. 配置とアーカイブ (ADR-405・ADR-406)

### 8.1 clang と lld

必要な道具: `clang`・`ld.lld` (ELF と、Windows 向けの MinGW モード)・(macOS 向けに) `ld64.lld`・`llvm-ar`・`llvm-nm`・`llvm-objcopy`。ドライバは ELF と MinGW に `ld.lld`、Mach-O に `ld64.lld` を呼ぶ。`lld-link` は今の msvc の形 (`CIRKA_WINDOWS_SDK_DIR`) のためにだけ残る。

- **Linux のリンクと bindgen (FEAT-0347 R3、FEAT-0350 のレビューの (1)(2)):** 配置の部品の確認は `libexec/llvm/bin/ld.lld` を求めるので、ドライバは **clang が配置のものであるときだけ** Linux のリンクに `-fuse-ld=lld` を足す (`Config::clang_in_layout`、`links_with_layout_lld`)。実行ファイル (`unix_link_args`)・`cdylib` (`cdylib_link_args`)・`staticlib` の再配置可能なリンク (`relocatable_link_args`) が同じ規則に従う。binutils のない機械でも、配置の `ld.lld` でリンクできる。`CIRKA_CLANG` の clang と PATH の clang は、今までのリンクの引数のまま。`cirka bindgen` がリソースディレクトリを尋ねる clang は、`CIRKA_CLANG`、配置の `libexec/llvm/bin/clang`、PATH の `clang-<版>` の順に探す。libclang はアーカイブに入れない (§8.3) ので、配置に従うのはこの clang だけである。binutils のない機械でのリンクの確認 (展開した Linux のアーカイブ) は R8 の試験で行う。

| 案 | 内容 | 長所 | 短所 |
|----|------|------|------|
| A (第一候補) | **llvm-mingw のリリースの配布物から、必要な道具と、それが動的に要る共有ライブラリを取り出す** (リリースとファイルの SHA-256 を `dist/pins.toml` に固定)。LLVM 23.1.8 で、`CIRKA_LLVM_VERSION=23` と合う | 再現できる。出所が確かで、同じリリースから mingw-w64 の部品も取れる (§4.5) | **道具は静的ではない** (`LINK_DYLIB=ON`)。`libLLVM` などの共有ライブラリも要り、大きさが増える。`ld64.lld` は配布物にない (`lld` への記号リンクを足す。下)。`lld-link` は Linux・macOS にだけあり、Windows にはない。X86・AArch64 の対象は Linux の `libLLVM` の記号で確かめた (D1a) |
| B | LLVM の公式の配布物 | 出所が一次 | 全部入りが約 2.0 GB (Linux)。小さな版は macOS・Windows では見つからなかった |
| C | 自分で LLVM を最小の構成でビルドする (静的、`lld` に全フレーバー、古い glibc の基盤) | 内容と glibc の下限を決められる | CI の時間が大きい (OS ごと) |
| D | apt.llvm.org のパッケージ (イメージだけ) | 手軽 | 版と内容が固定しにくい。共有ライブラリが大きい |

- **D1 が最初に確かめること (A の可否):**
  1. 3 つのホスト (Linux・macOS・Windows) の配布物にある道具と、`ldd`・`otool -L`・`dumpbin` 相当で分かる共有ライブラリの閉包、その大きさ。
  2. **`lld-link` と `ld64.lld` が配布物になければ、`ld.lld` (または `lld`) を別の名前で呼んで同じ働きが得られるか。** lld は 1 つの実行ファイルで、名前 (`ld.lld`・`ld64.lld`・`lld-link`) か `-flavor` で動作を替える。ライブラリの側に COFF と Mach-O のフレーバーが残っているか (`clang --print-targets`・`ld.lld --version` と、ダミーのオブジェクトでのリンク) を確かめる。
  3. 残っていなければ、C に進む (最小の構成の LLVM をビルドする)。
- **D1a の結果 (2026-12-30。上の 1〜3 の答え。静的な確認だけで、何も実行していない。数字と根拠は FEAT-0350 のメモ、固定は `dist/pins.toml` の `[llvm-mingw]` = リリース `20261215`・LLVM 23.1.8・UCRT):**
  - **閉包と大きさ (1 の答え):** 道具と共有ライブラリの閉包は Linux 137.1 MiB (7 ファイル)・macOS 245.6 MiB (7 ファイル、2 つの CPU の分を含む)・Windows 128.9 MiB (`clang.exe` を含む 10 ファイル)。z3 は含まない。Linux の `RUNPATH` は `$ORIGIN/../lib`、macOS の `LC_RPATH` は `@loader_path/../lib` なので、`libexec/llvm/{bin,lib}` の配置のまま動く見込み。A を採る (C には進まない)。
  - **`ld64.lld` と `lld-link` (2 の答え):** `lld` は `lld::elf`・`lld::coff`・`lld::macho`・`lld::mingw`・`lld::wasm` の入口を持つ (Linux の動的記号)。**Linux・macOS のアーカイブとクロスイメージは、`libexec/llvm/bin/` に `ld64.lld` を `lld` への記号リンクとして足す** (既にある `lld-link` の記号リンクのとなり)。**Windows のアーカイブは `ld64.lld` も `lld-link.exe` も要らない:** windows-gnu のリンクは clang が `ld.lld` を MinGW モードで呼び、Windows のアーカイブは macOS 向けにビルドしない (§8.3)。実際に動くことの確認は、D2 (Windows のプログラムを同梱の `ld.lld` の MinGW モードでリンクして実行する。FEAT-0351) と D3 (macOS のプログラムを `ld64.lld` でリンクして D3 の検査を通す。FEAT-0352) の受け入れ条件。clang が `-fuse-ld=lld` で `ld64.lld` を探す動きは D3 まで未確認 (§14)。
  - **Windows の `clang.exe` は呼び出し役:** 13 KB の `clang.exe` が `clang-23.exe` を呼ぶ。アーカイブは **両方を同梱する** (`libLLVM-23.dll`・`libclang-cpp.dll`・`libc++.dll`・`libunwind.dll` も同じ `bin/` に要る)。
  - **Linux のアーカイブの要件:** §6.1 (glibc 2.34 以降・`GLIBCXX_3.4.30`・システムの `libz.so.1` と `libzstd.so.1`)。clang の閉包は、これらのシステムのライブラリに頼る (配布物に入っていない)。
  - **z3 (Windows):** 公式の Windows の z3 は Microsoft の C++ ランタイムを要るので (§3)、使わない。クロスイメージの上で、llvm-mingw (UCRT。libc++ は静的) で z3 4.8.16 をソースからビルドする。失敗したら Windows のアーカイブは z3 なしで出す (§7)。
  - **z3 の版 (macOS):** 4.8.16 (§8.3)。2 つの CPU の z3 は、アーカイブを作るイメージの LLVM 23 の `llvm-lipo` で 1 つの universal にまとめる (llvm-mingw に `llvm-lipo` はない)。
- **llvm-mingw の設定ファイル (`*.cfg`) と compiler-rt は mingw 用である。** Linux と macOS のリンクに混ざらないことを確かめる (D1):
  - clang は `--no-default-config` を付けて呼び、llvm-mingw の `<triple>-clang.cfg` が暗黙に読まれないようにする。
  - **builtins が要るか:** Linux は、今のとおりシステムの `libgcc` (GCC の導入先) がコンパイラ補助関数 (`__udivti3` など) を与える。macOS は libSystem (libcompiler_rt を再輸出) が与える。ランタイムは Rust の compiler-builtins を持つ。よって、**Linux・macOS 向けには compiler-rt の builtins は同梱しない** (見込み)。Windows 向けは、`___chkstk_ms` などが要る形 ((i)) のときだけ、mingw 用の builtins を sysroot に含める。リンクの試験 (全例題のリンクで未解決の記号がないこと) で確かめる。
  - **(ii) に決まったあと (D2 の単位 1。2026-12-31):** (ii) も、shim の `__chkstk` が飛ぶ `___chkstk_ms` (compiler-rt の builtins。`libclang_rt.builtins-x86_64.a` が定義する) を要る。mingw の形のリンクは `-rtlib=compiler-rt` を渡すので、clang は **自分のリソースディレクトリ** (`<clang のディレクトリ>/../lib/clang/23` (配置では `libexec/llvm/lib/clang/23`)) の `lib/windows/libclang_rt.builtins-x86_64.a` を探す。**FEAT-0350 (D1) の配置はこれを持たない:** 上の閉包は道具と共有ライブラリだけ (Linux 7・macOS 7・Windows 10 ファイル。D1a の数字) で、§8.2 の木に `libexec/llvm/lib/clang/` はなく、ドライバにもリソースディレクトリを扱う部分はない (配置の探し方は `libexec/llvm/bin/` の道具・`libexec/z3`・ランタイム・sysroot だけ)。よって、**配布物の `libexec/llvm/lib/clang/23/lib/windows/libclang_rt.builtins-x86_64.a` (256,660 B。D1a が llvm-mingw の配布物の中で確かめたもの) を入れることは、リリースのワークフロー (FEAT-0347) の未決の項目**とし、アーカイブとクロスイメージの試験 (展開した木で Windows の hello をリンクする) で確かめる。試しは llvm-mingw の木が丸ごとあったので、これに当たらなかった。同じ理由で、`-unwindlib=libunwind` の `-lunwind` が取る `libunwind.a` (sysroot の `lib/`。`libunwind.dll.a` ではない。§4.5) も要る。**D2 の単位 4 の答え (2026-12-31。アーカイブが要る sysroot のファイルの一覧。§4.5 と同じ言葉):** sysroot の `lib/` の 13 個 (`crt2.o`・`crtbegin.o`・`crtend.o`・`libmingw32.a`・`libmingwex.a`・`libucrt.a`・`libmoldname.a`・`libkernel32.a`・`libbcrypt.a`・`libadvapi32.a`・`libshell32.a`・`libuser32.a`・`libunwind.a`) と、clang のリソースディレクトリの `lib/windows/libclang_rt.builtins-x86_64.a` の 1 個、合わせて 14 個 (4,291,537 バイト)。最初の試しのリンク行 (`ld.lld` の行) が開く入力と `-l` が選ぶファイルから決め、ドライバの FFI の引数 (`-lkernel32 -lbcrypt` と利用者の `link`) のために足すファイルはない。**ヘッダ (`include/`)・ほかの import ライブラリ・`libc++`・`libwinpthread`・`libunwind.dll.a`・`bin/` の DLL は入れない。** `-lunwind` は、`libunwind.a` だけを入れれば静的に解決される (`libunwind.dll.a` があると `libunwind.dll` を import する)。これらのファイルごとのライセンスと、レビューの決定は §4.5。FEAT-0347 のアーカイブとクロスイメージは、この 14 個に絞る (`scripts/build-mingw-layout.sh` は、単位 4b から、この 13 個だけを入れ、`libmingwex.a` は Cephes の 10 メンバーを抜く。§4.5)。
  - **単位 2 の組み立て (`scripts/build-mingw-layout.sh PREFIX`、FEAT-0351。FEAT-0347 の種):** 上の未決の項目への答えの形で、mingw の形のリンクが **実際に読むファイルだけ** を、固定した llvm-mingw から取って配置にする。`bin/cirka` (実行ファイルの複製。記号リンクにしない: `current_exe` が配置の中を指すため)、`libexec/llvm/bin/` = **D1a の Linux の閉包そのもの** (`clang-23` とその記号リンク `clang`、`lld` とその記号リンク `ld.lld`、`llvm-ar`・`llvm-nm`・`llvm-objcopy`) と `libexec/llvm/lib/` の `libLLVM.so.23.1`・`libclang-cpp.so.23.1`、**`libexec/llvm/lib/clang/23/lib/windows/libclang_rt.builtins-x86_64.a`** (リソースディレクトリのうち (ii) が要ると分かっている唯一の部分。`___chkstk_ms`)、`lib/cirka/sysroot/x86_64-w64-mingw32/lib/` (**単位 4b から、§4.5 の 13 ファイルだけ**。単位 2・3 の間は llvm-mingw の同名のディレクトリを丸ごと写していた。そのとき `include` は全ターゲットが共有するヘッダ (`../generic-w64-mingw32/include`) への記号リンクで写しの外を指し、CI 53005689850 の最初の実行が、スクリプトの「記号リンクは木の中で解決する」の検査でこれを見つけた。mingw の形は C をコンパイルせず (オブジェクト・shim・リンクのどれもヘッダを読まない)、§4.5 のとおりヘッダは配布しない。`libmingwex.a` は Cephes の 10 メンバーを `llvm-ar d` で抜いたもので、スクリプトが抜けたものと残るものを検査する)、`lib/cirka/rt/x86_64-pc-windows-msvc/{cirka_rt.lib,debug/cirka_rt.lib}`、`lib/cirkalang/` (標準ライブラリ。探し方は `crates/cirka/src/lib.rs` の `lib_dir`: `<bin>/../lib/cirkalang` に `core/Prelude.cirka` があること。`lib_roots` の `core`・`std`・`vulkan`・`linalg`・`gui`・`game` を読む)。スクリプトは、`libexec/llvm/{bin,lib}` の中身がこの閉包と過不足なく一致しなければ失敗する。**別のファイルが要るときは、リンクのジョブが大きな音で失敗する** ので、ディレクトリごと写して避けず、そのファイルを名指しでスクリプトに足し、ここに書く (初回の実行で要ったものは、この箇条書きの末尾に足す)。FEAT-0347 のアーカイブは、D1a の閉包にこの builtins と、初回の実行が足すものを足したものを Windows・Linux (Windows 向けのクロス) の `libexec/llvm` に持つ。

A が使えないと分かったら C。サイズは **測って記録する (要確認)**。道具が見つからないときの動きは §7。**道具なしのアーカイブ (slim) は今回は作らない**。

### 8.2 配置

インストール後の配置は、`cirka` の位置を基準にした相対パスで決める (環境変数は要らない)。

```
cirka-<version>-<os>-<arch>/
├── bin/cirka[.exe]
├── lib/
│   ├── cirkalang/<lib_roots の各ディレクトリ>/        # 既存の探し方 (<bin>/../lib/cirkalang)
│   └── cirka/
│       ├── rt/<triple>/{libcirka_rt.a|cirka_rt.lib, debug/, pic/, pic-debug/}   # アーカイブごとに §8.3 の表のとおり
│       ├── include/cirka_lib.h
│       └── sysroot/
│           ├── x86_64-w64-mingw32/…                     # mingw-w64 のライブラリ (§4.5)
│           └── macos/MacOSX11.3.sdk/…                   # Open SDK (§5)。ライセンス文は usr/share/licenses/open-sdk/
├── libexec/
│   ├── llvm/bin/…, llvm/lib/…                           # clang・lld・llvm-ar など (§8.1)。共有ライブラリを含む。Linux・macOS では `ld64.lld` → `lld` の記号リンクも置く
│   └── z3[.exe]                                        # §8.3
├── share/
│   ├── licenses/{cirka, rust, llvm-project, mingw-w64, open-sdk, z3, zig}/…   # 各部品のライセンス文 (§3、下の表。zig は macOS だけ)、APSL のソースの入手先 `open-sdk/SOURCE-OFFER.txt` (§5.6)
│   └── examples/{hello,words,proof}.cirka と、それぞれの .stdout      # 例題 3 本と期待する出力 (`dist/examples/`)
└── README.txt                                          # 版と OS を書いた使い方 (雛形 `dist/README.<os>.txt`)
```

- **標準ライブラリのディレクトリは、手で書いた一覧にしない。** `lib/cirkalang/` の下にある、`crates/cirka/src/lib.rs` の `lib_roots()` が返す各ディレクトリ (今は `core`・`std`・`vulkan`・`linalg`・`gui`、5A で `game` が加わる) を、`dist-products.sh` が `lib_roots()` から取って `products/<os>/lib/cirkalang/` に置き、`dist-archive.sh` はそこから写す (§9.1)。**試験が、`products/<os>/` とアーカイブの `lib/cirkalang/` の直下のディレクトリの集合が `lib_roots()` と等しいことを確かめる** (`game` のような追加が漏れない)。
- `debug` のランタイムは入れ、tsan は Linux の開発用なので入れない。
- **`README.txt` (FEAT-0347 R7a):** 雛形は `dist/README.linux.txt`・`README.windows.txt`・`README.macos.txt` (英語)。`dist-archive.py` は `@VERSION@` だけを `--version` に置き換えて、最上位の `README.txt` に置く。`@VERSION@` がない雛形、置き換えのあとに別の `@…@` が残る雛形、UTF-8 でない雛形は、名前を挙げて拒む。中身は、入っているもの、動く下限 (Linux: glibc 2.34 以降、`GLIBCXX_3.4.30`・`CXXABI_1.3.13` のある libstdc++、システムの `libz.so.1` と `libzstd.so.1`、リンクのための C ライブラリの開発ファイルと GCC の開始ファイル (`build-essential`)。macOS: 11 以降と、ダウンロードの印を外す `xattr -dr com.apple.quarantine`。Windows: SmartScreen の警告)、`bin/cirka --version` と例題の実行・ビルド、ライセンス文とソースの入手先の場所。試験 `the_readme_templates_say_what_section_8_2_asks` が雛形を、`archives_hold_the_readme_the_examples_and_the_licence_texts_of_section_8_2` が各アーカイブの `README.txt` (雛形の `@VERSION@` を置き換えたものと等しく、`@` が残らず、最上位のディレクトリの名前を言う) を確かめる。
- **`share/examples/` (R7a):** `dist/examples/` の全ファイルをそのまま置く。`hello.cirka` (最小)、`words.cirka` (標準ライブラリの `Data.String`。`tests/cirkalang/run/v002/strings.cirka` の一部)、`proof.cirka` (`requires`・`ensures`・`decreasing`。先頭が `-- requires: z3`。`tests/cirkalang/verify/pass/requires_v2.cirka` の一部)。それぞれ期待する出力 `.stdout` を持つ。`.stdout` は元の試験の期待する出力から、使った行だけを抜いたもので、`hello` だけは手で書いた (`Hello, world!` と `1 + 2 = 3`)。試験 `the_examples_run_as_the_run_tests_do_and_print_their_outputs` (misc) が、`cirkalang_run` と同じ道 (-O0・-O2 のインタプリタと VM、リークなし、ネイティブのデバッグとリリースのランタイム) で 3 本を動かして `.stdout` と比べる。`proof.cirka` は、ほかの証明の試験と同じ `-- requires: z3` で、z3 がなければ飛ばす。
- **`share/licenses/` (R7a。§8.4):** アーカイブごとの中身は次のとおり (公開前の検査 §10.5 の 6 が、この表の各ファイルを求める)。

  | ディレクトリ | 中身 | linux | windows | macos |
  |--------------|------|:-----:|:-------:|:-----:|
  | `cirka/` | `LICENSE-MIT`・`LICENSE-APACHE` (リポジトリの根のもの) | ○ | ○ | ○ |
  | `rust/` | `COPYRIGHT-library.html` と `licenses/*` (固定したツールチェーンのもの。`dist-products.sh` が `products/<os>/` に写す) | ○ | ○ | ○ |
  | `llvm-project/<部分>/LICENSE.TXT` | linux: llvm・clang・lld・compiler-rt・libunwind。windows: それに libcxx・libcxxabi。macos: llvm・clang・lld | ○ | ○ | ○ |
  | `mingw-w64/` | §4.5 の 6 つの文 | ○ | ○ | なし |
  | `open-sdk/` | SDK の `usr/share/licenses/open-sdk/` をそのまま、SDK の最上位の `README.LICENSE.txt`、リポジトリの `dist/licenses/open-sdk/` (`LICENSE`・`libiconv/`・`ncurses/`・`SOURCE-OFFER.txt`・`ADDED.txt`) | ○ | なし | ○ |
  | `z3/LICENSE.txt` | z3 の配布物のもの (§8.3) | ○ | z3.exe があるとき | ○ |
  | `zig/` | `LICENSE` (zig 0.16.0 の MIT) と `musl-COPYRIGHT` (zig 0.16.0 の `lib/libc/musl/COPYRIGHT`。musl の MIT)。理由: macOS の `bin/cirka` は cargo-zigbuild で zig 0.16.0 がリンクし、zig の compiler_rt の 14 モジュール (cos・sin・tan・exp・log・floor_ceil・rem_pio2・rem_pio2f・rem_pio2_large・floattidf・floatuntidf・memcpy・memmove・udivmod) を含む。musl から移したモジュールの頭は「Ported from musl, which is licensed under the MIT license」とし musl の `COPYRIGHT` を指し、ほかは zig 自身のコード (zig の `LICENSE`)。LLVM 由来の部分は `llvm-project/` の文が覆う | なし | なし | ○ |

  Linux の `cirka`・`cirka.exe`・`libexec/` のどのバイナリにも zig の compiler_rt はない (CI の実行 53130373878 のアーカイブの `bin/`・`libexec/` を調べた。この実行は R7a の最初の実行で、その後の修正の前のものである。修正も、その後の作り直しも、製品のバイナリは変えず、変えたのはスクリプトと文だけである)。だから `zig/` は macOS だけで、公開前の検査の 6 は、macos の種類と、`bin/` か `libexec/` のファイルに compiler_rt の名前があるどの種類にも、この 2 つを求める (§10.5)。

  `open-sdk/` の足す文は、SDK 自身のファイルを置き換えない: 同じ名前 (大文字小文字・Unicode の正規化の違いも同じとする) のファイルが `dist/licenses/open-sdk/` と SDK の木の両方にあれば、名前を挙げて拒む (SDK の文は配られたとおりに置く)。SDK の木 `lib/cirka/sysroot/macos/` の中は、何も足さず何も変えない (4b の一覧のとおり)。必要な文が 1 つ欠けても、アーカイブは作らない。試験 (`tests/dist.rs`、misc): `archive_refuses_an_added_text_that_clashes_with_the_open_sdks_and_a_missing_text`・`archive_refuses_a_product_without_the_rust_texts`。
- **`libexec/llvm` の一覧 `dist/llvm-tools.txt` (FEAT-0347 R5a):** 固定した llvm-mingw から取るファイルは、ホストごと (`[linux-x86_64]`・`[windows-x86_64]`・`[macos-universal]`) の 1 つの一覧で決める。`tool`・`lib` (D1a の閉包。Windows は 10 ファイルで DLL も `bin/`)・`link` (配布物にある記号リンク。存在と対象を確かめる)・`made-link` (どの配布物にもない。`ld64.lld` → `lld` は Linux と macOS の部分だけ)・`builtins` (Windows 向けの compiler-rt。macOS の部分にはない)。`scripts/build-mingw-layout.sh` は `[linux-x86_64]` を読み (`made-link` は作らないので出力は変わらない)、`scripts/dist-archive.sh` は 3 つの部分を読む。
- 探す順 (D1): 環境変数 → `<bin>/../lib/cirka/…`・`<bin>/../libexec/…` → 今までの探し方。

### 8.3 アーカイブの種類・名前・対象

| 名前 | ホスト | 作れる対象 | 持つランタイム・sysroot |
|------|--------|-----------|------------------------|
| `cirka-<version>-linux-x86_64.tar.xz` | Linux x86_64 | **linux・windows・macos の 3 つの OS すべて** (クロスビルドを約束する) | 4 つの triple (linux x86_64・windows x86_64・macos arm64・macos x86_64)・mingw-w64・Open SDK |
| `cirka-<version>-windows-x86_64.zip` | Windows x86_64 | **windows だけ** (自分の OS) | windows のランタイム・mingw-w64。Open SDK なし |
| `cirka-<version>-macos-universal.tar.xz` | macOS (arm64 と x86_64 の両方で動く `cirka`) | **macos の 2 つの CPU だけ** | macos arm64・x86_64 のランタイム・Open SDK。mingw-w64 なし |

- 約束するクロスビルドは、**イメージと Linux のアーカイブだけ**である。Windows と macOS のアーカイブは自分の OS だけで、その OS に要るランタイムだけを持つ (大きさを抑える)。以前の「どのアーカイブも linux・macos 向けにビルドできる」は取り下げる。
- **macOS は 1 つの `macos-universal` にする** (`cirka` は universal2 で作ってある。clang・lld は llvm-mingw の macOS の配布物が universal)。universal の道具が作れない・動かないと分かったら、`macos-arm64` と `macos-x86_64` に分ける (D1 で確かめる)。
- それぞれに `<名前>.sha256` を付け、全部の一覧 `SHA256SUMS` も付ける。
- **linux arm64 と windows arm64 は、ホストとしても対象としても未対応** (今のコンパイラの対象の表にない)。作るのは配布ではなくコンパイラの仕事なので、今回は含めない。
- **z3 は 3 つのアーカイブすべてに入れる** (証明は cirka の中心の機能なので、アーカイブでもイメージと同じことができるようにする)。Linux と macOS は各 OS の公式の配布物 (MIT) を `dist/pins.toml` に SHA-256 で固定し、`libexec/z3[.exe]` に入れる。**Windows は公式の配布物を使わず** (Microsoft の C++ ランタイムの DLL を要るため。§3)、llvm-mingw でビルドした z3 を入れる (ビルドが失敗したら z3 なし。§7・§8.1。z3 4.8.16 のソースのアーカイブは SHA-256 で `dist/pins.toml` に固定し、`LICENSE.txt` を `share/licenses/z3/` に置く)。Linux のものは glibc の検査 (§6.1、§10.5 の 6b) にかけ、**2.34 を超えるときは `ubuntu:22.04` の上でビルドした z3 を使う**。**イメージも同じ z3 を使う** (Ubuntu のパッケージではなく、`linux` の成果物の固定した z3。3 つのアーカイブとイメージで 1 つの版)。
- **z3 の版:** 開発用イメージ (Ubuntu 24.04 の `z3`) と同じ版を **第一の候補** にする。理由: 証明の資源の上限 `CIRKA_VERIFY_RLIMIT` (z3 の `rlimit`) の数え方は z3 の版で変わりうるので、版が違うと、試験で通る証明が利用者の手元で通らないことがある。その版の公式の配布物が 3 つの OS (macOS は 2 つの CPU) にそろわないか、Linux のものが glibc の下限を超えるなら、別の版を選ぶ。開発用と違う版を選ぶときは、開発用イメージも同じ版にそろえるかを、そのときに決める。どの版でも、公開の前に、配る z3 そのもので証明の試験を全部流す (FEAT-0347)。**決めた版は 4.8.16** (D1a。`dist/pins.toml` の `[z3-4.8.16]`): 開発用イメージの 4.8.12 に最も近く、4 つの配布物がそろう (4.8.12 に macOS arm64 はなく、4.8.13〜4.8.15 にもない)。開発用イメージを 4.8.16 にそろえるかは、`rlimit` の数え方が違うかを見て決める (下と §14)。macOS は CPU ごとの 2 つの zip を、アーカイブを作るイメージの LLVM 23 の `llvm-lipo` で 1 つの universal の `libexec/z3` にまとめる (llvm-mingw には `llvm-lipo` がない。`cirka` が 1 つで、実行時に CPU を選ぶ分岐が要らない)。公開の前の検査 (FEAT-0347 R8) は、アーカイブの z3 で、z3 を起動する 4 つの組 (下の `ci-z3` と同じ組。`tests/cirkalang/verify` を含み、`tests/achc/verify` ができればそれも) を流す。結果が開発用の 4.8.12 と違うときは、CI を 4.8.16 に移すかをコーディネータが決める。**公開の前に比べるのとは別に、早く測るために、CI の制御行 `ci-z3: 4.8.16` (10-testing.md §6.6。FEAT-0347 R6b) が、同じピンの Linux の zip で、z3 を起動する 4 つの組 (`unit`・`misc`・`cirkalang-run`・`cirkalang-rest`) を流す。証明の試験 `cirkalang_verify` (`tests/cirkalang/verify`) と `cirkalang_verify_libraries` (`lib/cirkalang`) は `cirkalang-rest` に、`-- requires: z3` のケースと契約の義務を持つ走らせるケース (`tests/cirkalang/run`) は `cirkalang-run` にある。`tests/achc/verify` はまだない (aCHC の H6 は未着手) ので、今の証明の試験は CirkaLang のものだけである。検証の答えのディスクの記録は問い合わせの文だけが鍵なので、手元で比べるときは 2 回目の前に `_build/` を消す (CI は `_build/` を復元しない。10-testing.md §6.6)。**
- **libclang** (`bindgen`) は今回は入れない。**aCHC (`achc`) は入れない** (リリースの対象外、AGENTS.md)。
- **組み立て `scripts/dist-archive.sh` (FEAT-0347 R5a・R5b1。mingw-w64 と z3 以外のライセンス文は R7):** `--products DIR --version VER --out DIR [--os …] [--pins FILE] [--cache DIR] [--offline] [--epoch SECONDS] [--lipo PATH] [--open-sdk-files FILE] [--open-sdk-symlinks FILE]`。(1) 各 `products/<os>/` を `sha256sum -c --strict` と「全ファイルが `SHA256SUMS` にある」で確かめ、ランタイムが上の表のとおりか (tsan などがないか) を見る。(2) `dist/pins.toml` の `[llvm-mingw]` の 3 つを `--cache` から `file` 名で探し (なければ、`--offline` でないときだけ `url` から取る)、使う前に `size` と `sha256` を確かめる (取るときのリダイレクトは https だけに従う)。(3) 展開は tar.xz も zip も安全に、2 回に分けて行う。1 回目はメンバーの一覧を読み、絶対名・`..`・文字の上で木の外を指す記号リンク・ハードリンク・装置と fifo などの特殊なメンバー・名前の重複 (**大文字小文字と Unicode の正規化 (NFC) だけが違う名前も重複とする**。3 つのアーカイブの木を作る側も同じ鍵 (`unicodedata.normalize("NFC", 名前).casefold()`) で拒む)・記号リンクやファイルの下のメンバーを、アーカイブとメンバーを名指して拒む。そのあと、**書く記号リンクをすべて、アーカイブ自身のメンバーを通して、何かを書く前に解く**: 成分ごとに、`.` は飛ばし、`..` は上がり (木の根より上は拒む。**上がる先の成分が、アーカイブのディレクトリでない (ファイルである・アーカイブにない) ときも、成分を名指して拒む**。カーネルは ENOTDIR か ENOENT を返す。例 `r/lnk -> ../out` (`out` はファイル)・`d -> r/lnk/..`・`w -> d/out`)、記号リンクのメンバーの名前は再帰して解き (**たどったリンクの数を、カーネルと同じに、1 つの欲しいリンクの解決ぜんぶで 1 つの数え方で数え** (欲しいリンク自身が 1 つ目)、**40 を超えたら拒む**。入れ子の深さだけを数えると、`d0 -> .`・`d_n -> d_{n-1}/d_{n-1}` のディレクトリのリンクの群れ (n = 20 で 2^20 の歩み) が終わらない。ループもここで止まる)、ファイルの後に成分が続けば拒み、欲しい記号リンクの行き先がアーカイブになければ拒む。記号リンクを**文字だけ**で見ると、`d -> ../..` のあとの `crt2.o -> d/../../../secret.txt` のような鎖が木の外のファイルを運ぶので (FEAT-0347 R5a の最初のレビュー)、文字の検査は残したうえで、この解決を足した。書くのは、名前を挙げたファイルと、それが通る木の中の記号リンクと、行き着くファイルだけで (sysroot は `x86_64-w64-mingw32/lib/` の下のすべてではなく、`build-mingw-layout.sh --print-lists` の `sysroot=` が挙げる 13 ファイル)、解決が通ったディレクトリ (`d -> store/sub` と `crt2.o -> d/../crt.real` の `store/sub` のように、そのアーカイブでは書くものがないディレクトリのメンバー) は、リンクを書く前に作る (ディスクの木がアーカイブと同じに解けるように)。書いたあとにも、すべての記号リンクが **厳密な** `os.path.realpath(…, strict=True)` で存在し、かつ木の内にあることを確かめる (ぶら下がるリンクは、あとの `build-mingw-layout.sh` の紛らわしい失敗ではなく、メンバーを名指して拒む。木の中の記号リンクは残す)。中身が壊れたメンバー (zip の CRC・deflate・LZMA・bzip2、tar.xz の xz)、暗号化されたメンバー、Python が読めない圧縮方式のメンバーも、リンクのメンバー (1 回目に対象を読む) も含めて、アーカイブとメンバーを名指す拒否 (「cannot be read」) にする (トレースバックを出さない)。書けないメンバーも、アーカイブとメンバーを名指す拒否 (「cannot be written」) にする。壊れた bzip2 は `BadZipFile` ではなく `OSError` になるので、読みの誤りと書きの誤りは例外の型ではなく、読みか書きかの場所で分ける (R5b1)。(4) Linux と Windows の mingw sysroot は、展開した Linux の llvm-mingw に対する `build-mingw-layout.sh --sysroot-only` が作る (`libmingwex.a` の Cephes の除去とその検査のコードを写さない。sysroot のファイル名の一覧もこのスクリプトだけが持ち、`--print-lists` で渡す)。`build-mingw-layout.sh` は、コピーするファイルの `realpath` が `LLVM_MINGW` の下にないと拒む (本物の配布物の木の中の記号リンクは、今までどおりたどる)。両方の archive が同じファイルを持つ。**Windows のアーカイブの compiler-rt の builtins も、sysroot と同じく Linux の llvm-mingw のもの** (D2 が試したバイト列)。Windows の zip の同じファイルと比べて `identical` か `differs` を出す (情報だけで、拒まない)。(5) 出力は `cirka-<ver>-<os>-<arch>.{tar.xz,zip}`・`<名前>.sha256`・全部の `SHA256SUMS` で、`--out` は空か無く、親のディレクトリがあること (作るのは最後の成分だけ)。同じ入力と `--epoch` (省略時は HEAD のコミット時刻) で同じバイト列になる (名前順、時刻は epoch、owner と group は 0、モードは 0755 (ディレクトリ・実行ファイル・リンク) と 0644、xz は単一スレッドの preset 6、zip は deflate 9)。`share/licenses/mingw-w64/` は `dist/licenses/mingw-w64/` から Linux と Windows の archive にだけ入れる。
- **z3 と Open SDK (FEAT-0347 R5b1):** z3 は `dist/pins.toml` の `[z3-4.8.16]` だけから取る (ADR-422。TOML では点がキーを分けるので、表は `z3-4` → `8` → `16` として読む)。使うのは `linux-x86_64`・`macos-x86_64`・`macos-arm64` の 3 つの zip で、ほかの配布物と同じく `size` と `sha256` を確かめる。各 zip は、最上位のディレクトリが 1 つ、その下の `bin/z3` がちょうど 1 つ、最上位の `LICENSE.txt` があり (どちらも通常ファイル)、ディスクに書くのはこの 2 つだけ。**Linux** は `libexec/z3` (0755) と `share/licenses/z3/LICENSE.txt`。**macOS** は、まず 2 つの `bin/z3` を、lipo にかける前に `scripts/check-cross-artifacts.py` の関数 (importlib で読む) で確かめる: x86_64 の zip のものは x86_64 の薄い Mach-O 1 つだけ (署名は求めない)、**arm64 の zip のものは arm64 の薄い Mach-O 1 つで、コード署名 (`LC_CODE_SIGNATURE`) があり、`code_signature_note` が通ること** (署名のない arm64 のプログラムは macOS が起動時に殺す。ページのハッシュが合わない署名も同じ)。`check_macho` と `check_macho_shape` は使わない (import の規則は私たちのコンパイラのもので、z3 は libc++ をリンクする)。違えば zip を名指して拒み、合えば署名の測定 (ハッシュの種類・ページの大きさ・ページ数) をログに出す。そのあと、2 つの `bin/z3` を `llvm-lipo -create` で 1 つの universal の `libexec/z3` にし、`-archs` がちょうど x86_64 と arm64 であること、各アーキテクチャの `-thin` がその zip の `bin/z3` とバイト単位で同じことを確かめる (lipo の出力は固定した入力ではないので、スライスを固定した入力と比べる)。2 つの `LICENSE.txt` は同じでなければならず、1 つだけ写す。lipo は `--lipo` (既定は PATH にあれば `llvm-lipo-23`、なければ `llvm-lipo`) で、`--version` の、"version" を含む最初の行 (大文字小文字を問わない。なければ 1 行目) をログに出す (本物の `llvm-lipo` は 1 行目に名前だけを、あとの行に `LLVM version 23…` を出す) (`docker/Dockerfile.dist-tools` の apt.llvm.org の `llvm-23`)。**Windows** は `products/windows/libexec/z3.exe` があればそのまま (0755) 入れ (R6 が置く)、なければ z3 なしで、ログに `windows: no z3.exe in the products` と出す。**Open SDK** は `[open-sdk.macos-universal]` を確かめ、上の安全な展開 (ディレクトリへの記号リンク `Versions/Current -> A` は許す) で `lib/cirka/sysroot/macos/MacOSX11.3.sdk/` (最上位の名前は `[open-sdk]` の `sdk_version` から) に置き、`dist/open-sdk.files.sha256` (通常ファイルと SHA-256) と `dist/open-sdk.symlinks` (リンクとその文字列) と完全に比べる: 同じ集合で、余分なファイルもリンクもなく、ほかの種類のメンバーもない。ディレクトリへのリンクの行き先に、その下にメンバーが 1 つもない (空の) ディレクトリは拒む (アーカイブは空のディレクトリを持たないので、リンクがぶら下がる)。`dist/open-sdk.symlinks` (と試験の一覧) の 1 行に ` -> ` が 2 つ以上あれば、行き先が決まらないので入力の誤りにする。違えば、数 (ファイルとリンクの欠け・余分・違い) と最初の 10 個の違いを出して失敗する (`--open-sdk-files`・`--open-sdk-symlinks` で試験は小さな一覧を渡す)。Linux と macOS のアーカイブにだけ入れる。アーカイブはファイルとリンクの上のディレクトリだけを持つので、SDK の空のディレクトリ 2 つ (§5.3) は入らない (`SOURCE-OFFER.txt` などのライセンスの部分は R7)。z3・SDK のファイルも、同じ入力で同じバイト列・tar の記号リンクを残す・z3 の実行ファイルは 0755 という性質を保つ。本物の z3 が `libz3` の共有ライブラリを要ると分かったら (R5c の走査に出る)、そのときに決める。

### 8.4 ライセンス文

`share/licenses/` に、`cirka` 自身 (MIT / Apache-2.0)、LLVM (Apache-2.0 + LLVM の例外)、mingw-w64 (§4.5 のとおり、入れる部品ごとの表示と条件)、Open SDK (§5.6。SDK の木の `usr/share/licenses/open-sdk/` と作者のリポジトリの `LICENSE`、`SOURCE-OFFER.txt`)、z3 (MIT)、macOS の `cirka` が含む zig の compiler_rt (zig の `LICENSE` と musl の `COPYRIGHT`、どちらも MIT)、Rust のランタイムが静的に含む compiler-builtins などの Rust の依存 (MIT / Apache-2.0) を置く (置き場と、アーカイブごとの中身は §8.2 の表)。**入れた部品の全部の文が揃っていること** を、公開前の検査 (§10.5) が一覧と突き合わせる。

- **取り込み、固定ではない (vendored, not pinned)。** 第三者のライセンス文は `pins.toml` で固定せず、バイトどおり `dist/licenses/` に取り込む。記録 `dist/licenses/SOURCES.toml` が、`dist/licenses/` の各ファイル (mingw-w64・LLVM の既存のものを含む) に 1 つずつ、`file`・`size`・`sha256`・`source` を持つ。一部を切り出したもの (ヘッダの頭の注記など) は、元のファイルの `upstream_sha256` と切り出した行 `lines` (`1-N`) も持つ。リリースの tarball の 1 メンバーであるもの (zig の 2 つ) は、`source` にその tarball の URL、`archive_sha256`・`archive_size`・`member` (tarball の中のパス。メンバー全体をバイトどおり) と、次の `zig_version`・`image_digest` を持つ。試験 `the_licence_record_lists_every_vendored_text_with_its_hash` (misc) が、ファイルと記録が 1 対 1 であること、大きさと SHA-256、並び順、R7a の切り出し (`dist/licenses/open-sdk/` の下) に `@` と `http` がないこと、zig の 2 つのフィールドを確かめ、記録の壊れた写し (1 バイト違う・記録の欠落・イメージのダイジェストの違い) が落ちることを確かめる (D2 の mingw-w64 の 2 つの切り出しは、元のとおり作者のメールアドレスを含むので対象外)。**生成器のマニフェスト (生成器の README が GPL-2.0-only とするもの) は、リポジトリにも、その履歴にも置かない** (公開のリポジトリの履歴は消せず、GPL-2.0-only の写しを配る形になるので)。ソースの申し出に要る事実だけを、私たちの形の表 `dist/open-sdk.projects.toml` に置く。表は SDK 自身の記録 (`OpenSDK.json`) のプロジェクトで、配布元で確かめたものである (§5.6)。
- LLVM の文は llvmorg-23.1.8 の `llvm`・`clang`・`lld`・`libcxx`・`libcxxabi`・`libunwind`・`compiler-rt` の `LICENSE.TXT`。アーカイブには出荷する部分の文を入れる (linux: llvm・clang・lld・compiler-rt・libunwind、windows: それに libcxx・libcxxabi、macos: llvm・clang・lld)。
- **zig の文 (R7a)。** macOS の `bin/cirka` は cargo-zigbuild が zig でリンクし、zig 0.16.0 の compiler_rt の関数 (14 モジュール。§8.2 の表) を含む。`dist/licenses/zig/LICENSE` (zig の MIT) と `dist/licenses/zig/musl-COPYRIGHT` (musl の MIT) を、公式の `https://ziglang.org/download/0.16.0/zig-0.16.0.tar.xz` (22503260 バイト、SHA-256 `43186959edc87d5c7a1be7b7d2a25efffd22ce5807c7af99067f86f99641bfdf`。どちらも公式の `index.json` の値) の `zig-0.16.0/LICENSE` と `zig-0.16.0/lib/libc/musl/COPYRIGHT` からバイトどおり取り込み、`SOURCES.toml` に記録する。`tan.zig` は Go の `tan.go` も名指すが、バイナリの f64 の `tan` は musl の算法 (`rem_pio2` と `trig` の核) で、Go のコードはない。**イメージとの結び付け:** zig の版は `docker/Dockerfile.macos` の `tool-builder` ステージの `FROM` のベースイメージ (ダイジェストで固定) が持つもので、`sdk` ステージのビルドログの `zig version` が 0.16.0 と出す。`SOURCES.toml` の zig の 2 つの記録は、その `zig_version` と `image_digest` (そのダイジェスト) を持ち、試験 (`tests/dist.rs`、misc) は記録の `image_digest` が `Dockerfile.macos` の `FROM ... AS tool-builder` のダイジェストと等しいことを確かめる。ベースイメージを更新すると試験が落ち、zig の版と文を読み直すことになる (`Dockerfile.macos` は、変えるとイメージのキャッシュが捨てられるので、この単位では変えない)。`dist-archive.py` は macOS のアーカイブだけに `share/licenses/zig/LICENSE` と `share/licenses/zig/musl-COPYRIGHT` を入れ、欠落・空・記号リンクは名前を挙げて拒む。試験: `archives_hold_the_readme_the_examples_and_the_licence_texts_of_section_8_2` (macos だけに `zig/`)、`archive_refuses_an_added_text_that_clashes_with_the_open_sdks_and_a_missing_text` (zig の文の欠落と空)。
- **Rust の文 (R7a)。** 標準ライブラリは `cirka` とランタイムに静的に入る。Cargo.lock のパッケージは全部 path パッケージなので、Rust の文はツールチェーンのもので全部である: `$(rustc --print sysroot)/share/doc/rust/` の `COPYRIGHT-library.html` と `licenses/*`。`dist-products.sh` は、ビルドの前に (1) `rustc --version` が `rust-toolchain.toml` の channel で始まる (`rustc <channel> `) ことを確かめ (`rustc` は checkout で動くので rustup がその channel を選ぶ)、(2) その sysroot から、空でない `COPYRIGHT-library.html` (記号リンクでない) と 1 つ以上の空でない `licenses/*` (名前は英数字と `._+-` だけ) を、各 `products/<os>/share/licenses/rust/` に写す。`licenses/` の直下に、空でない通常のファイルでないもの (空のファイル・記号リンク・ディレクトリ) が 1 つでもあれば、良い文が残っていても、名前を挙げて止める (黙って落とさない)。channel は `ci.yml` と同じ `tomllib` の 1 行で `rust-toolchain.toml` から読む (`sed` は `'1.99.1'` や値の後ろのコメントを読み違える)。**`licenses/*` は 12 個すべてを写す:** この一式はツールチェーンが、出荷するものについて自分で置いているライセンスのディレクトリなので、全部を写せば、当てはまる文を落とすことがない。費用は約 96 KB (`COPYRIGHT-library.html` の約 1.4 MB とは別)。そのうち `COPYRIGHT-library.html` が名指ししない 7 つ (GPL-2.0-only・GPL-3.0-or-later・GCC-exception-3.1・CC-BY-SA-4.0・OFL-1.1・NCSA・ISC) は約 80 KB で、当てはまるかどうかを私たちが選び分けるより、全部を置くほうを採る。channel が違う・文がない・名前が不正なときは、何も取らず、リポジトリの写しで代えることもせず、メッセージを出して止める。(3) `cargo metadata --locked --offline --format-version 1` で、`source` が null でないパッケージ (レジストリ・git) があれば、名前・版・`source` を挙げて止める (そのクレートの文を先に `share/licenses/` に足すまで)。`dist-archive.py` は、各 products に `COPYRIGHT-library.html` と 1 つ以上の `licenses/*` があることを確かめて (空のものは拒む)、そのままアーカイブに入れる。CI の dist ジョブは `dist-products.sh` の前に `rustup toolchain install <channel> --profile minimal` で固定のツールチェーンを入れ (channel は `tomllib` で `rust-toolchain.toml` から読み、書き写さない)、`rustc --version` を出す。`release.yml` の `products` ジョブは R8 がつなぐまで止めたままなので、まだこの手順がない (R8 が `dist-products.sh` を呼ぶときに同じ手順を足す。試験 `the_dist_job_installs_the_pinned_rust_toolchain_before_it_arranges_the_products` は、`release.yml` が `dist-products.sh` を呼ぶのにこの手順がなければ落ちる)。試験 (`tests/cross_build.rs`、misc): 偽の `rustc` と `cargo` (`.git/fake-rust/`) を PATH の先頭に置き、`dist_products_takes_the_rust_texts_from_the_pinned_toolchain_and_refuses_a_registry_crate` (channel の違いと `tomllib` での読み方 (単引用符・値の後ろのコメント)・文の欠落と空・良い文の隣の空のファイル・記号リンク・ディレクトリ・名前・レジストリと git のクレート・読めない metadata)、`dist_products_checks_the_toolchain_before_it_builds_anything` (docker の前に止まる)。
- **SDL3 と MoltenVK は入れない (確かめた)。** 3 つのアーカイブに SDL3 も MoltenVK も入らない: `dist-products.sh` は成果物の `sdl3/`・`moltenvk/` を products に入れず (試験 `dist_products_arranges_the_layout_and_writes_the_sums` が、products のどのファイルの名前にも `sdl3`・`moltenvk` がないことを確かめる)、`dist-archive.py` は products と固定した配布物 (llvm-mingw・z3・Open SDK) だけからアーカイブを作る。だからこの 2 つの文は要らない (§9.5)。GUI のアーカイブを足すときに、その文とこの一覧を足す。
- README の雛形と例題は §8.2。アーカイブへの組み込み (`share/licenses/cirka/`・`share/licenses/llvm-project/`・`share/licenses/open-sdk/`・macOS だけの `share/licenses/zig/`・`README.txt`・`share/examples/`) は `dist-archive.py` の手順 8 (`dist-archive.py` の頭に書いてある)。公開前の検査の新しい拒否は §10.5 の 6。

## 9. Docker イメージ (ADR-407)

### 9.1 2 つのイメージと組み立て: `docker buildx bake` と named context

- **軽いイメージ** (`cirka:<版>`・`cirka:latest`): cirka・標準ライブラリ・linux x86_64 のランタイム・コンパイルとリンクに要る clang と lld と libc の開発ファイル・z3・ライセンス・例題。windows・macos のランタイム、sysroot、mingw-w64、Open SDK、それだけが要る道具は **入れない**。
- **クロスイメージ** (`cirka:<版>-cross`・`cirka:cross`): 軽いイメージに、クロスの部品だけを足したもの。
- **`docker/Dockerfile.dist` は 1 つで、ステージが 2 つ:** `light` と `full`。**`full` は `FROM light`** で、足すのはクロスの部品 (windows・macos のランタイム、mingw-w64、Open SDK、`lld-link`・`ld64.lld` の役のリンカなど) だけである。これにより、
  - `cirka`・標準ライブラリ・linux のランタイムは **両方で同じファイル** (同じ層) になり、
  - 共通の層は 1 回だけビルドされ、両方を pull する人が落とす量が減る。
- 今の 3 つの Dockerfile (`Dockerfile`・`docker/Dockerfile.windows`・`docker/Dockerfile.macos`) の中身を写さず、**`docker buildx bake` の named context (`target:`) でつなぐ**。

**以下の bake の形は FEAT-0348 の形である。** FEAT-0347 の R4 は bake を使わず、`scripts/build-cross.sh` の系 (`linux`・`windows-mingw --runtime`・`macos --runtime --sdk open`) を `scripts/dist-products.sh` が呼ぶ (下の「Release の `products`」)。この 2 つは同じ成果物を作る。

```
docker/docker-bake.hcl
  target "linux"    # docker/Dockerfile.linux (新規): ubuntu:22.04 を基に、cirka と linux x86_64 のランタイム (4 つの flavour) だけをビルドし、/out にだけ置く (§6.1)
  target "windows"  # docker/Dockerfile.windows-gnu (FEAT-0348 の形。R4 では同じ役を docker/Dockerfile.windows-mingw が build-cross.sh windows-mingw --runtime で果たす): mingw-w64 で cirka.exe (gnullvm) と Windows のランタイムをビルドし、/out にだけ置く
  target "macos"    # docker/Dockerfile.macos --target artifact   (BUILD_RUNTIME=1)
  target "light"    # docker/Dockerfile.dist --target light  contexts = { linux = "target:linux" }
  target "full"     # docker/Dockerfile.dist --target full   contexts = { linux = "target:linux", windows = "target:windows", macos = "target:macos" }
```

- ルートの `Dockerfile` は開発用で、最後のステージが既定になる (compose がそれを使う)。成果物のステージを後ろに足すと既定が変わるので、**足さない**。24.04 の開発用のイメージは Linux の `cirka` の下限 (§6.1) に合わないので、`docker/Dockerfile.linux` は別の基盤から作る。
- **今の `docker/Dockerfile.windows` は配布に使わない** (xwin で Microsoft の SDK を取り、静的な CRT を含む `cirka.exe` を作るため)。CI の `ci-cross` は今のまま動く。配布の Windows のビルドは、R4 では `docker/Dockerfile.windows-mingw` (`build-cross.sh windows-mingw --runtime`) が、FEAT-0348 の bake の形では `docker/Dockerfile.windows-gnu` が行う。`docker/Dockerfile.macos` は今のまま named context で使う。
- **`Dockerfile.dist` は、named context の成果物のうち、名指ししたファイルだけを `COPY --from` で取る** (`/cirka.exe`・`/rt/…`・`/cirka` など。`COPY --from=windows / /` のような丸ごとの取り込みはしない)。**`light` は windows・macos の named context を名指さない** (`light` のステージに `COPY --from=windows|macos` の行がない)。SDK やキャッシュを持つ途中のステージ (`docker/Dockerfile.macos` の `cacher` など) は、`artifact` (`FROM scratch`) の後ろにあり、最後のステージには **何も渡らない**。試験が、`COPY --from` の行がすべて名指しのパスであること、`light` にクロスの named context がないことを確かめる (`tests/dist_scan.rs` 相当)。
- **Release のアーカイブも同じ `linux`・`windows`・`macos` の成果物から作る** (§10.2)。つまり `cirka`・標準ライブラリ・ランタイムは 1 回だけビルドされる。
- **Release の `products` (FEAT-0347 R4):** 3 つの成果物は、`scripts/dist-products.sh --os linux|windows|macos|all [--from DIR] [--out DIR]` が `products/<os>/` (既定は `docs/artifacts/products`) に集める。これが `archives` (`scripts/dist-archive.sh`) と、のちの FEAT-0348 の `image-build` への受け渡しである。bake は使わず、`scripts/build-cross.sh` の 3 つの系 (D2) を呼ぶ: `linux` (`docker/Dockerfile.linux`、§6.1)、`windows-mingw --runtime` (`cirka.exe` は gnullvm。msvc の triple のランタイムの release と debug は、同じ Dockerfile のステージ `rust` が作り、そのイメージの最後のステージ (`artifact`) が `/rt/x86_64-pc-windows-msvc/` として持つ。`--runtime` のときだけ `build-cross.sh` が `OUT/rt/` に写し出す。`--runtime` なしの呼び出しの並びは変わらない。CI の `ci-cross: windows-mingw` は `--runtime` つきで走らせ、3 系を 1 回で全部走らせた成果物をそのまま `--from` に渡せる。チェックの手順は `rt/` があればその 2 つの `cirka_rt.lib` も確かめる。msvc のランタイムのメンバーは COFF のオブジェクトで、先頭が 0x0000 0xFFFF のメンバーは big-object (版 2 以上) でなければならず、短い import オブジェクトと匿名オブジェクトは失敗にする。この規則は、のちの rustc が raw-dylib の import オブジェクトを msvc の staticlib に入れるようになったら見直す (ランタイムは no_std なので、入るとは見込んでいない))、`macos --runtime --sdk open` (ユニバーサルの `cirka` と、`aarch64-apple-darwin`・`x86_64-apple-darwin` の release と debug)。`--from DIR` は、`DIR/{linux,windows-mingw,macos}/` の `build-cross.sh` の出力を、ビルドせずに並べるだけである。**`--from` の入力の決まり (修正 3・4):** 各 `commit.txt` は、前後の空白を除いて 7 字から 40 字の小文字の 16 進でなければならず、かつ `git rev-parse HEAD` の接頭辞でなければならない (16 進でない・1 字・途中に空白がある文字列は、HEAD の接頭辞に見えても拒む)。ハッシュでないファイルは、名前だけを挙げて「is not a commit hash」と言い、中身は出力しない (ハッシュのときだけ、その文字列を HEAD の隣に出力する)。`/` は `--out` にも `--from` にも拒む。イメージを知っているのは `build-cross.sh` だけで、`dist-products.sh` は Docker のコマンドを 1 つも実行しない (試験が本文を確かめる)。`products/<os>/` は §8.2 の配置で、アーカイブに入るものだけ (`bin/cirka[.exe]` と `lib/cirka/rt/<triple>/…`。`achc`・試験のバイナリ・`commit.txt`・リンクの地図・SDL3・MoltenVK は入れない) に、標準ライブラリとヘッダを足したものである: どの OS にも `lib/cirkalang/<root>/…` (`crates/cirka/src/lib.rs` の `lib_roots()` の本体の `lib_dir().join("NAME")` から読んだ各ディレクトリ。手で書いた一覧ではない。`git ls-files` が返す追跡されたファイルだけを、同じバイトで、モード 644 で写す。名前が 1 つもないとき、または追跡されたファイルがないディレクトリがあるときは、ビルドの前に失敗する) と、`lib/cirka/include/cirka_lib.h` (`crates/cirka-runtime/include/cirka_lib.h`) が入り、どちらも `SHA256SUMS` に載る。これは `--from` の有無によらず、スクリプトを走らせたチェックアウトから取る (呼ぶ側が同じコミットでビルドして並べる。`release.yml` は自分の `products` をビルドする、決定 D6)。したがって `archives` (R5) も FEAT-0348 の `image-build` も、標準ライブラリを木からは取らず `products/<os>/` から取る。配る 3 つの系の `cirka` には、デバッグ情報がなく、記号の表は残る (Linux と Windows は `strip=debuginfo` で作る。Linux は `check-cross-artifacts.py linux` が確かめる: 節の名前が `.debug_` か `.zdebug_` で始まり、**読み込まれない** (`SHF_ALLOC` が立っていない) ものがあれば失敗にする。これはリンカ自身のデバッグ情報の定義で、rustc が linux-gnu のデバッグ情報つきの実行ファイルすべてに入れる `.debug_gdb_scripts` は読み込まれる節なので、`strip=debuginfo` (`--strip-debug`) は残し、検査も通す。失敗にするときも、`GLIBC_`・`GLIBCXX_`・`CXXABI_` の最大の実測は出力する。**macOS の規則 (R5b2):** リリースのプロファイルは `debug = 1` で、`Dockerfile.macos` の `cirka` のビルドだけが `CARGO_PROFILE_RELEASE_STRIP=debuginfo` を付ける (`achc` は付けない。Linux と同じ形)。**測定 (早い CI の実行 53099298114、`ci-cross: macos-runtime`):** 本物のユニバーサルの `cirka` は、strip の前に x86_64 が 34603、arm64 が 34918 のデバッグの地図の記号を持ち、`__DWARF` のセグメントも `__debug_*` のセクションもどこにもなかった (`.debug_gdb_scripts` に当たる読み込まれる節の心配は起きなかったので、例外は足さない)。`achc`・ランタイム・SDL3・MoltenVK は通った。zig をリンカにする cross のビルドで strip が効くかどうかは、次の CI が示す。`check-cross-artifacts.py macos` は、`cirka` のスライスごと (ユニバーサルの全部のスライス) に数える。(a) `__DWARF` のセグメント (`LC_SEGMENT_64`、32 ビットのスライスなら `LC_SEGMENT`)、(b) 名前が `__debug_` か `__zdebug_` で始まるセクション (どのセグメントにあっても。`__DWARF` の中のものは (a) の数に含める)、(c) シンボル表の全項目のうち `n_type & 0xe0` (N_STAB) が 0 でないもの (ld64 が DWARF のあるオブジェクトから書くデバッグの地図。N_OSO・N_FUN・N_SO など)。どれか 1 つでもあるスライスは失敗で、そのスライスの名前を挙げる。測定はスライスごとに、`ok` の行にも `FAIL` の行にも必ず書く (例: `arm64: no debug info`、`x86_64: 812 debug-map symbols, __DWARF with 9 sections`)。問題は最初の 1 つで止めず、Linux の検査と同じく全部集める。切れたシンボル表・ファイルの外を指すオフセット・`LC_SYMTAB` のないスライスは、通さずに壊れた入力として失敗にする。ランタイムは見ない (debug の flavour はデバッグ情報を持つのが仕様)。`achc` も見ない。測定と strip は上のとおり。**署名がページと合うこと (R5b2 の修正 3):** Apple の目標では、rustc が `strip` のためにリンクの後で外部の道具 (strip や objcopy) にファイルを書き換えさせることがある。そうなると、リンカが arm64 で付けたアドホックの署名のページのハッシュが中身と合わなくなり、arm64 の macOS はそのプログラムを最初のページフォールトで止める。`LC_CODE_SIGNATURE` があるかどうかだけでは分からないので、`check-cross-artifacts.py macos` は `cirka`・`achc`、`--runtime` の SDL3・MoltenVK の、`LC_CODE_SIGNATURE` を持つすべてのスライスの署名を、Apple の `cs_blobs.h` の形 (フィールドはビッグエンディアン、オフセットはスライスから) で読む。(1) `dataoff` と `datasize` がスライスの中にある。(2) SuperBlob は magic `0xfade0cc0`、長さは `datasize` 以下、blob の数には上限があり、索引の全項目 (型、オフセット) とその blob が SuperBlob の中にある。(3) CodeDirectory (スロット 0、magic `0xfade0c02`) は必須で、代わりの CodeDirectory (0x1000〜0x1004) があればそれぞれ同じく調べる。ハッシュの種類 (1 SHA-1・2 SHA-256・3 20 バイトに切った SHA-256・4 SHA-384) が既知でハッシュの大きさが合い、ページは 2^12〜2^16 バイト、`codeLimit` は `dataoff` に等しく (署名の始まりまでを覆う)、版にあれば `codeLimit64` は 0、scatter はなく、`nCodeSlots` は ceil(codeLimit / ページ)、スロットは CodeDirectory の中にある。どれかが外れれば閉じて失敗にする。(4) ページ i のハッシュ (i × ページから min((i + 1) × ページ, codeLimit) まで。最後のページは半端) がスロット i に等しい。合わなければ、スライスの名前、何ページ中何ページが違うか、最初のページのオフセット、ハッシュの種類を書く (例: `the arm64 slice's code signature does not match its contents: 3 of 1024 pages differ, the first at 0x4000 (SHA-256)`)。(5) SuperBlob に requirements (型 2)・entitlements (5)・DER の entitlements (7) の blob があり、CodeDirectory にその特別なスロットがあれば、スロットは blob のハッシュに等しい。(6) **署名の置き場所 (修正 4。範囲の中のバイトは (8)):** `codeLimit == dataoff` だけでは、署名を前のほう (`__TEXT` の中) に置いて、その前のページだけを署名した偽物が通る(レビューが本物の `achc` の arm64 スライスで示した: `dataoff` を 0x4000 に動かし、1 ページだけを署名し、0x5000 から後のコードを書き換えたものが通った)。そこで署名のあるスライスごとに、署名が ld64 と codesign の置く場所にあることを確かめる: (a) `dataoff >= 32 + sizeofcmds` (ヘッダとロードコマンドは署名される)、(b) `__LINKEDIT` 以外のすべてのセグメント (`LC_SEGMENT_64`、あれば `LC_SEGMENT`) は `fileoff + filesize <= dataoff`、(c) セグメントがあれば `__LINKEDIT` がちょうど 1 つあり、`__LINKEDIT.fileoff <= dataoff` かつ `dataoff + datasize == __LINKEDIT.fileoff + __LINKEDIT.filesize`、(d) `dataoff + datasize` がスライスの長さに等しいか、その後ろのバイトはすべて 0。セグメントのないスライス (試験の部品だけ) には (a) と (d) だけを求める。失敗はスライスの名前と見つけた値を書き、言葉に「load command」を使わない (`load_command_again` は変わらない)。この検査はページの比較の後に行う。(7) CodeDirectory のヘッダの大きさは版で決まる (0x20100 未満は 44 バイト、0x20100 は 48、0x20200 は 52、0x20300 は 64、0x20400 は 88、0x20500 は 96、0x20600 は 108)。ハッシュのスロットはその後ろになければならない。0x20600 の系列より新しい版は、知らないフィールドを持ちうるので、版を書いて拒む。0x20500 からは、`preEncryptOffset` が 0 でなければ拒む。SuperBlob に requirements・entitlements・DER の entitlements の blob があるのに、CodeDirectory がその特別なスロットを挙げない (`nSpecialSlots` が足りない) ときも拒む。fat の項目は、重なるものと、fat のヘッダと項目の表の中から始まるものを、項目を読むすべての場所で拒む。(8) **署名のあるスライスのすべてのバイトの出どころ (修正 5):** (6) は署名の置き場所を決めるだけで、署名の範囲の中のバイト (SuperBlob の後ろの `datasize` の残り、SuperBlob の中の blob でないバイト、調べない型の blob) は見ていなかった。レビューは本物の `achc` の arm64 スライスの写しで 2 つの偽物を作り、どちらも通った: (ア) `dataoff` を `__LINKEDIT.fileoff + 0x1000` に動かして正しい SuperBlob を置き、`datasize` をスライスの終わりまで伸ばし、SuperBlob の後ろを元の `__LINKEDIT` のデータと 0x55 の XOR にしたもの (何も署名しない 0 でないバイトが 1,697,319)、(イ) SuperBlob の中に 1 MB のごみを持つ型 0x10000 の blob を足したもの。そこで、署名のあるスライスのすべてのバイトは次のどれかでなければならない: 1. `dataoff` (= `codeLimit`) より前で、すべての CodeDirectory がハッシュするページの中 ((3) と (4))。2. SuperBlob のヘッダと索引。3. CodeDirectory (主と代わり) の中の、版で決まるヘッダ ((7))、識別子 (NUL まで)、チームの識別子 (`teamOffset` が 0 でないとき。同じく NUL まで)、ハッシュのスロット。4. 特別なスロットがそのハッシュを持つ requirements・entitlements・DER の entitlements の blob ((5))。5. アドホックの署名の空の CMS の包み (型 0x10000、magic `0xfade0b01`、ちょうど 8 バイト)。6. 0。検査は次のとおり: SuperBlob の後ろの `dataoff + length` から `dataoff + datasize` までは 0 (違えば 0 でないバイトの数と範囲を書く)。blob の型は 0・0x1000〜0x1004・2・5・7・0x10000 だけで、他の型は知っている型を挙げて拒む。magic は型で決まる (CodeDirectory と代わり `0xfade0c02`、requirements `0xfade0c01`、entitlements `0xfade7171`、DER の entitlements `0xfade7172`、CMS の包み `0xfade0b01`)。CMS の包みが 8 バイトより長ければ拒む: 調べるのはアドホックの署名 (空の包み) だけで、本物の CMS の署名は CMS の構文解析が要るので範囲の外とする。2 つの blob は重ならず、SuperBlob の中でヘッダ・索引・blob のどれでもないバイトは 0。CodeDirectory の中では、`identOffset` はヘッダの後ろで CodeDirectory の中にあり、識別子はその中の NUL で終わる。`teamOffset` (0x20200 から) は 0 か、同じ条件を満たす。識別子とチームの識別子はヘッダともハッシュのスロットとも重ならない。0x20600 からは、`linkageOffset` か `linkageSize` が 0 でなければ拒む (調べない)。ヘッダ・識別子・チームの識別子・スロットの外のバイトは 0。**上限 (修正 6。主と代わりのすべての CodeDirectory に):** 識別子は NUL を含めて 1024 バイト以下、チームの識別子は NUL を含めて 64 バイト以下、`nSpecialSlots` は 7 以下。特別なスロットが 0 でないハッシュを持てるのは、SuperBlob の blob のもの (スロット 2・5・7。すでに blob と一致が必要) と、Mach-O の外のファイルのもの (スロット 1 の Info.plist と 3 の CodeResources) だけで、スロット 4 と 6、および blob のない 2・5・7 は全部 0 でなければならない。本物の実測 (実行 53103276312): 識別子は NUL を含めて 53 バイト以下、チームの識別子なし、`nSpecialSlots` は `cirka`・`achc` が 0、MoltenVK が 2、SDL3 が 3 で、0 でない特別なスロットは SDL3 の 1・2・3 と MoltenVK の 2 だけである。上限の外の入力は、それぞれ名前のある文で失敗にする。失敗はそれぞれ名前のある文で、スライスの名前・オフセット・何が違うかを書き、「load command」の言葉を使わない (`load_command_again` は変わらない)。本物のファイルの形 (実行ごとの実測。arm64 と x86_64 の SDL3 と MoltenVK は両スライスとも同じ値): SuperBlob の後ろの詰め物はすべて 0 で、実行 53103276312 (strip 後) では `cirka` 0 バイト (CodeDirectory は 24。索引の終わり (20) との間に 0 の 4 バイトの隙間)・`achc` 6 (CodeDirectory は 20)・SDL3 18000・MoltenVK 18011、実行 53095736117 (strip 前) では `cirka` 5 (CodeDirectory は 20)・`achc` 6・SDL3 18000・MoltenVK 18011 である。SDL3 と MoltenVK は CodeDirectory・requirements (型 2)・8 バイトの CMS の包み (型 0x10000) を持ち、`cirka`・`achc` は CodeDirectory だけを持つ。実行 53095736117 の本物のファイル (`achc`、2 か所の SDL3、MoltenVK) はすべて通り、レビューの偽物と、本物の署名の後ろに 4096 バイトのごみを足した薄いスライスは、どちらも失敗する。修正 5 の後も、実行 53103276312 と 53095736117 の本物のファイルの署名はすべて通り、(8) の (ア)・(イ) を本物の `achc` の写しで作り直したものは、どちらも失敗する。壊れた署名はトレースバックでなく失敗の行になり、問題の報告は 1 回だけ (`load_command_again` の規則はそのまま)。`ok` の行には、署名のあるスライスごとに測定を足す (例: `arm64 signature: SHA-256, 4096-byte pages, 1024 pages match`)。arm64 のスライスは今までどおり署名が必須で、x86_64 の署名のないスライスは通す。MoltenVK は署名を求めないが、あれば合っていなければならない。自己試験は本物のページのハッシュを計算した署名 (SHA-256、SHA-1 と SHA-256 の代わり) を作り、書き換えたページ・半端な最後のページ・壊れた形を試す。`tests/cross_build.rs` の Mach-O の部品も同じ形で署名する (`write_all` が書くときに署名し直す)。)。`products/<os>/SHA256SUMS` は `sha256sum` の形で、パスは `products/<os>/` からの相対、バイトの順 (`LC_ALL=C`) に並べ、自分自身は含めない。
- **ランタイムは、その OS の target だけが作る。** `linux` は linux x86_64 のランタイムだけを、`windows` は windows のランタイムを、`macos` は macos の 2 つの CPU のランタイムを作る。Linux のアーカイブとクロスイメージ (`full`) は、windows・macos のランタイムを `windows`・`macos` の成果物から集める (どれも同じファイルで、二重にビルドしない)。

**bake が使えないとき (代案)**: 3 つの成果物を `scripts/build-cross.sh` と同じ形の `docker build --target artifact` と `docker cp` で取り出し (今の仕組みそのまま)、CI が成果物のディレクトリ (`rt/`・`cirka` …) を **ビルドコンテキストに置いて**、`Dockerfile.dist` が `COPY` する。`light` と `full` の 2 ステージの形はそのまま使える。bake の named context が `target:` を使えるのは BuildKit の機能 (buildx 0.8 以降) で、CI の Docker で使えるかは FEAT-0348 の最初の確認で決める。代案は成果物がレイヤーでなくファイルになるので、キャッシュが弱くなる。

### 9.2 最後のステージ (`light` と `full`)

- ベース: `ubuntu:22.04` を **ダイジェストで固定** (リンクが glibc と GCC の導入先を使うため、Debian 系が要る。`scratch` や alpine は使えない。22.04 を選ぶ理由は §6.1)。
- **`light` に入れるもの:** §8.2 の Linux の配置 `/opt/cirka` のうち、cirka・標準ライブラリ・**linux x86_64 のランタイム (release と debug)**・clang と lld (共有ライブラリを含む。linux 向けのコンパイルとリンクに要るものだけ)・ライセンス・例題。パッケージは `libc6-dev`・`libgcc-12-dev`・`libstdc++6`・`util-linux` の `setpriv`。**z3** は、Ubuntu のパッケージではなく、`linux` の成果物の固定した z3 (§8.3) を `libexec/z3` に置く (証明は cirka の中心の機能なので入れる。**大きさを測って記録し、目立って大きければ書く**)。
- **`full` が足すもの (`FROM light`):** windows・macos のランタイム (`lib/cirka/rt/<triple>/`)、`lib/cirka/sysroot/` の mingw-w64 と Open SDK、`lld-link`・`ld64.lld` の役のリンカ、クロスだけが要る部品、そのライセンス文 (`share/licenses/mingw-w64/`・`open-sdk/`)。
- **入れないもの (どちらも):** Rust・cargo・GHC・valgrind・ソース木・Docker のビルドの途中のもの・Microsoft と Apple の SDK のファイル。
- `WORKDIR /work`。`ENV PATH` に `/opt/cirka/bin`。配置の探し方 (§8.2) が既定なので、**環境変数は要らない**。
- **入口 (`ENTRYPOINT ["/opt/cirka/entry"]`、小さなシェルのスクリプト。`light` で作り、`full` は同じものを使う):** 固定した非 root のユーザでは、`docker run -v "$PWD:/work"` が利用者のディレクトリに書けない (持ち主が違う) ので、入口が **`/work` の持ち主の uid・gid に降りて** から `cirka` を動かす。
  1. `--user` が付いていて、すでに root でないなら、そのまま `cirka` を動かす (`--user` に従う)。
  2. root のとき、`/work` の持ち主の uid・gid を読み、**それが 0 でないなら**、`setpriv --reuid <uid> --regid <gid> --clear-groups` で降りてから動かす。出力は利用者のものになる。
  3. **持ち主が 0 のとき** (rootless の Docker や Docker Desktop は、コンテナの root を利用者に対応づける。ネイティブの Linux で root の所有するディレクトリを渡した場合も含む) は、**降りずに root のまま動かす**。rootless・Docker Desktop では出力は利用者のものになる。ネイティブの root のディレクトリでは root のものになるが、それは利用者がそう渡したためである。README に書く。
  4. **イメージ自身の `/work`** は、固定した非 root の uid・gid (`cirka`、例 10001:10001) の持ち物として作る (`RUN mkdir /work && chown 10001:10001 /work`)。マウントなしで同梱の例題を動かす (§9.3) とき、`/work` はイメージ自身のものなので、上の規則 (`/work` の持ち主に降りる) が **そのまま** その非 root のユーザに降ろす。root が持ち主のままだと、`cirka` が root で動いてしまうので、これを避ける。`-v` を付け忘れて `build` を動かしたときの出力は、コンテナの `/work` に書かれ、`--rm` で消える。README に書く。
  4b. `/work` が読めない (`-w` で別の場所にした・権限がない) ときは、メッセージを出して終了コード 2 で止まる。
  5. `HOME` は書ける場所 (`/tmp/cirka-home`) にする。実在しない uid でも動く。
  - **試験 (§9.7):** **マウントなしで同梱の例題を `run` し、その中の `id -u` (または例題が出す uid) が 0 でない** こと。`--user` なしで、持ち主が実在しない uid (例 1234) のディレクトリに、出力がその uid で作られる。`--user 4321:4321` を付けた場合は、それに従う。持ち主が 0 のディレクトリでは root のまま動き、出力が 0 のものになる。`/work` がないときは終了コード 2。**どちらのイメージでも同じ結果になる。**

### 9.3 使い方

```
# 軽いイメージ: コンパイルして、そのまま動かす (linux)
docker run --rm -v "$PWD:/work" ghcr.io/<owner>/cirka:<version> run hello.cirka
# 軽いイメージ: 同梱の例題を、何もマウントせずに動かす
docker run --rm ghcr.io/<owner>/cirka run /opt/cirka/share/examples/hello.cirka
# クロスイメージ: linux・windows・macos 向けにビルドする
docker run --rm -v "$PWD:/work" ghcr.io/<owner>/cirka:<version>-cross build --target aarch64-apple-darwin hello.cirka
docker run --rm -v "$PWD:/work" ghcr.io/<owner>/cirka:<version>-cross build --target x86_64-pc-windows-msvc hello.cirka
```

- **タグを指定しない人は、軽いイメージ (`latest`) を得る。** クロスは `:cross` か `:<版>-cross` を明示する。
- 軽いイメージの `run` は、コンパイルして実行する (linux)。`build` で作った linux の実行ファイルも、コンテナの中で動く (`./a.out` を `docker run --entrypoint` か、`run` で)。README に、マウントなしで同梱の例題を動かす例を書く。
- **軽いイメージで `--target` が windows・macos のとき**は、リンクの失敗ではなく、§7 の「部品がない」誤りが出る (クロスイメージを使うように案内する)。
- linux・windows・macOS のどれも (クロスイメージで)、環境変数も `--user` も受諾も要らず、`docker run` だけで動き、**出力は実行した利用者のもの** になる (§9.2 の入口)。
- フレームワークが要る macOS のプログラムは、`-e SDKROOT=/sdk-mac -v <自分の SDK>:/sdk-mac:ro` で利用者の SDK を渡す。自分の Windows の SDK (msvc の形) を持つ利用者は `-e CIRKA_WINDOWS_SDK_DIR=… -v …` で渡し、`--target x86_64-pc-windows-msvc` を使える (クロスイメージ)。
- Apple Silicon の Mac の Docker Desktop では、どちらのイメージ (linux/amd64) もエミュレーションで動く (遅い)。**README にそう書く**。linux/arm64 のイメージは最初は作らない (arm64 の Linux はホストとしても未対応、§8.3)。

### 9.4 サイズ

- **測って記録する (FEAT-0348):** 2 つのイメージそれぞれの **圧縮したサイズ と 展開したサイズ** と、その内訳 (ベース・libc の開発ファイル・LLVM の道具と共有ライブラリ・ランタイム・z3・mingw-w64・Open SDK・例題など、層ごと)。`light` の層は `full` と共通なので、共通の層の分も数える。
- 見込み: `light` の大半は LLVM である。**llvm-mingw の共有ライブラリは全ターゲットを含む** (§3、§8.1) ので、`light` が `full` よりほとんど小さくならないかもしれない。そのときは、`light` を小さくする案を比べる (**X86 だけの LLVM** (§8.1 の C: 最小の構成の LLVM)、clang が使わない共有ライブラリを外す、など)。クロスで足すのは、ランタイム・mingw-w64・Open SDK (約 2.4 MB)・リンカで、これらは LLVM に比べて小さい見込みである。
- **X86 だけの LLVM を `light` に使うと、`FROM light` の `full` は、全ターゲットの LLVM をもう 1 つ持つ** (`full` は windows・macos 向けにそれが要る)。したがって、縮める案は **2 つのイメージの両方の大きさ** (と、両方を pull する人が落とす量) で比べ、`light` だけで比べない。
- z3 (固定した公式の配布物) の大きさを測り、目立って大きいときは、そう書く。
- **上限は測ったあとに決める。** 測る前の仮の上限は、`full` が展開後 2 GiB 以下とし、`light` は `full` より小さいことを失敗の条件にしない (差が小さいと分かったときの扱いは、測ったあとに決める)。

### 9.5 GUI (SDL3・MoltenVK) は入れない

- SDL3 (zlib) と MoltenVK (Apache-2.0) は再配布できるが、(1) Linux の Ubuntu 24.04 に SDL3 がなく Linux の GUI がイメージで動かない、(2) Windows・macOS の窓はイメージの中で試せない、(3) 合計で約 110 MB (SDL3 の dmg 約 37 MB・Windows 用の zip 約 15 MB・MoltenVK 約 59 MB) 増える。
- よって **イメージはコンソールのプログラム向け** で、README に書く。GUI は利用者が SDL3 を用意する (`lib/cirkalang/gui/` の案内)。後で `-gui` のイメージを足せる。

### 9.6 固定・SBOM・来歴

- **固定:** ベースイメージはダイジェスト。取得するファイル (llvm-mingw の配布物・Open SDK など) は `dist/pins.toml` に URL・バイト数・SHA-256 (イメージのビルドは、これらの固定したファイルしか取らない。macOS の SDK を第三者の置き場から取ることはしない)。apt のパッケージの版はビルドのログと SBOM に記録する (apt の版は固定しない。要確認: 日付を指す snapshot の apt の URL を使うかどうか)。
- **SBOM と来歴:** `docker buildx build --sbom=true --provenance=mode=max` で、OCI のイメージに SBOM と来歴の証明を付けられる。ただし、普通の `docker load` はこれらを落とす。**軽いイメージとクロスイメージの両方に付ける。**
  - **公開するものそのものを試験するため、** ビルドのジョブは `light`・`full` のそれぞれを `--output type=oci,dest=<name>.tar` で 1 回だけ作り (共通の層は 1 回)、試験のジョブはそれを `docker load` して動かし、公開のジョブは **同じ tar を digest を保って** レジストリに置く (`skopeo copy --all oci-archive:image.tar docker://…`)。実行環境に `skopeo` があるかは **要確認** (なければ、公開の直前に取得して SHA-256 で固定する)。
  - GitHub の成果物の証明 (artifact attestation) は、`id-token: write`・`attestations: write` を公開のジョブにだけ足せば付けられる。**今回は任意** (提案: 付けない。必要なら後で)。

### 9.7 公開の前の試験 (そのイメージで)

`docker run --rm --network none` で、**軽いイメージとクロスイメージの両方を**、公開するものそのもの (§9.6 の tar を load したもの) で試験する。**どちらかが落ちたら、どちらも公開しない。**

**両方のイメージで:**

- **入口 (§9.2):** **マウントなしで同梱の例題を動かし、cirka の uid が 0 でない。** `--user` なしで持ち主が 1234 のディレクトリに出力が 1234 のものになること、`--user 4321:4321` に従うこと、持ち主が 0 のときは root のままで出力が 0 のものになること、`/work` が読めないときに終了コード 2 になること。
- **層と成果物の検査:** §10.5 の検査を、各イメージの **すべての層** のファイルに対して行う。Microsoft・Apple の SDK のファイルを、名前と **ハッシュ** で拒む。
- SBOM・来歴・ライセンス文 (`share/licenses/`) が、各イメージにある。
- **CI が取った SDK が残らないこと:** 配布のビルドは Microsoft の SDK を取らない。macOS のビルド用イメージの SDK と、CI の `ci-cross` が取る xwin のキャッシュは、成果物・`docker save` の出力・公開するキャッシュ (`--cache-to` は使わない)・層のどれにも入れない。
- **非 root:** 既定で `cirka` の uid が 0 でない (マウントなし・マウントありの両方)。
- **下限の配布 (§6.1):** `ubuntu:22.04` と `debian:12` のコンテナの上で、Linux のアーカイブを展開して `cirka --version`・hello のビルドと実行が通る。
- **サイズ:** 測って記録した値 (圧縮・展開・内訳) が、§9.4 の上限以下。

**軽いイメージ (`light`) で:**

1. `--network none` で、`run` により、**hello・標準ライブラリを使う例題・証明を使う例題** をコンパイルして動かし、出力が合う (証明の例題は z3 を使う)。`build` で作った linux の実行ファイルがコンテナの中で動く。出力の `GLIBC_2.x` の最大が §6.2 の定数以下。
2. **クロスのファイルがない:** イメージのファイルの一覧に、windows・macos のランタイム (`lib/cirka/rt/` の linux 以外の triple)・`lib/cirka/sysroot/`・mingw-w64・Open SDK・`lld-link`・`ld64.lld` の役のリンカ・それらのライセンス文がない (許す一覧にも、ない)。
3. `--target` が windows・macos のとき、§7 の「部品がない」誤りが出る (リンクの失敗ではない。終了コードは 1、メッセージに「cross image」の案内を含む)。

**クロスイメージ (`full`) で、軽いイメージの試験に加えて:**

4. **windows (mingw-w64):** `--network none` で、hello と例題をビルドし、PE のヘッダ (x86-64・PE32+・コンソール)・import 表 (§4.2) を `check-cross-artifacts.py` の mingw の検査が確かめる。実機での実行は今の手順 (遠隔・手動)。**受諾も SDK のボリュームも要らない。**
5. **macos (arm64・x86_64):** `--network none` で、hello と例題をビルドし、Mach-O のヘッダ・CPU・arm64 のコード署名・`LC_LOAD_DYLIB` が `/usr/lib/libSystem.B.dylib` だけであること・SDK 由来のオブジェクトが入っていないこと・`nm -u` の記号が §5.5 の一覧に収まることを見る。実機での実行は今の手順 (`scripts/mac-run-tests.sh`)。
6. `cirka`・標準ライブラリ・linux のランタイムが、`light` と **同じファイル** (層の digest が同じ) であること。

## 10. ワークフロー (ADR-408)

### 10.1 ファイルとトリガー

- 新しい `.github/workflows/release.yml`。**既存の `ci.yml` は変えない** (`ci/**` のブランチだけで動く)。
- `on: push: tags: ["cirkalang-v*"]`。最初のジョブ `plan` は `scripts/release-plan.py` を動かし (作ったとおり。ADR-428)、次を順に確かめる。1 つでも合わなければ「`release-plan: <検査>: <理由>`」の 1 行で止め (終了コード 1。使い方の誤りは 2)、何も出力しない。
  1. タグが `^cirkalang-v0\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$` に合う (先頭の 0 は拒む) (**`0.x.y` のすべてを受け、1 以上の版は拒む**)。
  2. 版 (`cirkalang-v` を除いた部分) が `Cargo.toml` の `[workspace.package] version` と **完全に等しい**。`0.1.1-dev` は拒む (リリースのコミットが版を上げる)。
  3. `CHANGELOG.md` に、行がちょうど `## CirkaLang v<版>` の見出しがある。
  4. **タグのコミットが `origin/main` の祖先である** (`git merge-base --is-ancestor`。ワークフローは `main` を `git fetch` してから `$GITHUB_SHA` と `origin/main` を渡す)。ブランチに載っていないコミットのタグからは公開しない。渡された値は、比べる前に `git rev-parse --verify --quiet <値>^{commit}` でコミットにする (コミットの id でも、注記付きタグのオブジェクトの id でもよい)。40 桁の小文字の 16 進でないとき、コミットにならないとき (値を名指して止める。閉じて失敗する)、git が比べられないときも止める。**この検査は、そのタグの `release.yml` と `release-plan.py` が動かすので、間違い (違うコミットへのタグ) を捕まえるもので、それらを書き換えて push する人を止めるものではない。** 後者は、所有者の選択として、`cirkalang-v*` のタグを作れる人を限るリポジトリのルール (tag ruleset) で止める (リポジトリの設定。要確認)。
  5. 同じ版の Release がない (§10.7)。
  6. `latest` の判定 (§10.7)。

  `plan` の出力は `version`・`tag`・`latest`・`publish` (`key=value`。`$GITHUB_OUTPUT` にも足す)。タグの実行では `publish=true` になる。
- `on: workflow_dispatch` (入力 `dry_run`、既定 true。入力は記録のためだけで、何も変えない): 同じ流れを、公開のジョブを除いて動かす。ワークフローの試験にだけ使う。**`plan` は `--dispatch` で動き、`version` は `Cargo.toml` の版そのまま (`-dev` のままで、ドライランのアーカイブの名前に使う)、`latest=false`・`publish=false` で、タグの確認 (1〜6) は飛ばす。公開のジョブは `push` のタグのときだけ動く。**
- `concurrency: release-${{ github.ref }}` (中止しない)。
- **`release.yml` は `ci/**` のブランチでは動かない** (トリガーはタグと dispatch だけ)。その検査は静的な試験 `tests/dist.rs` (`misc`。§10.2 の末尾) が受け持つ。
- **`release.yml` が main に入ったあとは、タグの push がこのワークフローを動かす。版のタグ (`cirkalang-v0.0.N`) も含め、所有者の許可なしにタグを push しない。**

### 10.2 ジョブ

| ジョブ | 権限 | 内容 |
|--------|------|------|
| `plan` | `contents: read` | タグと版の確認 |
| `products` | `contents: read` | FEAT-0348 の形: `docker buildx bake linux windows macos` を 1 回 (`--cache-to` は使わず、キャッシュを公開しない)。`cirka`・標準ライブラリ・ランタイムを成果物 `products` にする。ビルドは Docker の `/app` (Windows・macOS) と `/work` (Linux) で行う (§1.5)。Windows は mingw-w64 で作るので、Microsoft の SDK は取らない (§4)。**R4 の形:** `scripts/dist-products.sh --os all` が `build-cross.sh` の 3 つの系を呼び、`products/<os>/` と `SHA256SUMS` を作る (`--allow-commit-mismatch` は付けない。§9.1) |
| `archives` | `contents: read` | `products` と `dist/pins.toml` の外部ファイルから 3 つのアーカイブと SHA-256 を作る (`scripts/dist-archive.sh`) |
| `image-build` | `contents: read` | `docker buildx bake light full` を、それぞれ OCI の tar にする (共通の層は 1 回) |
| `scan` | `contents: read` | §10.5 の検査 (アーカイブと 2 つのイメージ) |
| `test` | `contents: read` | アーカイブ (Linux) を展開して hello・例題を動かす。2 つのイメージの試験 (§9.7)。hosted の Windows・macOS のランナーでの hello の実行は任意 (要確認: 費用) |
| `publish-release` | **`contents: write`** | `gh release create` で Release を作り、アーカイブと `.sha256`・`SHA256SUMS` を付ける。環境 `release` を指す (§10.6) |
| `publish-image` | **`packages: write`** (+ 任意で `id-token: write`・`attestations: write`) | 2 つの tar を GHCR に置く: 軽い `<version>` と、**最高の版のときだけ** `latest`。クロスの `<version>-cross` と、**最高の版のときだけ** `cross`。環境 `release` を指す (§10.6)。**2 つのイメージのどちらかの試験が落ちたら、どちらも置かない** (`needs` で 2 つの試験を共に要求する) |

- ワークフロー全体の権限は `contents: read` (今の `ci.yml` と同じ)。**`contents: write` と `packages: write` は公開の 2 ジョブだけ。**
- 公開の 2 ジョブは `needs: [scan, test]`。1 つでも落ちたら、何も作らない。
- **歯止めはタグ。** 公開の 2 ジョブは、所有者が許して push したタグから始まる。承認者を置く環境の承認は **求めない** (所有者が許したタグの push が承認である)。環境 `release` は使うが、**必須の承認者は設定しない**。設定できるなら、環境がデプロイできるブランチ・タグを `cirkalang-v*` のタグに限る (**要確認**: リポジトリの設定)。
- **Release の作成** は AGENTS.md の「タグとリリースの公開は利用者の確認を得てから」と、これまでの運用 (タグだけ。GitHub の Release は作らない) とは別の、所有者の今回の指示である。

**`publish-release` の手順 (作ったとおり、FEAT-0347 R1):**

0. この版のタグの Release がすでにあれば (下書きも。このジョブのトークンは下書きを見られるが、`plan` のは見られない)、名指して止める。**既存の Release は消さず・直さず・上書きしない** (§10.7)。
1. 成果物 `archives` を取る。
2. `gh release create "$TAG" --verify-tag --draft --title "CirkaLang v$VERSION" --notes-file <CHANGELOG の節>` で **下書き** を作り、`*.tar.xz`・`*.zip`・`*.sha256`・`SHA256SUMS` を付ける。注記は `scripts/release-notes.py` が `CHANGELOG.md` の節から切る。アーカイブと `.sha256` の数が合わないとき、`SHA256SUMS` がないときは作らない。
3. `gh release download "$TAG"` を空のディレクトリへ行い、ファイルの集合が送ったものと同じこと、`SHA256SUMS` の名前が各アーカイブと同じこと、`sha256sum -c SHA256SUMS` と各 `.sha256` を確かめる。
4. そのあとでだけ `gh release edit "$TAG" --draft=false --latest=<plan の latest>`。

3 で落ちたら下書きのままジョブが落ちる。値 (`TAG`・`VERSION`・`LATEST`・`GH_TOKEN`・`GH_REPO`) は `env:` で渡し、`run:` の中に `${{ }}` を書かない。`GH_TOKEN` (`github.token`) は `plan` (Release の一覧を読むだけ) とこのジョブにだけある。このジョブのチェックアウトは `persist-credentials: false` (書き込みの権限のトークンを `.git` に残さない)。

**今のところ本物なのは `plan` と `publish-release` だけである。`products`・`archives`・`scan`・`test` は、作るまで失敗で閉じる stub** (1 ステップが `::error::` を出して `exit 1`。R4・R5・R2 と R7・R8 が本物にする)。どのジョブも、することをしないまま成功にはならない。`image-build` と `publish-image` は FEAT-0348 の単位で、`release.yml` には `archives` と `scan` のあいだ・`publish-release` の隣に、同じ歯止めで足す。

**`ci.yml` の `dist` ジョブ (FEAT-0347 R5c。`archives` と `scan` の写し):** `release.yml` は main に入るまで動かないので、同じスクリプトを呼ぶ写しを `ci.yml` に置く (`ci-dist: archives [from <run-id>]`、10-testing.md §6.3)。`scripts/dist-products.sh --os all --from DIR` (DIR は `cross-linux`・`cross-windows-mingw`・`cross-macos` を `linux/`・`windows-mingw/`・`macos/` に置いたもの。`from <run-id>` のときだけ `--allow-commit-mismatch`)、`docker/Dockerfile.dist-tools` のイメージの中の `scripts/dist-archive.sh --products … --version <版> --out … --cache … --epoch <時刻>` (版は `crates/cirka/Cargo.toml` のもの、時刻はランナーで `git log -1 --format=%ct` が出す HEAD のコミット時刻)、展開した 3 つのアーカイブへの `scripts/dist-scan-archives.sh ARCHIVES LOGS VERSION` (ランナーの上。`scripts/dist-scan.py` を種類ごとに呼ぶ。`release.yml` の `scan` ジョブ (R8) も同じスクリプトを呼ぶ。**3 つの種類をいつも全部走査し**、種類ごとにログと判定 (`pass`・`FAIL`・`error`) を書き、終了状態は 3 つの走査のあとで決める。終了 1 は、ログの最後が走査自身の要約の行 `scan <種類>: N entries, M failures` (M が 1 以上) のときだけ `FAIL` (指摘) で、Python のトレースバックなどそれ以外の終了 1 と、終了 2 はすべて `error`。`--manifest`・`--external`・`--licences` は R7 の `dist/manifest.txt`・`dist/external.files.sha256`・`dist/licences.txt` で、三つそろえば厳密なモード (`FAIL` でジョブを落とす。`error` があれば 2、なければ `FAIL` で 1)、1 つもなければ `--allow-stand-ins` のときだけ、木から作った代わりの一覧を使い (`FAIL` は出力するがジョブは落とさない。`error` は落とす)、1 つか 2 つだけなら走査の前にエラー。どの一覧を使ったかを出力する (試験用の走査 `DIST_SCAN_PY_FOR_TESTS` のときはそのパスも `scan-lists.log` に書く)。展開したあとは、種類のディレクトリの中身がちょうど最上位のディレクトリ 1 つで、それがリンクでないことを確かめ、そうでなければ `error` (最上位の外のメンバー、`.` へのリンクの最上位)。zip は `zipfile` で展開するので Unix のモードは落ち、`dist-scan.py` は今のところモードを確かめない (実行ビットの検査が要るなら、zip のモードは別に読む)。`--open-sdk`・`--open-sdk-symlinks` は `dist/open-sdk.files.sha256`・`dist/open-sdk.symlinks`。R7 がこのオプションと代わりの一覧のモードを外す。`release.yml` はこのオプションを持たない (10.2 の規則 (u))。スクリプトも `--allow-stand-ins` を、`GITHUB_REF` が `refs/tags/` で始まるとき、または `GITHUB_WORKFLOW_REF` が `.github/workflows/release.yml` を指すときは拒む (終了 2)。R8 の `release.yml` はこのスクリプトを、包むスクリプトもオプションもなしで直接呼ぶ。規則 (u) と防護は両方残る。スクリプトは `-e` を使わない: ステップのシェルが `bash --noprofile --norc -eo pipefail` なので、`-e` で最初の `FAIL` のところで止まって、ほかの種類の走査も判定も残らないのを避けるため)。`Dockerfile.dist-tools` は `release.yml` の `archives` (R8) が同じファイルを使う。基底はメインの `Dockerfile` と同じ参照 (今のところ `ubuntu:24.04` で、ダイジェストはない。メインが固定したら同じ値に揃える)。別の実行の成果物を取る (D6) ので、このジョブだけ `actions: read` を持つ。取る前に `gh api` で、その実行の ID が 1〜16 桁の数字で先頭が 0 でなく、9007199254740991 (2^53 − 1) 以下である (`actions/download-artifact` が `run-id` を JavaScript の数として読み、2^53 を超える ID は丸めるため。`ci-plan.py` も同じ上限で拒み、ステップはパターンのあとに数として比べる) こと、その実行がこのリポジトリのもので、この実行と同じワークフローのもの (`workflow_id`。どちらも `gh api` で読み、両方を出力する) で、`push` で始まったもの (`event`) で、`completed`・`success` であることを確かめる。固定したファイル (llvm-mingw・z3・Open SDK) のキャッシュのキーは `dist-pins-v2-<pins.toml のハッシュ>` で、**ジョブが取る固定ファイルの集合が変わったら版 (v2) を上げる** (キーは不変なので、v1 で llvm-mingw だけを保存したキャッシュは、z3 と SDK を毎回取り直して二度と保存しなくなる。最初の走りの 53110471930 がそうなった)。そのキャッシュの保存は `continue-on-error` なしで、`!cancelled() && steps.pins.outcome == 'success' && steps.pins.outputs.cache-hit != 'true'` の条件でビルドが失敗したときも行う (復元のステップが成功していないと `cache-hit` が空になり、空のキャッシュを不変のキーで保存してしまうので、成功したときだけ) (`dist-archive.py` は大きさと SHA-256 を確かめてからでないとキャッシュに移さず、使うたびに確かめ直す)。ステップの要約は、ブランチを、コードの囲みの外で `._/-` と英数字以外を `?` にして出す。`ci.yml` のこのジョブも、`release.yml` と同じ規則の中にある: 書き込みの権限も秘密もなく、アクションは `ci.yml` の他のジョブと同じ SHA で固定し、値は `env:` で渡す。`check-release-workflow.py --ci` が `ci.yml` から読むのは `uses: <アクション>@<SHA>` の行の SHA だけである。

**静的な検査 (`scripts/check-release-workflow.py`、ADR-428。CI の別の段ではなく `tests/dist.rs` が動かす):** 厳しい YAML の部分集合 (ブロックの写像と列・素の値か引用した値・`|` のブロック・`needs` と `tags` の `[a, b]`) だけを読み、アンカー・エイリアス・タグ・他の流れ形・`>` のブロック・タブ・重複したキーなど、知らない構文は **失敗にして飛ばさない**。

**文字:** ファイルはバイト列として読み、UTF-8 として厳密に復号する (UTF-8 でないバイトは `FAIL parse`)。改行は変換しないので、CR は見える (CRLF のファイルは `FAIL parse: line 1: a carriage return`。タブも `FAIL parse: line N: a tab character …` で、ほかの拒む文字と同じく行番号が付く)。Unicode の一般カテゴリが `Z` か `C` で始まる文字は、空白 (U+0020) と `\n` 以外すべて、行番号つきの `FAIL parse` で拒む。コメントの中も含む。U+2028・U+2029・U+0085 はこの部分集合の読み手には普通の文字だが、YAML の読み手と GitHub はそこで行を分けるので、キーをコメントや素の値や `|` のブロックの中に隠せてしまう。NBSP などの Unicode の空白は Python の `strip()` が落とすが YAML は落とさない。タブ・CR・他の制御文字・BOM・幅のない文字・双方向制御文字も同じ。本物の `release.yml` (コメントに `§` だけ) は通る。

規則:

- (a) 全体の権限がちょうど `contents: read`。
- (b) `contents: write` は `publish-release` の 1 ジョブだけ。`packages`・`id-token`・`attestations` の write は `publish-image` (FEAT-0348) だけ。`write-all` と他の write はなし。
- (c) `uses:` は 3 つの `actions/*` だけで、40 桁の小文字の SHA が `ci.yml` と同じ。
- (d) write のあるジョブは `scan`・`test` を `needs` し、環境 `release` を持ち、`if` が `github.event_name == 'push'`・`startsWith(github.ref, 'refs/tags/cirkalang-v')`・`needs.plan.outputs.publish == 'true'` を、最上位の `&&` の項として要求する (`||`・`!`・`inputs.`・`workflow_dispatch` は拒む)。
- (e) トリガーは `push` の `tags: [cirkalang-v*]` (`branches` なし) と `workflow_dispatch` だけ。
- (f) `cancel-in-progress` は false。
- (g) `secrets` という語がどこにもない (`secrets.X`・`secrets['X']`・`toJSON(secrets)`・キー。`\bsecrets\b`)。write のあるジョブと `plan` の外では、`github` コンテキストは `github.<名前>` (`<名前>` は `token` でない。大文字小文字を問わず、ドットのまわりの空白は可) の形だけ。添字 `github[…]` (`github[format('{0}', 'token')]` など)・`github.*`・裸の `github` (`toJSON(github)`・`${{ github }}`) はトークンの使用とみなして拒む。`${{ }}` の中すべてと、すべての `if` の値全体 (`${{ }}` がなくても式) を調べる。`GITHUB_SHA` や `${{ }}` の外の `github.com` は式でないので対象外。
- (h) write のあるジョブとその `steps`、それが (間接に) `needs` するジョブの `if` に `always()`・`failure()`・`cancelled()` がない (落ちた、または取り消された `scan`・`test` を通してしまうため)。
- (i) `continue-on-error` がどこにもない (落ちた `scan`・`test` を緑にするため)。
- (j) `run`・`shell`・`working-directory` の値に `${{` がない (注入)。ステップ・ジョブの `defaults.run`・ワークフローの `defaults.run` のどこでも。値は `env:` で渡す。
- (k) ジョブと各ステップの `if` に `${{` があるなら、前後の空白を除いて、ちょうど 1 つの `${{ … }}` で、中に `${{` も `}}` もない。`${{ }}` のまわりに文字があると、GitHub はそれを式でなく **文字列** と見て、空でない文字列は真になる (例: `… && ${{ needs.plan.outputs.publish == 'true' }}`、`${{ success() }} || true`)。
- (l) ジョブの鎖: `scan` は `archives` を、`test` は `scan` を `needs` し、**`publish-release` 以外のどのジョブも `if` を持たない** (R8 が頼る)。`products` や `archives` の `if: false` は後のすべてのジョブを飛ばし、何も作らないまま実行が緑になる。安全側だが静かなので拒む。本物の `release.yml` にそのような `if` はない。
- (m) `m-key-case`: 構造のキーは小文字。対象は最上位と `on` の下のすべて、ジョブ id と各ジョブの写像、`permissions`・`defaults` (と `defaults.run`)・`concurrency`・`environment`・`strategy`、各ステップの写像。`env`・`with`・`outputs` の中のキーはワークフローが選ぶ名前なので、小文字の規則の対象外のまま (r と t が閉じた一覧に限る)。**この規則は GitHub がキーの大文字小文字をどう扱うかに依らない**: 小文字でないキーは (GitHub が同じに読むかどうかに関わらず) 拒み、`Continue-On-Error` や `Permissions` のような綴りで他の規則をすり抜けさせない。
- (n) `n-container-services`: どのジョブにも `container` も `services` もない (値は問わない。大文字小文字も問わない)。どちらも、ステップを (または、その隣で) 誰かが選んだイメージで動かす。
- (o) `o-runs-on`: どのジョブの `runs-on` も、検査の中の一覧にある名前の **素の文字列** だけ。一覧は今は `ubuntu-24.04` だけ (`release.yml` のジョブはすべてそこで動く。別のホステッド runner が要る単位は一覧に足す)。`self-hosted`・`ubuntu-latest` など一覧にない名前、列、写像 (`group:`・`labels:`)、`${{`、空の値、`runs-on` がないジョブはすべて拒む (`[a, b]` の流れ形は YAML の部分集合の外なので、規則の前に `FAIL parse`)。
- (p) `p-shell`: ステップの `shell` とジョブの `defaults.run.shell` は、ないか、ちょうど `bash` のどちらか。**ワークフローの `defaults.run.shell` は必須で、ちょうど `bash`** (ないと GitHub は `bash -e {0}` で動かし、`pipefail` がない)。GitHub は `shell: bash` を `bash --noprofile --norc -eo pipefail {0}` として動かし、他の値はユーザーが書いたコマンドになる: `bash -c true {0}` はすべてのステップを何もせず成功にし、`bash {0}` は `-e` と `pipefail` を落とす。`sh`・`pwsh`・`python`・`Bash`・この 2 つはすべて拒む。
- (q) `q-step-if`: **どのジョブの** どのステップにも `if` がない (`${{` の有無を問わない)。ステップの `if: false` はそのステップ (`publish-release` の和の確認や `scan` の stub) を飛ばし、ジョブは緑のまま通る。(h)・(k) はこれを拒まない。ステップの `if` が要る単位は、この規則を変える。`scan`・`test` 自体の `if` は (l) が拒む。
- (r) `r-env-names`: `env` の写像 (ワークフロー・ジョブ・ステップ) のキーはどれも、検査の中の固定の一覧にある名前で、比較は完全一致。今の一覧は `GH_TOKEN`・`GH_REPO`・`TAG`・`VERSION`・`LATEST` (本物の `release.yml` が使う名前。名前が要る単位は一覧に足す)。bash は `BASH_ENV` (コマンド置換も) と `SHELLOPTS` (`noexec`) をスクリプトの前に読むので、どの階層の `env` の 1 項目も、すべての `shell: bash` のステップを何も実行せずに `exit 0` させられる。`PATH` なども同じ。`env` が写像でない (`${{ fromJSON(…) }}` など) ものも拒む。
- (s) `s-env-files`: どの `run` の文にも `GITHUB_ENV` と `GITHUB_PATH` がない (大文字小文字を問わない)。そこへ書くステップは後のステップの環境や `PATH` を変える。**これは文字列の防護**: `run` の文面に合わせるだけで、事故を防ぐもの。名前を間接的に組み立てる `run` は防げない (`run` は何でもでき、その文面は査読する)。
- (t) `t-with-keys`: ステップの `with` のキーは、そのアクションの一覧にあるものだけ (完全一致): `actions/checkout` は `fetch-depth`・`persist-credentials`、`actions/download-artifact` は `name`・`path`、`actions/upload-artifact` は `name`・`path`・`if-no-files-found`。`repository`・`ref`・`token`・`ssh-key`・checkout の `path`・`run-id`・`github-token`・`pattern` などは、単位が足すまで拒む。`release.yml` は自分で作った成果物だけを使う (決定 D6) ので、別の run からのダウンロードは通してはならない。
- (u) `u-no-stand-ins`: どのキーにも値にも (`run` の文面を含めて) 語としての `stand-in`・`stand-ins` (大文字小文字を問わず、語のあいだは `-`・`_`・空白・なし。`outstanding` や `long-standing` のように長い語の中にあるものは数えない。失敗の表示は一致した行を出す) も `DIST_SCAN_PY_FOR_TESTS` もない。`scripts/dist-scan-archives.sh` は `--allow-stand-ins` を渡されたときだけ (`ci.yml` が、R7 の一覧が木に入るまで)、アーカイブから作った代わりの一覧で走査し、その変数があると `scripts/dist-scan.py` とは別の走査を走らせる (試験用)。Release はどちらも使ってはならない。(s) と同じく、事故を防ぐ文字列の防護で、語を間接に作る `run` までは防がない。

試験 `tests/dist.rs` (`misc`) は、本物の `release.yml` が通ることと、規則ごとに壊した写し (置き換えが 1 回で当たらなければ試験が落ちる) が落ちることを確かめる。`products`・`archives`・`scan`・`test` が stub で `exit 1` することの試験もある (R8 が外す)。

### 10.3 アクションの固定

- 使うのは `actions/checkout`・`actions/upload-artifact`・`actions/download-artifact` だけ。**今の `ci.yml` と同じ SHA で固定する** (版はコメントに書く)。
- Docker は runner の `docker`・`docker buildx` をそのまま使い、**第三者のアクションを足さない** (`docker/build-push-action` などを使わない)。GHCR へは `GITHUB_TOKEN` を標準入力で `docker login` に渡す。Release は runner の `gh` を使う。
- 将来アクションを足すときは、40 桁の SHA で固定する。

### 10.4 SHA-256

- 各アーカイブの `<名前>.sha256` は `sha256sum` の形式 (`<hash>  <名前>`)。`SHA256SUMS` は 3 つの全部。
- `publish-release` は、付けたあとに Release から取り直して `sha256sum -c` で確かめる。

### 10.5 公開の前の検査 (`scripts/dist-scan.py`)

アーカイブを展開したものと、イメージのファイルの一覧 (`docker export` 相当) に対して、すべて通ったときだけ次へ進む。

1. **許す一覧。** `dist/manifest.txt` の許すパス (と許すパターン。アーカイブごと・`light`・`full` ごとに分ける) 以外のファイルがあれば失敗にする。これがいちばん強い歯止めである。
2. **入れないファイル。** `.env`・`.env.*` (`.env.sample` も)・`.git`・`docs/artifacts/`・`target/`・`_build/`・`*.pem`・`id_*`・認証の情報。
3. **局所のパスとホストの情報。** 私たちが作ったファイルの中身 (バイナリは文字列) に、`/home/<名前>`・`/Users/`・`C:\Users\`・IPv4 のアドレス・ssh のホスト名とユーザ名の形があれば失敗にする。許すのは `/app/`・`/work/` と、ライセンス文・例題の中の一般的な記述だけ。`CIRKA_REMOTE_*` の変数名は、`.env.sample` を含めないので、そもそも入らない。**SHA-256 で固定した外部のファイル** (LLVM の道具・共有ライブラリ・mingw-w64 の部品・Open SDK の木など。`dist/external.files.sha256` に、パスと SHA-256 を、固定した配布物から作って持つ) は、**この文字列の検査から外し、ハッシュの一致だけで調べる**: 一覧に載るパスのファイルのハッシュが一致することと、一覧にないファイルがないこと。外部のバイナリには、作った人の `/home/...` のパスや、IPv4 に見える版の番号が入っていることがあるため。
4. **Microsoft・Apple のファイル。** (a) 名前: `libcmt*.lib`・`libucrt.lib`・`libvcruntime.lib`・`kernel32.lib`・`msvcrt*.lib`・`vcruntime*.dll`・`msvcp*.dll`・`*.sdk` (許すのは下の Open SDK の木だけ)・`MacOSX*`・`*.tbd` (同じ)。(b) **許す一覧とハッシュ:** Open SDK の木は、固定した配布物 (SHA-256 を確かめたもの) から作る **一覧 `dist/open-sdk.files.sha256` (パスと SHA-256)** とだけ一致してよい。`lib/cirka/sysroot/macos/` の下に、一覧にないファイル、または一覧と違うハッシュのファイルがあれば失敗にする。(c) **Apple の SDK のハッシュ:** `docker/Dockerfile.macos` のベースイメージの `MacOSX11.3.sdk` の全ファイル (配布のビルドの上にあるもの) と、CI の `ci-cross` が取った SDK がその場にあれば、その全ファイルの SHA-256 を一覧にする。**一覧 (b) にないファイルが、この一覧と同じハッシュなら失敗にする。** Open SDK のヘッダは Apple の公開ソースから来るので、Apple の SDK のファイルと **同じバイト列になりうる**。そのため (b) に載るファイルは (c) より先に許し、(b) に載らないものだけ (c) で拒む。(d) **`.lib`・`.a` のメンバーと PE の中身:** Microsoft の CRT のオブジェクト (メンバー名が `libcmt`・`libucrt`・`libvcruntime` などの由来) や、Microsoft の著作権表示の文字列がないこと。`cirka.exe` の import 表に `VCRUNTIME*`・`MSVCP*`・`msvcrt.dll` がないこと。
5. **秘密の形。** トークン・秘密鍵の形の文字列。
6. **ライセンス。** §8.4 の一覧の全部の文が `share/licenses/` にあること。アーカイブの種類 (`linux`・`windows`・`macos`) では、`--licences` の中身に関わらず、§8.2 の表の文と `README.txt` が、それぞれ空でない通常のファイルとしてあること (足りないパスごとに 1 行、パスを挙げて失敗にする。下の「6・6a・6b」)。
6a. **軽いイメージにクロスのファイルがない。** `light` のファイルの一覧に、windows・macos のランタイム・`lib/cirka/sysroot/`・mingw-w64・Open SDK・クロスだけが要るリンカがあれば失敗にする (許す一覧 `dist/manifest.txt` が `light` 用と `full` 用に分かれる)。
6b. **glibc と libstdc++ の下限。** すべての ELF の `GLIBC_2.x` の最大が 2.34 以下 (§6.1。`cirka`・ランタイムの実測で緩めるときは、FEAT-0347 が理由を書く)、`GLIBCXX_3.4.x` の最大が 3.4.30 以下、`CXXABI_1.3.x` の最大が 1.3.13 以下 (§6.1。Linux のアーカイブで `readelf` で読む)。`GLIBC_`・`GLIBCXX_`・`CXXABI_` で始まるが数の版でない名前 (`GLIBC_ABI_DT_RELR`・`GLIBC_PRIVATE`・`CXXABI_TM_1` など) は、名前を挙げて失敗にする。
7. 検査そのものの試験 (`tests/dist_scan.rs` 相当、`misc`): 禁止のファイルや文字列を入れたダミーの木が失敗すること。

**作ったとおり (FEAT-0347 R2、`scripts/dist-scan.py`。上の 1〜7 に足す)。** 同じ説明をスクリプトの頭にも書いた。項目 3 の形の文字列は、スクリプトも試験も、実行のときに部品から組み立てる (私たちの push の前の走査が、追加した行にその形を見つけて止めるため)。

- **呼び出し:** `python3 -I -B scripts/dist-scan.py --tree DIR --kind linux|windows|macos|light|full --manifest FILE --external FILE --open-sdk FILE --open-sdk-symlinks FILE --licences FILE [--apple-sdk FILE] [--readelf PATH]`。`--tree` は、展開したアーカイブか、展開したイメージのインストール先。イメージを木にする方法は FEAT-0348 の仕事で、ファイルの一覧を読む別の形は持たない。木は記号リンクをたどらずに歩く。
- **出力:** 失敗は 1 件 1 行の `FAIL <検査> <パス>: <理由>`。検査の名前は `1`・`2`・`3`・`4a`・`4b`・`4c`・`4d`・`5`・`6`・`6a`・`6b`・`links`。そのあとに、通った検査ごとの `ok <検査>`、当てはまらなかった検査 (`--apple-sdk` がないときの `4c`、`light` でないときの `6a`) の `skip <検査>`、要約の 1 行が続く。1 つの検査の失敗の行は 100 行まで (残りは `FAIL <検査> -: <n> more not listed`)。
- **照合した中身は出力しない。** 出すのは検査・パス・一致の種類・バイトの位置だけである。R8 が公開の CI のログで動かすので、見つけたパスや秘密をそのまま載せると、検査が漏らすことになる (`.lib` のメンバーは番号で言う)。パスは ASCII だけにし、制御文字と ASCII 以外は `\uXXXX` に直す (ファイル名が行を偽造できない)。
- **終了コード:** 0 は、全部の検査が通ったときだけ。1 は、1 つでも失敗があるとき。2 は使い方と入力の誤り (一覧や許す一覧の欠落と形の誤り、木がディレクトリでない、ELF があるのに `readelf` がない)。`readelf` がないことは 2 で、検査を飛ばして通すことはしない (ELF がなければ `readelf` は使わない)。
- **許す一覧 (`--manifest`):** 節 `[linux]`・`[windows]`・`[macos]`・`[light]`・`[full]`。1 行に 1 つの型。`#` で始まる行と空行は無視する。**1 行がそのまま型** (名前に空白があってよい。Open SDK の名前の 11 個がそうである)。型は木の根からのパスで、`*` は 1 つの成分の中だけに当たり、最後の `/**` はディレクトリの下のすべてに当たる。ほかの記号はない。`--kind` の節だけを使い、その節がなければ 2。本物の `dist/manifest.txt` は R7 が書く。
- **ハッシュの一覧 (`--external`・`--open-sdk`・`--apple-sdk`):** `sha256sum` の形 (小文字の 16 進 64 桁、空白 2 つ、パス。パスに空白があってよい)。`--external` のパスは木の根から。`--open-sdk` のパスは `dist/open-sdk.files.sha256` と同じ `./<パス>` で、`lib/cirka/sysroot/macos/MacOSX11.3.sdk/` からの相対。`--apple-sdk` はハッシュだけを使う。`--open-sdk-symlinks` は `dist/open-sdk.symlinks` の形 (`./<パス> -> <リンクの文字列>`)。`--licences` は 1 行に 1 つ、`share/licenses/` からのパス (`#` の注釈と空行は無視)。
- **1・2:** 許す一覧はファイルと記号リンクに当てる (ディレクトリには当てない)。入れないファイルの名前は、すべての項目 (ディレクトリも) の名前で見る: `.env`・`.env.*`・`.git`・`.ssh`・`.aws`・`.docker/config.json`・`.netrc`・`.git-credentials`・`.npmrc`・`.pypirc`・`*.pem`・`*.key`・`*.p12`・`*.pfx`・`id_*`、ディレクトリの `docs/artifacts`・`target`・`_build`。
- **3・5:** 文字列の検査は、`--external` になく、4b も通さなかったファイルだけにする (私たちのファイル)。形は項目 3 のもの (局所のパス・IPv4・ssh の `user@host`) で、IPv4 は 4 つの部分がそれぞれ 0〜255 で、数字と点の長い並びの中でないもの。ssh の形は、`user@host.tld`・`ssh [オプション] user@host`・`user@host:<パス>`。`share/licenses/` の下と、`examples` というディレクトリの下は、ssh の形だけを見ない。秘密の形 (検査 5) は同じファイルに当て、秘密鍵の見出し・GitHub のトークン (`ghp_` の仲間・`github_pat_`)・クラウドのアクセスキー ID (AWS・Google の API)・Slack のトークンを探す。記号リンクは、対象の文字列を検査 3 にかける。`--external` のファイルは、一覧にあるパスのものだけ、ハッシュの一致を見る (合わなければ `3`。一覧にあって木にないパスは失敗にしない。1 つの一覧が複数のアーカイブを覆うため。一覧にあって通常のファイルでないものは失敗にする)。
- **4a〜4d:** 名前は大文字小文字を区別しない。`libucrt*.lib`・`libvcruntime*.lib` は、デバッグ版の名前を含めるために、項目 4 の名前を広げたもの。`*.sdk`・`MacOSX*`・`*.tbd` は、4b が通すエントリーだけ許す。4b は、`lib/cirka/sysroot/macos/` の下のすべてのエントリーを、`MacOSX11.3.sdk` 自身とその下のディレクトリ、`--open-sdk` に同じハッシュである通常のファイル、`--open-sdk-symlinks` に同じリンクの文字列である記号リンクのどれかにする。一覧にない記号リンクは `4b` と `links` の両方で落とす。4c は、4b が通さなかった空でない通常のファイルで、ハッシュが `--apple-sdk` にあるものを落とす (空のファイルのハッシュは見ない)。4d は、`.lib`・`.a`・PE (マジックの `MZ` と PE の署名) のすべてに、外部のものも含めて当てる。`.obj` のメンバーの名前 (GNU と BSD の長い名前をたどる) に `vctools`・`crts`・`libcmt`・`libvcruntime`・`libucrt`・`vcruntime`・`msvcrt` のどれかがあるもの、メンバーと PE の中の Microsoft の著作権表示 (ASCII と UTF-16LE。「copyright」か記号の近くの社名)、PE の import 表 (遅延の表も) の `VCRUNTIME*`・`MSVCP*`・`msvcrt.dll` を落とす。メンバーの名前の規則は狭くしてあり、mingw-w64 の import ライブラリ (`.a` の `.o` のメンバー) は名前だけでは落ちない。PE と `.a` の読み方は `scripts/check-cross-artifacts.py` のもので、パスで読み込む (`python3 -I` では `scripts/` が `sys.path` にない)。
- **6・6a・6b:** 6 は、一覧の各パスが `share/licenses/` の下の空でない通常のファイルであること。**アーカイブの種類 (`linux`・`windows`・`macos`) は、これに加えて (FEAT-0347 R7a、一覧 `--licences` に何があっても)、次の各パスを空でない通常のファイル (記号リンクは通常のファイルではない) として求める:** `README.txt`、`share/licenses/cirka/LICENSE-MIT`・`LICENSE-APACHE`、`share/licenses/rust/COPYRIGHT-library.html` と、`share/licenses/rust/licenses/` の直下の空でないファイルが 1 つ以上、`share/licenses/llvm-project/<部分>/LICENSE.TXT` (linux: llvm・clang・lld・compiler-rt・libunwind、windows: それに libcxx・libcxxabi、macos: llvm・clang・lld)、mingw-w64 の 6 つの文 (linux と windows。macos は `lib/cirka/sysroot/x86_64-w64-mingw32` があるときだけ)、`share/licenses/z3/LICENSE.txt` (`libexec/` の直下に名前が `z3` で始まるものがあるとき)、`share/licenses/zig/LICENSE` と `share/licenses/zig/musl-COPYRIGHT` (macos の種類、と、どの種類でも `bin/` か `libexec/` の下の通常のファイルに zig の compiler_rt の記号の名前 (バイト列 `compiler_rt.<モジュール>.<関数>`: モジュールは小文字・数字・`_` が 1 字以上、そのあと `.` と英字か `_`) があるとき。そのファイルのパスも、見つけた文字列も、出力に出さない。CI の実行 53130373878 (R7a の最初の実行で、その後の修正の前のもの。修正も作り直しも製品のバイナリは変えず、変えたのはスクリプトと文だけである) の本物のアーカイブでは、macOS の `bin/cirka` だけが合い、Linux と Windows のアーカイブのどのファイルも合わない (`bin/`・`libexec/` の通常のファイルは 10・9・12 個)。`light`・`full` は `--licences` だけ)、Open SDK の 9 つの文 `share/licenses/open-sdk/` の `SOURCE-OFFER.txt`・`README.LICENSE.txt`・`LICENSE`・`LICENSES.md`・`libiconv/COPYING.LIB`・`libiconv/head-of-iconv.h.txt`・`libiconv/head-of-libcharset.h.txt`・`libiconv/head-of-localcharset.h.txt`・`ncurses/head-of-curses.h.in.txt` (linux と macos。windows は `lib/cirka/sysroot/macos` があるときだけ)。**SDK の木の写し:** 木に `lib/cirka/sysroot/macos/MacOSX11.3.sdk/usr/share/licenses/open-sdk/` があれば、その各通常のファイル `<相対パス>` について `share/licenses/open-sdk/<相対パス>` を、同じバイトの通常のファイルとして求める (欠落は `missing`、通常のファイルでなければ `not a regular file`、違えば `differs from the Open SDK's own copy`。上の 9 つのパスと重なるものは 1 行だけ)。足りないパスは 1 つずつ `FAIL 6 <パス>: missing (<理由>)` (空なら `empty`、通常のファイルでなければ `not a regular file`)、`rust/licenses/` に文がなければ `FAIL 6 share/licenses/rust/licenses: holds no licence text (…)`。`light`・`full` (イメージ。FEAT-0348) は今までどおり `--licences` だけ。6a は `--kind light` だけで、`lib/cirka/sysroot/` の下・`lib/cirka/rt/` の windows と macos のランタイム・clang のリソースディレクトリの `windows` と `darwin`・名前に `mingw` があるもの・Open SDK (`MacOSX*`・`*.sdk`・`*.tbd`・`open-sdk`)・`ld64.lld`・`lld-link` を落とす。6b は、マジックが ELF のすべてのファイル (外部のものも含む) に `readelf -V --wide` をかけ、必要とする版だけを読む (`Version needs section` の行の後の、`File:` の行の下の各項目の `Name:`。`Version definition section` のファイル自身が定義する版は数えない)。`GLIBC_2.x` の最大が 2.34 以下、`GLIBCXX_3.4.x` の最大が 3.4.30 以下、`CXXABI_1.3.x` の最大が 1.3.13 以下であることを、成分ごとに数で比べて確かめる (`2.4` は `2.34` より小さく、`1.3.9` は `1.3.13` より小さい)。`GLIBC_`・`GLIBCXX_`・`CXXABI_` で始まるが数の版でない名前は、名前を挙げて失敗にする (`GLIBC_ABI_DT_RELR` は「glibc 2.36 以降を要る」と言う)。`GCC_*` など他のライブラリの名前はそのままで、`check-cross-artifacts.py linux` の ok の行が、最大の `GCC_` を情報として出す。読み取りは `Readelf.needs` 一つで、`dist-scan.py` と `check-cross-artifacts.py linux` が使う (3 つの最大・拒む名前・エラーを返す)。
- **links:** 装置・FIFO・ソケットを落とす。記号リンクは、絶対のもの・空のもの・対象を、置かれたディレクトリから字面で解いて木の外に出るものを落とす。
- **試験 (R7a の 6):** `scan_passes_the_complete_tree_of_each_archive_kind` (3 つの種類の完全な木が通る。z3 があるときはその文も置く)・`scan_names_each_text_that_an_archive_kind_lacks` (種類ごとに、求める文を 1 つずつ抜いて、その 1 行だけが落ちる。`SOURCE-OFFER.txt`・libiconv の文・Rust の著作権ファイルを含む)・`scan_refuses_the_named_texts_of_r7a_each_with_its_own_path` (z3 があって文がない木を含む)・`scan_refuses_a_text_that_is_empty_a_link_or_a_directory`・`scan_asks_the_other_kinds_for_only_what_they_hold`・`scan_asks_for_zigs_texts_of_the_macos_kind_and_of_any_tree_with_a_compiler_rt_name` (macos の種類は 2 つを求める。Linux の木は名前があるときだけ求め、`bin/` と `libexec/` の外の名前・モジュールか関数のない形・大文字は求めない。出力に名前もパスもない)・`scan_requires_the_open_sdks_licence_tree_again_under_share_licenses_byte_for_byte` (SDK の木の 71 ファイルそれぞれ。欠落・1 バイトの違い・長さの違い・記号リンク)。`tests/dist.rs` の `Case::new` は 3 つの種類の文をすべて置いた木で、`light` は mingw-w64 と Open SDK の文を外す (6a が落とすので)。
- **試験 (項目 7):** `tests/dist.rs` (`misc`) が、木とその一覧を一時のディレクトリに作って動かす (`tests/dist/make_inputs.py` が、最小の ELF・PE・`ar` の書庫・Open SDK の木を作る)。`.env`・私たちのファイルの局所のパス・`libcmt.lib`・Microsoft の CRT のメンバーを含む `.lib`・Open SDK の一覧にない Apple のファイル・一覧と名前が同じでハッシュが違うもの・一覧にない Apple と同じバイト列・許す一覧にないファイル・ライセンス文の不足・`GLIBC_2.36` を要る ELF・`GLIBCXX_3.4.31` を要る ELF・`CXXABI_1.3.14` を要る ELF・`GLIBC_2.34` の隣に `GLIBC_ABI_DT_RELR` (ほかに `GLIBC_PRIVATE`・`CXXABI_TM_1`) を要る ELF (偽の `readelf` で、必要とする版の節を出力させ、定義の節の `GLIBC_2.99` は数えないことも確かめる)・秘密の形・`VCRUNTIME140.dll` を import する PE・木の外を指す記号リンク・`light` のクロスの部品が、それぞれの検査で落ち、Open SDK の木そのもの (本物の `dist/open-sdk.files.sha256` と `dist/open-sdk.symlinks` の名前で、中身はダミー) と正しい木が通る。固定した外部のファイルは、CI のランナーのホームのパス (項目 3 の形) と IPv4 に見える版の番号を含んでも、ハッシュの一致で通り、1 バイト変えるとハッシュの不一致 (`3`) でだけ落ちる。`readelf` は CI のイメージ (binutils) にあり、試験はそれを確かめて、ないときは飛ばさずに落ちる。

**修正の 1 回目 (FEAT-0347 R2 の修正。レビューで動かして見つかった穴。上の「作ったとおり」に足す)。**

- **6b:** `readelf` が標準エラーに何か書いたか、0 以外で終わったときは失敗にする。実行ファイルと共有オブジェクト (`ET_EXEC`・`ET_DYN`) で、セクションヘッダが 0 個のもの、またはセクションヘッダの表がファイルの終わりを越えるものも失敗にする (`readelf` の前に Python で見る)。 読み取りは**閉じて失敗する**: ELF に `SHT_GNU_verneed` (`.gnu.version_r`) のセクションがあるとき、出力に `Version needs section` の行がなければ (翻訳された `readelf` など)、`File:` の行ごとに下の `Name:` の数が `Cnt:` と違えば、`Name index:` の行 (binutils が名前のオフセットの不正に出す) があれば、失敗にする。そのセクションがないファイルは従来のまま。`Version needs section` の行の個数 (`contains N entry/entries:`) も読み、行になければ、また `File:` の行の数が N と違えば (`contains 0 entries` で `File:` の行が 0 個なら通る)、同じく「readelf's version needs are not recognised」で失敗にする (修正 4)。認識できない `readelf` の出力には、6b は常に失敗で応える。`Readelf.needs(path, data=None)` は、呼び手がファイルのバイトを持っているとき (`check_6b`・`check-cross-artifacts.py linux`) それを受け取り、ファイルを 2 度読まない。
- **links:** 対象は、置かれたディレクトリから 1 成分ずつ、木の実際のファイルに `lstat` をかけて解く。記号リンクの成分は、そのリンクの対象の成分に置き換える (そのリンクのあるディレクトリから)。OS には記号リンクをたどらせず、本物のディレクトリだけを組み立てる道に入れる。40 回より多くたどる (ループ)・`..` が根の外に出る・たどる途中に絶対のリンクがある・成分がない (宙に浮いたリンク) のどれも `links` で落とす。
- **2・4a:** 各成分を、小文字にして末尾の `.` と空白を落とした形で比べる (Windows が展開したときの名前)。`.ENV`・`Id_rsa`・`.env ` (末尾に空白)・`k.PEM.` は項目 2 の名前として、`libcmt.lib.` は 4a の名前として落ちる。4b の Open SDK の木の許しは変えない。
- **3 (圧縮):** 3 が読むファイルが、gzip・zip・xz・bzip2 (`BZh` と数字)・zstd・7z・lz4・rar・compress・lzip のマジックで始まれば、「圧縮してあり、中身を調べられない」として落とす。3 が読む ELF で、`SHF_COMPRESSED` のセクションか `.zdebug` で始まる名前のセクションがあるものも落とす。私たちのファイルには圧縮したものはない。
- **3 (形):** 局所のパス・macOS と Windows のユーザのディレクトリの形は、各区切りを `\` と `/` の 1 個以上にする (エスケープした文字列の二重の `\` と、JSON の `\/` を捕まえる)。PE には、3 と 5 を UTF-16LE の文字列にも当てる (印字できる ASCII が 4 文字以上続き、それぞれに `\0` が付くもの。どの位置から始まってもよい。出す位置はファイルのバイト位置)。IPv4 の各部分は、先頭の 0 を許す (1〜3 桁、値は 255 以下)。数字と点の長い並びの中のものは、今までどおり当てない。
- **3 (ssh の形):** `login@host` を、次の 3 つのどれかで落とす。(a) 直後に `:` とその次の 1 文字 (空白・`@`・`:` 以外) がある (scp・rsync・git の宛先)。(b) 同じ行の中 (改行を含まず、200 バイトまで) で、`ssh`・`scp`・`sftp`・`rsync` の語か `ssh://`・`sftp://` より後にある。(c) 単独の語で、host に点がなく、login は `[a-z_][a-z0-9_-]*`・host は `[a-z0-9][a-z0-9-]*` の小文字だけ (`t@Leaf` のようなコードの型は当たらない)。左隣は先頭・空白・引用符・`(`・`=`・`,`、右隣は終わり・空白・引用符・`)`・`,`・`;`。(a)(b) の外の、点のあるドメインのメールアドレスは通す。`share/licenses/` と `share/examples/` だけが ssh の形を見ない (ほかの場所の `examples` というディレクトリは見る)。
- **4d:** `!<arch>` で始まるファイルは、拡張子によらず (`.rlib`・拡張子なしも) 書庫として読む。GNU の `/N` の名前で `//` の表がないもの、N が表の外のものは「読めないメンバー名」として落とす。COFF と GNU の長い名前は、最初の `\0`、または `/` と改行で終わる (llvm-lib は NUL で終わる名前を書く)。薄い書庫 (`!<thin>`) は、メンバーがファイルの中にないので落とす。著作権表示は、`(c)` と `©` (UTF-8 と UTF-16LE) のあとの社名も、大文字小文字を区別せず当てる。
- **試験:** `tests/dist.rs` に、上の 1 つずつの穴の試験を足した (`scan_refuses_an_elf_with_a_broken_section_header_table`・`scan_resolves_symlinks_component_by_component`・`scan_compares_names_as_windows_unpacks_them`・`scan_refuses_compressed_files_whose_content_it_cannot_read`・`scan_reads_escaped_separators_and_the_utf16_strings_of_a_pe`・`scan_applies_the_three_cases_of_the_ssh_form`・`scan_reads_an_ipv4_address_with_leading_zeros`・`scan_exempts_only_share_examples_and_share_licenses`・`scan_reads_the_long_names_of_an_archive`・`scan_reads_an_archive_by_its_magic_and_refuses_a_thin_one`・`scan_finds_the_short_forms_of_the_microsoft_copyright_in_a_pe`)。

### 10.6 公開の時期

Release とイメージは、(1) FEAT-0347・FEAT-0348 のチケットがレビューを通り、(2) `scan` と `test` が通り、(3) 所有者が許したタグが push されたとき**だけ**公開する。承認者を置く環境の承認は求めない (§10.2)。それまでは、`workflow_dispatch` の試験の実行でも、何も公開しない (成果物はワークフローの保存だけ)。

### 10.7 版とタグ

- 始まるタグ: **`cirkalang-v0.x.y` のすべて** (`x`・`y` は数字)。**1 以上の版 (`cirkalang-v1.0.0` など) は拒む** (仕様が固定されたあとの別の判断)。どのタグを打つかは、AGENTS.md の運用と所有者の許可に従う。**`release.yml` が main に入ったあとは、タグの push がワークフローを動かすので、版のタグ (`cirkalang-v0.0.N`) も含め、所有者の許可なしにタグを push しない。**
- **同じ版の Release がすでにあれば、`plan` が `already-released` で止める。上書きも、消して作り直しもしない。** 下書きの Release は `plan` のトークンには見えないので、`publish-release` の最初のステップが止める (§10.2)。
- **`latest` の判定 (`scripts/release-plan.py`、作ったとおり):** その版が、既存の **すべてのタグと Release の版より高い** ときだけ `latest=true`。比べる相手は `git ls-remote --tags` のタグ (`--tags` のファイル) と `gh release list` の Release (`--releases` のファイル。下書きは除き、件数の上限を 1000 にして、満ちたら失敗)。版は数の順に比べる (`0.1.10` は `0.1.9` より高い)。現在のタグは除く。Release のないタグも相手に入る (未公開でも高い版があれば `latest` を動かさない)。タグの形でない行は無視し、名指す。GitHub の Release の `latest` の印は、この値を `gh release edit --latest=` に渡す。
- イメージのタグ: 軽いイメージは `<version>` (例 `0.1.1`) と `latest`、クロスイメージは `<version>-cross` と `cross`。**タグを指定しない人が軽いイメージを得る。`latest` と `cross` は、上の判定が true のとき (その版が、すでにあるタグと Release のどれよりも高いとき) だけ動かす** (古い版の再ビルドや、遅れて打った古い系列のタグでは `latest` を動かさない)。**既存の版のタグを上書きしない**。
- イメージの名前: `ghcr.io/<owner>/cirka` (`<owner>` は `github.repository_owner` の小文字)。OCI のラベル (`org.opencontainers.image.source`・`version`・`licenses`) を付ける。パッケージの公開範囲は初回は非公開なので、所有者が公開に変える (**要確認**)。

## 11. 実装の単位

| 単位 | 内容 | 状態 |
|------|------|------|
| FEAT-0346 | この設計書 | done |
| D1 (ドライバ) | インストール後の配置の探し方 (道具・共有ライブラリ・ランタイム・z3・sysroot)、LLVM の主版の確認、`--no-default-config`、lld の別名の確認 (D1a が静的に済ませた: `ld64.lld` → `lld` の記号リンクを足す。§8.1) と、LLVM の道具の取り出し (§8.1)、`.env.sample` | todo (FEAT-0350) |
| D2 (ドライバ + ランタイム) | **mingw-w64 でのリンク** (§4.2。同梱の `ld.lld` の MinGW モードで Windows のプログラムをリンクして実行する確認を含む): (i) windows-gnu と (ii) msvc の IR・ABI のままライブラリと起動だけを替える形を小さく試して選ぶ。TLS・`__chkstk`・personality・`memcpy` の出どころ・BUG-0028 の順序・FFI のヘッダの扱い。`cirka.exe` の gnullvm でのビルド。ファイルごとのライセンスの確認 (§4.5)。`check-cross-artifacts.py` の mingw の検査 | todo (FEAT-0351) |
| D3 (ドライバ) | Linux から macOS へのリンク (`-isysroot`・`SDKROOT`・`ld64.lld` (`lld` への記号リンク。リンクした macOS のプログラムが D3 の検査を通る確認を含む)・署名・ADR-262 の更新)。ランタイムが使う libSystem の記号の一覧の試験。出力に SDK 由来のオブジェクトが入らない検査。Open SDK が使えないときの代案 (§5.2) の用意 | todo (FEAT-0352。実装と試験は `feat/p5-d3`、CI で確定。§5.10) |
| D4 (実機) | Open SDK でリンクしたプログラムを **本物の Mac** (arm64 と x86_64。今の手順 `scripts/mac-run-tests.sh`) で動かす。ランタイムの記号の存在・stub と SOURCES.md の突き合わせ・配布物の木のハッシュの再現を確かめる。配布物の木から `dist/open-sdk.files.sha256` を作る | todo (FEAT-0353) |
| D5 (ビルド用のイメージ) | `docker/Dockerfile.macos` の `MacOSX11.3.sdk` を Open SDK 11.3 で置き換えられるかの確認と、置き換え (引数で切り替え)。`check-cross-artifacts.py` の検査が同じ結果になること | todo (FEAT-0354。実装は書いた。CI の比較が残る、§5.8。FEAT-0347 の前に確かめる。うまくいかなくても公開は止めない) |
| D6 (CI の Windows、D2 のあと) | 今の CI の Windows のビルド (`docker/Dockerfile.windows`、cargo-xwin。Visual Studio のビルドツールの条件の下) を mingw-w64 に切り替えられるか調べ、切り替える | todo (FEAT-0355。D2 のあと。配布の公開の条件ではない) |
| FEAT-0347 | Release のワークフローとアーカイブ (`dist/`・`scripts/dist-*`) | todo (D1〜D4 = FEAT-0350〜0353 と、D5 (FEAT-0354) の確認に依存。D6 には依存しない) |
| FEAT-0348 | `docker/Dockerfile.linux`・`Dockerfile.dist` (`light` と `full`)・`docker-bake.hcl` と、2 つのイメージの試験 | todo (FEAT-0347、D1〜D4 = FEAT-0350〜0353 に依存) |

D1〜D6 は FEAT-0350〜0355 (2026-12-28 に起票)。D1〜D3 はコンパイラの実装で、AGENTS.md の作業フロー (テスト・ADR・設計書の更新) に従う。D2・D3 が通らない間は、アーカイブとイメージはその OS 向けの機能なしで作れる (OS ごとに外せる)。

## 12. Phase 7 での切り替え (ADR-409)

Phase 7 ([11-roadmap.md](11-roadmap.md) §5.4、FEAT-0349) は Rust のコードをすべて CirkaLang に移す。配布の中身も替わる。

- **替わるもの:** `bin/cirka` はセルフホストのビルド。**`lib/cirka/rt/` のランタイムも CirkaLang で書いたものに替わる** (最初は境界を変えず、同じファイル名・同じ配置・同じ flavour (release・debug・pic・pic-debug)。Rust のものと同じ試験で比べる)。
- **替わらないもの:** 配置 (§8.2)、アーカイブの名前、イメージの使い方。
- **7A の間は替わらないもの:** clang・lld・llvm-ar など (LLVM は C++ の外部の道具で、`cirka` が IR を渡す先であり、7A の移行の対象ではない)、z3、mingw-w64 の部品、Open SDK。clang・lld・llvm-ar と z3 は、7A のあとの段が置き換える (ADR-418〜420、[24-selfhost-evolution.md](24-selfhost-evolution.md))。mingw-w64 の部品と Open SDK の扱いは、7B-1 (PE32+・Mach-O のリンカ) の単位で決める。
  - 7B-1 (自前のネイティブバックエンドと内蔵のリンカ) が、clang・llvm・ld (lld) の役を置き換える。比べるために `--backend=llvm` は 7B-1 の門まで残す。
  - 7C (内蔵の SMT ソルバ) が z3 を置き換える。z3 は検証用の oracle `--smt=z3` として、任意で残す。
  - 7C が終わると、Linux のアーカイブとイメージは clang・lld・z3 なしで足りる (`FROM scratch` に `cirka` だけを置いて動く)。配置 (§8.2) とアーカイブの中身は、そのとき改める。
- **配布が種になる。** Phase 7 のブートストラップでは、各版を **前の版の配布物の `cirka`** でビルドする。公開された Release のアーカイブの SHA-256 を、リポジトリに種として固定する (`bootstrap/seed.toml` 相当。Phase 7 の単位が作る)。Rust も Cargo もない環境で全部がビルド・試験できることが、Phase 7 の完了の条件の 1 つである。
- 期間中は、同じタグの Release に Rust のビルドとセルフホストのビルドの両方の内容を **作って比べる** (公開するのは 1 つ。どちらかは Phase 7 の切り替えの単位が決める)。Rust のビルドは凍結のあと、タグで残す。
- 実行ファイルの `cirka` と同じく、`lib/cirka/rt/` のランタイムも置き換わる。配置・ファイル名・flavour が同じなので、`cirka` の探し方 (D1) は変わらない。
- `docker/Dockerfile.windows`・`Dockerfile.macos`・`Dockerfile` の Rust のステージは、Phase 7 の切り替えのときに、セルフホストの種から作る形に替わる。`docker-bake.hcl` の named context の形は変わらない。

## 13. 提案と、レビューの答え

最初の版 (2026-12-28) の提案に、査読者が答えた。承認されたものは決定になった。

| 提案 | 答え (2026-12-28) | この文書での扱い |
|------|-------------------|------------------|
| zig の `libSystem.tbd` を使わない。代案の順は、自分で生成する stub、`SDKROOT`、オブジェクトまで | 承認 | §5.2 |
| 対象は linux x86_64・windows x86_64・macos の 2 つの CPU (arm64 の Linux・Windows は含めない) | 承認。macOS の詰め方は 1 つの `macos-universal` (可能なら) | §8.3 |
| 新しい `docker/Dockerfile.linux` を足す | 承認 | §9.1。ただし 24.04 の開発用のイメージを基にせず、22.04 から作る (§6.1) |
| 試験と公開で同じ OCI の tar を使う | 承認 | §9.6 |
| 環境 `release` の承認を歯止めにする | **求めない** (承認者は置かない。歯止めは所有者が許したタグ) | §10.2・§10.6 |
| LLVM と z3 が残る | 査読側が所有者に伝える。Rust の `cirka` のコードではない外部の道具なので、残るものとして書く。xwin は入らなくなった。**所有者の決定 (2026-12-30、ADR-418〜420):** 7A の間は残る。7B-1 が clang・llvm・ld を自前のバックエンドとリンカに、7C が z3 を内蔵のソルバに置き換え、z3 は検証用の oracle `--smt=z3` に残す | §12 |

この文書の改訂 (査読の第 1 回) で変えたこと:

- Windows の既定を、xwin の取得から **mingw-w64 (UCRT)** に替えた (§3 の最初の行、§4)。
- 入口で `/work` の持ち主に降りる (§9.2)。配布した `cirka`・clang・lld の glibc の下限を 2.34 にする (§6.1)。`cirka` は 22.04 でビルドする。
- llvm-mingw の道具が動的であることと、`lld-link`・`ld64.lld` が欠けうることを D1 の確認にした (§8.1)。
- アーカイブの対象を、Linux のアーカイブとイメージだけがクロスビルドを約束する形にした。標準ライブラリのディレクトリは `lib_roots()` から取る (§8.2・§8.3)。
- タグは `0.x.y` のすべて、`latest` は最高の版だけ (§10.7)。外部の固定したファイルは文字列の検査から外し、ハッシュで調べる (§10.5)。

この文書の改訂 (D1a の最初の確認のあと、2026-12-30。ADR-422):

- `ld64.lld` を `lld` への記号リンクとして足す。Windows のアーカイブには `ld64.lld` も `lld-link.exe` も要らない (§8.1)。
- Linux のアーカイブの要件に、`GLIBCXX_3.4.30` (GCC 12 以降)・`libz.so.1`・`libzstd.so.1` を加えた。RHEL 9 は含まない (§6.1・§10.5)。
- Windows の z3 は公式の配布物を使わず、llvm-mingw でビルドする。失敗したら z3 なし (§3・§7・§8.1・§8.3)。
- z3 の版を 4.8.16 に決め、macOS は `llvm-lipo` で universal にする (§8.3)。Windows の `clang.exe` は `clang-23.exe` の呼び出し役で、両方を同梱する (§8.1)。

## 14. 不明と要確認の一覧

「不明」は条文や出どころを読めなかったもの、「要確認」は作業の中で測る・試すもの。

不明:
1. Apple の Xcode and Apple SDKs Agreement の条文 (Apple の SDK は再配布しない)。
2. zig の `libSystem.tbd` の由来とライセンス (使わない)。
3. Open SDK が「Apple のものを含まない」こと (作者の言明)、stub と SOURCES.md の一致、SOURCES.md の後半、`LICENSES.md` の所在 (D4 が配布物を開いて確かめる)。 **`LICENSES.md` は配布物の `usr/share/licenses/open-sdk/` にある (D3 の CI のログ。§5.6)。** **配布物の木の一覧 (`dist/open-sdk.files.sha256`・`dist/open-sdk.symlinks`) は D4 の単位 1 で作った (§5.3)。stub と SOURCES.md の突き合わせは Mac での確認とともに残る。**
4. APSL 2.0 で私たちに課される義務の範囲 (§5.6。原文を読み直す。必要なら法務)。
5. ランタイムの記号の 11.0 での存在のうち、`getentropy` の availability と、stub が `_Unwind_*` を持つか (§5.5)。 **答え (D3、§5.5): `getentropy` は `sys/random.h` で 10.12 から。`_Unwind_*` は Open SDK の stub にある (D3 の試験 `the_listed_symbols_are_in_the_open_sdk_stub` も CI で確かめる)。**
6. **mingw-w64 の入れる部品のライセンス:** (調べ済み: D2 の単位 4、§4.5) 入れる 14 ファイルに Cephes のメンバーが 10 (`libmingwex.a`。リンクの地図には出ない)、LGPL・Wine 由来のメンバーは 0。元の `.def` 20 個と、小さなソース 95 メンバーには表示がない。**決まったこと (レビュー、2026-12-31):** Cephes の 10 メンバーは抜く (その結果、long double の複素数関数 7 つが使えなくなる)、表示のないものは ZPL 2.1、`strtok_r`・Marshall・LLVM の文を足す。**残るもの:** 公開前の LLVM の部品 (`libunwind.a`・builtins) のメンバーごとの SPDX の確認 (FEAT-0347)、`cirka.exe`・`achc.exe` に入るメンバー (地図がまだない。§4.5 の追従)。

(解消したもの: 以前の 1〜3。Visual Studio のビルドツールの条文は査読者が読み、Windows の既定を mingw-w64 にしたので、配布には使わない。Microsoft のファイルを使わないので、`cirka.exe` の再配布の不明もなくなった。)

要確認 (作業で確かめる):
7. lld の arm64 のアドホック署名の動作と、OSXCross 本体を使わず `--target`・`-isysroot`・`-fuse-ld=lld` だけで足りること (D3 の試験と実機)。 **D3 の試験を書いた (§5.10。CI の結果で確定)。実機は D4。** **CI 52942542496 で、`--target`・`-isysroot`・`-fuse-ld=lld` だけのリンクが通り、arm64 の出力に署名があった。**
8. (答え済み: D1a、FEAT-0350 のメモ。§8.1) llvm-mingw の道具の閉包 (共有ライブラリを含む) と大きさ、`lld-link`・`ld64.lld` の代わりが得られるか、macOS の universal の道具。残りは、18 と 19 (実行しての確認)。
9. D2 で、(i) windows-gnu と (ii) msvc の IR のままの形のどちらを取るか (**2026-12-31 に (ii) に決まった**。§4.2・ADR-426) (TLS・`__chkstk`・personality・`memcpy`・数学関数の順序)。`cirka.exe` の gnullvm でのビルド。
10. 各配布物の実際の大きさ (FEAT-0347・FEAT-0348 が測る)。
11. 出力が動く glibc の下限 (見込みは 2.34)、配布した道具の下限の確認 (道具は最大 `GLIBC_2.34`、`GLIBCXX_3.4.30`。§6.1 で答えた。`cirka`・ランタイムが 2.34 に収まるかは FEAT-0347 が測る)。
12. `skopeo` が runner にあるか、`docker buildx bake` の `target:` が CI の Docker で使えるか (FEAT-0348 の最初の確認)。
13. 代案 C (自作の stub) を使うことになったときだけ: その `compatibility-version` の値 (実機で動くこと)。
14. 環境 `release` を `cirkalang-v*` のタグに限れるか、GHCR のパッケージの公開範囲 (所有者の設定)。
15. コード署名・公証・SmartScreen (所有者の開発者アカウント)。
16. (答え済み: D1a、FEAT-0350 のメモ。§8.3) z3 の版は 4.8.16 (4.8.12 は macOS arm64 がない)。Linux の z3 の glibc は、4.8.12 と 4.8.17 で最大 `GLIBC_2.29` を測った (4.8.16 は FEAT-0347 の検査が確かめる)。大きさは FEAT-0347 が測る。libclang は入れない (決めた)。
17. 入口 (`setpriv`) が rootless の Docker・Docker Desktop で想定どおりに動くこと (FEAT-0348 の試験)。
18. **z3 の `rlimit` の数え方が 4.8.12 と 4.8.16 で同じか** (未確認)。FEAT-0347 の公開の前の検査 (R8) が、アーカイブの z3 で z3 を起動する 4 つの組 (`tests/cirkalang/verify` を含み、`tests/achc/verify` ができればそれも) を流して比べ、違えば CI を 4.8.16 に移すかをコーディネータが決める (§8.3)。比べ方は、同じコミットで `ci-z3: 4.8.16` (と `ci-shards: lint,misc,unit,cirkalang-run,cirkalang-rest`) のある実行とない実行を 1 回ずつ走らせ、4 つの組 (`unit`・`misc`・`cirkalang-run`・`cirkalang-rest`) の結果を比べる (10-testing.md §6.6。FEAT-0347 R6b)。`tests/achc/verify` はまだ存在しない (aCHC の H6 は未着手) ので、今比べられる証明の試験は CirkaLang のものだけである。
19. **Windows の z3 を llvm-mingw でビルドできるか** (UCRT・libc++ を静的)。できなければ Windows のアーカイブは z3 なしで出す (§3・§7)。FEAT-0347 が確かめる。
20. **clang が macOS 向けに `ld64.lld` を探す動き** (`-fuse-ld=lld` で、`libexec/llvm/bin/` の `lld` への記号リンクが見つかるか)。D3 (FEAT-0352) まで未確認。 **D3 の試験を書いた (§5.10。開発用イメージの `ld64.lld` で。アーカイブの記号リンクは FEAT-0347)。CI の結果で確定。** **CI 52942542496 で確かめた (開発用イメージの `ld64.lld`)。**同じく、Windows のプログラムが `ld.lld` の MinGW モードでリンクして動くことは D2 (FEAT-0351) まで未確認。

## 15. 一次の資料 (2026-12-28 に読んだ)

- llvm-mingw: `https://github.com/mstorsjo/llvm-mingw` の README・`LICENSE.txt`、`https://api.github.com/repos/mstorsjo/llvm-mingw/releases/latest` (`20261215`、LLVM 23.1.8)。ビルドのスクリプトの既定 (`build-llvm.sh` の `LINK_DYLIB`、`strip-llvm.sh`) は査読者が読んだ。
- mingw-w64: `https://raw.githubusercontent.com/mingw-w64/mingw-w64/master/COPYING.MinGW-w64-runtime/COPYING.MinGW-w64-runtime.txt`。
- Microsoft: `https://www.nuget.org/packages/Microsoft.Windows.SDK.BuildTools.MSIX/1.3.20250314.1/License` (Windows SDK の使用許諾)。`https://go.microsoft.com/fwlink/?LinkId=2086102` → `https://visualstudio.microsoft.com/license-terms/mlt031519/` のページと、リンクされた docx (査読者が読んだ。SHA-256 `03c90f7595dd03827e3944af29c5647598a8ce3ef0c97d3e1f99342f73a786b1`)。
- xwin: `https://github.com/Jake-Shadle/xwin` の README・`src/main.rs`・`src/manifest.rs` (配布には使わない)。
- osxcross-open-sdk: `https://github.com/tpoechtrager/osxcross-open-sdk` の README・`docs/SOURCES.md`・`docs/BUILDING.md`・`docs/FEATURES.md`、リリース API (`c5f472a`)、`SHA256SUMS`、コミット API。
- APSL 2.0: `https://opensource.apple.com/apsl/`。
- Apple の公開ソースの availability: xnu の `spawn.h` と Libc の `time.h` の写し (opensource.apple.com)。
- LLVM: `https://api.github.com/repos/llvm/llvm-project/releases/latest` (`llvmorg-23.1.8`)。
- zig: `https://ziglang.org/learn/overview/`、`https://ziglang.org/download/index.json` (0.17.1)、`https://raw.githubusercontent.com/ziglang/zig/master/lib/libc/darwin/libSystem.tbd`、`https://raw.githubusercontent.com/ziglang/zig/master/LICENSE`。
- LLVM の lld の Mach-O: `https://reviews.llvm.org/D97994`。
- Apple: 使用許諾そのものは読めていない (§3)。
