# 23. 配布 (Release のアーカイブと Docker イメージ)

`cirkalang-v*` のタグを push すると GitHub の Release に OS ごとの `cirka` のアーカイブを付け、同じ成果物から作った Docker イメージを GHCR に置く。
利用者がすぐに試せること (イメージ 1 つで linux・windows・macos 向けにビルドできること) が目的である。
設計は FEAT-0346、Release のワークフローは FEAT-0347、イメージは FEAT-0348。設計判断は [00-overview.md](00-overview.md) の ADR-401〜ADR-409。

この文書は設計だけで、何も公開しない。公開は、配布の単位がレビューを通り、所有者が許したタグが push されたときに限る (§10.6)。

## 1. 今の状態 (調べたこと)

### 1.1 リンク

`cirka` は LLVM IR をテキストで書き、外部の道具で機械語にしてリンクする (07-backend.md §4、`crates/cirka-driver/src/native.rs`)。

- 呼ぶ道具は `Config` の `clang` (`CIRKA_CLANG`)・`opt`・`llc`・`ar`・`objcopy`・`nm` と、SMT の `z3` (`CIRKA_Z3`)。
  - 実行ファイルは `clang` 1 つでコンパイルとリンクをする。`opt`・`llc` はテストと診断だけ。ライブラリ (`staticlib`・`cdylib`) は `llvm-ar`・`llvm-nm`・`llvm-objcopy` も使う。
  - `bindgen` は共有ライブラリの libclang を読み込む (`CIRKA_LIBCLANG`)。
- 生成した IR は **clang と同じ LLVM の版でなければ読めない** (ADR-110、`CIRKA_LLVM_VERSION`。今は 23)。利用者の PATH の古い clang は使えない。配布が clang を含める最大の理由である。
- Linux (`x86_64-unknown-linux-gnu`): `clang -O3 out.ll -lm libcirka_rt.a -lm -lpthread -Wl,--gc-sections`。システムの glibc と、clang が GCC の導入先から見つける `crtbeginS.o`・`libgcc` を使う。
- macOS: `clang --target=<arm64|x86_64>-apple-macosx11.0.0 … -Wl,-dead_strip`。**その Mac の上でだけ** リンクできる。Linux からのリンクは今は誤り (`pipeline::check_linkable`、ADR-262)。
- Windows (`x86_64-pc-windows-msvc`): Linux の上で `clang -fuse-ld=lld` (lld-link) が、静的な CRT (`libcmt`・`libvcruntime`・`libucrt`) と kernel32・bcrypt の import ライブラリにリンクする。`CIRKA_WINDOWS_SDK_DIR` (xwin の配置) がなければ誤り (ADR-283、07-backend.md §4.2)。

### 1.2 クロスビルド (今の CI)

- `cirka`・`achc` の Windows 版は `docker/Dockerfile.windows` (cargo-xwin)、macOS 版は `docker/Dockerfile.macos` (cargo-zigbuild、universal2) で作る。`scripts/build-cross.sh` が `docker build --target artifact` と `docker cp` で取り出し、`scripts/check-cross-artifacts.py` が PE・Mach-O のヘッダ、import 表、コード署名を検査する。CI では `ci-cross:` の制御行があるときだけ動く (10-testing.md §6.3、ADR-252〜254、ADR-284、ADR-286)。
- `--runtime` で、ランタイム (`rt/x86_64-pc-windows-msvc/cirka_rt.lib`、`rt/<mac の triple>/libcirka_rt.a`。release と debug) も作る。`--tests` で Windows のテストの実行ファイル `tests-win/` を作る。
- **Microsoft の CRT と Windows SDK は xwin が `/xwin-cache` に取得し、成果物に入れない。** macOS の SDK (`MacOSX11.3.sdk`) はベースイメージ `messense/cargo-zigbuild` に入っていて、zig のリンカが libSystem の stub を読むのに使う。これも成果物に入れない。どちらの Dockerfile にも、その旨が書いてある。
- SDL3 (zlib ライセンス) と MoltenVK (Apache-2.0) は、サイズと SHA-256 を固定して取得し、成果物の `sdl3/`・`moltenvk/` に入れている (Mac の GUI の試験のため)。
- 通常の CI は `ci/**` ブランチの push だけで動く。タグを契機にするワークフローは今はない。

### 1.3 ランタイムが Windows の CRT から何を使うか

`cirka-runtime` は `no_std` の staticlib で、CRT の `/DEFAULTLIB` を書かない (07-backend.md §4.2)。ただし `sys/windows.rs` は **UCRT の関数を手で宣言して呼ぶ**。

- UCRT: `_read`・`_write`・`_close`・`_fstat64`・`_wstat64`・`_wunlink`・`_wmkdir`・`_wrmdir`・`_pipe`・`_open_osfhandle`・`_get_osfhandle`・`_setmode`・`_errno`・`_set_invalid_parameter_handler`・`memset` など。
- Win32: `kernel32` と `bcrypt` (`#[link]`)。
- 入口は CRT の `mainCRTStartup` で、ランタイムの C の `main` を呼ぶ。プログラムはランタイムが `CreateThread` で作る自分のスレッド (既定 512 MiB の予約) で走るので、PE のスタックの予約 (1 MiB) は効かない。
- これらの UCRT の関数はどれも `ucrtbase.dll` が輸出する。**静的な CRT (`libucrt.lib`) である必要はなく、Windows 10・11 に標準の UCRT の DLL にリンクしてもよい。**
- ランタイムは `+crt-static` で作る (`cfg(target_feature = "crt-static")`)。msvc の形のまま使うので変わらない (§4.4)。

### 1.4 ファイルの探し方

| もの | 今の探し方 | 配布のとき |
|------|-----------|-----------|
| 標準ライブラリ | `CIRKA_LIB_DIR` → `<cirka のある場所>/../lib/cirkalang` (`core/Prelude.cirka` があれば) → ソースの木 → チェックアウト (`crates/cirka/src/lib.rs` の `lib_dir`) | **そのまま使える** (インストール後の配置が既にある) |
| ランタイム | `CIRKA_RUNTIME_DIR` (`libcirka_rt.a`、`debug/`、`pic/`、`pic-debug/`、`tsan/`。Windows は `<triple>/cirka_rt.lib`) → 実行ファイルの祖先の `target/rt/release/libcirka_rt.a` → ソースの木 | **インストール後の配置の探し方がない。D1 で足す** |
| clang など | `CIRKA_CLANG` など (既定は PATH の `clang`・`llvm-ar`…) | **配置の探し方がない。D1 で足す** |
| z3 | `CIRKA_Z3` (なければ検証しない) | D1 で足す |
| Windows の SDK | `CIRKA_WINDOWS_SDK_DIR` | D2 で `CIRKA_SDK_CACHE_DIR/windows` の探し方と、受諾したときの取得を足す (§4.2) |

目標は、**環境変数なしで** アーカイブを展開した場所とイメージの中で動くこと。順番は「環境変数 → インストール後の配置 → 今までの探し方」とし、今までの動きは変えない。

### 1.5 バイナリに埋め込まれるパス

`lib_dir` は `env!("CARGO_MANIFEST_DIR")` を使うので、ビルドした場所のパスが `cirka` に入る。クロスビルドは Docker の `/app` で行うので、入るのは `/app/...` だけである。
公開の前の検査 (§10.5) は、`/app/` と `/work/` を既知の許す接頭辞とし、`/home/`・`/Users/`・`C:\Users\` を拒む。

## 2. 方針 (ADR-401)

- **同じ成果物。** `cirka`・標準ライブラリ・ランタイムは 1 回だけビルドし、アーカイブとイメージが同じものを取る。試験したものが公開される。
- **今の Rust の `cirka` で作る。** Phase 7 が終わるまでの配布は今のコンパイラ (Stage 0) のビルドで、次のタグの前に出す。Phase 7 の最後に中身がセルフホストのビルドに替わる (§12)。
- **Microsoft と Apple のファイルは配らない。** CRT・Windows SDK・Apple の SDK は、アーカイブにもイメージの層にも入れない。Windows は、利用者が受諾したときに利用者の側で取る (今の cargo-xwin と同じ仕組み、§4)。macOS は、出どころと各ファイルのライセンスが文書にある Open SDK (osxcross-open-sdk) を、コミットと SHA-256 で固定して同梱する (§5)。
- **保守的に選ぶ。** 再配布してよいか不明なものは入れず、利用者が自分で用意する形 (または最後のリンクをその OS でする形) にし、目標 (イメージですぐ試せること) に何が足りなくなるかを書く。
- **公開は最後の最後。** 試験・検査・環境の承認・タグの 4 つがそろったときだけ公開する (§10)。

## 3. ライセンスの調査

一次の資料を、**2026-12-28 に** 読んだ。読めなかったものと、読んでも決められなかったものは「不明」と書く。「不明」を「問題ない」と読み替えない。

| 対象 | 読んだ URL (2026-12-28) | 読めたこと | 状態 |
|------|--------------------------|-----------|------|
| Visual Studio のビルドツールのライセンス (xwin が受諾を求める文書) | `https://go.microsoft.com/fwlink/?LinkId=2086102` (xwin のソースの文面。移転先は `https://visualstudio.microsoft.com/license-terms/mlt031519/`、「Microsoft Visual Studio 2019 Remote Debugger, Stand-alone Profiler, Intellitrace, Snapshot Debugger, other Debuggers and Build Tools」の使用許諾) | ページは本文を持たず、docx のダウンロードへのリンクだけだった。**条文は読めていない** | **不明**。インストールの場所の制限 (Windows 以外のホストで使ってよいか)、再配布、第三者への提供の条文を読めていない。確かめる方法: 人が docx を読む |
| Windows SDK の使用許諾 | `https://www.nuget.org/packages/Microsoft.Windows.SDK.BuildTools.MSIX/1.3.20250314.1/License` (「MICROSOFT WINDOWS SOFTWARE DEVELOPMENT KIT (SDK) FOR WINDOWS 10」、EULAID:WIN10SDK.RTM.AUG_2018。NuGet に載る版であり、xwin が取る版そのものではない) | 1.a「自分の機器に何部でもインストールして使ってよい。目的は、Microsoft の OS で動くプログラムを設計・開発・テストすること」。1.c ビルドのマシンやサーバにも入れてよい。再配布してよいのは `REDIST.TXT` の一覧のコードで、`.lib` は「自分のプログラムとリンクした結果」だけ。「Microsoft の OS 以外で動かすために配布してはならない」。クロスコンパイルに触れる条文も、Windows 以外のホストを禁じる条文も **見つからなかった** | `.lib` を単体のファイルとして成果物・イメージの層に入れることは **できない** (読めた条文による)。利用者が Linux のホストで使うことが許されるかは **不明** (禁じる条文は見つからないが、許す条文も見つからない)。「使ってよい」とは書かない |
| xwin | `https://github.com/Jake-Shadle/xwin` (README、`src/main.rs`、`src/manifest.rs`、リリース API) | xwin 自体は MIT または Apache-2.0 (どちらか選べる)。リリース 0.10.0 (2026-08-12): `x86_64-unknown-linux-musl` の tar.gz が 3 416 863 バイト、`x86_64-pc-windows-msvc` が 3 074 443 バイトで、それぞれに `.sha256` がある。受諾は `--accept-license` または `XWIN_ACCEPT_LICENSE=1`。受諾していなければ「Do you accept the license at https://go.microsoft.com/fwlink/?LinkId=2086102 (yes \| no)?」と標準入力に尋ね、標準入力が閉じていれば失敗する。マニフェストは `https://aka.ms/vs/{version}/{channel}/channel`、各ファイルの URL はマニフェストが与える (ホストは固定されていない)。`--manifest` で手元のマニフェストを使え、`--sdk-version`・`--crt-version` で版を固定できる | xwin の再配布は問題ない (ライセンス文を同梱する)。**xwin が取るファイルの再配布の条件は不明** (上の 2 行) なので、**取るのは利用者の機械の上でだけ** にする |
| macOS: osxcross-open-sdk | `https://github.com/tpoechtrager/osxcross-open-sdk` の `README.md`・`docs/SOURCES.md` (全 178 466 バイトのうち先頭の 100 000 文字だけ)・`docs/BUILDING.md`・`docs/FEATURES.md`、ファイルの一覧、リリース API (リリース `c5f472a`、2026-12-23)、`SHA256SUMS` | 「Apple の SDK にも製品にも由来するものを含まず、公開のコンテナイメージでも配れる」(作者の言明。本物の SDK は試験だけに使い、元にしない)。元は Apple の公開ソース (apple-oss-distributions のタグ)・LLVM・Swift・xz・自分で書いた 0BSD のファイル。libSystem の stub は、ヘッダの宣言を候補にし、プロジェクトのソースが名指すものだけを残す生成器の出力。一部は手で足され、各々に出どころが書かれ、「生成器が選んだ」値もある。READMEは「stub にある関数がある macOS にはなく、起動で止まりうる」と書く。ライセンスは §5.6。11.3 の full は 2 466 832 バイト、SHA-256 は `a9b04233…e038` | **作者の言明であり、私たちは確かめていない。** SOURCES.md の説明は読めたが、**stub のファイルそのものを開いての突き合わせはしていない** (ダウンロードしないという条件のため。D4 が配布物を開いて確かめる)。SOURCES.md の後半 (フレームワークの節) は読めていない。**不明**: `LICENSES.md` の所在、stub と SOURCES.md の一致、Apple のものを含まないこと |
| APSL 2.0 | `https://opensource.apple.com/apsl/` (Version 2.0、2003-08-06。2007-01 の注記は社名と年だけの変更) | §5.6 の条項 (要約を読んだ。条項の番号は原文と突き合わせていない) | 実装のとき原文を読み直す。私たちの義務の範囲は **不明** |
| macOS: zig の `libSystem.tbd` | `https://raw.githubusercontent.com/ziglang/zig/master/lib/libc/darwin/libSystem.tbd` (348 607 バイト。先頭の 100 000 文字だけ読んだ)、`https://raw.githubusercontent.com/ziglang/zig/master/LICENSE`、`https://ziglang.org/learn/overview/` | zig の LICENSE は MIT で、`lib/` に別の条件があるとは書いていない。`.tbd` の先頭に由来もライセンスの文もない。中身は `current-version: 1359.40.3` と 6 つの targets を持つ libSystem の stub で、形も数も Apple の SDK のものに見える。由来を書いたコミットは読めなかった | **由来は不明。使わない** (ADR-404) |
| macOS: Apple の SDK の使用許諾 | Apple の条文そのものは **読めていない**。二次の資料 (Apple の開発者フォーラム、osxcross・xmac・tinygo の説明) は「SDK は再配布しない」とする | — | **不明**。Apple の SDK も、そこから写したファイルも **再配布しない** |
| macOS の関数の availability | `spawn.h` (xnu・Libc の公開ソースの写し)、`time.h` (Libc-1353.41.1)、開発者の報告 (`clock_gettime` が 10.12 から) | §5.5 | Apple のドキュメントのページは読めていない |
| lld の Mach-O の署名 | `https://reviews.llvm.org/D97994` とコミットの記録の検索結果 | arm64 の Mach-O はアドホックの署名がないと OS が拒む。lld は arm64 のバイナリに既定で署名する (`-adhoc_codesign`、`-no_adhoc_codesign`) | 動作は **要確認** (D3 の試験と実機) |
| llvm-mingw | `https://github.com/mstorsjo/llvm-mingw` (README、`LICENSE.txt`、リリース `20261215` の API) | 作りは ISC。道具は主に LLVM の Apache-2.0 (LLVM の例外付き)。LLVM 23.1.8。配布物 (圧縮): Linux x86_64 約 84 MB、Linux aarch64 約 78 MB、macOS universal 約 125 MB、Windows x86_64 約 191 MB | LLVM の道具の出所として使ってよい。含める部品のライセンス文は元のソースから集める (§8.4) |
| LLVM 公式 | `https://api.github.com/repos/llvm/llvm-project/releases/latest` (`llvmorg-23.1.8`) | 見えた配布物は `LLVM-23.1.8-Linux-X64.tar.xz` (約 2.0 GB) など全部入りの大きなものだけ。macOS・Windows (x86_64) の小さな配布物は見つからなかった (一覧は不完全かもしれない) | Apache-2.0 + LLVM の例外。大きさのため丸ごとは使わない (§8.1) |
| mingw-w64 (代案のときだけ。§4.7) | `https://raw.githubusercontent.com/mingw-w64/mingw-w64/master/COPYING.MinGW-w64-runtime/COPYING.MinGW-w64-runtime.txt` | BSD 風・ISC・MIT 風・BSD 2 条項などの混在。Cephes の一部は条件が確認されていない (FIXME)。ヘッダと IDL の一部は Wine 由来の LGPL 2.1 以降 | 代案を採るときに、入れる部品を決めて調べる |
| SDL3 (zlib)・MoltenVK (Apache-2.0) | 今の `docker/Dockerfile.macos`・`Dockerfile.windows` の記述 | 再配布できるライセンスと書いてある | 入れない (§9.5) |
| z3・Ubuntu のパッケージ | — (一般に知られる MIT・パッケージごとの条件) | イメージに入れる分は `copyright` ファイルを残す | SBOM に載せる (§9.6) |

## 4. Windows: 利用者の側で取得する xwin の形 (ADR-403)

### 4.1 方針

今のクロスビルド (cargo-xwin) は、使うときに xwin が Microsoft のサーバから CRT と Windows SDK を取り、キャッシュに置く。アップストリームの Dockerfile に、Microsoft のファイルをイメージに入れる手順はない (`docker/Dockerfile.windows` の注記も同じ)。**この仕組みを真似る。**

- **配布物 (アーカイブとイメージの層) に Microsoft のファイルを 1 つも入れない。**
- 利用者が **受諾の動作を明示したときだけ**、`xwin` が Microsoft のサーバから 1 回取り、ボリュームに置く。2 回目からは網なしで動く。
- 受諾がなければ **何も取らず**、ライセンスの URL と受諾の方法を出して止まる。受諾を黙って仮定しない。
- 今の `x86_64-pc-windows-msvc` のリンク (`CIRKA_WINDOWS_SDK_DIR`、ADR-283) とランタイムは **そのまま使う** (ABI も試験も変えない)。

### 4.2 流れ

```
docker run --rm -v cirka-sdk:/sdk -v "$PWD:/work" <image> build --target x86_64-pc-windows-msvc --accept-microsoft-license hello.cirka
```

1. `cirka` はリンクの前に SDK の場所を探す: `CIRKA_WINDOWS_SDK_DIR` → `CIRKA_SDK_CACHE_DIR/windows` (イメージでは `/sdk/windows`) → (Windows ホストでは §4.5)。見つかれば、受諾も網も要らない。
2. 見つからず、**受諾がある** (`--accept-microsoft-license`、または `CIRKA_ACCEPT_MICROSOFT_LICENSE=1`) とき、同梱の `libexec/xwin` を `--accept-license --cache-dir <cache>/xwin splat --output <cache>/windows --sdk-version <固定> --crt-version <固定>` で動かす。取り終わったら、版と取得の時刻を `<cache>/windows/.cirka-fetched` に書く。取得の失敗は誤りにし、半端な `windows/` を残さない (一時の場所に作ってから移す)。
3. 見つからず、**受諾がない** とき、何も取らず、何も作らず、終了コード 1 で止まり、次を出す。

```
error: building for x86_64-pc-windows-msvc needs Microsoft's C runtime and Windows SDK, which this distribution does not contain.
They are fetched once from Microsoft's servers, under Microsoft's license: https://go.microsoft.com/fwlink/?LinkId=2086102
To accept it and fetch them, run again with --accept-microsoft-license (or set CIRKA_ACCEPT_MICROSOFT_LICENSE=1).
Keep them between runs with a volume: docker run -v cirka-sdk:/sdk ...
Or give your own copy (xwin's layout) with CIRKA_WINDOWS_SDK_DIR.
```

- 受諾は **取得のときだけ** 要る。取得済みのボリュームがあれば、フラグなしで動く。
- 取得は xwin が行い、`cirka` 自身は HTTP のクライアントを持たない (Rust の標準ライブラリだけ、外部クレートなし)。
- 網の経路: xwin の `--https-proxy` / `HTTPS_PROXY`。取得の量は約 1 GB (`docker/Dockerfile.windows` の注記)。splat 後の大きさは測って記録する (要確認)。
- ボリューム `/sdk` は非 root のユーザが書ける持ち主にする (`VOLUME /sdk`)。

### 4.3 取得の道具を固定する

- xwin の版 (0.10.0) と、その tar.gz の SHA-256 (リリースの `.sha256`)、MIT と Apache-2.0 の両方のライセンス文を、`dist/pins.toml` と `share/licenses/xwin/` に固定する。イメージには linux x86_64 の musl の静的な版 (約 3.4 MB)、Windows のアーカイブには Windows x86_64 の版 (約 3.1 MB) を入れる。macOS のアーカイブには入れない (Windows 向けのビルドを macOS ホストから行うことは、今回は扱わない。xwin は macOS 版も配っている)。
- Microsoft のマニフェストの版と CRT・SDK の版は `--manifest-version`・`--crt-version`・`--sdk-version` で固定する。**古い版が Microsoft のサーバから消えたら固定が効かなくなる** (要確認)。そのときの動きは「版が取れない」という誤りで止め、固定を直す。

### 4.4 ランタイムとリンクへの影響

なし。`cirka_rt.lib`・静的な CRT (`libcmt`・`libvcruntime`・`libucrt`)・`kernel32`・`bcrypt`・BUG-0028 の順序・スタック (自分のスレッド) は、今の 07-backend.md §4.2 のとおり。`check-cross-artifacts.py` の PE の検査も同じ。

### 4.5 Windows の Release の `cirka.exe`

同じ仕組みを使える。

- Windows のアーカイブに `libexec\xwin.exe` と `lld-link`・`clang` を入れる。`cirka.exe` は、SDK が見つからず受諾があれば §4.2 と同じに取る (置き場は利用者のキャッシュ。`CIRKA_SDK_CACHE_DIR` の既定を OS の標準の場所にする)。
- Windows ホストで Visual Studio の開発用のプロンプト (`LIB` が設定されている) から使う利用者は、取得なしで、自分の SDK で `cirka.exe` がリンクする (今の `linkable` は SDK の場所を渡さなくても動く)。これは利用者が自分で入れたものを使う形で、配布物は何も入れない。
- Windows 上で `x86_64-pc-windows-msvc` 以外 (Linux・macOS 向け) をクロスビルドすることは、今回は扱わない。

### 4.6 Release のワークフローが `cirka.exe` を作るとき

`cirka.exe` のビルドには今のとおり cargo-xwin (SDK をランナーで取る) を使う。取った SDK は Docker のビルドのキャッシュとランナーの上にあるだけで、成果物・公開するキャッシュ・イメージの層に入らない (§9.1、§10.5)。
**不明:** リンクの結果である `cirka.exe` の再配布は、Windows SDK の使用許諾では「`.lib` は自分のプログラムとリンクした結果だけ」と読めるが、Visual Studio のビルドツールの条文を読めていない (§3)。ランナーでの受諾 (cargo-xwin が利用者に代わって受諾する) が所有者の受諾として足りるかも不明。リリースの前に所有者が確かめる。

### 4.7 代案: mingw-w64 (計画しない)

Microsoft の条文を読んで、利用者の側での取得が許されないと分かったときだけ使う代案である。**今は計画しない** (両方は作らない)。
- 形: `x86_64-pc-windows-gnu` (clang の `--target=x86_64-w64-mingw32`) を足し、UCRT 版の mingw-w64 のライブラリにリンクする。ランタイムは `x86_64-pc-windows-gnu` で作り直す。ABI (Microsoft x64・LLP64) は変わらず、変わるのは triple とリンクの形である。
- 気をつけること: `long double` が 80 ビット、`___chkstk_ms`、TLS の方式、数学関数の順序 (BUG-0028: `-lmingwex -lucrt` をランタイムの前に置く)、import 表の検査 (`api-ms-win-crt-*` を許し、`VCRUNTIME*`・`MSVCP*` を拒む)。ライセンスは §3 の mingw-w64 の行。
- 費用: sysroot の大きさ (llvm-mingw の Windows の配布物は約 191 MB、必要な部分だけ) と、試験の作り直し。

## 5. macOS: Open SDK で Linux からリンクする (ADR-404)

### 5.1 今の仕組みと、真似られないところ

- 今の Mac 向けの `cirka`・ランタイムは cargo-zigbuild で作る。リンカは zig で、リンクに要る libSystem の stub は **アップストリームの Dockerfile が第三者の GitHub の置き場から取った `MacOSX11.3.sdk`** (`docker/Dockerfile.macos` の注記) から読む。**公開するイメージはこの部分を真似られない。**
- 今のドライバは macOS へのリンクをその Mac の上でだけ許す (ADR-262)。Linux のイメージから macOS の実行ファイルを作るには、ドライバにそのリンクを足す。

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
- **再現 (可能なら):** 同じコミット・同じ macOS の版・同じオプションなら、2 回のビルドは同じファイルの木になる (コンパイラの版は影響しない)。`make-open-sdk.sh --tree-hash` が木のハッシュを出す。**配布物と自分のビルドを比べる命令は文書にない** ので、ファイルの木のハッシュを私たちが計算して比べる (D4 の単位)。比べられないとき (取得が要る・時間・Swift の追加分) は、**固定した SHA-256 だけを根拠にし、再現はしなかったと記録する**。
- 取得は CI で、固定した SHA-256 を確かめてから使う (イメージのビルドは、固定したファイルしか取らない)。

### 5.4 どの版の SDK か

**11.3 (full) を選ぶ。**
- 最低の配備目標が 10.9 で、私たちの対象 (`macosx11.0.0`、arm64 は 11.0 以上) を覆う。26.0・26.5 も最低が 11.0 で覆うが、**新しい SDK ほど、古い macOS にない関数が stub に載り、起動のときに「symbol not found」で止まりうる** (§5.5)。11.3 なら、載る関数は macOS 11.3 までに存在したものに限られ、最低の 11.0 との差が小さい。
- 今の `docker/Dockerfile.macos` のベースイメージが持つ `MacOSX11.3.sdk` と **同じ版** なので、ビルド用のイメージでも置き換えられる (§5.8)。
- x86_64 と arm64 の両方がある (配布物の一覧)。full は約 2.4 MB で、core (約 1.4 MB) にはフレームワークのリンク用 stub がない。
- CoreFoundation のヘッダは 2018 年のもので、新しい関数は手で宣言が要る (README)。Foundation・AppKit のヘッダはない。これらを使う GUI は対象外 (§9.5)。

### 5.5 ランタイムが macOS で使う記号と、11.0 での存在

README は「stub にある関数が、ある macOS にはなく、起動で止まりうる」と警告する。ランタイムのソースの `extern` 宣言 (`sys/posix.rs`・`sys/macos.rs`・`os.rs`・`io.rs`・`net.rs`・`evloop.rs`・`bytes.rs`・`dense/abi.rs`・`exception.rs`) から、macOS で使う記号を拾った。

| 種類 | 記号 | 11.0 での存在 |
|------|------|--------------|
| メモリ | `malloc`・`calloc`・`realloc`・`free`・`mmap`・`munmap`・`madvise`・`mprotect`・`memset`・`memchr`・`memcmp` | 古い (10.x) |
| ファイルとディレクトリ | `open`・`close`・`read`・`write`・`unlink`・`rename`・`mkdir`・`rmdir`・`chdir`・`getcwd`・`dup`・`dup2`・`pipe`・`fcntl`・`isatty`・`fstat`・`stat`・`lstat`・`opendir`・`readdir`・`closedir` (x86_64 は `…$INODE64`) | 古い。`$INODE64` は x86_64 の 10.6 以降の記号 |
| 時刻・乱数 | `clock_gettime` | **10.12 から** (ヘッダの availability と、10.12 の SDK での弱いリンクの報告による)。11.0 にある |
| 時刻・乱数 | `getentropy` | **10.12 から** と読める (GNOME のバグの記述)。ヘッダの availability は読んでいない。11.0 にあるはず。**不明 (確定していない)** |
| スレッド | `pthread_create`・`pthread_join`・`pthread_self`・`pthread_kill`・`pthread_sigmask`・`pthread_attr_*`・`pthread_mutex_*`・`pthread_cond_*`・`sched_yield` | 古い |
| シグナル | `sigaction`・`sigaltstack`・`sigpending`・`sigwait`・`raise`・`kill`・`alarm`・`waitpid`・`fork` | 古い |
| ソケット | `socket`・`bind`・`listen`・`accept`・`connect`・`shutdown`・`getsockname`・`getsockopt`・`setsockopt`・`send`・`sendto`・`recvfrom`・`socketpair`・`getaddrinfo`・`freeaddrinfo`・`gethostname`・`inet_ntop`・`inet_pton` | 古い |
| イベント | `kqueue`・`kevent`・`poll` | 古い (10.3 以降) |
| プロセス | `posix_spawn*` (`_adddup2`・`_addopen`・`attr_*`)、`posix_spawn_file_actions_addinherit_np` | `posix_spawn*` は古い。`addinherit_np` は xnu の `spawn.h` の availability で **10.7 から** |
| その他 | `getenv`・`_exit`・`abort`・`sysconf`・`getrlimit`・`setrlimit`・`__error`・`_NSGetEnviron` | 古い |
| 数学 | `sinf`・`cosf`・`powf`・`sqrtf`、IR が使う libm 一式 (`floor`・`fma`・`cbrt` など) | 古い (libSystem が持つ) |
| 巻き戻し | `_Unwind_GetLanguageSpecificData`・`_Unwind_GetIPInfo`・`_Unwind_GetRegionStart`・`_Unwind_SetGR`・`_Unwind_SetIP` (と、`--unwind` のコードが使う `_Unwind_RaiseException` など) | libSystem が libunwind を再輸出する。SOURCES.md は libunwind を元に挙げる。11.0 にあるはずだが、**stub が持つかは確かめていない** (**不明**) |
| テストだけ | `pthread_getattr_np`・`pthread_attr_getstack` (`exception.rs` の Linux の試験) | macOS にはない。macOS で使われないことを cfg で確かめる (**不明**: 今は確かめきれていない) |

- 根拠の限界: Apple のドキュメントのページは読めず、`spawn.h`・`time.h` の availability の記述と、報告の記述から読んだ。表で「古い」と書いたものは、BSD の定番で 10.x にあるという一般の知識によるもので、**1 つずつの availability は確かめていない**。Open SDK の stub 自体 (ダウンロードが要る) も読んでいない。
- よって **確定していないことを、D4 (実機で動かす単位) が確かめる**: (1) ランタイムの記号の一覧を `nm -u` で作る、(2) その全部が Open SDK の `libSystem.B.tbd` にあること、(3) macOS 11.0 以降の実機で hello・例題・ランタイムの試験が起動すること。
- ランタイムが使う libSystem の記号を一覧にして保つ試験を、D3 が持つ (記号が増えたら、availability を確かめる)。

### 5.6 ライセンスと APSL 2.0 の条件

- SDK の中身のライセンス (READMEより): 生成器・`data/`・`tests/` は GPL-2.0-only (配布物には入らない)。Open SDK 用に書かれたファイルは 0BSD。ほかは各プロジェクトのライセンスのままで、**多くは APSL 2.0**、ほかに Apache-2.0 (LLVM の例外)・BSD・MIT・zlib・パブリックドメインがある。各 SDK は `usr/share/licenses/open-sdk/` にライセンス文を持つ。README は「事実の記述であり、法的な助言ではない」と書く。
- **ファイルごとのライセンスの一覧 `LICENSES.md`** は README が挙げるが、リポジトリの上でも `docs/` でも見つけられなかった (**不明**。SDK の中にあるのかもしれない。実装のときに配布物を開いて確かめる)。
- **APSL 2.0 の配布の条件** (`https://opensource.apple.com/apsl/` の本文を 2026-12-28 に読んだ。**条項の番号は、読んだ要約と原文で食い違いうるので、実装のときに原文を読み直す**):
  - 「Covered Code」(オリジナルのコードと変更) を「Externally Deploy」(配る・提供する) するとき: ソースコードの複製ごとに **ライセンスの写しを付ける** (2.1(b))。
  - 変更したファイルには、**変更の注記と日付** と Exhibit A の通知を付ける (2.2(b))。
  - 変更のソースコードを、配った相手に、または公開して、**使えるようにし、最後に配ってから 12 か月か配っている間のどちらか長い間** 保つ (2.2(c))。
  - **オブジェクトコードや実行形式だけを配るとき**、ソースがこのライセンスのもとで入手できること・入手の方法を、コードと文書に目立つ形で書く (2.3)。
  - 条件を守らないと、30 日で直さなければライセンスが終わる (12.1(a))。
- **私たちの義務 (案):**
  1. 同梱する SDK の木は **変更しない** (固定した配布物のまま)。ライセンス文 (`usr/share/licenses/open-sdk/` と、リポジトリの `LICENSE`) を `share/licenses/open-sdk/` に写す。
  2. `share/licenses/open-sdk/SOURCE-OFFER.txt` に、**ソースの入手先** を書く: 作者のリポジトリ (コミット `c5f472a028b7…`)、`data/manifests/` が固定する Apple の公開ソース (`github.com/apple-oss-distributions/*` のタグ)、LLVM・Swift・xz のタグ。**配布を続ける間と、最後の配布から 12 か月、これらの入手先が使えることを確かめる** (使えなくなったら、私たちがソースの写しを置く)。
  3. 私たちが作る実行ファイル (`cirka`・ランタイム) は APSL のコードを含まない。ただし **リンクした利用者のプログラムに、SDK の APSL のオブジェクトが入るかは確かめていない**: SOURCES.md は起動のオブジェクト (`crt1.10.6.o` など。APSL 1.1・2.0) を挙げるが、配備目標が 10.8 以上なら通常は使われない。D3 が、出力の実行ファイルに SDK 由来のオブジェクトが入らないことを `nm` で確かめる (**要確認**)。入るなら、2.3 の通知を README に書く。
  4. **どこまでが私たちの義務かは不明** (法務に聞く)。
- **GPL**: 生成器 (GPL-2.0-only) は配らない。配るのは出力の木だけで、Open SDK 用に書かれたファイルは 0BSD。

### 5.7 利用者の SDK と署名

- フレームワークが要るプログラムなどは、利用者が **`SDKROOT`** に自分の SDK を渡せる。ドライバは `SDKROOT` があれば `-isysroot` に使い、なければ同梱の Open SDK を使う。新しい環境変数は作らない。
- arm64 のアドホックの署名は、lld が arm64 で既定で行う (§3)。`check-cross-artifacts.py` が `LC_CODE_SIGNATURE` を検査する。
- 隔離の属性・署名・公証は §5.9。

### 5.8 ビルド用のイメージの SDK も置き換えられるか

`docker/Dockerfile.macos` のベースイメージ (`messense/cargo-zigbuild`) が持つ `MacOSX11.3.sdk` は第三者の置き場から来たもので、由来が不明である。同じ 11.3 の Open SDK で置き換えられる可能性がある (**要確認**): `SDKROOT` を Open SDK に向けて `cargo zigbuild` を動かし、`cirka`・`achc`・ランタイムのビルドと `layout_check.c` (SDL3 のヘッダの配置の検査。libc のヘッダを SDK から読む) が通り、`check-cross-artifacts.py` の検査が同じ結果になるかを確かめる。通れば、`cirka` 自身のビルドにも出どころの不明な SDK が残らない。これは **別の単位 (D5)** とし、今の Dockerfile のステージは変えずに、Open SDK を使う引数を足す形にする。

### 5.9 リンク行 (案)

```
clang -O3 --target=<arm64|x86_64>-apple-macosx11.0.0 -fuse-ld=lld -Wno-override-module out.ll \
    -lm libcirka_rt.a <FFI の引数> -lm -lpthread -Wl,-dead_strip \
    -isysroot <SDKROOT または同梱の Open SDK> -o a.out
```

- `ld64.lld` は `-dead_strip` を受ける。`-lm`・`-lpthread` は libSystem に解決される。`Target::llvm_triple` は今のまま。
- `musttail` を壊す hot/cold の分割 (ADR-274、BUG-0172) は Apple の clang だけの動きなので、clang 23 + lld の組には要らないことを D3 で確かめる。
- Mac の上のアーカイブも同じ SDK と lld で動く (Xcode が要らない)。ダウンロードしたファイルの隔離の属性は、README に解除の方法 (`xattr -d com.apple.quarantine`) と、署名・公証をしていないことを書く (**要確認**: 所有者の Apple の開発者アカウントで取るかどうか)。Windows の SmartScreen も同じ。

## 6. Linux: glibc

- イメージのリンクは Ubuntu 24.04 の glibc (2.39) とそのヘッダ・`libc.so` に対して行う。生成物が参照する記号の版が、動く下限を決める。
- 見込み: `pthread_*`・`__libc_start_main` などが `GLIBC_2.34` なので、**出力は glibc 2.34 以降 (Ubuntu 22.04・Debian 12・RHEL 9 など) で動き、Ubuntu 20.04・RHEL 8 では動かない**。これは見込みである (**要確認**: FEAT-0348 が `objdump -T` で hello の出力の `GLIBC_2.x` の最大を測り、その値を試験の定数にする。超えたら試験が落ちる)。
- 古い環境のための道は 2 つある。入れるのは今回はしない。
  - `-static` で glibc を静的にリンクする (NSS の警告がある)。
  - 古い glibc の sysroot を使う。
- アーカイブ (Linux) は利用者のシステムの glibc の開発ファイル (`libc6-dev` など) と GCC の導入先 (`crtbeginS.o`・`libgcc`。clang が探す) を使う。ない環境では、clang のドライバが誤りを出す。README に `apt install build-essential` 相当を書く。

## 7. 外部の道具が足りないとき

- clang がない (PATH にも同梱にもない): 誤りで止め、`CIRKA_CLANG` と配置を案内する。
- clang の版が `CIRKA_LLVM_VERSION` と違う: **古い clang は IR を読めない** ので、リンクの前に `clang --version` の主版を確かめ、違えば誤りにする (D1)。今は読めずに clang の診断が出る。
- z3 がない: 今のとおり、検証を使うプログラムは誤り (または検証を飛ばす設定) になる。
- libclang がない: `bindgen` だけが誤りになる。

## 8. 配置とアーカイブ (ADR-405・ADR-406)

### 8.1 clang と lld

必要な道具: `clang`・`ld.lld`・`lld-link`・`ld64.lld`・`llvm-ar`・`llvm-nm`・`llvm-objcopy`・と、clang の resource ディレクトリ (compiler-rt の builtins)。

| 案 | 内容 | 長所 | 短所 |
|----|------|------|------|
| A (採用) | **llvm-mingw のリリースの配布物から、必要な道具だけを取り出す** (リリースとファイルの SHA-256 を `dist/pins.toml` に固定)。LLVM 23.1.8 で、`CIRKA_LLVM_VERSION=23` と合う | 再現できる。静的にリンクされた道具で、LLVM の全部入りよりずっと小さい (配布物が圧縮で Linux 約 84 MB・macOS 約 125 MB・Windows 約 191 MB)。取り出すのは LLVM の道具だけで、mingw のライブラリは使わない | LLVM の版は llvm-mingw に追従する。全ターゲット (ELF・Mach-O・COFF) を持つかは **要確認** (D1 の試験の最初に `clang --print-targets` と `ld64.lld --version` で確かめる) |
| B | LLVM の公式の配布物 | 出所が一次 | 全部入りが約 2.0 GB (Linux)。小さな版は macOS・Windows では見つからなかった |
| C | 自分で LLVM を最小の構成でビルドする | 内容を完全に決められる | CI の時間が大きい (OS ごと) |
| D | apt.llvm.org のパッケージ (イメージだけ) | 手軽 | 版と内容が固定しにくい。共有ライブラリが大きい |

A が使えないと分かったら C。ここで固定するのは「同じ LLVM の版」であり、サイズは **測って記録する (要確認)**。
道具が見つからないときの動きは §7。**道具なしのアーカイブ (slim) は今回は作らない**。

### 8.2 配置

インストール後の配置は、`cirka` の位置を基準にした相対パスで決める (環境変数は要らない)。

```
cirka-<version>-<os>-<arch>/
├── bin/cirka[.exe]
├── lib/
│   ├── cirkalang/{core,std,vulkan,linalg,gui}/        # 既存の探し方 (<bin>/../lib/cirkalang)
│   └── cirka/
│       ├── rt/<triple>/{libcirka_rt.a|cirka_rt.lib, debug/, pic/, pic-debug/}   # 4 つの triple
│       ├── include/cirka_lib.h
│       └── sysroot/macos/MacOSX11.3.sdk/…               # Open SDK (§5.2)。ライセンス文は usr/share/licenses/open-sdk/
├── libexec/
│   ├── llvm/bin/{clang, ld.lld, lld-link, ld64.lld, llvm-ar, llvm-nm, llvm-objcopy}
│   ├── llvm/lib/clang/23/lib/…                         # compiler-rt の builtins
│   ├── xwin[.exe]                                      # §4.3 (Windows 向けの SDK を利用者の側で取る道具。macOS のアーカイブにはない)
│   └── z3[.exe]                                        # §8.3
├── share/
│   ├── licenses/{…, open-sdk/SOURCE-OFFER.txt}         # 各部品のライセンス文 (§3、§8.4)、APSL のソースの入手先 (§5.6)
│   └── examples/…                                      # 例題 (hello と標準ライブラリを使う 1 本)
└── README.txt
```

- **同じ `lib/` の木を、4 つのアーカイブすべてが持つ。** 違うのは `bin/`・`libexec/` のホスト用の実行ファイルだけ。どのアーカイブも linux・macos の 2 つの CPU 向けにビルドできる。windows 向けは、利用者が受諾して SDK を取ったあとにビルドできる (§4)。
- `--runtime=tsan` と `debug` は、debug だけを入れる (tsan は Linux の開発用で入れない)。
- 探す順 (D1): 環境変数 → `<bin>/../lib/cirka/…`・`<bin>/../libexec/…` → 今までの探し方。

### 8.3 アーカイブの種類と名前

| 名前 | ホスト | 中身 |
|------|--------|------|
| `cirka-<version>-linux-x86_64.tar.xz` | Linux x86_64 | §8.2 |
| `cirka-<version>-windows-x86_64.zip` | Windows x86_64 (msvc の形で作った `cirka.exe`。§4.5・§4.6) | §8.2 (`libexec/z3` は要確認) |
| `cirka-<version>-macos-arm64.tar.xz` | macOS arm64 | §8.2 |
| `cirka-<version>-macos-x86_64.tar.xz` | macOS x86_64 | §8.2 |

- それぞれに `<名前>.sha256` を付け、全部の一覧 `SHA256SUMS` も付ける。
- **要望の「linux・windows・macos の arm64 と x86_64」は、今のコンパイラが持つ対象に合わせる。** 対象の表にあるのは linux x86_64・windows x86_64・macos の 2 つだけで、**Linux の arm64 と Windows の arm64 は、ホストとしても対象としても未対応**である。両方を作るのは配布ではなくコンパイラの仕事なので、今回は含めない (提案。所有者の確認が要る)。
- **z3 を入れるか:** イメージには入れる (Ubuntu のパッケージ)。アーカイブは各 OS の公式の配布物 (MIT) を SHA-256 で固定して `libexec/z3` に入れるのが筋だが、大きさを測っていない (**要確認**)。入れないときは、検証を使うプログラムのために README に導入を案内する。
- **libclang** (`bindgen`) は今回は入れない。
- **aCHC (`achc`) は入れない** (リリースの対象外、AGENTS.md)。

### 8.4 ライセンス文

`share/licenses/` に、`cirka` 自身 (MIT / Apache-2.0)、LLVM (Apache-2.0 + LLVM の例外)、xwin (MIT と Apache-2.0)、Open SDK (§5.6。SDK の木の `usr/share/licenses/open-sdk/` と作者のリポジトリの `LICENSE`、`SOURCE-OFFER.txt`)、z3 (MIT)、Rust のランタイムが静的に含む compiler-builtins などの Rust の依存 (MIT / Apache-2.0) を置く。**入れた部品の全部の文が揃っていること** を、公開前の検査 (§10.5) が一覧と突き合わせる。

## 9. Docker イメージ (ADR-407)

### 9.1 組み立て: `docker buildx bake` と named context

今の 3 つの Dockerfile (`Dockerfile`・`docker/Dockerfile.windows`・`docker/Dockerfile.macos`) の中身を写さず、**`docker buildx bake` の named context (`target:`) でつなぐ**。新しい `docker/Dockerfile.dist` は、成果物だけを `COPY --from` で取る。

```
docker/docker-bake.hcl
  target "dev"      # Dockerfile (開発用のイメージ。clang 23・Rust・z3 などがある)
  target "linux"    # docker/Dockerfile.linux (新規): FROM dev (named context) で、cirka と Linux のランタイム (4 つの flavour) を release でビルドし、/out にだけ置く
  target "windows"  # docker/Dockerfile.windows --target artifact  (BUILD_RUNTIME=1)
  target "macos"    # docker/Dockerfile.macos --target artifact   (BUILD_RUNTIME=1)
  target "dist"     # docker/Dockerfile.dist  contexts = { linux = "target:linux", windows = "target:windows", macos = "target:macos" }
```

- ルートの `Dockerfile` は開発用で、最後のステージが既定になる (compose がそれを使う)。成果物のステージを後ろに足すと既定が変わるので、**足さない**。成果物の `docker/Dockerfile.linux` を別に置く。
- `windows`・`macos` は今のとおり (`ci-cross` と `build-cross.sh` はそのまま動く)。ステージを足すのは構わないが、既存のステージは変えない。
- **`Dockerfile.dist` は、named context の成果物のうち、名指ししたファイルだけを `COPY --from` で取る** (`/cirka.exe`・`/rt/…`・`/cirka` など。`COPY --from=windows / /` のような丸ごとの取り込みはしない)。`cacher` のステージ (Microsoft の CRT と SDK、zig のキャッシュを持つ) は、`artifact` (`FROM scratch`) の後ろにあり、最後のステージには **何も渡らない**。試験が、最後のステージの `COPY --from` の行がすべて名指しのパスであること、`cacher` を名指さないことを確かめる (`tests/dist_scan.rs` 相当)。
- **Release のアーカイブも同じ `linux`・`windows`・`macos` の成果物から作る** (§10.2)。つまり `cirka`・標準ライブラリ・ランタイムは 1 回だけビルドされる。

**bake が使えないとき (代案)**: 3 つの成果物を `scripts/build-cross.sh` と同じ `docker build --target artifact` と `docker cp` で取り出し (今の仕組みそのまま)、CI が成果物のディレクトリ (`rt/`・`cirka` …) を **ビルドコンテキストに置いて**、`Dockerfile.dist` が `COPY` する。bake の named context が `target:` を使えるのは BuildKit の機能 (buildx 0.8 以降) で、CI の Docker で使えるかは FEAT-0348 の最初の確認で決める。代案は成果物がレイヤーでなくファイルになるので、キャッシュが弱くなる。

### 9.2 最後のステージ

- ベース: `ubuntu:24.04` を **ダイジェストで固定** (リンクが glibc と GCC の導入先を使うため、Debian 系が要る。`scratch` や alpine は使えない)。
- 入れるもの: §8.2 の Linux の配置 `/opt/cirka` (cirka・標準ライブラリ・4 つの triple のランタイム・clang と lld・xwin・Open SDK・ライセンス・例題)。`libc6-dev`・`libgcc-13-dev` (clang が使う)・`z3`・`ca-certificates` (xwin が Microsoft のサーバに TLS でつなぐ)。
- **入れないもの:** Rust・cargo・GHC・valgrind・ソース木・Docker のビルドの途中のもの・Microsoft と Apple のファイル (xwin が取るものは実行時にボリュームに置かれ、層には入らない)。`VOLUME /sdk`。
- 非 root のユーザ `cirka` で動く。`WORKDIR /work`。`ENTRYPOINT ["/opt/cirka/bin/cirka"]`。`ENV PATH` に `/opt/cirka/bin`。
- 配置の探し方 (§8.2) が既定なので、**環境変数は要らない**。

### 9.3 使い方

```
docker run --rm -v "$PWD:/work" ghcr.io/<owner>/cirka:<version> build --target aarch64-apple-darwin hello.cirka
docker run --rm -v "$PWD:/work" -v cirka-sdk:/sdk ghcr.io/<owner>/cirka:<version> build --target x86_64-pc-windows-msvc --accept-microsoft-license hello.cirka
```

- linux と macOS は、環境変数なしで、`docker run` だけで動く。windows は、**初回に受諾の動作が 1 回要る** (§4.2)。2 回目からは `--accept-microsoft-license` もネットワークも要らない。
- フレームワークが要る macOS のプログラムは、`-e SDKROOT=/sdk-mac -v <自分の SDK>:/sdk-mac:ro` で利用者の SDK を渡す。
- 利用者が書いたファイルの持ち主を保つため、コンテナの中のユーザの uid は `--user "$(id -u):$(id -g)"` で渡すか、`/work` の持ち主に合わせる (D1 が、`/work` の uid/gid で動く入口の小さなスクリプトを足すかを決める。**要確認**)。README の使い方に `--user` を書く。「出力は実行した利用者のもの」が受け入れ条件。
- Apple Silicon の Mac の Docker Desktop では、このイメージ (linux/amd64) はエミュレーションで動く (遅い)。**README にそう書く**。linux/arm64 のイメージは最初は作らない (提案。arm64 の Linux はホストとしても未対応、§8.3)。

### 9.4 サイズ

見込みは、ベース約 30 MB + libc の開発ファイル約 50 MB + LLVM の道具 (測っていない) + ランタイム (測っていない) + xwin (約 3.4 MB) + z3。**Microsoft の SDK (約 1 GB の取得) は含まない** (ボリュームに置かれる)。**合計は 1 GiB を超えない見込み** で、FEAT-0348 が測って記録し、1.5 GiB を超えたら失敗にする (定数は測った後に決め直してよい)。

### 9.5 GUI (SDL3・MoltenVK) は入れない

- SDL3 (zlib) と MoltenVK (Apache-2.0) は再配布できるが、(1) Linux の Ubuntu 24.04 に SDL3 がなく Linux の GUI がイメージで動かない、(2) Windows・macOS の窓はイメージの中で試せない、(3) 合計で約 110 MB (SDL3 の dmg 約 37 MB・Windows 用の zip 約 15 MB・MoltenVK 約 59 MB) 増える。
- よって **イメージはコンソールのプログラム向け** で、README に書く。GUI は利用者が SDL3 を用意する (`lib/cirkalang/gui/` の案内)。後で `-gui` のイメージを足せる。

### 9.6 固定・SBOM・来歴

- **固定:** ベースイメージはダイジェスト。取得するファイル (llvm-mingw の配布物・xwin など) は `dist/pins.toml` に URL・バイト数・SHA-256 (イメージのビルドは、これらの固定したファイルしか取らない。macOS の SDK を第三者の置き場から取ることはしない)。apt のパッケージの版はビルドのログと SBOM に記録する (apt の版は固定しない。要確認: 日付を指す snapshot の apt の URL を使うかどうか)。
- **SBOM と来歴:** `docker buildx build --sbom=true --provenance=mode=max` で、OCI のイメージに SBOM と来歴の証明を付けられる。ただし、普通の `docker load` はこれらを落とす。
  - **公開するものそのものを試験するため、** ビルドのジョブは `--output type=oci,dest=image.tar` で 1 回だけ作り、試験のジョブはそれを `docker load` して動かし、公開のジョブは **同じ `image.tar` を digest を保って** レジストリに置く (`skopeo copy --all oci-archive:image.tar docker://…`)。実行環境に `skopeo` があるかは **要確認** (なければ、公開の直前に取得して SHA-256 で固定する)。
  - GitHub の成果物の証明 (artifact attestation) は、`id-token: write`・`attestations: write` を公開のジョブにだけ足せば付けられる。**今回は任意** (提案: 付けない。必要なら後で)。

### 9.7 公開の前の試験 (そのイメージで)

`docker run --rm --network none` で、公開するイメージそのもの (§9.6 の `image.tar` を load したもの) を使う。

1. **linux:** `--network none` で、hello をビルドして実行し、出力を比べる。標準ライブラリを使う例題 (`share/examples/`) も同じ。出力の `GLIBC_2.x` の最大が §6 の定数以下であること。
2. **macos (arm64・x86_64):** `--network none` で、hello と例題をビルドし、Mach-O のヘッダ・CPU・arm64 のコード署名・`LC_LOAD_DYLIB` が `/usr/lib/libSystem.B.dylib` だけであること・SDK 由来のオブジェクトが入っていないこと・`nm -u` の記号が §5.5 の一覧に収まることを見る (`check-cross-artifacts.py` の検査)。実機での実行は今の手順 (`scripts/mac-run-tests.sh`)。
3. **windows (受諾がないとき):** 空のボリュームで `--network none`、受諾なしで `build --target x86_64-pc-windows-msvc` を動かし、終了コードが 1 で、メッセージに `https://go.microsoft.com/fwlink/?LinkId=2086102` と `--accept-microsoft-license` を含み、ボリュームにもファイルシステムにも何も作られないこと (網があっても何も取らないこと。網ありの実行でも確かめる)。
4. **windows (SDK のボリュームがあるとき):** 前段 (網あり) で、同じイメージが受諾して SDK を **テスト用のボリューム** に取る。そのあと `--network none` でボリュームをつけて hello と例題をビルドし、PE のヘッダ・import 表を今の msvc の検査で見る。実機での実行は今の手順 (遠隔・手動)。ボリュームはジョブの最後に必ず消す (`if: always()`)。
5. **層と成果物の検査:** §10.5 の検査を、イメージの **すべての層** のファイルと、4 つのアーカイブに対して行う。Microsoft・Apple の SDK のファイルを、名前と **ハッシュ** で拒む。ハッシュの一覧は、(3)・(4) の前段で取った SDK のすべてのファイルの SHA-256 と、`docker/Dockerfile.macos` のベースイメージの SDK のファイルの SHA-256 から、その場で作る。
6. **CI が取った SDK が残らないこと:** SDK のボリューム・`/xwin-cache`・zig のキャッシュは、成果物・`docker save` の出力・公開するキャッシュ (`--cache-to` は使わない)・層のどれにも入れない。
7. **非 root:** `id -u` が 0 でない。出力ファイルの持ち主が `--user` の利用者。

## 10. ワークフロー (ADR-408)

### 10.1 ファイルとトリガー

- 新しい `.github/workflows/release.yml`。**既存の `ci.yml` は変えない** (`ci/**` のブランチだけで動く)。
- `on: push: tags: ["cirkalang-v*"]`。最初のジョブ `plan` が、タグが `^cirkalang-v(0\.0\.[0-9]+|0\.1\.[0-9]+)$` に合い、版 (`cirkalang-v` を除いた部分) が `Cargo.toml` のワークスペースの版 (`-dev` なし) と **`CHANGELOG.md` の節** と一致することを確かめる。合わなければ止める。
- `on: workflow_dispatch` (入力 `dry_run`、既定 true): 同じ流れを、公開のジョブを除いて動かす。ワークフローの試験にだけ使う。**公開のジョブは `push` のタグのときだけ動く。**
- `concurrency: release-${{ github.ref }}` (中止しない)。

### 10.2 ジョブ

| ジョブ | 権限 | 内容 |
|--------|------|------|
| `plan` | `contents: read` | タグと版の確認 |
| `products` | `contents: read` | `docker buildx bake linux windows macos` を 1 回 (`--cache-to` は使わず、キャッシュを公開しない)。`cirka`・標準ライブラリ・ランタイムを成果物 `products` にする。ビルドは Docker の `/app` で行う (§1.5)。Windows のビルドは今のとおりランナーの上で Microsoft の SDK を取る (§4.6)。SDK は成果物に入れない |
| `archives` | `contents: read` | `products` と `dist/pins.toml` の外部ファイルから 4 つのアーカイブと SHA-256 を作る (`scripts/dist-archive.sh`) |
| `image-build` | `contents: read` | `docker buildx bake dist` を OCI の tar にする |
| `scan` | `contents: read` | §10.5 の検査 (アーカイブとイメージ) |
| `test` | `contents: read` | アーカイブ (Linux) を展開して hello・例題を動かす。イメージの試験 (§9.7。windows の試験は、受諾して取る前段を含み、ボリュームを最後に消す)。hosted の Windows・macOS のランナーでの hello の実行は任意 (要確認: 費用) |
| `publish-release` | **`contents: write`** | `gh release create` で Release を作り、アーカイブと `.sha256`・`SHA256SUMS` を付ける。**環境 `release` の承認が要る** |
| `publish-image` | **`packages: write`** (+ 任意で `id-token: write`・`attestations: write`) | `image.tar` を GHCR に `<version>` と `latest` で置く。**環境 `release` の承認が要る** |

- ワークフロー全体の権限は `contents: read` (今の `ci.yml` と同じ)。**`contents: write` と `packages: write` は公開の 2 ジョブだけ。**
- 公開の 2 ジョブは `needs: [scan, test]`。1 つでも落ちたら、何も作らない。
- 環境 `release` (リポジトリの設定。所有者が必要な承認者を設定する。**要確認**) が、「所有者が許したタグ」の機械的な歯止めになる。`v0.1.N` 以降は、所有者が承認するまで公開されない。
- **Release の作成** は AGENTS.md の「タグとリリースの公開は利用者の確認を得てから」と、これまでの運用 (タグだけ。GitHub の Release は作らない) とは別の、所有者の今回の指示である。承認の歯止めは上の環境。

### 10.3 アクションの固定

- 使うのは `actions/checkout`・`actions/upload-artifact`・`actions/download-artifact` だけ。**今の `ci.yml` と同じ SHA で固定する** (版はコメントに書く)。
- Docker は runner の `docker`・`docker buildx` をそのまま使い、**第三者のアクションを足さない** (`docker/build-push-action` などを使わない)。GHCR へは `GITHUB_TOKEN` を標準入力で `docker login` に渡す。Release は runner の `gh` を使う。
- 将来アクションを足すときは、40 桁の SHA で固定する。

### 10.4 SHA-256

- 各アーカイブの `<名前>.sha256` は `sha256sum` の形式 (`<hash>  <名前>`)。`SHA256SUMS` は 4 つの全部。
- `publish-release` は、付けたあとに Release から取り直して `sha256sum -c` で確かめる。

### 10.5 公開の前の検査 (`scripts/dist-scan.py`)

アーカイブを展開したものと、イメージのファイルの一覧 (`docker export` 相当) に対して、すべて通ったときだけ次へ進む。

1. **許す一覧。** `dist/manifest.txt` の許すパス (と許すパターン) 以外のファイルがあれば失敗にする。これがいちばん強い歯止めである。
2. **入れないファイル。** `.env`・`.env.*` (`.env.sample` も)・`.git`・`docs/artifacts/`・`target/`・`_build/`・`*.pem`・`id_*`・認証の情報。
3. **局所のパスとホストの情報。** ファイルの中身 (バイナリは文字列) に、`/home/<名前>`・`/Users/`・`C:\Users\`・IPv4 のアドレス・ssh のホスト名とユーザ名の形があれば失敗にする。許すのは `/app/`・`/work/` と、ライセンス文・例題の中の一般的な記述だけ。`CIRKA_REMOTE_*` の変数名は、`.env.sample` を含めないので、そもそも入らない。
4. **Microsoft・Apple のファイル。** (a) 名前: `libcmt*.lib`・`libucrt.lib`・`libvcruntime.lib`・`kernel32.lib`・`msvcrt*.lib`・`vcruntime*.dll`・`msvcp*.dll`・`*.sdk` (許すのは下の Open SDK の木だけ)・`MacOSX*`・`*.tbd` (同じ)。(b) **許す一覧とハッシュ:** Open SDK の木は、固定した配布物 (SHA-256 を確かめたもの) から作る **一覧 `dist/open-sdk.files.sha256` (パスと SHA-256)** とだけ一致してよい。`lib/cirka/sysroot/macos/` の下に、一覧にないファイル、または一覧と違うハッシュのファイルがあれば失敗にする。(c) **Apple の SDK のハッシュ:** CI が取った Windows の SDK (xwin の splat の全ファイル) と、`docker/Dockerfile.macos` のベースイメージの `MacOSX11.3.sdk` の全ファイルの SHA-256 を、その場で一覧にする。**一覧 (b) にないファイルが、この一覧と同じハッシュなら失敗にする。** Open SDK のヘッダは Apple の公開ソースから来るので、Apple の SDK のファイルと **同じバイト列になりうる**。そのため (b) に載るファイルは (c) より先に許し、(b) に載らないものだけ (c) で拒む。(d) `.lib` の中の Microsoft の著作権表示の文字列。
5. **秘密の形。** トークン・秘密鍵の形の文字列。
6. **ライセンス。** §8.4 の一覧の全部の文が `share/licenses/` にあること。
7. 検査そのものの試験 (`tests/dist_scan.rs` 相当、`misc`): 禁止のファイルや文字列を入れたダミーの木が失敗すること。

### 10.6 公開の時期

Release とイメージは、(1) FEAT-0347・FEAT-0348 のチケットがレビューを通り、(2) `scan` と `test` が通り、(3) 所有者が許したタグが push され、(4) 環境 `release` が承認されたとき**だけ**公開する。それまでは、`workflow_dispatch` の試験の実行でも、何も公開しない (成果物はワークフローの保存だけ)。

### 10.7 版とタグ

- 始まるタグ: `cirkalang-v0.0.N` (これまでの運用。タグは AGENTS.md の運用に従う)、`cirkalang-v0.1.N` 以降 (**所有者の承認が要る**)。`cirkalang-v1.0.0` は、パターンに入れない (仕様が固定されたあとの別の判断)。
- イメージのタグ: `<version>` (例 `0.1.1`) と `latest`。`latest` は常に最後のタグ。**既存のタグを上書きしない** (同じ版は再 push できない)。
- イメージの名前: `ghcr.io/<owner>/cirka` (`<owner>` は `github.repository_owner` の小文字)。OCI のラベル (`org.opencontainers.image.source`・`version`・`licenses`) を付ける。パッケージの公開範囲は初回は非公開なので、所有者が公開に変える (**要確認**)。

## 11. 実装の単位

| 単位 | 内容 | 状態 |
|------|------|------|
| FEAT-0346 | この設計書 | in-progress |
| D1 (ドライバ) | インストール後の配置の探し方 (道具・ランタイム・z3・xwin・sysroot)、LLVM の主版の確認、`.env.sample` (`CIRKA_SDK_CACHE_DIR`・`CIRKA_ACCEPT_MICROSOFT_LICENSE`) | 起票予定 |
| D2 (ドライバ) | Windows 向けの SDK を利用者の側で取る流れ (§4.2): 受諾の印 (`--accept-microsoft-license`・`CIRKA_ACCEPT_MICROSOFT_LICENSE`)、`xwin` の呼び出し、受諾がないときの停止とメッセージ、取得の失敗の後始末、`CIRKA_SDK_CACHE_DIR` からの探し方、試験 (Windows ホストの `cirka.exe` の扱い §4.5 を含む) | 起票予定 |
| D3 (ドライバ) | Linux から macOS へのリンク (`-isysroot`・`SDKROOT`・`ld64.lld`・署名・ADR-262 の更新)。ランタイムが使う libSystem の記号の一覧の試験。出力に SDK 由来のオブジェクトが入らない検査。Open SDK が使えないときの代案 (§5.2) の用意 | 起票予定 |
| D4 (実機) | Open SDK でリンクしたプログラムを **本物の Mac** (arm64 と x86_64。今の手順 `scripts/mac-run-tests.sh`) で動かす。ランタイムの記号の存在・stub と SOURCES.md の突き合わせ・配布物の木のハッシュの再現を確かめる。配布物の木から `dist/open-sdk.files.sha256` を作る | 起票予定 |
| D5 (ビルド用のイメージ) | `docker/Dockerfile.macos` の `MacOSX11.3.sdk` を Open SDK 11.3 で置き換えられるかの確認と、置き換え (引数で切り替え)。`check-cross-artifacts.py` の検査が同じ結果になること | 起票予定 (配布の公開の条件ではない) |
| FEAT-0347 | Release のワークフローとアーカイブ (`dist/`・`scripts/dist-*`) | todo (D1〜D4 に依存) |
| FEAT-0348 | `docker/Dockerfile.linux`・`Dockerfile.dist`・`docker-bake.hcl` と、イメージの試験 | todo (FEAT-0347、D1〜D4 に依存) |

D1〜D5 の番号は、FEAT-0346 のレビューのあとに起票して決める。D1〜D3 はコンパイラの実装で、AGENTS.md の作業フロー (テスト・ADR・設計書の更新) に従う。D2・D3 が通らない間は、アーカイブとイメージはその OS 向けのリンクの機能なしで作れる (OS ごとに外せる)。

## 12. Phase 7 での切り替え (ADR-409)

Phase 7 ([11-roadmap.md](11-roadmap.md) §5.4、FEAT-0349) は Rust のコードをすべて CirkaLang に移す。配布の中身も替わる。

- **替わるもの:** `bin/cirka` はセルフホストのビルド。**`lib/cirka/rt/` のランタイムも CirkaLang で書いたものに替わる** (最初は境界を変えず、同じファイル名・同じ配置・同じ flavour (release・debug・pic・pic-debug)。Rust のものと同じ試験で比べる)。
- **替わらないもの:** 配置 (§8.2)、アーカイブの名前、イメージの使い方、clang・lld・llvm-ar など (LLVM は C++ の外部の道具で、`cirka` が IR を渡す先であり、Phase 7 の移行の対象ではない。**要確認**: 所有者が「Rust 以外の外部の道具は残る」ことを認めること)、z3、xwin、Open SDK。
- **配布が種になる。** Phase 7 のブートストラップでは、各版を **前の版の配布物の `cirka`** でビルドする。公開された Release のアーカイブの SHA-256 を、リポジトリに種として固定する (`bootstrap/seed.toml` 相当。Phase 7 の単位が作る)。Rust も Cargo もない環境で全部がビルド・試験できることが、Phase 7 の完了の条件の 1 つである。
- 期間中は、同じタグの Release に Rust のビルドとセルフホストのビルドの両方の内容を **作って比べる** (公開するのは 1 つ。どちらかは Phase 7 の切り替えの単位が決める)。Rust のビルドは凍結のあと、タグで残す。
- 実行ファイルの `cirka` と同じく、`lib/cirka/rt/` のランタイムも置き換わる。配置・ファイル名・flavour が同じなので、`cirka` の探し方 (D1) は変わらない。
- `docker/Dockerfile.windows`・`Dockerfile.macos`・`Dockerfile` の Rust のステージは、Phase 7 の切り替えのときに、セルフホストの種から作る形に替わる。`docker-bake.hcl` の named context の形は変わらない。

## 13. 提案が、レビューの決定と違う点

| レビューの決定 | 見つけたこと | 提案 (提案であり、決定ではない) |
|----------------|--------------|----------------------------------|
| macOS の第一案は osxcross-open-sdk、zig の `libSystem.tbd` は代案 | zig のファイルは由来もライセンスも書かれておらず、Apple の SDK の stub と同じ形に見えるので、**代案としても使えない** (§3)。Open SDK の出どころは作者の言明と SOURCES.md で、stub の突き合わせは未了 | 決定どおり Open SDK。zig の代わりの代案は、同じ形の stub を自分で生成する案 (§5.2 の C)。次に `SDKROOT`・オブジェクトまで。**11.3 の SDK を選ぶ** (§5.4) |
| APSL 2.0 の条件を 23 に書く | 条項は読んだが、要約を介しており、番号は未突き合わせ。義務の範囲は不明 | §5.6 に案を書き、実装のときに原文を読み直す。ソースの入手先を保つ約束 (12 か月) が増える |
| 公開前の検査で Open SDK を許し、Apple の SDK を止める | Open SDK のヘッダは Apple の公開ソース由来で、Apple の SDK と **同じバイト列になりうる**。単純なハッシュの拒否は誤って止める | Open SDK の一覧 (パスとハッシュ) を先に許し、一覧にないものだけをハッシュで拒む (§10.5) |
| Windows は xwin の形 (利用者の側で取得) | Microsoft のビルドツールの条文は docx で、読めていない。Windows SDK の条文は読めたが、Windows 以外のホストでの使用を許すとも禁じるとも書いていない | 決定どおり xwin の形。**法的な状態は不明** と書き、受諾は利用者が明示する。リリースの前に所有者が条文を確かめる。条文が禁じていたら mingw-w64 の代案 (§4.7) |
| アーカイブは linux・windows・macos の arm64 と x86_64 | 対象の表は linux x86_64・windows x86_64・macos の 2 つだけ | 4 つのアーカイブ (linux x86_64・windows x86_64・macos arm64・macos x86_64)。linux arm64 と windows arm64 は、コンパイラの対象に加わってから (所有者の確認) |
| 公開するものと試験するものが同じ | `docker load` は SBOM・来歴を落とす | OCI の tar を 1 回作り、試験も公開も同じ tar を使う (`skopeo copy --all`、要確認) |
| bake の named context で 3 つの Dockerfile をつなぐ | ルートの `Dockerfile` は成果物のステージを持たない | 新しい `docker/Dockerfile.linux` を足す。ルートの `Dockerfile` は変えない |
| Release を作る | 今の運用はタグだけ。AGENTS.md は公開に確認を要求する | 環境 `release` の承認を歯止めにする (所有者の設定) |
| Windows の Release の `cirka.exe` も同じ仕組みを使えるか | 使える (§4.5)。Visual Studio の開発用プロンプトの利用者は取得も要らない | `xwin.exe` を同梱する |

## 14. 不明と要確認の一覧

「不明」は条文や出どころを読めなかったもの、「要確認」は作業の中で測る・試すもの。

不明:
1. Visual Studio のビルドツールの使用許諾 (xwin が受諾を求める文書) の条文: 非 Windows のホストでの使用、再配布、第三者への提供。docx で、読めていない。
2. Windows SDK の使用許諾が、Linux のホストでの使用を許すか (禁じる条文は見つからず、許す条文も見つからない)。
3. リンクの結果である `cirka.exe` (静的な Microsoft の CRT を含む) の再配布と、ランナーでの受諾が所有者の受諾として足りるか (§4.6)。
4. Apple の Xcode and Apple SDKs Agreement の条文 (Apple の SDK は再配布しない)。
5. zig の `libSystem.tbd` の由来とライセンス (使わない)。
6. Open SDK が「Apple のものを含まない」こと (作者の言明)、stub と SOURCES.md の一致、SOURCES.md の後半、`LICENSES.md` の所在 (D4 が配布物を開いて確かめる)。
7. APSL 2.0 で私たちに課される義務の範囲 (§5.6。原文を読み直す。必要なら法務)。
8. ランタイムの記号の 11.0 での存在のうち、`getentropy` の availability と、stub が `_Unwind_*` を持つか (§5.5)。

要確認 (作業で確かめる):
9. lld の arm64 のアドホック署名の動作と、OSXCross 本体を使わず `--target`・`-isysroot`・`-fuse-ld=lld` だけで足りること (D3 の試験と実機)。
10. llvm-mingw の LLVM が ELF・Mach-O・COFF の全部を持つか、道具の一覧と大きさ (D1 の最初の確認)。
11. 各配布物の実際の大きさ、SDK の splat 後の大きさ (FEAT-0347・FEAT-0348 が測る)。
12. 出力が動く glibc の下限 (見込みは 2.34)。
13. `skopeo` が runner にあるか、`docker buildx bake` の `target:` が CI の Docker で使えるか (FEAT-0348 の最初の確認)。
14. xwin に渡す SDK・CRT の版の固定が、Microsoft のサーバから古い版が消えても効くか (§4.3)。
15. 代案 C (自作の stub) を使うことになったときだけ: その `compatibility-version` の値 (実機で動くこと)。
16. 環境 `release` の承認者の設定、GHCR のパッケージの公開範囲 (所有者の設定)。
17. コード署名・公証・SmartScreen (所有者の開発者アカウント)。
18. アーカイブに z3 と libclang を入れるか (大きさを測ってから)。
19. 入口が `/work` の uid/gid で動くスクリプトを持つか (D1)。
20. 「Rust 以外の外部の道具 (LLVM・z3・xwin) は残る」ことの所有者の確認 (§12)。

## 15. 一次の資料 (2026-12-28 に読んだ)

- llvm-mingw: `https://github.com/mstorsjo/llvm-mingw` の README・`LICENSE.txt`、`https://api.github.com/repos/mstorsjo/llvm-mingw/releases/latest` (`20261215`、LLVM 23.1.8)。
- mingw-w64 (代案): `https://raw.githubusercontent.com/mingw-w64/mingw-w64/master/COPYING.MinGW-w64-runtime/COPYING.MinGW-w64-runtime.txt`。
- Microsoft: `https://www.nuget.org/packages/Microsoft.Windows.SDK.BuildTools.MSIX/1.3.20250314.1/License` (Windows SDK の使用許諾)。`https://go.microsoft.com/fwlink/?LinkId=2086102` → `https://visualstudio.microsoft.com/license-terms/mlt031519/` (ビルドツールの使用許諾。条文は docx で、読めていない)。
- xwin: `https://github.com/Jake-Shadle/xwin` の README・`src/main.rs`・`src/manifest.rs`、`https://api.github.com/repos/Jake-Shadle/xwin/releases/latest` (0.10.0)。
- LLVM: `https://api.github.com/repos/llvm/llvm-project/releases/latest` (`llvmorg-23.1.8`)。
- osxcross-open-sdk: `https://github.com/tpoechtrager/osxcross-open-sdk` の README・`docs/SOURCES.md`・`docs/BUILDING.md`・`docs/FEATURES.md`、リリース API (`c5f472a`)、`SHA256SUMS`、コミット API。
- APSL 2.0: `https://opensource.apple.com/apsl/`。
- Apple の公開ソースの availability: xnu の `spawn.h` と Libc の `time.h` の写し (opensource.apple.com)。
- zig: `https://ziglang.org/learn/overview/`、`https://ziglang.org/download/index.json` (0.17.1)、`https://raw.githubusercontent.com/ziglang/zig/master/lib/libc/darwin/libSystem.tbd`、`https://raw.githubusercontent.com/ziglang/zig/master/LICENSE`。
- LLVM の lld の Mach-O: `https://reviews.llvm.org/D97994`。
- Apple: 使用許諾そのものは読めていない (§3)。
