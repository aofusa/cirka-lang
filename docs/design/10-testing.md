# 10. テスト戦略

正しさ、メモリ安全性 (リーク・不正アクセスなし)、性能 (Rust / GHC 比) を継続的に計測する。
正しさの基準は、aCHC では「GHC と同じ結果」、CirkaLang では「期待出力と証明の検査結果」。
すべて Docker コンテナ内の `scripts/ci.sh` で実行できること。

## 1. テストの種類と配置

| 種類 | 配置 | 対象 | 判定 |
|------|------|------|------|
| ユニット | 各クレート `#[cfg(test)]` | 全部 | |
| スナップショット | 各クレート `tests/` + `insta` | 全部 | AST / TT / Core / MIR / LLVM IR のダンプが期待どおり |
| MIR 実行 | `tests/mir/*.mir` + `.stdout` | 共通基盤 | インタプリタとネイティブの出力・確保/解放回数が一致 |
| Core 実行 | `tests/core/*.core` + `.stdout` (`.exitcode`) | 共通基盤 | 手書き Core が共通ドライバで動き、インタプリタとネイティブ (両 CLI の `run` を含む) の出力と終了コードが一致する。シグナルで終わったプログラムの終了コードは、シェルと同じく 128 + シグナル番号 (インタプリタの `cirka_exit_signal` と同じ。05-runtime.md §7) |
| bindgen | `tests/bindgen/gen/*.h` + `.hs`・`.cirka`・`.v2.cirka` (`.stderr`)、`tests/bindgen/run/<ケース>/` (ヘッダ・C のライブラリ・`Main.hs`/`Main.cirka`/`Main.v2.cirka`・`Main.stdout`)、`math.h` と `vulkan_core.h` の全体 | 共通基盤 (FEAT-0048) | 生成した宣言が期待どおりで aCHC と CirkaLang のフロントエンドを通る (`.v2.cirka` は `cirka bindgen --syntax=v2` の出力で、legacy の出力と同じ AST になる。予約語の名前を変える `keywords.h` を除く。FEAT-0306。`// achc: <バグ>` のケースは aCHC がまだ読めないので `.hs` を作らない)。`.v2.cirka` は整形した形 (`cirka bindgen --syntax=v2` が `cirka fmt` の正規の形で書く。FEAT-0307、ADR-179) で、`bindgen_v2_output_passes_fmt_check` が `cirka bindgen --syntax=v2 -o` の出力を `.v2.cirka` と比べ、`cirka fmt --check` を通すことと、標準エラーが空 (警告なし) のことを確かめる。`wide.h` は表示したままでは 100 桁を超える入力で、整形しなければ落ちる。整形できないときの経路 (表示したままの文と警告) は `cirka-bindgen` の単体テスト `v2_output_falls_back_to_the_printed_text`。生成したモジュールを使うプログラムが両 CLI の -O0/-O2 (と GHC) で期待どおりに動きリーク 0 (`Main.v2.cirka` は v2 で生成したモジュールを使い、`Main.cirka` と同じ出力)。システムのヘッダ全体を不透明型への後退なしに変換できる (両構文の出力が同じ宣言 (`print::print_module`) で、`vulkan_core.h` の v2 の出力は整形して比べ、もう一度整形しても変わらず、検査を通る。ライブラリの `Vulkan/Sys.cirka` はこの整形した v2 の出力と同じ)。bindgen は字句解析器のすべての予約語を名前に使わない (`bindgen_reserves_every_keyword`)。`CIRKA_LLVM_VERSION` の LLVM がなくても `CIRKA_CLANG` の LLVM の libclang を読み込む (`bindgen_finds_the_libclang_of_cirka_clang`、BUG-0086)。`requires: <ヘッダ>` のケースはそのヘッダがなければスキップする (Vulkan のヘッダは Docker イメージにあり、`scripts/ci.sh` はそれを要求する) |
| aCHC 実行 | `tests/achc/run/**/*.{hs,chs}` + `.stdout` (`.stdin`, `.args`, `.exitcode`, `.stderr`, `.warn`)。`Main.hs` のあるディレクトリは複数モジュールの一つのプログラム (他のモジュールはテストにしない) | aCHC | 出力一致、debug ランタイムでリーク 0 (終わり方が整ったもの: `main` が返ったか、捕まらなかった例外がアンワインドした。`exit`・`error`・中止の様式の例外 (`exitSuccess` を含む) でその場で終わったものはフレームが持つオブジェクトが残るので数えない。BUG-0067) |
| aCHC エラー | `tests/achc/fail/**/*.{hs,chs}` + `.stderr` | aCHC | 診断コードとメッセージが一致 |
| aCHC 差分 | `tests/achc/diff/**/*.hs` + `.stdout` (`.exitcode`) | aCHC | 期待値は GHC 9.4 (`-O0`) の出力。実行テストと同じ検査 (リーク 0・ネイティブとの一致) を -O2 だけで行い、GHC とも比べる (FEAT-0117)。`CIRKA_GHC` は未設定なら `ghc` で、空のときだけ比べない (`CIRKA_Z3` と同じ)。始める前に `[achc-diff] GHC comparisons with ghc <版>` か `[achc-diff] skipped the GHC comparisons: <理由>` を 1 行出し、CI は後者を許さない (BUG-0341) |
| aCHC 互換計測 | `tests/achc/compat/` (GHC testsuite / nofib の一部) | aCHC | 合格率は目標にせず、失敗理由の分類を記録 (ADR-025) |
| aCHC 検証 (後期) | `tests/achc/verify/{pass,fail}/**/*.{hs,chs}` | aCHC (H6〜) | 洗練型・契約・全域性が通る / 反例付きで失敗する (`CIRKA_Z3` 未設定ならスキップ) |
| CirkaLang 実行 | `tests/cirkalang/run/v0.0.N/**/*.cirka` + `.stdout` | CirkaLang | 出力一致、リーク 0。版ごとにディレクトリを分ける (v0.1.0 で加えたものは `run/v010/`。ソースの構文は下のヘッダ `-- syntax:` で決まる。legacy のものは `-- syntax: legacy` を書く)。C ライブラリの結果が OS で違うときは、OS ごとの期待の出力 `<名前>.<os>.stdout` (と `.exitcode`) を置く。`<os>` は `macos` か `windows` で、その OS で走るときに `<名前>.stdout` の代わりに使う (`Case::expect_file`)。Linux では使わない。bless はそのとき使ったファイルを書き換えるので、OS ごとのファイルは手で作る (例: `v006/libm_link.macos.stdout`。Apple の libm の `cbrt 27.0` は 3。BUG-0182) |
| CirkaLang 構文 | `tests/cirkalang/parse/*.cirka` + `.ast`、`tests/cirkalang/fail/syntax/*.cirka` + `.stderr` (legacy)、`tests/cirkalang/parse-v2/` と `tests/cirkalang/fail/syntax-v2/` (v2、FEAT-0304) | CirkaLang | AST のダンプと構文エラーが一致。`-- same-ast-as:` を持つ v2 のものは legacy の AST とも一致する (下記) |
| CirkaLang 整形・移行 | `tests/cirkalang/fmt/*.cirka` + `.fmt` (v2 の整形)、`tests/cirkalang/fmt-to-v2/*.cirka` + `.v2` と `fmt-to-v2/fail/*.cirka` + `.stderr` (`--to-v2`)、`crates/cirka/tests/fmt_cli.rs` (FEAT-0306) | CirkaLang | 整形の結果が一致し、もう一度整形しても変わらない。tests/ の v2 のソースはすべて整形でき (`cirkalang_fmt_v2_sources`)、`test/v2/` は整形済み。そのすべての行の末にコメントを加えても、コメントを失わず (1 行に 1 つ) に整形できる (`cirkalang_fmt_keeps_a_comment_at_the_end_of_every_line`)。`--to-v2` の結果は v2 で名前解決でき、整形済みで、2 度目の変換も同じ。`same-ast-as` の組の legacy 側は v2 側の AST になる。凍結した legacy のライブラリ (`tests/cirkalang/fmt-to-v2/lib/`。v2 に移す前の 27 モジュールの写しで、`Data/{Nat,Fin,Vect,Borrow}` と `Foreign` の 5 つは変換した `.v2` の写しも持ち、ライブラリのモジュールと同じ) を変換した結果と 14 の実行テストは、コマンドで検査・実行し (`--syntax=v2`)、変換したモジュールを読むプロセス内のビルド (`cirka::compile_with_library_dirs`) でテストを検査して MIR インタプリタで実行する (`cirkalang_fmt_to_v2_conversions`)。`cirkalang_library_is_formatted` は、ライブラリ (v2 の 28 ファイル) が `cirka fmt --check --syntax=v2` を通ることを確かめる。凍結した legacy のライブラリと tests/ の legacy のソース (失敗の試験 `fail/`・`parse/` を含む) はすべて変換でき、結果は整形済み (例外は試験の表 `TO_V2_CORPUS_UNCONVERTED` に書く。失敗の試験のソースで変換できないものはそれぞれのエラーで、E1012 でも内部エラーでもない)。`Vulkan/Sys.cirka` は変換の対象にしない (bindgen の出力で、v2 は `cirka bindgen --syntax=v2` で作り直す。その出力は bindgen の試験が検査する) |
| CirkaLang エラー | `tests/cirkalang/fail/**/*.cirka` + `.stderr` | CirkaLang | 型・所有権・全域性・証明の診断が一致 (ソースの構文は下のヘッダ `-- syntax:` で決まる。自分の構文で読まれていることも確かめる: 下の「読み違いの検査」。`fail/resolve-v2/` は v2 の名前解決の診断: 宣言していない型変数の E1101、FEAT-0305。`fail/syntax-mode/` は構文のモードの違うファイルの E1011。よくある書き誤りの案内 (FEAT-0306、ADR-162) は段ごとに `fail/syntax-v2/` (パーサ)・`fail/resolve-v2/` (名前解決)・`fail/type/` (推敲。`call_tuple*`・`match_partial_v2`) などに置き、書き誤りの形と試験の対応は FEAT-0306 のメモにある) |
| 診断の JSON | `tests/diag_json.rs` (厳密な JSON の読み取りと形式の検査)、`tests/lib.rs` の `compile_cirka_with` (`tests/cirkalang.rs` と `tests/guide.rs` が使う) と `tests/cirkalang.rs` の `cirkalang_json_diagnostics`、`tests/achc.rs` の `achc_json_diagnostics`、`tests/driver.rs` の `json_report_ends_before_the_program`、`tests/bindgen.rs` の `bindgen_json_errors` | 両 CLI (FEAT-0306、ADR-161) | CirkaLang のテストが報告するすべての診断と、aCHC の `tests/achc/fail` の診断・`run/h1` の警告を、プロセスの中で JSON にして検査する: JSON として正しい・すべての項目を持つ・行と列がバイトのオフセットの位置・レコードから人向けの表示を作り直すと元の表示と同じ。CLI では `--error-format=json` の出力を同じ実行の人向けの出力と比べ、終了コード・`summary` の数・`run` と `test` で `summary` がプログラムの出力より前にあることを確かめる。`achc_json_diagnostics` は `cargo test --test achc achc_json` で単独で動く |
| 診断の提案 | `tests/cirkalang/fail/fixable/*.cirka` + `.stderr`、`tests/cirkalang.rs` の `cirkalang_suggestions_fix_the_errors` | CirkaLang (FEAT-0306、ADR-161) | 提案 (JSON の `suggestions`) は正確な編集であることを確かめる: `fail/fixable` のプログラムはどのエラーにも編集があり、編集をすべて行うと (重なる編集は次の段に回し、段ごとに) コンパイルが通る。ほかの `fail` のケースでは、編集を行った診断が同じ所 (そのラベルの位置) で再び報告されず、構文解析だけの `fail/syntax-v2` では編集した所にエラーが出ない。`-- requires: z3` のケースは `CIRKA_Z3` 未設定ならスキップ |
| CirkaLang ソース内のテスト | `tests/cirkalang/test/**/*.cirka` + `.stdout` (`cirka test` の出力)・`.exitcode` | CirkaLang (v0.0.2〜) | `test` 宣言の成否と集計が期待どおり (ネイティブで、テストごとにリークの検査あり。オブジェクトを残すテストは失敗する: `leak`)。本体のビルドにテストが残らない (12-cirkalang.md §11、FEAT-0216)。`test/v2/` は `-- syntax: v2` のファイルで、同じ名前の legacy のファイル (双子) と同じ出力・終了コードになる (双子のないものは `-- v2-only: 理由` を書く)。`--contracts=check` で実行時の検査が失敗したときの文は、検査する所のファイルの構文の記法で洗練を書く (ADR-178)。そのため、述語に `if`・`match`・`let` がある検査の失敗は、双子で同じ報告にならず、双子に使えない (`twin_agrees` の注。それが要るテストは `-- v2-only:`)。ヘッダの `-- flags:` は `cirka test` に渡す。v2 のパッケージ (`packages/mixed_syntax/new-lib`) のテストもネイティブで実行する (FEAT-0306) |
| ゼロコスト | 抽象版と手書き版の組 | 共通基盤 | 確保回数と最適化後の IR の大きさが一致 (16-performance.md §2、FEAT-0061) |
| CirkaLang 検証 | `tests/cirkalang/verify/{pass,fail}/**/*.cirka` | CirkaLang (v0.0.4〜) | 証明が通る / 反例付きで失敗する (`CIRKA_Z3` 未設定ならスキップ。ソースの構文は下のヘッダ `-- syntax:` で決まり、`verify/fail/` は読み違いの検査も受ける) |
| ガイドの doctest | `docs/guide/**/*.md` のコードのブロック (`tests/guide.rs`) | 利用者向けのガイド | 完全なプログラムは終了コード 0・リーク 0・`output` と一致、`check` は通り、`fail` は拒否される (§1.1) |
| 契約の実行時検査 | `tests/cirkalang/contracts/` (名前のあるテスト関数が使う) | CirkaLang | `--contracts=check` で違反時に期待どおり停止 (インタプリタとネイティブ。正常に終わるものはリーク 0)。契約と洗練型の費用が 0 であること: `off` と、すべて示せた `verify` で、契約・洗練のない同じプログラムと MIR・LLVM IR (-O0・-O2) が同一 (`cirkalang_preconditions_cost_nothing`・`cirkalang_refined_values_cost_nothing`。FEAT-0305・0306) |
| メモリ | 実行テスト全体 | 全部 | `CIRKA_ALLOC=system` + valgrind でエラー 0 (ローカルは `scripts/memcheck.sh`、CI は制御行 `ci-memcheck: 1` (§6.5)。valgrind は開ける記述子の上限を起動時のソフトな上限に固定するので、起動の前にソフトな上限をハードな上限まで上げる。BUG-0038) |
| 並行性 | `tests/mir/run/` (`tsan: 1`)、`tests/mir/tsan/`、`tests/cirkalang/run/v005/` (`tsan: 1`)、`tests/cirkalang/fail/thread/` | 共通基盤 (FEAT-0045)、CirkaLang (v0.0.5〜、FEAT-0240) | ThreadSanitizer でエラーなし (TSan が動く環境で。下記)、`Send` の診断が一致 |
| 非同期 I/O | `tests/mir/run/evloop.mir` (`tsan: 1`)・`tests/mir/run/echo_10k.mir`、ランタイムの単体テスト、`tests/cirkalang/run/v005/` の `async`・`async_task`・`net_tcp`・`net_udp`・`http_echo`、`tests/cirkalang/fail/net/` | 共通基盤 (FEAT-0046)、CirkaLang (v0.0.5〜、FEAT-0241) | 1 つのループで 1 万の接続を同時に開いてエコーし、リーク 0。ループバックだけを使い、外の名前解決はしない (05-runtime.md §10.4)。ソケットの誤用 (2 度使う、何度も実行される関数に捕捉させる) と `extern "C"` への `Handle` の診断が一致 |
| OS 層 | ランタイムの単体テスト (`os.rs`、ヘッダの宣言)、`tests/cirkalang/run/v005/os_tool.cirka` | CirkaLang (v0.0.5〜、FEAT-0242) | 子プロセス (パイプ・終了コード・シグナルでの終了・ないプログラム)、シグナル (ブロックと待ち、プロセスへ送ったシグナルをループで受け取る)、メモリマップ、ディレクトリの操作が期待どおりで、リーク 0。作業は `/tmp` の新しいディレクトリで行い後片付けする (05-runtime.md §11.6) |
| Vulkan compute | `tests/cirkalang/run/v0.0.6/vulkan/` | CirkaLang (v0.0.6〜) | lavapipe 上で CPU 計算と一致、検証レイヤーのエラー・警告 0 (Vulkan がなければスキップ) |
| 双方向 FFI のサンプル | `examples/ffi/*/build.sh` と `tests/ffi_examples.rs`、`bench/ffi/` | 共通基盤 (FEAT-1041) | 各サンプルの `build.sh` を動かし、できたプログラムを `CIRKA_LEAK_CHECK=1` で動かす (終了コード 0・標準エラーが空・標準出力が `expected/main.stdout` と一致)。`c_to_cirka` は、リリース用のランタイムで作って `CIRKA_ALLOC=system` + valgrind でも動かし (ビルドは相対パスの変数で。エラー 0)、panic する書き出しは `abort` (終了コード 134) とメッセージを確かめる。`bench/ffi` は N 回と 2N 回の確保の回数が等しい (呼び出しごとの確保がない) ことと、`checksum` が N から計算した値であることを確かめ、既定の N でも 1 回動かす。`python3`・`valgrind` がなければそのケースだけスキップし、数える (08-ffi.md §10.4) |
| アプリとセルフホスト (`apps/`・`selfhost/`) | `tests/apps.rs` (ハーネス)、各プロジェクトの `tests/cases/`、見本 `tests/apps-harness/` | CirkaLang (Phase 3、FEAT-0326) | プロジェクトごとに、`src/` の `cirka fmt --check` と `cirka lint` (エラー 0・警告 0)、`cirka test`、アプリのビルドと各ケース (引数・標準入力・環境変数・作業ディレクトリのファイルを決めて動かし、標準出力・標準エラー・終了コード・書いたファイルを期待と比べる。`CIRKA_LEAK_CHECK=1` でリーク 0、既定では release ランタイム + `CIRKA_ALLOC=system` + valgrind でもエラー 0)。形式と bless は 18-apps.md §1.2、設計判断は ADR-291・292。自己テストが、見本の成功と、出力の違い・整形の違反・Linter の警告・リークの検出を確かめる。Linux だけ (ほかではスキップの行を出す)。プロジェクトがなければ「見つからない」と表示して通る |
| 遠隔 GUI (任意) | `scripts/remote.sh` で手動実行 | macOS / Windows | CI には含めない。結果は `docs/artifacts/remote/` に置き、結論をチケットに記録 (§7)。スクリプト自体は `tests/remote_script.rs` が検査する (下の行) |
| 遠隔スクリプト | `tests/remote_script.rs` (偽の `ssh`・`rsync`・`scp`・環境ファイルと一時的な git リポジトリ) | 共通基盤 (FEAT-0052、ADR-241) | 変数が空ならスキップ・`--dry-run` は何も呼ばない・同期は追跡されるファイルだけ (`.env`・`target/` は送らない。macOS は rsync の一覧、Windows は tar の中身)・作業ディレクトリの規則 (絶対パス・`..`・空白・引用符・`$`・`;` などは拒否して何も呼ばない)・`fetch` は `docs/artifacts/remote/<側>/` にだけ書く (リンク・`..`・絶対パスを含む tar は拒否。`in/`・`rustup/`・`cargo/` は戻さない)・`build`/`run` は `RUSTUP_HOME`・`CARGO_HOME` を作業ディレクトリの中に設定し、ツールチェーンの `bin` を `PATH` の先頭に置き (チャンネルは `[0-9A-Za-z._-]` だけ)、cargo が無いときだけインストールする。`check` は `RUSTUP_AUTO_INSTALL=0` だけを設定する・`put` は普通のファイルだけを `_remote/in/` へ送る (`.env`・シンボリックリンク・空白や `;` を含む名前は拒否)・Windows の行は cmd.exe でも PowerShell でも同じ意味になる (引数は英数字と `. _ / : = , + @ \ -` だけ。外側以外の `"`・`$`・バッククォート・非 ASCII を行に置かない。dry-run でも検査)・Windows のデバイス名のファイルは `put` で拒否する・`check` は何も変えない・リポジトリのファイルにホスト名・IP・ホームのパスがない。本物のホストへの接続は含まない |
| 性能 | `bench/` | 全部 | hyperfine で比較し記録 |
| ファズ | `fuzz/` (cargo-fuzz、後半) | 両パーサ・型検査 | パニックしない |

### 1.1 利用者向けドキュメントのコード

`docs/guide/` (利用者向けのガイド、FEAT-0308) のコードのブロックは、`tests/guide.rs` が取り出して検査する (doctest。ADR-223)。
ブロックの情報文字列 (` ``` ` の直後) を次の規則で書く (ADR-220。読者向けの説明は `docs/guide/README.md`)。

| 情報文字列 | 検査 |
|------------|------|
| `cirka` | v2 の構文の CirkaLang (`.cirka`) |
| `cirka-legacy` | legacy の構文の CirkaLang (`--syntax=legacy`) |
| `chs` | aCHC の `.chs` |
| `hs` | aCHC の `.hs` |
| `cirka-repl`・`achc-repl` | `cirka repl`・`achc repl` の会話の記録。入力の行 (`> ` と `\| ` で始まる行) を、同じプロセスの中で REPL のセッション (`cirka_driver::repl::run_session`) に流し込み、標準出力を残りの行と比べる (ADR-224) |
| `output` | 直前のブロックの標準出力の期待値 (検査の対象ではなく、直前のブロックの比較先) |
| `sh`・`text`・`toml`・`json`・`rust`・`c`・`diff`・`yaml`・`markdown` | 検査しない (許可リスト) |

すべてのフェンスに言語を書く。上の一覧にない名前 (綴りの誤りを含む)・言語のないフェンス・語が 2 つ以上の情報文字列 (`cirka check`) は、そのブロックのケースの失敗にする。
言語の後にコンマで属性を続ける (空白は入れない)。

| 属性 | 扱い |
|------|------|
| (なし) | 完全なプログラム (`main` のあるモジュール)。検査して、`--interp` とネイティブの両方で実行し、終了コード 0・リーク 0 で終わること。直後が `output` のブロックなら、両方の標準出力がそれと完全に一致すること |
| `,native` | ネイティブの機械語が要る完全なプログラム (スレッド・イベントループ・`Std.Net`・C のコールバックなど、`--interp` が `Unsupported` で拒否するもの)。ネイティブだけで実行する。`--interp` が拒否しないブロックに付けると失敗にする (印を正確に保つ)。直後の `output` のブロックが必要 (ADR-223) |
| `,check` | 検査だけして実行しない (`main` のないモジュール、入力・ファイル・ネットワーク・引数が要るプログラム)。ただし aCHC (`hs`・`chs`) のブロックには `main` が要る (`achc check` は `main` のないモジュールを E0606 で拒否する) |
| `,fail=E1234` | `cirka check` (`achc check`) が拒否すること。`=` の後は、期待する診断のエラーのコード (`E`。警告の `W` は不可) で、**必須** (コードのない `,fail` は失敗にする。無関係な誤りでも通ってしまうため) |
| `,ignore` | 検査しない。同じ節の近くに完全な例がある断片と、擬似コードだけに使う |
| `,flags=--contracts=check` | コンパイラのフラグを 1 つ渡す (テストのヘッダ `-- flags:` と同じ働き)。完全なプログラム・`check`・`fail=…` と組にでき、`flags=` は何度も書ける (`cirka,check,flags=--contracts=check`)。渡せるのは検査・実行の経路が取るフラグと、検査を弱めない値だけ: `cirka`・`cirka-legacy` は `--contracts=check\|verify`・`--libraries=verify\|trust`・`--extern-items=all\|used`、`chs`・`hs` は `--ownership=warn\|strict`・`--cycles=warn\|error\|collect` (`off` は渡せない)。aCHC のブロックの先頭のコメントの `-- flags:` (実行テストと同じく効く) も、同じ許可リストに従い、外れると失敗にする。`--syntax=` は言語が決めるので渡せない |

- 例は、通っているテストから写して作る。ガイドは、テストで動くことを確かめてある機能だけを書く。

**doctest の動き** (`tests/guide.rs`、スイート名 `guide`):

- `docs/guide/**/*.md` を並べ替えた順に読み、フェンス (` ``` ` と `~~~`。字下げしたものも) で囲まれたブロックをすべて取り出す (読み取りは `tests/markdown.rs`。
  リンクの検査も同じものを使う)。情報文字列が `cirka`・`cirka-legacy`・`chs`・`hs` のブロック (と、規約に違反するブロック) 1 つが、ハーネスの 1 ケース (名前は
  `docs/guide/<ページ>:<開きのフェンスの行>`) で、並列に動く。件数は `[guide] N passed, …` の行に出るので、ほかのスイートと同じく数えられる。
- ブロックは、ケースごとの作業ディレクトリ (`_build/test-work/guide-src/`) に、言語に合う拡張子 (`.cirka`・`.chs`・`.hs`) のファイルとして書き出す。
  `cirka` は `--syntax=v2`、`cirka-legacy` は `--syntax=legacy` で読む (ブロックの言語がそのまま構文を決める。ヘッダ `-- syntax:` は要らない)。
  aCHC のブロックの先頭のコメントの `-- flags: --ownership=…` は、実行テストと同じく効く。コンパイルは、実行・失敗のテストと同じ
  `cirka_integration::compile_cirka_with` (CirkaLang。診断の JSON も検査する) と `achc::compile` で行う。
- 属性ごとの検査:
  - (なし): 完全なプログラムを (テストを取り除いて) コンパイルして -O2 の MIR にし、2 通りで実行する (ADR-223):
    1. `--interp`: `cirka run --interp` の既定のモード (`fast`) と同じ実行 (`cirka_driver::interp::capture`。`run` と同じ `execute_with` を、出力をためて呼ぶ)。
       終了コード 0・リーク 0 (`interp::leak_line`。`cirka run --interp` と同じ規則) で終わり、直後のブロックが `output` なら標準出力がそれと完全に一致すること。
       `Unsupported` で拒否されたら、`,native` の印を勧める診断で失敗にする。
    2. ネイティブ: `check_native_linked` で、デバッグ用とリリース用のランタイムの両方でリーク 0 (`CIRKA_LEAK_CHECK=1`)・終了コード 0 を確かめる。標準出力は `output` のブロックと
       **完全に** 一致すること (正規化なし。末尾の改行も含む。`.stdout` ファイルと同じ比べ方で、差は `-` が期待・`+` が実際の行の差分で示す)。
    `output` がなければ標準出力は決まらないので、`--interp` の出力をネイティブの基準にする (今のガイドに `output` のないプログラムはない)。確保・解放の回数の比較は、
    ネイティブ同士 (デバッグとリリース) だけで、機械とはしない。入力・引数はない (標準入力は空)。
  - `,native`: `--interp` の実行を、拒否されること (`RunError::Unsupported`。スレッドや C のコールバックの呼び出しに来たところで、機械が実行を終える) の確認にする。
    動いてしまった (終了した) 場合と、`Unsupported` 以外の誤りで終わった場合は失敗にする。そのあと、ネイティブだけで実行して `output` と比べる。`output` のブロックがなければ失敗にする。
    今のガイドの `native` は 3 つ: `book/05` と `examples/04` のセッション型 (`S.connect` のスレッド)、`book/06` の `qsort` (C のコールバック)。
  - `cirka-repl`・`achc-repl`: 記録の入力の行 (プロンプト `> `、続きは `| `。プロンプトを除く) を、`cirka_driver::repl::run_session` に読ませる。
    これは `<tool> repl` が標準の入出力で呼ぶのと同じ関数で、標準出力だけをバッファにする (診断は標準エラー出力のまま)。バッファが、記録の出力の行 (入力でも空行でもない行を、並びのままつないだもの) と
    一致すること。入力ごとの対応ではなく、全体の並びを比べる。終了状態が 0 でなければ失敗にする。直後の `output` は期待出力ではない (規約の違反)。
    記録が誤りを見せることはない: セッションが標準エラー出力に報告した誤り (診断・ツールの誤り・終了コードが 0 でない実行) の数を `run_session_counted` が返し、0 でなければ失敗にする。
    入力の終わりを `:{` が閉じていない記録と、最後の入力が括弧の閉じ忘れや行末の `=` で続いたままの記録も失敗にする (読み手は終わりでそれを実行してしまうので、切れた記録が通ってしまう)。
    空行の出力と、`> `・`| ` で始まる出力の行は書けない (README に書く)。
  - `,check`: フロントエンドだけを (テストを残して) 通す。`cirka check` / `achc check` が検査する型・所有権・全域性・証明 (Z3) を含み、コード生成は含まない。
    エラーがなければ合格。aCHC は `SourceTests` を見ず、どのモードでも `main` を要求する (E0606)。
  - `,fail=E1234`: 同じ検査が誤りを報告し、診断に `error[E1234]` があること (失敗のテストの `.stderr` と同じ表示を探す)。コードは必須。
    別の構文で読んだための誤り (E1011。`, but it is read in the …`) は、`fail=E1011` でなければ失敗にする。
  - `,flags=…`: 検査・実行のコンパイルに、そのフラグを足す (aCHC は、ブロックの先頭のコメントの `-- flags:` の後に足す)。
    ガイドの例は、テストのヘッダが `-- flags:` を使うものを、そのまま写せる (`,ignore` のブロックは、ページ名がスキップを失敗にする CI のパターンに当たると、その行も失敗にされる。今はない)。たとえば `--contracts=check` のテスト (book/07 の契約の例) は
    `cirka,check,flags=--contracts=check` と書く。既定の `--contracts=verify` では、示せない事前条件が E0501 になるため。
  - `,ignore`: 検査しない。ハーネスの skipped として数える。
  - 規約の違反は、そのブロックのケースの失敗にする: 属性の誤り (`,chek`・コードのない `,fail`・`check` と `fail=…` の両方)・許可されない `flags=`・
    言語の誤り (許可リストにない名前: `Cirka`・`cirka_legacy`・`crika`・`haskell` など。言語のないフェンス)・語が 2 つ以上の情報文字列・
    閉じていないブロック・引用 (`>`) の中のフェンス (読み取りが見ないので、そのままでは検査されない)・完全なプログラムの直後でない `output`。
    許可リストの言語 (`sh`・`text` など) は検査しない。
- Z3: 証明を含むブロックは Z3 が要る。検証のテストと同じく、Z3 がなく、診断が「Z3 が見つからない」ためのものなら、そのケースは skipped にする
  (`CIRKA_Z3` を含むので CI の `--forbid-skip` が失敗にする。Docker のイメージには入っている)。
- 失敗は、ケースの名前 (`docs/guide/<ファイル>:<行>`)・情報文字列・理由 (診断・差分・終了コード・リーク) の順に報告する。
- 1 ページだけを動かすには、`CIRKA_TEST_FILTER=<名前の一部>` (ケース名の部分文字列。ほかのスイートと同じ) を付ける:
  `CIRKA_TEST_FILTER=book/03- scripts/ci.sh test guide`、1 ブロックなら `CIRKA_TEST_FILTER=book/03-ownership-and-borrowing.md:64`
  (部分文字列なので `:64` は `:640` にも当たる。ケースの作業用のファイルの名前は、ケース名から作った読める部分にケース名のハッシュを付けるので、ページ名が大文字小文字や記号だけ違っても衝突しない)。
  GitHub の CI の `ci-filter:` は環境変数を渡せないので、CI での再実行は `ci-shards: cirkalang-rest` のジョブ全体になる (doctest は 1 分ほど)。
- 完全なプログラムの実行は、`run_program` の 1 か所に集めてある。`--interp` (FEAT-0309) への切り替えは済んでいて、`--interp` とネイティブの両方を実行する (ADR-223)。
- Markdown のリンクの検査 (`tests/workspace.rs` の `doc_links_resolve`。本体は `tests/markdown.rs` の `broken_links`) は、フェンスで囲まれたコード (` ``` `・`~~~`、情報文字列は問わない) と
  インラインのコード (バッククォートで囲んだ部分。同じ長さのバッククォートで閉じ、空行をまたがない) を読まない。そのため、コードの中に `](x)` と書いてよい (GitHub でもリンクにならない)。
  読み取りが正しくできないページ (閉じていないフェンス・引用の中のフェンス) は、リンクの検査が失敗にする (読まれない部分が黙って増えないように)。`page.md#anchor` と `#anchor` のリンクは、対象の ATX 見出し (`#`〜`######`。下線の見出しは読まない) に
  GitHub の規則の見出しの ID (小文字にし、文字・数字・`-`・`_` 以外の記号を除き、空白を `-` にする。同じ ID の 2 つ目からは `-1`、`-2`) があるかも確かめる
  (リンクの検査の関数 `broken_links` は、見出しのある・ない 2 つのリンクを持つ小さなファイルの組で `tests/markdown.rs` の単体テストが動かす)。
  - GitHub と違う点 (既知): 強調の記号 (`## _a_` の `_`) は ID に残る。下線の見出し (setext) と `<a name=…>` の ID は読まない。明示した見出し `Part 1` と、番号を付けた 2 つ目の `Part` (`part-1`) の衝突は区別しない。結合文字は落ちる。
    ガイドの見出しにはどれも当たらない。当たりそうなら、見出しを言い換える。
  - インラインのコードの読み取りの限界 (既知): 空白だけの行でしか終わらない (リストの項目・見出し・表の区切りでは終わらない)。バックスラッシュによるバッククォートのエスケープは読まない。全文書のリンクの検査が通ることは CI で分かるが、この限界で隠れたリンクは検出できない (誤った「壊れたリンク」は CI に出るが、隠れたものは見えない)。
  - フェンスの読み取りの限界 (既知): 引用 (`>`) の中のフェンスは読まない (上のとおり失敗にする)。バイトオーダーマークは読み飛ばす。4 文字以上の字下げのフェンスは、CommonMark では字下げのコードだが、
    リストの項目の中のブロックを見つけるためにフェンスとして読む。閉じないフェンスはページの最後までをブロックとして読む。

## 2. テストハーネス (`tests/harness`)

- 各テストファイル先頭のコメントでオプションを指定できる (Haskell の `{-# ... #-}` の pragma の行は飛ばす。BUG-0010):
  ```
  -- flags: -O2 --ownership=strict   (aCHC の typeck / run テストは --ownership= を解釈する。typeck の既定は strict)
  -- runtime-env: CIRKA_STACK_SIZE=64M
  -- expect-leak: 1          (循環の警告テストなど、意図的なリーク)
  -- skip-backend: llvm      (インタプリタのみで実行)
  -- skip-backend: interp    (ネイティブのみで実行。スレッドや C からのコールバックを使うテスト。期待出力は `.stdout`
                             (と `.exitcode`。aCHC と Core の例外のテストは `.stderr` もリリース版のランタイムの実行と比べる)。
                             各構成の実行が、解放されずに残るオブジェクトの数 (allocs − frees) と CAF が持つオブジェクトの数
                             (統計の caf_held) の一致を自分で確かめる (下の「インタプリタが動かせないプログラムの残るオブジェクト」)。
                             確保の数そのものはスレッドの進み方で変わってよい)
  -- opt-levels: 2           (aCHC の run テスト: 指定した最適化レベルだけで実行。既定は 0 と 2)
  -- max-allocs: 3001000     (ネイティブ実行の確保回数の上限。CIRKA_STATS の allocs)
  -- max-forced: 1001000     (ネイティブ実行で評価されたサンクの数の上限。CIRKA_STATS の forced)
  -- max-live: 400           (ネイティブ実行で同時に生きていたオブジェクトの数の上限。CIRKA_STATS の max_live。BUG-0067)
  ; opt-max-allocs: 20       (Core の run テスト: 最適化した後のインタプリタの確保回数の上限。FEAT-0081)
  -- max-array-copies: 0     (in-place 更新で共有配列をコピーした回数の上限。CIRKA_STATS の array_copies)
  -- tsan: 1                 (ネイティブ実行を ThreadSanitizer 版でも行う。既定のアロケータと CIRKA_ALLOC=system の 2 通り)
  -- memcheck: skip          (scripts/memcheck.sh でも valgrind を通さない。理由を続く注釈に書く: 時間に依存する順序、
                             valgrind が posix_spawn を通常の fork で動かすことなど。BUG-0038)
  -- same-cost-as: x_hand.hs (ゼロコストの組。下記)
  -- same-ast-as: parse/x.cirka (CirkaLang の parse-v2 テスト: v2 の構文の AST が、tests/cirkalang/ からの相対パスの
                             legacy のプログラムの AST と、ソースの位置を除いてすべて一致する。下記)
  -- syntax: v2|legacy       (CirkaLang の run・エラー (`tests/cirkalang/fail/` の `syntax`・`syntax-v2` 以外)・verify のテスト: このソースの
                             構文。`--syntax=<値>` でコンパイルする。FEAT-0304、FEAT-0305、FEAT-0307。決め方は下の「テストのソースの構文」)
  ```
- **インタプリタが動かせないプログラムの残るオブジェクト** (`-- skip-backend: interp` など、ハーネスに `interp_ok` が偽で渡るもの。
  BUG-0345、ADR-423): リーク検査をする実行 (`check_native_linked` の `leak_check`) では、debug・release と、`-- tsan: 1` なら ThreadSanitizer の
  2 通り (既定のアロケータと `CIRKA_ALLOC=system`) の、どの実行も統計の行に `caf_held` (終了のときに CAF から届くオブジェクトの数。05-runtime.md §8) を出し、
  `allocs >= frees` かつ `allocs − frees == caf_held` を満たす。欄がなければ `no caf_held`、合わなければ
  `[<構成>] allocs/frees (a, f): expected allocs − frees == caf_held (N)` で失敗にする。比べるのは同じプロセスの中の数だけである。
  - debug の実行のリーク検査 (`objects leaked`・`debug runtime`・`leak check skipped` の行で失敗) は変えない。debug のランタイムは、リークが
    なかったとき `caf_held` の歩き方を生きているブロックの数と比べ、違えば `cirka: caf_held mismatch` を出す。ハーネスはこの行でも失敗にするので、
    debug のどの実行も歩き方そのものを確かめる (歩き方は全構成で同じコード)。release と ThreadSanitizer の実行は、リークの検査を持たない
    代わりに、残ったオブジェクトがすべて CAF から届くことを数で確かめる。
  - 前の規則 (debug の実行の allocs − frees を基準にし、ほかの構成も同じ数にする) をやめた理由: プロセスが評価する CAF の数は、スレッドの
    進み方で変わりうる。`callback_struct_args_late` では、C のスレッドの旗をまだ見ていない枝だけが `Std.Thread.yield` の CAF (IO の
    大域の値は MIR では CAF で、`$init` が動作の閉包を 1 度確保する) を評価するので、yield した実行は 3 つ、しなかった実行は 2 つを残す。
    debug の実行が yield せず、ThreadSanitizer の実行が yield すると、どちらも正しいのに数が合わずに落ちた。各実行の中で比べれば、
    評価した CAF の分だけが数に入る。
  - インタプリタが動かせるプログラム (`interp_ok`) は今までどおり、確保と解放の数をインタプリタの数とちょうど比べる。`check_limits` と、
    リーク検査をしないテスト (`leak_check` が偽: 整った終わり方でないもの) も変えない。
  - 制限: 実行ファイルでは、C のスレッドが Cirka のコールバックを呼んで確保した数は、合計の統計に足されない (足すのはライブラリの形の
    `watch_host_thread` だけ)。そのようなテストでは allocs − frees が caf_held より小さくなり、この規則で失敗する。今のテストにはない
    (検証層のコールバックをドライバのスレッドで受ける `vulkan_async` は、CI の結果で確かめる)。
- **v2 の構文と legacy の AST の一致** (`-- same-ast-as: parse/<名前>.cirka`、FEAT-0304): `tests/cirkalang/parse-v2/` のテストは、
  v2 の構文の AST が指定した legacy のプログラムの AST と一致することを確かめる。比べるのは `--dump=ast` の表示 (`print_module`。
  多重度の一部や暗黙の引数などを省く) ではなく、AST 全体の `Debug` の形からソースの位置 (`Span`) を除いたもの
  (`cirkalang_syntax::print::structure`)。値が `parse/<名前>.cirka` の形でない・ファイルを読めない・先頭のコメントに `same-ast-as` が
  あるのに `-- same-ast-as: 値` の形でない、のいずれもテストの失敗にする (比較が黙って行われなくなるのを防ぐ)。
- **テストのソースの構文** (FEAT-0307、12-cirkalang.md §9.1 の設計判断 44。CirkaLang): 既定の構文が v2 でも legacy のテストが変わらないよう、
  ハーネスはテストのソースの構文を既定に頼らずに、次の順で決める: (1) ヘッダ `-- syntax: v2|legacy`、(2) 名前 (`.v2.cirka`・`parse-v2/`・
  `fail/syntax-v2/` は v2。ヘッダを書けない `bindgen/gen/<case>.cirka` (`cirka bindgen --syntax=legacy` の出力そのもの) と `fmt-to-v2/` (変換の入力。
  変換は注釈を写すのでヘッダを書くと期待出力にも入る) は legacy)、(3) 最も近い `cirka.toml` の `syntax`、(4) 既定 (`Syntax::DEFAULT`)。
  - `cirka` はヘッダを読まない。テストが `cirka` にソースを渡すときは、呼び出し側が `--syntax=` を渡さなければ、ヘッダの値を `--syntax=` にして
    渡す (`cirka_integration::syntax_flag`。`compile_cirka_with`・`cirkalang_modules`・`same-cost-as` の手書き版・`mir_of` が通る)。
  - legacy のパッケージは `cirka.toml` に `syntax = "legacy"` を書く (`edition` は `"0.1.0"`)。キーのないパッケージは既定の構文で読まれる。
  - **読み違いの検査** (`read_in_its_syntax`): 失敗のテスト (`fail/`・`verify/fail/`・modules と packages の `.stderr`) の診断が「他方の構文で読んでいる」
    と言う (E1011、または他方の構文に見える行の注記。どちらも「, but it is read in the」を含む) なら、期待出力と比べる前に失敗にする。わざと他方の
    構文で読む `fail/syntax-mode/` と `packages/wrong_syntax` だけは除く。印を残したまま `--to-v2` で変換したファイルが E1011 を期待出力にして、その
    テストがほかに何も確かめなくなるのを防ぐ (`--to-v2` は注釈を写すので、v2 に移すときはヘッダを外す)。変換の集まりの失敗のテストも同じ検査を通す。
- **確保回数の上限による性能の回帰試験** (`-- max-allocs: N`): 時間の上限は機械の速さで揺れるので置かず、確保回数 (`CIRKA_STATS` の `allocs`) で
  漸近の悪化 (2 乗の挙動) を捉える。例: `run/v010/show_linear` (v2。BUG-0111) は文字列とリストの `show` が長さに比例して確保することを、確保回数の上限
  (修正後 8,808 に対し 9,000。修正前のライブラリでは 29,360) で確かめる。上限は修正の前後の比で決め、入力の大きさによらない比にする。
- **ゼロコストの組** (`-- same-cost-as: FILE [+N]`、FEAT-0061。aCHC と CirkaLang の run テスト): 抽象 (newtype・型クラス・高階関数・借用) を使うプログラムと、
  同じディレクトリに置いた手書き版 `FILE` を -O2 で比べ、抽象版が **確保回数・実行した MIR の命令数・RC 操作の数・最適化後の MIR の大きさ**
  のどれも手書き版を超えないことを確かめる (`+N` は入口の定数のコストなどの許容量)。命令数はインタプリタが数える
  (`interp::Stats::steps`、命令と終端命令。機械に依存しない)。MIR の大きさは全関数の命令と終端命令の数。
  手書き版も通常の run テストとして実行される。例: `tests/achc/run/zerocost/`、`tests/cirkalang/run/v003/borrow_loop.cirka`。
- **ThreadSanitizer** (`tsan: 1`、FEAT-0045、05-runtime.md §9.7): TSan 版のランタイム (`target/rt-tsan`、`RUSTC_BOOTSTRAP=1` でビルド) と
  `sanitize_thread` 付きの生成コードで実行し、`TSAN_OPTIONS=halt_on_error=1` で報告が出れば失敗にする。
  検査が働いていることは、わざとデータ競合を入れた `tests/mir/tsan/race.mir` を TSan が報告することで確かめる
  (`tests/mir.rs` の `tsan_reports_a_data_race`)。TSan は実行で起きた競合だけを報告するので、共有されたオブジェクトのアトミックな RC が
  どの実行でも 2 つのアクセスを順序づけない形にしてある。
  TSan (LLVM 18) は高エントロピーの ASLR のもとで `personality(2)` を使って自分を再実行する。Docker の既定の seccomp プロファイルは
  これを禁じるので、開発用コンテナはこれだけを許すプロファイル (`docker/seccomp.json`、FEAT-0084) で動かす。
  ハーネスは小さなプログラムで TSan が動くか試し、動かない環境 (既定のプロファイルのコンテナなど) では TSan の構成を飛ばす。
  `scripts/ci.sh` は TSan が動かなければ失敗する。
- **ランタイムの単体テストの ThreadSanitizer** (`scripts/ci.sh runtime-tsan`、`runtime` のジョブ、BUG-0322・FEAT-1048): `cirka-runtime` の
  単体テストのうち、ランタイムのコードを複数のスレッドで動かすもの、ランタイムのオブジェクトをスレッドの間で渡すものを
  `-Zsanitizer=thread` で動かす (05-runtime.md §9.7)。`-Zbuild-std` で std も計装して建て直す (計装しない std では、std 自身の同期と
  `Arc` の fence に偽の競合が報告される)。そのために CI のイメージに `rust-src` を入れる (`rust-toolchain.toml` には書かない)。
  この建て直しは unwind で行う (`CARGO_PROFILE_DEV_PANIC=unwind`。テストの二進は unwind するので、dev の `panic = "abort"` のままだと core が 2 通り建ち、`duplicate lang item` で止まる。CI の実行 52141553590)。
  std の crates.io の依存は、ジョブのコンテナが実行時に取ってくる。
  前から使っているローカルのイメージには `rust-src` がないので、`docker compose build` で作り直すまで、この段 (と `scripts/ci.sh runtime`・`all`) は失敗する。
  - 絞り込みは libtest の位置引数 (テストの名前の部分文字列) で、どれかに当たるテストを 1 つの二進の 1 回の実行で動かす。
    `main_thread::` (最初のスレッドで呼ぶ待ち行列と、同じ頼みの中で文字列を写す 2 つの関数。21-gui-input-audio.md §6.1)、
    `evloop::` (別のスレッドからの遠隔の投入、`blocking` のスレッドプールとその結果の受け口。1 つのスレッドで動く残りのテストも一緒に動く)、
    `tls::` (スレッドごとの TLS のブロックと errno)、`library::` (8 つのスレッドから同時の init と shutdown、ホストのスレッドの終わり)、
    `src/tests.rs` のスレッドを使う 7 つ (`MVar` とチャネル、ピンポン、共有のサンク、共有の `MUTVAR`、`spawn` と join、スレッドごとのアロケータの状態、
    別のスレッドが解放するオブジェクト)、`alloc::tests::take_stats_counts_since_the_last_take` (終わったスレッドの統計)、
    `dense::tests::the_detection_is_race_free` (同時に CPU を調べるスレッド)。
    `src/tests.rs` のモジュールの名前 `tests::` はどのモジュールのテストの名前にも含まれるので、名前で 1 つずつ選ぶ。
    `alloc::`・`dense::` の残りは 1 つのスレッドのテストで、`alloc::` の巨大ページのテストは glibc の `malloc` を前提にする (TSan は `malloc` を置き換える)。
  - 外すもの: `os::` はスレッドを、試験のプロセスから fork した子で動かす (試験のハーネスのスレッドにシグナルを取らせないため)。
    スレッドのあるプロセスの fork の後、TSan は子で何も検査せず、子がスレッドを作ると子を終える (`die_after_fork`)。
    `exception::tests::the_hook_gets_a_new_stack_deep_in_one` のスレッドは、大きさの分かったスタックを与えるだけで何も共有しない。
    `io::tests::stdin_characters`・`stdin_lines` の 2 つ目のスレッドは std でパイプに書くだけで、ランタイムは 1 つのスレッドで読む。
    足したテストに、TSan の遅さ (5〜15 倍) で壊れる時間の条件はない (待つ時間の下限と、10 秒・60 秒の上限だけ)。
  - 出力先は `target/rt-tsan-test` で、`scripts/test-counts.py` はこの二進を `cirka_rt <src/lib.rs> [tsan]` と数え、debug の実行と分ける (今は 49 のテスト)。
    テストを 1 つも通さなかった実行 (どの絞り込みも何にも当たらない、二進が見つからない) は失敗にする (`--require-passed`)。
    絞り込みのどれか 1 つが何にも当たらない実行も失敗にする (名前を変えたテストが、黙って段から落ちないように)。
- `ACHC_BLESS=1` / `CIRKA_BLESS=1` で期待ファイルを更新。
- MIR モジュールの写し (dup/drop を外して入れ直したもの。`mir_perceus_roundtrip`、`mir_borrow_inference`) の実行は、bless の実行でも比べるだけにする。期待出力は持ち主の試験が書く (`tests/mir/run` は `mir_run_interpreter`・`mir_run_vm`・`mir_run_native`、`tests/mir/perceus` は `mir_perceus`)。期待出力が正しく変わる bless の実行では、写しの試験が古い `.stdout` と比べて落ちることがある (同じ二進の中で並列に走るため)。この赤は、パッチを当てた後の bless なしの実行で判定する。
- 失敗時は生成した `.ll`・ダンプを `_build/test-failures/<name>/` に残す。
- 並列実行 (`CIRKA_TEST_JOBS`)。
- ケースの時間とメモリの上限 (BUG-0041): コンパイラと MIR インタプリタはテストのプロセスの中で動くので、終わらないケースは
  止められない。ハーネスは見張りのスレッドを置き、1 ケースが `CIRKA_TEST_CASE_TIMEOUT` 秒 (既定 1800) を超えるか、テストのプロセスの
  実メモリ (`VmRSS`) が `CIRKA_TEST_MAX_RSS_MB` (既定は機械のメモリ (コンテナでは cgroup の上限 `memory.max` が小さければそれ) の 4 分の 3) を超えたら、走っているケースの名前と超えた上限を標準エラーに書いて
  プロセスを失敗 (終了コード 1) で終える。`scripts/memcheck.sh` (valgrind) では時間の上限を 10 倍にする。
- 対話するコマンドの試験 (FEAT-0309): `crates/cirka/tests/repl_cli.rs`・`crates/achc/tests/repl_cli.rs` は REPL の標準入力をパイプにして
  (プロンプトが出ない) 標準出力と標準エラーを比べる。`crates/cirka/tests/watch_cli.rs` は `CIRKA_WATCH_RUNS=2` で `--watch` を 2 回の実行で
  止め、出力の行を待ってからファイルを書き換える。どの待ちも 60 秒で打ち切り、残ったプロセスは止める (壊れたループが CI を止めない)。
  標準入力を流し込む試験は `cirka_testkit::run_with_stdin_timeout` で、動いている間に入力を書く試験とウォッチの試験は自分の待ちで、それぞれ打ち切る。
- CirkaLang のテストは版ごとのディレクトリに置き、古い版のテストも原則として通し続ける。
  版の変更で意図的に壊す場合は、リリースチケットと CHANGELOG に記録してテストを更新する。
- Vulkan の検証レイヤーの出力 (BUG-0287): `-- requires: vulkan` の実行テストは検証レイヤーを有効にして走り、レイヤーは誤りをプロセスの標準出力 (記述子 1) に書く。インタプリタと VM の段階はハーネスと同じプロセスで走るので、その出力は `RunResult.stdout` に入らず、何も検査しなかった。`cirkalang_run` は、そのような試験のインタプリタ (-O0・-O2) と VM の実行の間、`cirka_testkit::capture_stdout_fd` で記述子 1 を一時ファイルへ向けて捕まえ、`Validation Error` か `VUID-` を含む行があれば段階の名前とその行 (20 行まで) を付けて失敗にする (`cirka_integration::run_watching_validation`)。記述子 1 はプロセス全体のものなので、捕まえている間は 1 つのロックを取り、Vulkan の試験のこの段階は互いに直列になる (コンパイル・リンク・ネイティブの段階はロックの外)。捕まえた出力は終わりに記述子 1 へそのまま書き戻す (他のスレッドが書いた行を失わない)。捕まえるのは記述子 1 だけで、標準エラーは捕まえない。Rust の標準エラーは無バッファで、`eprintln!` が複数回の書き込みになり、捕まえている間に他の試験の行が分かれてしまうことがあるためで、レイヤーは標準出力に書く。ライブラリ (`Vulkan`) にメッセンジャを足さず、C のヘルパも試験に足さない。回帰試験は `cirka-testkit` の単体試験と、わざと誤りを出す `tests/cirkalang/harness/vulkan_validation_error.cirka` を使う `cirkalang_run_fails_on_vulkan_validation_errors`。

## 3. aCHC: GHC との差分テスト

GHC (Docker イメージに同梱、Ubuntu 24.04 の `ghc` パッケージ) を参照実装として使う。

1. `ghc -O0 Foo.hs -o foo.ghc && ./foo.ghc < stdin` の結果を `_build/ghc-cache/` にキャッシュ。
2. aCHC でコンパイル・実行した結果と比較。
3. 差分が出たら、まず MIR インタプリタで再現するか確認し、フロントエンド/バックエンドどちらのバグかを切り分ける。

GHC は `CIRKA_GHC` で決まる。未設定なら `ghc` を探し (`CIRKA_Z3` と同じ)、空のときだけ使わない。
コンテナに環境変数が渡らない CI でも比べるためである。GHC と比べるスイート (`achc-run`・`achc-diff`・`bench`・`bindgen-run`) は、
ケースを始める前に `ghc --numeric-version` を 1 度確かめ、`[<スイート>] GHC comparisons with ghc <版>` か
`[<スイート>] skipped the GHC comparisons: <理由>` を 1 行 (1 回の書き込みで) 出す。CI の `Counts` は後者の行を許さない
(`CIRKA_Z3` の行などと同じ。BUG-0341)。
終わりには `[<スイート>] compared <n> with GHC` (aCHC の 2 つは続けて `, <m> marked ghc: skip, <k> .chs`) を出す。n は GHC が結果を出して比べたケースの数 (一致しても違っても数える)。
ケースが落ちたときも出す。GHC が使えるのに、`CIRKA_TEST_FILTER` がなく n が 0 ならスイートを落とす。
CI の `Counts` は、走ったスイートについて、始めの行と終わりの行の両方を必須にする (`ci-cases` がないときは n が 0 の行も許さない)。
`bench/run.sh` の GHC -O2 の計時も同じ決まりで、使わないときは `bench: skipped the GHC -O2 runs: <理由>` を 1 度出す。

## 4. aCHC: 互換性の計測

- GHC の `testsuite/tests/**/should_run/*.hs` と `nofib/{imaginary,spectral}` の一部を取り込み (BSD ライセンス表記を保持)、
  失敗理由 (パース / 未対応拡張 / 型検査 / 実行時差分 / リーク / 性能) を分類する。
- 合格率は目標にしない (ADR-025)。分類結果は「GC なし実行で何が問題になるか」「CirkaLang で何を捨てるか」の材料として
  `docs/design/compat-report.md` と aCHC 評価レポート (前期 FEAT-0132、後期 FEAT-0164) に記録する。
- 後期 (H5) では GADTs・型族などを使う GHC testsuite のテストも計測対象に加え、前期との差を記録する。
- 実装 (FEAT-0119): `scripts/import-compat.py` が GHC 9.4.7 の testsuite から選んだプログラムを `tests/achc/compat/ghc/`
  に取り込む (LICENSE 同梱)。nofib は単一のライセンスを持たないためコミットせず、`CIRKA_NOFIB_DIR` から
  `_build/compat/nofib` に取り込む。`scripts/compat.sh` (`tests/achc_compat.rs` の ignored テスト) が各プログラムを
  子プロセスでビルド・実行し (コンパイラの異常終了も 1 本の分類で済む)、`docs/artifacts/compat/` に結果を書く。
  `tests/achc/compat/baseline.tsv` で `pass` だったものが落ちると失敗する (回帰検出)。分類器は通常の `cargo test` で検査する。

## 5. 性能の計測

`bench/<name>/` に同じアルゴリズムの実装を並べる:

```
bench/binary-trees/
  plain.hs        -- 素の Haskell (GHC -O2 と aCHC で比較)
  own.chs         -- 一意性・借用を使った aCHC 版
  main.cirka      -- CirkaLang 版
  direct.cirka    -- 抽象を使わない CirkaLang 版 (bench/effects: ハンドラを名前で呼ぶ。抽象のコストを測る)
  mir/            -- 手書き MIR (M1 の基礎性能検証)
  rust/main.rs    -- Rust 版 (基準)
```

- 題材: binary-trees, n-body, spectral-norm, fannkuch-redux, mandelbrot, fasta、配列の in-place 更新、文字列処理、遅延ストリームの走査 (`bench/lazy-nth`: 欄の欄の drop 特殊化の性能の回帰試験。BUG-0346)。
  CirkaLang の実用版の題材: CUI ツール (v0.0.2)、HTTP サーバ (v0.0.5)、効果のハンドラ (v0.0.7、`bench/effects`)。
- `bench/run.sh` は CirkaLang の版 (`main.cirka`・`direct.cirka`) を `cirka build -O2` で作れなければ、コンパイラのエラーを付けて「its row is missing」と
  書き、最後に「not built: …」で終了コード 1 になる (以前は行が黙って消えた。FEAT-0307)。aCHC の行は従来どおり。
- 目標 (00-overview G3): `main.cirka` と `own.chs` が Rust の 1.5 倍以内、`plain.hs` が GHC -O2 と同等。
- 計測値 (時間・最大 RSS) はチケットと `docs/design/bench-report.md` に記録する。CirkaLang は版ごとの推移も記録する。
- 時間の差が数 % のときは、コード配置の揺らぎを疑う。関数やループの 32 バイト境界に対する位置だけで ±8% 変わることがある
  (FEAT-0045 の cli-grep。ランタイムの関数が増減すると、生成コードの番地がずれる)。命令数 (callgrind) と、
  先頭に 0/16/32/48 バイトの詰め物を置いてリンクした 4 通りの平均で確かめる。valgrind の下では既定のアロケータの 64 GiB の予約が
  失敗して `malloc` に切り替わるので、既定のアロケータの命令数は予約を小さくしたランタイムで数える。
- 正しさ: `bench/<name>/check` (1 行目が小さい引数、続きが期待出力 = Rust 版の出力) に対し、`tests/bench.rs` が各実装を
  `-O2` の MIR インタプリタでリークなしに実行して比較する (`rust/main.rs` と、GHC の `plain.hs` も。`CIRKA_GHC` は未設定なら `ghc`、空なら比べない。始める前に `[bench] GHC comparisons with ghc <版>` か `[bench] skipped the GHC comparisons: <理由>` を出し、CI は後者を許さない。BUG-0341)。
  スレッドを使う題材 (`bench/session`) は先頭に `-- skip-backend: interp` と書き、ネイティブで実行して比較する。
  in-place 更新が共有の配列を複製しないこと (インタプリタの `array_copies` が 0) も確かめる (BUG-0032)。
  aCHC で作れない `plain.hs` (例: `Data.Array.ST` を使う GHC 専用の基準) は先頭に `-- achc: skip` と書く (FEAT-0043)。
- VM とインタプリタの速度 (FEAT-1035): `tests/bench.rs` の `vm_speed` (`#[ignore]`) が、同じプロセスで `RunMode::Safe` (参照のインタプリタ) と
  `RunMode::Fast` (バイトコード VM) を交互に N 回ずつ実行し、中央値・最小・最大と比 (インタプリタ / VM) の Markdown の表を出す。
  - 対象はループの mandelbrot・spectral-norm・n-body、再帰の binary-search、データ構造の binary-trees・array-sort の `main.cirka` (fannkuch-redux には CirkaLang の実装がない)。`check` より大きく `args` よりずっと小さい引数で、
    リリースビルドのインタプリタで 1〜3 秒を狙う。
  - 計るのは `execute` の実行だけ (MIR への変換は 1 回で、計らない)。`Fast` の時間にはバイトコードへの変換を含む。
    各プログラムは、計らない暖機の 1 組を先に実行し、計る組は Safe→Fast と Fast→Safe を交互にする (先に走るほうが冷えた状態を負わないように)。中央値は偶数回なら中央の 2 値の平均。
    両モードの標準出力・終了コード (0)・リーク 0 が全回で一致しなければ失敗する。速度の assert はない。
  - 起動時間: 1 行を出すだけのプログラムで `execute(Fast)`・バイトコード変換だけ・`execute(Safe)` の中央値を 10 回以上で出す (目標は 50 ms 未満)。
  - 実行: `cargo test --release --test bench -- --ignored --nocapture vm_speed` (Docker のコンテナ内でも同じ)。デバッグビルドでは遅く、表の先頭に profile を出す。
  - 環境変数: `CIRKA_VM_BENCH_RUNS` (回数。既定 3。1〜2 は 3 になる。整数でない値・0・負の値はエラー)、`CIRKA_VM_BENCH_ARGS` (`binary-trees=16,mandelbrot=300` のように引数を上書き。`=` のない項目と未知のプログラム名はエラーで、既知の名前を示す)、
    `CIRKA_BENCH_OUT` (報告をこのファイルにも書く)。
- VM のプロファイル (FEAT-1035): `tests/bench.rs` の `vm_profile` (`#[ignore]`) が、`vm_speed` のプログラムを 1 つずつ、モードごとに callgrind にかける。
  - 各プログラムを `-O2` で MIR にし、MIR の印字器で作業ディレクトリ (`_build/test-work/bench/vm-profile-<name>/`) に書き、
    `valgrind --tool=callgrind cirka-mir exec --mode=<mode> <file> -- <arg>` で実行する。`cirka-mir` はテストと同じプロファイルで `cargo build` する。
  - 先に、命令数 (callgrind の Ir) の表を出す: プログラムごとに Safe と Fast の合計と比 (Safe / Fast)。時間と違って、混んだ計算機でも変わらないので、
    実行の間の比較はこちらで行う。
  - 続けて、Fast のときだけ `callgrind_annotate` の `--inclusive=no` (自分のコスト) と `--inclusive=yes` (呼び出し先を含む) の上位 40 関数と、
    `--auto=yes` の注釈から `vm.rs`・`bytecode.rs`・`interp.rs` のいちばん重い 30 行 (数・ファイル・行番号・本文) を出す。
    valgrind か `callgrind_annotate` がなければ、そう出して成功する。
  - 実行: `cargo test --release --test bench -- --ignored --nocapture vm_profile`。
  - 環境変数: `CIRKA_VM_PROFILE` (`binary-trees,n-body=50000` のようにプログラムと引数。既定は `mandelbrot,binary-trees,n-body`。`=` がなければ `vm_speed` の引数)、
    `CIRKA_VM_PROFILE_MODES` (既定は `fast,safe`。`fast` だけにすると遅いインタプリタの実行を省く)、`CIRKA_VALGRIND_BIN` (valgrind のコマンド)。
- 編集から実行までの時間 (FEAT-0309): `tests/bench.rs` の `edit_run` (`#[ignore]`) が、編集と実行の繰り返しを真似る。
  - 対象は 4 つ: CirkaLang の 1 行のプログラム (`cirka-small`)、標準ライブラリの `Std.*` をいくつかと自前のモジュールを 1 つ読むもの (`cirka-std`)、
    aCHC の同じ 2 つ (`achc-small`・`achc-base`。base の mtl などと自前のモジュール)。作業ディレクトリは `_build/test-work/bench/edit-run-<name>/`。
  - 各プログラムを 1 回コンパイルして実行し (最初の回)、主ファイルだけを書き換えて (`edit <n>` を出す) 5 回繰り返す (温まった回)。ほかのファイルは変えない。
    同じプロセスの最初の回は、2 つ目のプログラムからはプロセスで 1 回だけの作業 (aCHC の `prims.core` を読むなど) を済ませた後なので、冷えた回ではない
    (表では「first」)。
  - 同じプロセスの中: 1 つの `FrontendCache` (ADR-213) を通して、フロントエンド・`compile_core` (LLVM IR なし)・VM を `run --interp` と同じ順で動かし、
    `Options::timings` で `--time-passes` の段階の時間を受け取る。加えて、フロントエンドの合計・構文解析だけ (コンパイルの後に全ファイルを解析し直して計る。
    名前解決は読み込みながら解析するので、段階では分けていない)・コンパイルの合計・バイトコード変換だけ・実行 (変換を含む) を出す。
    編集の後で、編集せずに 5 回動かす (キャッシュが答える。答えなければ失敗)。
  - 1 回ごとに別のプロセス: `cirka run --interp --time-passes` と `cirka run --time-passes` (ネイティブ。`-O2` で LLVM とリンク) を交互に、順も交互にし、
    出した段階の時間とコマンド全体の壁時計の時間を記録する。冷えた回の前は `_build` を消す (SMT のキャッシュも空になる)。温まった回は残す。
    計らない `--version` を先に 1 回実行し、その起動時間も 5 回の中央値で出す。
  - 表: 先頭に要約 (プログラムごとに、同じプロセスの最初の回・温まった回・キャッシュの当たり、`run --interp` の冷えた回と温まった回、ネイティブの
    温まった回、その比。どれも中央値か 1 回の値)、続けてプログラムごとに段階の表 (最初の回と冷えた回は 1 回の値、温まった回は中央値 (最小 - 最大)。ms)。
  - ランタイムをビルドできなければ、ネイティブの実行を省いて `--interp` だけを計り、その理由を報告に書く (失敗にしない)。
  - 同じ編集の出力は、同じプロセス・`run --interp`・`run` のすべてで一致し、編集の印を含まなければ失敗する。速度の assert はない。
  - 実行: `cargo test --release --test bench -- --ignored --nocapture edit_run`。`achc` と `cirka` はテストと同じプロファイルで `cargo build` する。
    `CIRKA_BENCH_OUT` があれば報告をそのファイルにも書く。成功したプログラムの作業ディレクトリは最後に消す (`interp_levels`・`frontend_profile` も同じ)。
- `--interp` の最適化の段階 (FEAT-0309): `tests/bench.rs` の `interp_levels` (`#[ignore]`) が、`-O0` と `-O2` で、`edit_run` の 4 つのプログラムの
  温まった編集から実行までの時間 (同じプロセス、キャッシュを通す) と、`vm_speed` のプログラムの VM での実行時間 (3 回の中央値。計らない暖機の 1 巡を先に、
  段階と順は交互) を比べる。`-O1` は Core では `-O2` と同じ (`opt_level > 0` で最適化する) ので計らない。段階の間で出力が違えば失敗する。
  実行: `cargo test --release --test bench -- --ignored --nocapture interp_levels`。
- フロントエンドのプロファイル (FEAT-0309): `tests/bench.rs` の `frontend_profile` (`#[ignore]`) が、テストと同じプロファイルの `cirka run --interp` (`cirka-std`) と
  `achc run --interp` (`achc-small`) を callgrind にかけ (Z3 の子プロセスは追わない)、`callgrind_annotate` の自分のコストと呼び出し先を含むコストの上位 25 関数を出す。
  valgrind か `callgrind_annotate` がなければ、そう出して成功する。実行: `cargo test --release --test bench -- --ignored --nocapture frontend_profile`。
- 基準のコミットとの速度の比較は GitHub の CI で行う (`ci-bench`、§6.4)。`bench/<name>/args.small` (callgrind 用の小さい引数)・`args.wall` (時間の測定用の中くらいの引数) は、そのためのファイルで、`bench/run.sh` は読まない。
- v0.0.4 以降は、証明付きコードと証明なしコードの性能が同じであること (消去の確認) も計測する。

## 6. CI スクリプト (`scripts/ci.sh`)

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo build -p cirka-runtime --profile release   (+ debug runtime)
ThreadSanitizer と vulkan_core.h があることの確認 (ないと失敗。テスト側はなければスキップする)
cargo test --workspace                           (ユニット・スナップショット・mir・core・bindgen・achc run/fail・cirkalang run/fail)
cargo test --release -p cirka-runtime --lib      (ランタイムの単体テストを最適化ビルドでも。BUG-0025)
cargo test --workspace の achc_diff               (GHC との比較。CIRKA_GHC は未設定なら ghc。比べないと `skipped the GHC comparisons` の行が出て CI が落ちる。BUG-0341)
cargo test --test cirkalang_verify               (CIRKA_Z3 があれば)
cargo test --test achc_verify                    (後期 H6〜、CIRKA_Z3 があれば)
```

`scripts/memcheck.sh`、`scripts/compat.sh`、`scripts/bench.sh` は時間がかかるため任意実行 (マイルストーン完了時・CirkaLang のリリース時は必須)。

`scripts/ci.sh` は段階の名前を引数に取れる (FEAT-1036)。引数なしは上のすべてをこの順に実行する (ローカルの実行は変わらない)。

| 引数 | 内容 |
|------|------|
| `lint` (`fmt`、`clippy`) | `cargo fmt --check`、`cargo clippy` |
| `build-runtime` | ランタイムの 3 種 (release・debug・tsan) |
| `env-checks` (`tsan`、`vulkan-headers`、`vulkan-compute`、`blas`) | TSan・Vulkan・BLAS の確認 (なければ失敗) |
| `tests`、`runtime-release` | `cargo test --workspace`、ランタイムの単体テスト (最適化) |
| `unit` | `cirka-runtime` 以外のクレートの単体テストとドキュメントテスト。3 つの `cargo test` を `--no-fail-fast` で動かし、落ちた呼び出しがあっても残りを動かして、最後にまとめて失敗にする (FEAT-1051) |
| `runtime` | `cirka-runtime` の単体テスト (debug と最適化)、続けて `runtime-tsan` |
| `runtime-tsan` | `cirka-runtime` のスレッドをまたぐ単体テストを ThreadSanitizer で (上の「ランタイムの単体テストの ThreadSanitizer」) |
| `test <バイナリ> [cargo の引数] [-- libtest の引数]` | `tests/` の統合テスト 1 つ (`core`、`mir`、`achc` など) |
| `build`、`list`、`fresh` | CI のビルド・テスト一覧・再コンパイルの有無の確認 |

`CIRKA_TEST_NOCAPTURE=1` を付けるとテストを `--nocapture` で動かす。ハーネスの `skipped` の行と各スイートの集計 (`[achc-run] 237 passed, 0 failed, 3 skipped`) がログに残り、`scripts/test-counts.py` が数える。

### 6.1 GitHub Actions (`.github/workflows/ci.yml`, FEAT-1036)

**ローカルの Docker での実行が基準である。** GitHub の CI は、その実行と各テストバイナリの件数が一致すると確かめられるまで、補助として扱う (一致の確認は `scripts/test-counts.py` で行う。後述)。

- **起動**: `ci/**` ブランチへの push だけ。ほかのトリガーはなく、main は変更も実行もしない。権限は `contents: read` のみで、シークレットは使わず、リポジトリにもレジストリにも書き込まない。使うアクションは公式 (`actions/*`) だけで、完全なコミット SHA に固定してバージョンをコメントに書く。同じ ref の古い実行は `concurrency` で取り消す。
- **イメージ**: Dockerfile からランナー上で `docker build` する (`scripts/ci-docker.sh`。USER_UID はランナーの uid、USER_GID は同じ値にする。ランナーのグループ ID がイメージ内のグループと衝突しうるため)。`docker save` した tarball (zstd) を `actions/cache` に Dockerfile のハッシュで保存し、次回以降は読み込むだけにする。ビルド前に事前インストールの SDK を消してディスクを空ける (`scripts/ci-host.sh free-disk`)。コンテナは compose.yaml と同じく `--security-opt seccomp=docker/seccomp.json`・スタック無制限・チェックアウトを `/work` に置いて動かす。メモリには上限を付ける (`CIRKA_DOCKER_MEMORY=auto`: ランナーのメモリから 2 GiB を引いた量、`--memory-swap` も同じ値。BUG-0214)。上限がないと、終わらないテストがランナーのメモリを使い切り、ランナーごと止まってログも残らない。上限があれば、コンテナの中で最も大きなプロセスが止められ、テストはその失敗を報告して続く。ランナーの `vm.mmap_rnd_bits` は 28 に下げる (TSan のため)。
- **ビルドは 1 回**: `build` ジョブがランタイム 3 種・`cargo test --workspace --no-run`・`cargo build -p achc -p cirka`・`cargo test --release -p cirka-runtime --lib --no-run` までコンパイルし (`CARGO_INCREMENTAL=0`)、`target/` と cargo のレジストリをコミットごとのキーでキャッシュする (キャッシュがなければ同じブランチの直前のビルドから始める)。テストのジョブはそれを復元するだけで、再コンパイルしない。cargo は更新時刻で再ビルドを決めるため、`scripts/ci-mtime.py` が全ファイルの更新時刻を最後にそのファイルを変えたコミットの時刻に戻し (履歴をすべて取得する)、キャッシュの元のコミットから変わったファイルだけを現在時刻にする。テストの各ジョブは `scripts/ci.sh fresh` で再コンパイルがないことを確かめ、あれば警告する。
- **ジョブ** (テストのジョブは同時に 6 つまで。レーンのブランチでは 3 つまで。下の「レーン」): 各統合テストの先頭で TSan・Vulkan・BLAS の確認 (`env-checks`) を行い、ハーネスが黙ってスキップする構成を CI では許さない。ログの `skipped` の行にこれらが現れたら失敗にする。

| ジョブ | 内容 | 目安 (4 コア) |
|--------|------|---------------|
| `lint` | fmt・clippy。test モードでは下の「lint を先に」のとおりテストの前の `fmt`・`clippy` のジョブになり、表のジョブとしては bless モードと調査用の実行でだけ動く | 数分 |
| `unit` | 各クレートの単体テスト・ドキュメントテスト | 数分 |
| `runtime` | `env-checks`、`cirka-runtime` の単体テスト (debug・最適化・スレッドをまたぐものを ThreadSanitizer で) | 数分 (TSan の std の建て直しを含む) |
| `achc-run` / `achc-diff` / `achc-rest` | `tests/achc.rs` を関数名で分割 (`achc_run`、`achc_diff`、残り) | ローカルで 39 分かかる 1 つを 3 つに |
| `cirkalang-run` / `cirkalang-rest` | `tests/cirkalang.rs` を分割 (`cirkalang_run` と `cirkalang_type_errors`、残り)。`cirkalang-rest` は `tests/guide.rs` (ガイドの doctest、§1.1) も動かす | ローカルで 19 分以上 |
| `misc` | `core`・`mir`・`driver`・`harness_selftest`・`workspace`・`achc_compat`・`bench`・`bindgen`・`cross_build`・`dist`・`ffi_examples` | 15〜20 分 |
| `apps` / `apps-gui-1` / `apps-gui-2` / `apps-gui-3` | `tests/apps.rs` を関数名で分割 (FEAT-0326、ADR-292、分割は FEAT-0339、GUI の組の 2 分割は FEAT-0341 の U4-s、3 分割は FEAT-0342 の U5-s)。`apps_gui_1` が `apps-gui-1`、`apps_gui_2` が `apps-gui-2`、`apps_gui_3` が `apps-gui-3` (ゲームの GUI のプロジェクト: パスが `apps/games-core/<ゲーム>/gui` かその下のもの。`gui`・`gui/headless`・`gui/sdl`。どれが取るかはゲームごとに、`tests/apps.rs` の表 `GUI_SHARDS` (ゲームの名前 → 1 から 3 の番号) だけが決める。今は `chess`・`dungeon` が 1、`mahjong`・`shooter`・`solitaire` が 2、`bullet-hell`・`platformer` が 3。3 は横スクロールのアクション (FEAT-0343 の U6b で足した) を受けた組、麻雀は 2 に入れた (FEAT-0344 の U7a))、残りの 5 関数 (そのほかのプロジェクトの検査と、ハーネスの自己テスト) と `tests/selfhost.rs` が `apps`。分け方の規則は `tests/apps.rs` の `game_of` (`is_game_gui`) に 1 つだけあり、`apps_gui_1`・`apps_gui_2`・`apps_gui_3` はそれに合うプロジェクトのうち表でその番号のもの、`apps` はその否定 (残り) を検査する。表にないゲームの GUI のプロジェクトは、既定の組に入れずにどの GUI の関数も失敗し (プロジェクトの名前と「`GUI_SHARDS` に足す」を言う)、ゲームを足すときは表に 1 行足す (組の目安は valgrind の時間で 1 組 1000 秒以下)。新しいプロジェクトで GUI でないものは必ず `apps` に入り、どのプロジェクトも 2 回検査されず、抜けもしない。どれも見つけるべきプロジェクト (GUI の関数は、ゲームがその組のものを `REQUIRED_GUI` (ソリティア・チェス・シューティング・ローグライク・弾幕の `gui`・`gui/headless`・`gui/sdl` と、横スクロールのアクションの `gui`・`gui/headless`・`gui/sdl`、麻雀の `gui`・`gui/headless`・`gui/sdl` の 21 個。シューティングの `gui/sdl` は FEAT-0340 の U3c で、ローグライクの `gui` は FEAT-0341 の U4a で、`gui/headless` は U4b で、`gui/sdl` は U4c で、弾幕の `gui`・`gui/headless` は FEAT-0342 の U5b で、`gui/sdl` は U5c で、横スクロールの `gui`・`gui/headless` は FEAT-0343 の U6b で、`gui/sdl` は U6c で、麻雀の `gui` は FEAT-0344 の U7a (19 個) で、`gui/headless` は U7c (20 個) で、`gui/sdl` は U7w (21 個) で足した) から、`apps` は `apps/calc` と `selfhost`) を確かめ、空の集合では通らない。表と `REQUIRED_GUI` の整合 (どの項目のゲームも表にあり、表のどのゲームも項目を持ち、1 から 3 のどの組にもゲームがある) は単体テストが確かめる。まとめの行の名前は `[apps-gui-1]`・`[apps-gui-2]`・`[apps-gui-3]` と `[apps]` (`[apps-time]`・`[apps-tests]` の行は、プロジェクトのパスで分かるので `apps` のまま)。`ci-memcheck` では動かさない (どれもハーネスが自分で valgrind を通す)。タイムアウトはどれも 60 分。Phase 3 の単位は `ci-shards: lint,apps,apps-gui-1,apps-gui-2,apps-gui-3` (先に走る fmt・clippy と、この 4 つだけ。`apps` だけでは fmt と clippy が動かない)。`.cirka` を変える単位の小さな CI は `ci-shards: lint,unit,apps,apps-gui-1,apps-gui-2,apps-gui-3`。`lib/cirkalang` の `.cirka` を変える単位は `cirkalang-rest` も入れる (ライブラリの書式の試験 `cirkalang_library_is_formatted` はこの組にある。FEAT-0340 の U3-0a の `Game/Input.cirka` の書式の誤りは、これを入れない小さな CI を通り、全体の実行で初めて見つかった)。4 つのジョブは同時に動く枠 (`max-parallel`、リポジトリ全体で 6、レーンで 3) の中で順に待つだけで、枠は増えない | 実行 52318771023 で `apps` の 1 関数は 1438.79 秒 (valgrind の合計 3988 秒を約 2.8 件ずつ並べた)。GUI は 2097 秒 (52.6 %)、それ以外は 1891 秒 (47.4 %) なので、分けるとほぼ半分ずつ。分割後も `apps_gui` の 1 関数は実行 52372117204 (普通の速さの実行機) で 1108 秒 / 限度 1300 秒まで伸びたので、GUI の組を 2 つに分けた (FEAT-0341 の U4-s): valgrind のケースは chess 20 件 1489 秒、shooter 12 件 692 秒、solitaire 11 件 644 秒 (約 2.8 件ずつ並ぶ) で、`apps-gui-1` (chess) 約 610 秒、`apps-gui-2` (shooter・solitaire) 約 570 秒の見積もり。目安は 1 組 1000 秒以下。弾幕の GUI を足した全体の実行 52456662609 (遅い実行機。実行 52449117851 の 1.35〜1.43 倍) で `apps-gui-2` が 930.93 秒になり、約 900 秒の線を超えたので、3 つ目の組 `apps-gui-3` を足して弾幕を移した (FEAT-0342 の U5-s)。実行 52449117851 の速さで、3 つの組のケースの行の時間の和は約 1605 秒・1057 秒・596 秒。3 つ目には横スクロールのアクションを入れた (FEAT-0343 の U6b。最初の CI の実行 52503240504 で、このゲームのケースの行の和は 554.6 秒 (見積もりは約 627 秒)、`apps-gui-3` の全体は 455 秒)。麻雀の GUI (FEAT-0344 の U7a) は `apps-gui-2` に入れた (`GUI_SHARDS` の `("mahjong", 2)`。valgrind の窓のケースは 6 つで、時間は最初の CI の実行で測り、約 900 秒の線を超えたら組を見直す)。詳しい時間は 22-games-2d.md §12.2.2 |

  分割した最後のジョブは `--skip` で「そのほか全部」を動かすので、テスト関数は必ずどれか 1 つに入る。さらに `report` ジョブが `scripts/ci.sh list` (`--list`) の件数と各ジョブの合計を照合し、どのジョブにも入らない (または 2 つに入る) テストがあれば失敗にする。
- **lint を先に (FEAT-1037)**: test モードで `lint` を選んだ実行 (何も書かない実行を含む) では、lint はテストの表から外れ、次の順に動く。
  `plan`・`image` → `fmt` (`cargo fmt --check`) → `clippy` と `build` を並べて → テストのジョブ → `report`。
  - `fmt` が落ちたら、そこで実行を終える (`clippy`・`build`・テストは動かない)。push から 1〜2 分で分かり、何もコンパイルしない。
  - `clippy` は `build` と並べて動く。同じレーンの直前のビルドのキャッシュ (`target/` と cargo のレジストリ) を読むだけで、保存しない
    (リポジトリのキャッシュは上限の 10 GB に近く、ワークスペースの clippy は 1〜2 分で終わるため)。`lint` だけを選んだ実行では `build` も動かない。
  - テストのジョブは、`fmt`・`clippy`・`build` のすべてが通ってから始まる。`clippy` が落ちたら、テストも `report` も動かない。
  - bless モード (`lint` は `fmt-fix` と `clippy` でパッチを作る) と、`ci-shards` で `lint` を外した調査用の実行は、前のとおり。
  - 1 つの実行で同時に動くジョブはレーンあたり 3 つまで (`clippy` と `build` で 2 つ、テストの表で 3 つ) なので、2 つのレーンで 6 つに収まる。
  - push の前に、ローカルで `cargo fmt --all` を実行し、その差分をコミットに含める (コンパイルは要らない。CI の書式の失敗を前もって防ぐ)。
  - 失敗することを確かめるための実行は、先頭コミットの件名に `expect red` と書き、失敗の集計から分ける。
- **制御行の一覧**: `ci-mode`・`ci-shards`・`ci-filter`・`ci-parallel` (このあと)、`ci-cross`・`ci-dist` (§6.3)、`ci-bench`・`ci-bootstrap-measure`・`ci-dense-bench` (§6.4)、`ci-memcheck`・`ci-cases` (§6.5)、`ci-z3` (§6.6)、`ci-z3-windows` (§6.3)。
- **`release.yml` (FEAT-0347、ADR-428、23 §10)**: このワークフローはタグの push と `workflow_dispatch` だけで動き、`ci/**` のブランチでは動かない。そのため検査は `misc` の `tests/dist.rs` の静的な試験が受け持つ: `scripts/release-plan.py` (タグ・版・`latest`・タグのコミットが main にあること。一時の git リポジトリで確かめる)、`scripts/release-notes.py`、`scripts/check-release-workflow.py` (本物の `release.yml` が通ることと、規則ごとに壊した写しが落ちること)。Docker・ネットワーク・ビルド済みの `cirka` は要らない。
- **モード**: push するブランチの先頭コミットのメッセージで選ぶ (空のコミットを積む)。`ci-mode: bless` は `CIRKA_BLESS=1`・`ACHC_BLESS=1` でテストを動かし、各ジョブの `git diff --binary` を成果物 `patch-<ジョブ>` に出す (期待出力はこのパッチを当てて更新する。`lint` は `cargo fmt --check` の代わりに `cargo fmt` で整形し、そのパッチが整形の差分になる。`runtime` は動かさない)。`ci-shards: a,b` は指定したジョブだけ、`ci-filter: <引数>` は統合テストのジョブの `cargo test` の引数 (ジョブ自身のテストの選択の代わり。1 つの失敗の再実行用) を指す。`ci-filter` に `--nocapture` は書かない (テストのジョブが自分で付け、libtest は 2 回目を拒む。計画が取り除いて記録する)。何も書かなければ全ジョブを動かす。詳細はワークフローの先頭に書く。
- **件数と成果物**: `scripts/test-counts.py` がログからテストバイナリごとの passed / failed / ignored (分割したバイナリは足し合わせる) とハーネスの `skipped` の行の数を正規化して出す。CI は各ジョブの件数を `$GITHUB_STEP_SUMMARY` に書き、ログと件数を成果物として 7 日間残す。ローカルのログ (`CIRKA_TEST_NOCAPTURE=1 scripts/ci.sh`) に同じスクリプトを使い、CI の `report` ジョブの出力 (成果物 `totals`) と `diff` すれば、一致を確かめられる。
- **レーン**: 並行する作業はそれぞれのブランチ `ci/lane-<名前>` (`ci/lane-s`・`ci/lane-d` など) に push する。`concurrency` は ref ごとなので、push が取り消すのは同じブランチの古い実行だけで、別のレーンの実行は取り消さない。このリポジトリの GitHub の枠は全体で同時に 6 ジョブなので、レーンのブランチのテストのジョブは同時に 3 つ (2 つのレーンが並んで動く)、ほかの `ci/**` ブランチ (`ci/run` など) は 6 つにする (`ci-parallel: <1-6>` で変えられる。3 つのレーンを並べるときは 2)。
- **キャッシュの制約**: キャッシュはブランチごとに分かれ (別の `ci/**` ブランチのキャッシュは読めない)、リポジトリ全体で 10 GB までで古いものから消える。イメージの tarball と `target/` が主な使用量である。

### 6.2 LLVM IR の同一性のゲート (`ir_hashes`, FEAT-1042, ADR-257)

コード生成器やドライバを変える作業 (ライブラリの出力、ターゲットの三つ組など) は、「実行ファイルのビルドの LLVM IR はバイト単位で変わらない」ことを受け入れ条件にする。
レビューとテストだけでは全プログラムについて確かめられないので、実行ファイルになるプログラムの IR のハッシュを、統合の前のブランチと統合の結果で取って比べる。

- **何をするか**: `tests/ir_hashes.rs` の `ir_hashes` (`#[ignore]`。通常の実行では動かない) が、次の群の全プログラムを、その群のテストやスクリプトと同じ構文・フラグ・最適化レベルで Core までコンパイルし、
  `compile_core` が作る LLVM IR (`clang` に渡すテキスト) を FNV-1a 64 でハッシュして 1 行ずつ出す。

  | 群 | 場所 | コンパイルの仕方 |
  |----|------|------------------|
  | CirkaLang の実行テスト | `tests/cirkalang/run/**` (全版) | `cirkalang_run`: 構文のヘッダ、-O2 |
  | aCHC の実行テスト | `tests/achc/run/**` | `achc_run`: `-- flags:`・`-- opt-levels:`、既定は -O0 と -O2、`-- skip-backend: interp` は全レベル |
  | aCHC の差分テスト | `tests/achc/diff/**` | `achc_diff`: 同じ、既定は -O2 だけ (GHC は要らない) |
  | CirkaLang のパッケージ | `tests/cirkalang/packages/<ケース>` | `cirkalang_packages`: `<ケース>/app` を `compile_package`、-O2。拒否されるケースは `IRHASH-SKIP` |
  | ベンチマーク | `bench/*/{main,direct,server}.cirka`・`bench/*/{own.chs,plain.hs}` | `bench/run.sh` の `cirka build -O2`・`achc build -O2` (CLI の既定、ファイル名の語幹を名前にする、リリースのランタイム)。`bench/http-server/server.cirka` は `bench/run.sh` が作らず `tests/bench.rs` がデバッグのランタイムで作るが、ゲートは他と同じくリリース・-O2 で出す |

  実行テストのプログラムは、最後のレベルのリリース用ランタイムの IR (ラベルは相対パスのまま)、デバッグ用ランタイム (`#debug`)、`-- tsan: 1` なら ThreadSanitizer (`#tsan`) を出す。
  インタプリタで動かせないプログラムは、スイートがネイティブで全レベルを作るので、前のレベルは `#O<n>` が付く。ベンチマークはリリースのランタイムだけ。
  プロジェクトの形のベンチ (`bench/<名前>/cirka.toml` を持つもの。`bench/chess-step`) は、`bench/*` と `bench/dense/*` の直下にプログラムのファイルがないので、このゲートの対象外である。`bench/tailcc-xargs/<a〜d>/main.cirka` のように 1 段深いものも同じ。
- **出力** (標準出力、ラベルの順。最初に改行を出すので、`--nocapture` で libtest の `test ir_hashes ... ` に続いても、1 行目は行頭から始まる):

  ```text
  IRHASH <相対パス>[#variant] <バイト数> <16 桁の 16 進数>
  IRHASH-SKIP <ラベル> <理由>           (IR にできないプログラム。黙って落とさない)
  IRHASH-TOTAL <プログラム数> <スキップ数> <上の全行のハッシュ>
  IRTHUNKS <ラベル> <サンクの関数の数>
  IRTHUNKFN <ラベル> <持ち上げた元の関数> <サンクの関数の数>
  IRFLOATIN-ROUNDS <ラベル> <ラウンド数> <仕事量> <first>
  IRFLOATIN-WORK <ラベル> <ラウンド数> <仕事量> <first>
  IRFLOATIN-MAX <変種の数> <最多のラウンド数> <そのラベル> <work/first の最大 (小数 2 桁)> <そのラベル>
  IRFLOATIN-SEED <ラベル> <種の仕事量>
  IRSEEDLOST <ラベル> <関数> <引数の位置>
  ```

  `IRTHUNKS` と `IRTHUNKFN` は合計の後に出し、合計には入らない (`IRHASH` の行と合計は、その前のログと比べられる。BUG-0339)。`IRTHUNKS` は変種ごとに、Core → MIR が持ち上げたサンクの本体 (`…$thk<n>`。コード生成が足す C のスタブ `…$thk<n>$thk` は数えない) の数。`IRTHUNKFN` は CirkaLang のプログラムのリリースのビルドごとに、サンクを持ち上げた元の関数 (サンクの名前から `$thk<n>` を除いたもの) とその数で、正格なプログラムに残ったサンクの出どころを見るためのもの。

  `IRFLOATIN` の行 (BUG-0339) はその後に出し、これも合計には入らない。Core の最適化を通った変種 (-O0 以外。`compile_core` の `core_stats` がある変種) ごとに、float-in が使う「評価済みの引数と結果の同時の最大不動点」(`ww::whnf_params_and_results_counted`) の費用を `opt::Stats` から取る。`<ラウンド数>` は float-in の 1 回の呼び出しでの最多のラウンド数、`<仕事量>` は全呼び出し・全ラウンドでの二つの解析の仕事量の和、`<first>` は各呼び出しの最初のラウンドの引数の解析だけの仕事量の和 (すべて評価済みから始める。BUG-0344 から、結合解析だけの規則の仕事、すなわち letrec の束縛子を集める `rec_binders` と R1 の積の結合の末尾の歩き (`join_fields`) もここに入るので、`whnf_params` と同じではなく、BUG-0339 の修正の前の費用より大きい。BUG-0344 の前の門の値と比べると `first` は増え、`work / first` の比は下がる)。`IRFLOATIN-ROUNDS` はラウンド数の多い順 (同じならば仕事量の多い順、次にラベルの順) の上位 5 件、`IRFLOATIN-WORK` は仕事量の多い順 (同じならばラベルの順) の上位 5 件。`IRFLOATIN-MAX` の 1 行は、上位 5 件だけでなく全変種について、変種の数、最多のラウンド数とそのラベル (`IRFLOATIN-ROUNDS` の順で先頭のもの)、`work / first` の最大とそのラベル (同じならばラベルの順で先頭) を出す。`first` が 0 の変種の比は 0 とする。ラウンド数が 5 を超えるか、仕事量が `first` の 10 倍を超えるプログラムがあれば、後続のチケットを起こす。対象の変種がなければ `IRFLOATIN` の行は出ない。

  `IRFLOATIN-SEED` の行 (BUG-0344) はその後に出し、同じ変種について、簡約器の種 (`simplify_rounds` の呼び出しごとに最初に求める同時の不動点。`opt::Stats::seed_work`) の仕事量の多い順 (同じならばラベルの順) の上位 5 件を出す。

  `IRSEEDLOST` の行 (BUG-0344) は最後に出し、Core の統計がある変種ごとに、失われた種 (`opt::Stats::seeds_lost`) を 1 つ 1 行、ラベル・関数・位置の順に並べて出す。種は、同時の事実が真なので簡約器が評価済みとして扱った引数で、最適化の後もその関数が同じ名前と同じ値の引数の数で残っていて、その位置の事実が偽になったものを「失われた」と数える (名前の変わる複製・後の worker は調べない)。失われた種は `force` が 1 つ残るだけの性能の損失で、正しさは損なわない (Core → MIR は最後の Core の事実で判断し、必要なところで評価する)。内部エラーにもパニックにもしない。ゲートを比べるときは、どの行も説明の要る変化として扱う: `force_fields` が遅延の構築子を開いたまま束縛が残る aCHC の形 (`seq` の前に別の呼び出しがその変数に触れるもの) では出ることがあり、CirkaLang のプログラムでも、書き換えが静的な定数でない CAF の大域を渡す呼び出しを作ると出る (06-ir.md §1.9 の (a)〜(c)、FEAT-1058)。それ以外の形で CirkaLang のプログラムに出たら説明がつかない。

- **正規化**: リポジトリの絶対パス (`<root>/`) だけを除く。ほかは何も変えない (バイト列のまま)。除いたあとの IR にリポジトリの絶対パスか一時ディレクトリが残っていれば (プログラム自身のソースに書いてあるものを除く) 失敗にする。
- **決定性の確認**: 全バリアントを 2 回コンパイルする。2 回目は、プログラムもバリアントも逆の順で、スレッドの割り当ても変わる (順序・スレッドの動き・プロセスの大域のカウンター `NEXT_TYVAR` への依存があれば見える)。
  違う IR があれば失敗にし、違うラベルをすべて、最初に違う行と一緒に (1 ラベル数行で) 挙げる。
- **CI での動かし方**: 先頭コミットのメッセージに次の 2 行を書く (`ci-filter` に `--nocapture` は書かない。ジョブが付ける)。

  ```text
  ci-shards: misc
  ci-filter: --release -- --ignored --test-threads=1 ir_hashes
  ```

  `ir_hashes` は `misc` ジョブの `test ir_hashes` で動く (ほかのバイナリは、フィルターに合うテストがないので何も動かさない)。
  `CIRKA_TEST_FILTER=<パスの一部>` は環境変数なので CI のフィルターでは渡せないが、手元・コンテナでは使える。
- **2 つの実行の比べ方**: 基準 (統合の前) と候補 (統合の結果) のログから `IRHASH` の行だけを取って比べる。`grep -a -o` は、行の途中から始まる行も拾う。差が出た行が、IR が変わったプログラム。

  ```sh
  grep -a -o 'IRHASH.*' base.log > base.txt
  grep -a -o 'IRHASH.*' candidate.log > candidate.txt
  diff base.txt candidate.txt
  ```

  `IRHASH-TOTAL` の最後のハッシュが同じなら、全行が同じ。**ゲートのコード (`tests/ir_hashes.rs` とそれが使う `tests/lib.rs`) を変えたときは、基準を同じ SHA でもう一度取り直す** (行の集合やラベルが変わるため)。
- **差の中身を見る (`ir_text`、FEAT-0336)**: ハッシュが違うプログラムの IR の本文は、同じファイルの `ir_text` (`#[ignore]`) で取り出す。`ci-cases: <パスの一部>` で 1〜4 本を選び、`ci-filter: --release -- --ignored --test-threads=1 ir_text` で `misc` だけを動かす。変種ごとに、ハッシュと同じ正規化をした本文を base64 の行で `IRTEXT-BEGIN <ラベル> <バイト数>` と `IRTEXT-END <ラベル>` の間に出す (本文の文字列定数が `skipped` などを含んでも、ハーネスの行と取り違えられないため)。最後の `[ir-text] <n> passed, 0 failed, 0 skipped` の行が、`ci-cases` の実行の Counts の段が求める件数になる。比べる 2 つの木の両方に、このコミットを載せて取る。
- **ほかの `#[ignore]` のテスト (BUG-0345)**: `tests/ffi_examples.rs` の `bug0345_callback_late_repeat` (`#[ignore]`) は、`callback_struct_args_late{,_yield,_noyield}` を、ハーネスが使うネイティブの構成 (debug・release・TSan の 2 つ) ごとに 1 度ビルドして 300 回 (`CIRKA_BUG0345_RUNS` で変える) 流し、各回に §2 の 1 回ごとの規則 (`check_native_output`) を当て、構成ごとに `bug0345-repeat <プログラム> <構成>: runs N, failures F, caf_held {…}, leftover {…}` の行を出す (`leftover` は各回の `allocs − frees`)。TSan が使えないと `skipped tsan runs` の行を出し、CI の禁止のスキップの規則で落ちる。1 回でも落ちれば失敗にする。制御行は `ci-shards: misc` と `ci-filter: --release -- --ignored --test-threads=1 bug0345_callback_late_repeat`。
- **見えないもの (範囲外)**:
  - `clang` のコマンドライン (`--target`・`-O` の旗・`-fsanitize`・`-Wno-override-module`)、リンクの順序、ランタイムのライブラリ (PIC の版を含む)。IR が同じでも、これらが変われば実行ファイルは変わる。Linux の -O2 の性能の退行が、IR の同一のまま起きるなら、原因はここにある。
  - 手書きの MIR (`tests/mir/`・`bench/*/mir*`)、手書きの Core、診断のテスト、`cirkalang_packages_in_two_syntaxes`、`-O1`、`--unwind`・`--emit=lib` などの実行テストにないオプション。
  - コンパイルできないプログラム (`IRHASH-SKIP` の行。基準と候補で同じ理由が並べば、同じと見なす)。
  - 実行時の挙動。IR が同じなら、同じ入力の挙動が同じとは限らない (ランタイムが違えば)。実行テストが別に見る。

### 6.3 クロスビルドのジョブ (`ci-cross`、FEAT-0053・FEAT-0054、ADR-252〜254)

Windows と macOS 向けのツールチェーン (`cirka`・`achc`) を Docker でクロスビルドし、成果物を検査する。**先頭コミットのメッセージに制御行があるときだけ動く。通常の実行にはこのジョブはなく、ジョブの数も変わらない。**

```
ci-cross: windows,macos      # または windows / macos / all / windows-tests / macos-runtime / macos-bundled-sdk / windows-mingw-trial / windows-mingw / linux / windows-z3
ci-shards: misc              # テストを減らして、全体を小さく保つ (任意)
```

- ジョブ `cross` (1 システムに 1 つ。行列は `plan` の出力 `cross_matrix`):
  1. `scripts/ci-host.sh free-disk` でディスクを空ける。
  2. `scripts/build-cross.sh <os> --out $RUNNER_TEMP/cross/<os>` (Docker のビルド。SDK の取得とビルドで 30 分ほど、上限は 90 分)。
  3. `python3 -I scripts/check-cross-artifacts.py <os> <ディレクトリ>` で成果物を検査する。
     - Windows: `cirka.exe`・`achc.exe` が PE で、machine が 0x8664、PE32+、コンソール (サブシステム 3)、import に `VCRUNTIME`・`MSVCP`・`api-ms-win-crt-*` がない (C ランタイムは静的)。
     - macOS: `cirka`・`achc` が Mach-O の実行ファイルで、fat (x86_64 と arm64 の 2 つのスライス)。arm64 のスライスには、コード署名 (`LC_CODE_SIGNATURE`) が要る (リンカが ad hoc に署名する。署名のない arm64 のコードは macOS が起動時に終わらせる)。x86_64 のスライスには要らない。ロードコマンドは、ヘッダのサイズと件数の範囲でだけ読む。
     - `rt/<triple>/` があれば、ランタイムのアーカイブが空でないこと。`.lib` (Windows) は x86-64 の COFF のオブジェクトだけを持つこと。`libcirka_rt.a` (macOS) は triple の CPU (arm64 0x0100000C、x86_64 0x01000007) の 64 ビットの Mach-O のオブジェクト (BSD の `ar` の名前 `#1/N` を読む) だけを持ち、ELF・COFF のメンバーがないこと。**ランタイムは `--runtime`・`--tests` のときだけビルドする**。`--runtime` の検査 (macOS) は、2 つの triple の release と debug の 4 つがそろっていることも求める。
  4. 成果物 `cross-<os>` と、ログ `cross-logs-<os>` を 7 日間保存する。検査の結果は、検査が失敗したときも、ジョブの要約に書く。
- `ci-cross: windows-tests` (`all` には入らない、ADR-284): Windows のビルドに `--tests` を付ける。ランタイム (release と debug) と、
  Windows のテストのバイナリ `tests-win/` (`tests/cirkalang/windows-smoke.txt` のプログラムと cirka-runtime の単体テスト。
  Docker の中で Linux の `cirka`・clang・lld-link でリンクする、07-backend.md §4.2) を作り、`check-cross-artifacts.py --tests` が
  マニフェストと各 `.exe` (x86-64・コンソール・C ランタイムの DLL とデバッグの CRT を import しない) を検査し、成果物
  `cross-windows-tests` に保存する。上限は 120 分。CI はこれを動かさない (Windows のホストで `scripts/win-run-tests.ps1`、
  [15-gpu-and-remote.md](15-gpu-and-remote.md) §3.3)。`windows` と並べたときは、`windows-tests` の 1 つだけを作る。
- `ci-cross: macos-runtime` (`all` には入らない、ADR-286): macOS のビルドに `--runtime` を付ける。aarch64-apple-darwin と x86_64-apple-darwin の
  `rt/<triple>/libcirka_rt.a` と `rt/<triple>/debug/libcirka_rt.a` を作り、`check-cross-artifacts.py macos --runtime` が検査し、成果物 `cross-macos` に保存する。
  上限は 120 分。CI はこれを動かさない (Mac で `scripts/mac-run-tests.sh`、[15-gpu-and-remote.md](15-gpu-and-remote.md) §3.2.5)。`macos` と並べたときは、`macos-runtime` の 1 つだけを作る。
- `ci-cross: macos-bundled-sdk` (`all` には入らない、FEAT-0354、ADR-425・ADR-427): `macos-runtime` と同じビルドと同じ検査を、**ベースのイメージの macOS の SDK** で行う (`build-cross.sh macos --runtime --sdk bundled`、[23-distribution.md](23-distribution.md) §5.8)。`macos` と `macos-runtime` は、スクリプトの既定の **Open SDK** (`dist/pins.toml`) で作るので、これは比べるための値である。成果物は `cross-macos-bundled-sdk`、ログは `cross-logs-macos-bundled-sdk` で、`macos-runtime` と並べても **置き換えない** (1 つのコミットで両方を動かし、2 つの成果物を比べるため)。行列の項目は `sdk` が `bundled` (ほかは空で、ワークフローは空でないときだけ `--sdk "$CROSS_SDK"` を渡す)、ジョブの名前は `cross (macos, bundled SDK)`。上限は 120 分。旧い値 `macos-open-sdk` は別名なしで廃止し、書くと `plan` が未知の値として知っている値を並べて失敗にする。
- `ci-cross: windows-mingw-trial` (`all` には入らない、FEAT-0351 の最初の試し、23-distribution.md §4.2): 別の Dockerfile
  (`docker/Dockerfile.windows-mingw-trial`。Ubuntu から始め、xwin のキャッシュも Microsoft のファイルも見ない) で、`dist/pins.toml` の
  llvm-mingw (UCRT) だけを使い、`tests/cirkalang/windows-smoke.txt` のプログラムを 2 つの形 ((i) `bin-i/`・(ii) `bin-ii/`) でリンクする
  (`scripts/build-mingw-trial.sh`)。検査の代わりに `facts/summary*.txt` (import 表・リンクの地図から読んだ記号の出どころ) をジョブの要約に書き、
  成果物 `cross-windows-mingw-trial` に保存する。判断は人が行う。上限は 120 分。Windows のホストでは `scripts/win-run-tests.ps1 -BinDir bin-i -Manifest manifest-i.tsv`
  (と `-BinDir bin-ii -Manifest manifest-ii.tsv`) で動かす (マニフェストは形ごとで、その形でリンクできたものだけを載せる)。
- `ci-cross: windows-mingw` (`all` には入らない、FEAT-0351 の単位 2、23-distribution.md §4.2・§8.1): **mingw の形で、本物のドライバが Windows のプログラムをリンクする** ジョブ。`docker/Dockerfile.windows-mingw` (Ubuntu から始め、xwin のキャッシュも Microsoft のファイルも見ない) が、`dist/pins.toml` の llvm-mingw (大きさと SHA-256 を確かめる。LLVM の主版は開発用イメージの `ARG LLVM_VERSION` と同じ) から **インストール後の配置** `scripts/build-mingw-layout.sh` (`bin/cirka`・`libexec/llvm/` (D1a の Linux の閉包と、compiler-rt の builtins)・`lib/cirka/{sysroot,rt}/`・`lib/cirkalang/`) を作り、LLVM のない素の `ubuntu:24.04` (`libstdc++6`・`zlib1g`・`libzstd1` だけを入れる) で、`CIRKA_CLANG`・`CIRKA_RUNTIME_DIR`・`CIRKA_WINDOWS_SDK_DIR` を外して `scripts/build-win-tests-mingw.sh` を動かす (配置の `bin/cirka` で `tests/cirkalang/windows-smoke.txt` の 30 本を release と debug のランタイムで 60 件、`apps/games-core/*/cui` の CUI のアプリを 2 つずつリンクし、ケースの行を `scripts/win-cui-manifest.sh` で書く。ランタイムの単体試験 `runtime-cirka_rt` は、ステージ `compilers` が gnullvm で作って渡す。組の名前は `windows-tests` の組と同じ: FEAT-0351 の単位 3b)。`tests-win/` の形は `windows-tests` と同じ (`manifest.tsv`・`bin/`・`expected/`・`stdin/`。名前も同じ) なので、`scripts/win-run-tests.ps1` がそのまま動かせ、単位 5 が 2 つの形を名前で比べる。`build-cross.sh windows-mingw` は `--tests` を断り、`--runtime` は取る (CI は `--runtime` つきで走らせ、行列の `runtime` は "1"。`rt/x86_64-pc-windows-msvc/` に msvc の triple のランタイムが出て、`dist-products.sh --from` の入力になる。行列の `tests` は成果物 `cross-windows-mingw-tests` を上げるための "1")。`check-cross-artifacts.py windows-mingw DIR --list tests/cirkalang/windows-smoke.txt` が検査する: PE32+ x86-64 のコンソール、import する DLL は 23 §4.2 の利用者のプログラムの一覧 (`KERNEL32.dll`・`bcrypt.dll`・`ucrtbase.dll`・`api-ms-win-crt-*`) だけ、`KERNEL32.dll` と `api-ms-win-crt-*` を 1 つ以上 import する (msvc の形が紛れ込むのを見つける)、`__CxxFrameHandler3` は `api-ms-win-crt-private-l1-1-0.dll` からだけ、`__chkstk`・`___chkstk_ms` は import しない、`tests-win/` に `.dll` がない、マニフェストを種類ごとに数える (プログラムは一覧の行数の 2 倍の行と `bin/*.exe`、`CUI_GAMES` の各ゲームに 2 つの実行ファイル、`runtime-*.exe` が 1 つ以上。どれも行つきで、0 は失敗)。実行ファイルの列は `bin/<file>.exe` そのもので、行の名前はビルドのスクリプトが付けるもの。上の利用者のプログラムの一覧で見るのはプログラムと CUI のアプリで、`runtime-*.exe` はコンパイラの規則 (下) に `USERENV.dll` を足したもので見る。TLS の有無は注記だけ。msvc の形の検査 (`api-ms-win-crt-*` を拒む) は使わない。`windows-tests` と同じ実行に並べてよい。単位 3 から、同じジョブが `cirka.exe`・`achc.exe` も gnullvm で作る (23 §4.4。成果物 `cross-windows-mingw`。検査は同じ呼び出しが `DIR/cirka.exe`・`DIR/achc.exe` の import する DLL (コンパイラ用の一覧)・DWARF のないこと・`DIR` の直下に `.dll` がないことも見る)。単位 4b から、同じジョブがステージ `maps` で `cirka.exe`・`achc.exe` を `cargo rustc … -- -C link-arg=-Wl,--Map=` で作り直した lld の地図 `maps/cirka.map`・`maps/achc.map` を成果物 `cross-windows-mingw` に入れ (作り直した実行ファイルは配らない)、同じ呼び出しが、地図が lld の MinGW のリンクのもので、`dist/mingw-w64-removed-members.txt` の 10 メンバー (配る `libmingwex.a` から抜いた Cephes) が地図の入力にないことを見る (`ok` の行は `lib64_libmingwex_a-*.o` のメンバーの数を書く。23 §4.4)。同じステージが `cargo rustc` の JSON のメッセージ `maps/cirka.cargo.json`・`maps/achc.cargo.json` も残し、同じ呼び出しが、作り直されたユニットが実行ファイル自身だけであること (依存が作り直されていれば、地図は配るリンクのものではない) を見る (`ok` の行は `cargo rebuilt only the binary cirka, N other units fresh`。23 §4.4)。上限は 120 分 (試しの上限と同じ。単位 2 の 90 分は、2 回目のリリースのビルドが加わる前の推測だった。最初の実行で確かめる)。
- `ci-cross: linux` (`all` には入らない、FEAT-0347 の R4、23-distribution.md §6.1・§9.1): **Linux の `cirka` とランタイムを `ubuntu:22.04` で作る** ジョブ。`docker/Dockerfile.linux` が、`cirka` (リリース、`--locked`) と `x86_64-unknown-linux-gnu` のランタイムの 4 つの flavour (release・debug・pic・pic-debug。tsan はなし) を作り、§8.2 の配置 (`bin/cirka`・`lib/cirka/rt/<triple>/…`) で出す。`scripts/build-cross.sh linux` は `--runtime`・`--tests`・`--sdk` を取らない (ランタイムは常に作る)。`python3 -I scripts/check-cross-artifacts.py linux <ディレクトリ>` が、`bin/cirka` が x86-64 の ELF の実行ファイルで、4 つのランタイムが x86-64 の ELF のオブジェクトの書庫であることを見て、`cirka` が要る `GLIBC_2.x`・`GLIBCXX_3.4.x`・`CXXABI_1.3.x` の最大を `dist-scan.py` の読み取りで測って出力し、2.34・3.4.30・1.3.13 を超えれば、また数の版でない名前 (`GLIBC_ABI_DT_RELR` など) があれば失敗にする (`readelf` がなければ失敗)。`bin/cirka` に、名前が `.debug_`・`.zdebug_` で始まり読み込まれない (`SHF_ALLOC` なし) 節があっても失敗にする (`strip=debuginfo` で作るため、記号の表は残る。rustc の読み込まれる `.debug_gdb_scripts` は通す)。問題はすべて集めて出力し、`GLIBC_`・`GLIBCXX_`・`CXXABI_` の実測の最大はほかが失敗していても必ず出す。4 つのランタイムは互いに違うバイト列で、pic の flavour だけが `cirka_rt_init`・`cirka_rt_shutdown` を定義し、debug の flavour だけが `cirka debug runtime: ` の文字列を持つことも見る。`ci-cross: windows-mingw` は `--runtime` つきで作り (`rt/x86_64-pc-windows-msvc/{cirka_rt.lib,debug/cirka_rt.lib}` も出る)、`check-cross-artifacts.py windows-mingw` は `rt/` があれば、2 つが x86-64 の COFF の書庫で互いに違うことを確かめる。成果物は `cross-linux` (`bin/cirka` と `lib/cirka/rt/`)。上限は 60 分。3 つの系 (`linux,windows-mingw,macos-runtime`) を 1 回で全部走らせた成果物を、`scripts/dist-products.sh --from` で `products/<os>/` にそろえる (R5。`windows-mingw` が `--runtime` つきなので、msvc のランタイムもそこにある)。各系の成果物の `commit.txt` (`build-cross.sh` が書く、ビルドしたコミット) は、チェックアウトの `git rev-parse HEAD` と並べて出力され、違うとき・空のとき・ないときは、`--allow-commit-mismatch` がなければ拒む (`release.yml` は付けない)。`--from` と `--out` は空にできず、同じディレクトリや一方が他方の中にもできない。どれかの系の入力が足りなければ、どの `products/<os>/` も置き換える前に失敗する。`lib/cirkalang/` と `crates/cirka-runtime/include/` の追跡されたファイルが HEAD と違うときも拒む (23-distribution.md §9.1。標準ライブラリとヘッダも入る。試験は一時的な git のリポジトリで走らせ、実際のチェックアウトでは git を動かさない)。
- `ci-cross: windows-z3` (`all` には入らない、FEAT-0347 の R6a、23-distribution.md §3・§8.3): **Windows の z3 を、固定したソースから llvm-mingw でビルドする** ジョブ。`docker/Dockerfile.windows-mingw` の D2 のステージの後ろのステージ `z3`・`z3-artifact` を `scripts/build-cross.sh windows-z3` がビルドし (`dist/pins.toml` の `[z3-4.8.16-source]` を読んで渡す。`--runtime`・`--tests`・`--sdk` は取らない)、`check-cross-artifacts.py windows-z3` が **`--allow-missing` で** 検査する (R6c。R6a は `--allow-missing` なし): `z3-build.txt` の 1 行目が `built` なら `z3.exe` (x86-64 のコンソールの PE32+、import する DLL が利用者のプログラムの一覧か `Z3_WINDOWS_EXTRA_DLLS` にあり、Microsoft の C・C++ ランタイムと llvm-mingw・GCC の DLL がない)・`LICENSE.txt` (`MIT License`)・置換の注記 `z3-patches.txt` (頭の `exactly N replacements` の N が `  src/<パス>: <説明>` の行の数) を確かめる。`failed`・`skipped` なら、ステップが `::error title=z3 for Windows::z3 for Windows was not built (<状態>); the Windows archive has no z3` と同じ行をステップの要約に書き、**ジョブは成功する** (dist ジョブが z3 なしの Windows のアーカイブを作れるように)。成果物 `cross-windows-z3`。上限は 120 分。
  - **制御行 `ci-z3-windows: build|skip`** (R6c。既定 `build`、計画の出力 `z3_windows`): `windows-z3` の項目の `build-cross.sh` に `--z3-windows` を渡す。`ci-cross` に `windows-z3` がなければ計画が拒み、`build`・`skip` 以外の値も拒む。`skip` は失敗した z3 の道筋 (z3 なしの Windows のアーカイブと赤い `z3-windows`) を、120 分のビルドなしで最後まで通す。
  - **ジョブ `z3-windows`** (「z3 for Windows」、R6c): `needs: [plan, cross, dist]`、`if: ${{ always() && 計画の cross に windows-z3 がある }}`、上限 5 分。`cross-windows-z3` を取り (成果物がなければ取るステップが失敗し、次のステップも `!cancelled()` で走って理由を注釈に書く。ワークフローのどのステップも `continue-on-error` にしない)、成果物がないか、`z3-build.txt` の 1 行目が `built` でなければ失敗する (状態は英数字と `._-` 以外を `?` にして 40 文字まで出す)。z3 for Windows がビルドされなかった実行を赤にするのはこのジョブで、dist は止めない。23-distribution.md §7。
- **枠**: リポジトリ全体で同時に 6 ジョブまで、レーンのブランチは 3 つ (§6.1)。クロスのジョブは 1 度に 1 つだけ動き、`ci-cross` があるとき `plan` はテストの行列の並列を 1 つ減らす (`ci-parallel` を書けばその値のまま)。`ci-shards: none` は、テストと lint とイメージを省き、クロスのジョブだけを動かす (`ci-cross` が必須。`none` だけでは何も動かないので `plan` が失敗にする)。クロスのジョブはテストのイメージもキャッシュも使わない。
- **コミットの確かめ (BUG-0351):** Docker のイメージには `.git` がない (`.dockerignore`) ので、`build-cross.sh` は `git rev-parse --short HEAD` をビルド引数 `CIRKA_COMMIT` として全ての系に渡し (git が失敗すれば空で渡し、ビルドは止めない)、同じ値を出力ディレクトリの `commit.txt` に書く。`check-cross-artifacts.py` は、`windows`・`windows-mingw`・`macos` で、`commit.txt` のバイト列が `achc` の中にあることを見る (`ok   DIR/commit.txt: achc.exe holds the commit <コミット>`。`commit.txt` がない・空・`achc` に入っていないときは失敗)。`achc --version` が `aCHC unknown` を出さないための検査で、アップロードは出力ディレクトリ全体なので `commit.txt` も成果物に入る。ほかの検査の試験は `--no-commit-check` でこの検査を外す (CI は渡さない)。詳細は [23-distribution.md](23-distribution.md) §4.4。
- **ローカル**: `scripts/build-cross.sh <windows|macos>` を Docker のあるホストで動かし (開発コンテナの中ではない)、`scripts/check-cross-artifacts.py` で検査する。出力は `docs/artifacts/cross/<os>/` (git 管理外)。ビルドの後に消すのは、このスクリプトが付けたタグのイメージだけである。
- **テスト**: `tests/cross_build.rs` (`misc`)。Dockerfile の構成と固定、スクリプトの動き (偽の `docker` で、呼び出しの並びと後始末を確かめる)、`plan` の出力 (`ci-cross` あり・なし・`ci-shards: none`)、検査スクリプト (テストの中で作った PE と Mach-O のファイル) を、Docker なしで確かめる。Mac の一覧 (`tests/cirkalang/macos-smoke.txt`) の中身と、ランナー `scripts/mac-run-tests.sh` (偽の `cirka`・`clang` で、ビルド・実行・比較・飛ばし・数え方・ディレクトリの外に書かないこと) も確かめる。Docker のビルドそのものは、このジョブが確かめる。
- **Windows の z3 のテスト (FEAT-0347 R6a、`tests/cross_build.rs` (`misc`)。Docker なしの静的な試験):** `dist/pins.toml` の `[z3-4.8.16-source]` (タグのアーカイブの名前・大きさ・SHA-256・コミット。`<os>-<cpu>` の表がない。値は Dockerfile に書かない)。ステージ `z3` (`FROM llvm-mingw`、`artifact` の後ろで、D2 のステージは z3 を名指さない。https だけの取得、大きさと SHA-256 の確かめがメンバーの確かめと `tar` の前、所有者と権限を取らない展開、llvm-mingw のコンパイラだけを名指すツールチェーンファイル、z3 の CMake の選択肢と `-static`、ソースへの 4 つの置換 (インラインの Python をテストが Dockerfile から切り出して、抜粋に対して走らせ、4 つの置換と `z3 source: 4 patches applied`、2 回目の実行が 4 つのパスと回数 0 で止まること、古い文字列が 2 回あるときは何も書かずに止まることを確かめる)、libc++ のマクロ、`-- -k0`、`-w` と `-fdelayed-template-parsing` を使わないこと、Microsoft の道具・パス・ファイルを名指さない、`z3-build.txt` の 3 つの状態 (`failed` は `errors:` とエラーの行と最後の 200 行)、失敗してもイメージのビルドが続く)。`build-cross.sh windows-z3` は、CIRKA_COMMIT を渡さないので、コミットについて何も言わない (linux の出力は変わらない)。D2 のステージの一覧の試験は、後ろに `z3`・`z3-artifact` を足しただけ。偽の `docker` での `build-cross.sh windows-z3` (ピンの値と `Z3_WINDOWS` がビルドに届く、`--z3-windows skip` が通る、`failed`・`skipped` では `z3-build.txt` だけを取り出し古いファイルを消す、ほかの 1 行目は誤り、`--z3-windows` の誤った値と組み合わせは 2、`[z3-4.8.16-source]` がない・値が壊れているときは、テストの木の写しで、表を名指して docker の前に 1)。`plan` と `ci.yml` (`ci-cross: windows-z3` は 120 分で `all` になく、検査の段が `--allow-missing` を渡さない。`dist` ジョブは変わらない)。検査スクリプトの self-test の場合の名前 (きれいな PE、`MSVCP140.dll`・`VCRUNTIME140.dll`・`msvcrt.dll`・`libwinpthread-1.dll` などの拒否、一覧の外の DLL の名指し、GUI、i386、PE32 (マジック 0x10B) に x86-64 のマシン、`failed` (`errors:` のある配置も)・`skipped` と `--allow-missing`、`z3.exe` のない `built`、`z3.exe` のある `failed`、壊れた 1 行目) を固定し、self-test を動かし、テストで作った PE で CLI を確かめる。
- **`scripts/dist-archive.sh` のテスト (FEAT-0347 R5a、`tests/dist.rs` (`misc`)):** 偽の `products/<os>/` (`SHA256SUMS` つき。標準ライブラリの名前は `cirka::lib_roots()` から) と、偽の llvm-mingw の 3 つのアーカイブ (`dist/llvm-tools.txt` のファイルをダミーの中身で持ち、Linux のものの `llvm-ar`・`llvm-nm` は小さな Python のスクリプト) と、その大きさと SHA-256 を持つ pins を一時ディレクトリに作り (`tests/dist/make_archive_inputs.py`)、`--offline` で動かして読み戻す。3 つの名前と §8.2 の木 (ファイルの集合・モード・owner・時刻・並び・`libexec/llvm`・sysroot の 13 ファイルと Cephes の除去・`share/licenses/mingw-w64`。z3 と Open SDK は Windows のアーカイブにないこと。Linux と macOS のものは R5b1 の項)、`lib/cirkalang` の直下が `lib_roots()` と等しいこと、アーカイブごとのランタイムの集合 (§8.3)、`ld64.lld` の記号リンク (Windows は記号リンクなしの 10 ファイル)、`.sha256` と `SHA256SUMS` の `sha256sum -c`、2 回で同じバイト列 (入力の時刻が違っても、epoch が違えば違う)、`--os` 1 つなら自分の products だけで足りること、既定の epoch を確かめる。拒否は、pins の sha256 と size の違い・`--offline` でファイルがない・https でない url・products の `SHA256SUMS` の食い違いと載っていないファイルと記号リンクとランタイムの余り・安全でないメンバーの 24 種 (tar の 9 つ: 絶対名・`..`・外を指す記号リンクと絶対の対象・ハードリンク・装置・fifo・重複・記号リンクの下。zip の 5 つ。大文字小文字だけと NFC/NFD だけが違う名前 3 つ。**記号リンクの鎖 6 つ**: `d -> ../..` のあとの `crt2.o -> d/../../../secret.txt` (Linux の tar と zip)・ループ・ファイルを通る・行き先がない・41 個の鎖 (40 個までは通る)・壊れた zip のメンバー (CRC。名指しの拒否で、traceback なし)。ディレクトリのリンクの群れ (n = 20。たどった数で早く拒む。全体で約 1 秒。数えなかった以前は約 8 秒)。`..` がディレクトリのリンクのあとにあるとき (`d -> store/sub`、`crt2.o -> d/../crt.real` は `store/crt.real`。`store/sub` が空でも、書かない中身を持っても通り、正しいファイルが書かれる)。zip の良い鎖 (ヘルパーの `zip-chain` が `unpack` を直接呼ぶ。Windows の zip の欲しいメンバーにリンクはない)。木の中の鎖 (`crt2.o -> alias/crt2.real`、`alias -> store`) は通り、行き着くファイルが書かれること。products の `Bin/x` と `bin/x`、NFC と NFD は木の側で拒む)・書けない長さ (300 文字) の名前・https 以外へのリダイレクト (ハンドラを直接)・親のない `--out`・`build-mingw-layout.sh` が木の外を指す記号リンク (sysroot のファイルと `llvm-ar`) を拒むこと・Windows のアーカイブの builtins が Linux のものであることと `identical`/`differs` の表示・悪い `--version`・空でない `--out` と products の中や外の `--out` とルート・悪い `--os`・`--epoch`。共有の一覧は、`build-mingw-layout.sh --print-lists` の出力が `[linux-x86_64]` の `made-link` 以外と等しいこと、D1a の閉包 (Linux 7・macOS 7・Windows 10 ファイル) であることを確かめる。本物の llvm-mingw では走らせない (本物の 3 つは R5c の CI が取って走らせる)。
- **z3 と Open SDK のテスト (FEAT-0347 R5b1、`tests/dist.rs` (`misc`)):** 偽の入力に、`[z3-4.8.16]` の 3 つの zip (名前は本物の固定のもの、中身は偽)、小さな偽の Open SDK とその 2 つの一覧 (`dist/open-sdk.*` と同じ形)、独自の簡単な fat 形式の偽の lipo (`--lipo`) を足した。通る側: Linux・macOS のアーカイブの `libexec/z3` (0755)・`share/licenses/z3/LICENSE.txt`・一覧どおりの SDK (ディレクトリへのリンクを含む)、universal の z3 のスライスが 2 つの zip の `bin/z3` であること、既定の lipo (PATH の `llvm-lipo-23`)、Windows の `z3.exe` のあり・なし、z3・SDK・lipo を要らない Windows。拒む側: z3 と SDK の誤った固定、`bin/z3` のない zip・2 つある zip・リンクの `bin/z3`・`LICENSE.txt` のない zip・2 つの macOS の zip で違うライセンス、スライスの違う lipo・アーキテクチャの違う lipo、SDK の違うファイル・欠けたファイル・余分なファイル・違うリンク先・余分なリンク・ハードリンク・違う最上位の名前、10 を超える違い (数と最初の 10 個)。macOS の `bin/z3` は本物の小さな Mach-O (薄い実行ファイル。arm64 のものは `__TEXT` と `__LINKEDIT` を持ち、`LC_CODE_SIGNATURE` が `__LINKEDIT` の終わりにあり、CodeDirectory は版 0x20400・SHA-256・4096 バイトのページ・特別なスロットなし・短い識別子の ad hoc 署名。ヘルパーの約 60 行の署名器が書く) で、偽の lipo は Mach-O の cpu 種別から組を読む。lipo の `--version` は 1 行目が名前だけで版は 2 行目 ("version" を含む行が選ばれること、ない lipo では 1 行目)。通る側に、署名の測定のログ (arm64 は署名・x86_64 は薄い 1 スライス) を足した。拒む側に、署名のない arm64 の z3・ページが署名と食い違う arm64 の z3・arm64 の zip にある x86_64 の z3・fat の z3 (arm64 と x86_64 の zip の両方)・x86_64 の zip にある arm64 の z3、SDK の空ディレクトリへのリンク (`dir_links` の行き先に下のメンバーがない)、` -> ` が 2 つある `open-sdk.symlinks` の行 (入力の誤り) を足した。R5a の不安全なメンバーの表に、壊れた bzip2 のリンクと通常メンバー (`OSError`) を足した (メンバー名・「cannot be read」・トレースバックなし)。
- **`ci-dist: archives [from <run-id>]` と `dist` ジョブ (FEAT-0347 R5c、`.github/workflows/ci.yml`、23-distribution.md §10.2):** 3 つのアーカイブを CI で作って走査するジョブ。`ci-dist: archives` は `ci-cross` が 4 つの成果物 `linux`・`windows-mingw`・`windows-z3`・`macos-runtime` を持つときだけ通り (足りなければ、名前を挙げて計画が失敗する。`windows-z3` は R6c から: Windows の z3 の状態は、ないディレクトリではなく、いつも決めた状態である。z3 を待たずに試すときは `ci-z3-windows: skip`)、`ci-dist: archives from <run-id>` (`<run-id>` は半角の数字 1〜16 桁で、先頭は 0 でなく、9007199254740991 (2^53 − 1) 以下。`actions/download-artifact` は `run-id` を JavaScript の数として読み、2^53 を超える ID は丸められるため。`ci-plan.py` が拒み、`ci.yml` のステップもパターンのあとに数として比べる。D6) は `ci-cross` に何も求めず (ただし `ci-cross` に `windows-z3` があれば、`ci-plan.py` が 2 つの行を名指して拒む: ジョブ `z3-windows` がこの実行の成果物を調べ、`dist` は前の実行の製品を使うことになるため)、前の実行の成果物 `cross-linux`・`cross-windows-mingw`・`cross-windows-z3`・`cross-macos` (7 日残る) を使う。z3 for Windows が失敗したか飛ばされた実行は、設計どおり赤で終わり、`from` は成功した実行だけを受け付けるので、その実行を `from` の元にはできない。`cross-windows-z3` は `$RUNNER_TEMP/cross/windows-z3` に取る。`ci-mode: bless`・`ci-bench`・`ci-bootstrap-measure`・`ci-dense-bench` とは併せられない。計画の出力は `dist` (`archives` か空) と `dist_run` (数字か空)。ジョブは同時に動く数の枠に数え、テストのジョブが 1 つ譲る (`ci-cross` があるときは、`dist` がそれらの後に始まるので 1 つを分け合う)。ジョブ `dist` は `needs: [plan, cross]` で、`dist_run` があるか、`cross` が成功したときに動く。権限はこのジョブだけ `contents: read` と `actions: read` (別の実行の成果物を読むため)、ほかのジョブに `actions:` はなく、秘密も書き込みもない。チェックアウトは `persist-credentials: false`。`dist_run` があれば、成果物を取る **前** に `gh api` (トークンは `github.token`、環境から渡す) で、その実行がこのリポジトリのもので、この実行と同じワークフローのもの (`workflow_id` が等しい。どちらも `gh api` で読む) で、`push` で始まったもの (`event`) で、`completed` で結論が `success` であることを確かめ、先頭の SHA・ブランチと 2 つのワークフロー ID を出力する。ステップの要約にはブランチを、コードの囲みの外に、英数字と `._/-` 以外を `?` にして (100 文字まで) 出し、ログには元のまま残す。取るのは `actions/download-artifact` (固定は `ci.yml` の他のジョブと同じ SHA) の `run-id` と `github-token` で、`dist_run` がなければ `run-id` は今の実行になる。`scripts/dist-products.sh --os all --from … --out …` は `dist_run` があるときだけ `--allow-commit-mismatch` を受け取り (ログがそう言う)、なければコミットの一致を求める。アーカイブは `docker/Dockerfile.dist-tools` (`ubuntu:24.04` と apt.llvm.org の `llvm-23` だけ。メインの `Dockerfile` と同じ基底と同じ鍵・ソースの行。python3・xz-utils・ca-certificates。python3 と `llvm-lipo` の版を出力する。`docker build` するだけで、レジストリには置かない) の中で、`scripts/dist-archive.sh --products … --version <crates/cirka/Cargo.toml の版> --out … --cache … --epoch <HEAD のコミット時刻>` が作る。固定した llvm-mingw は `dist/pins.toml` のハッシュをキーに `actions/cache` に置く (保存は `continue-on-error` なしで、ビルドが失敗したときも行うが、復元のステップが成功したときだけ (`if: ${{ !cancelled() && steps.pins.outcome == 'success' && steps.pins.outputs.cache-hit != 'true' }}`。復元より前のステップが失敗すると `cache-hit` が空になり、空のキャッシュを不変のキーで保存してしまうため)。`dist-archive.py` は大きさと SHA-256 を確かめてからでないと取得したファイルをキャッシュに移さず、使うたびにもう一度確かめる)。走査は `scripts/dist-scan-archives.sh ARCHIVES LOGS VERSION` (`release.yml` の `scan` ジョブ (R8) も同じスクリプトを呼ぶ) が、展開した 3 つのアーカイブに `scripts/dist-scan.py` をランナーの上で (`readelf` が要るため) 行う。**3 つの種類 (linux・windows・macos) をいつも全部走査し** (ステップのシェルは `-e` つきなので、スクリプトは `-e` を使わない)、種類ごとにログ `scan-<種類>.log` を書き、`verdicts` に種類ごとに 1 行 (`linux pass`・`windows FAIL`・`macos error`)、`scan-summary.txt` にそれと判定の 1 行 (`scan pass`・`scan FAIL: the job fails`・`scan error: the job fails`) を書く。終了状態は 3 つの走査のあとで決める。判定は、走査が 0 で終わり (ログの最後の行が走査自身の要約の行 `scan <種類>: N entries, M failures` で M が 0) なら `pass`、1 で終わりログの最後がその要約の行で M が 1 以上なら `FAIL` (指摘)、それ以外の終了 1 (Python のトレースバックなど)・終了 2・要約の行のない終了 0・展開できないアーカイブは `error`。一覧は R7 の `dist/manifest.txt`・`dist/external.files.sha256`・`dist/licences.txt` (FEAT-0347 R7b2 が入れた本物の一覧。23-distribution.md §10.5 の「R7b2」) で、走査はいつも厳密である (全部 `pass` で 0、`error` がなく `FAIL` があれば 1、`error` があれば 2。`FAIL` でジョブが落ちる)。この 3 つと Open SDK の 2 つの一覧のどれかがなければ、走査の前にエラー (2) で、足りない一覧をすべて名指す。使った一覧は出力する (`DIST_SCAN_PY_FOR_TESTS` があれば、その走査のパスも出力して `scan-lists.log` に書く)。展開したあと、種類のディレクトリの中身はちょうど最上位のディレクトリ 1 つで、それがリンクでないことを確かめ、そうでなければその種類は `error` (最上位の外のメンバー・最上位が `.` へのリンクのアーカイブ)。木から作った代わりの一覧のモードとそのオプション `--allow-stand-ins` は R7b2 が外した (今は知らないオプションで、使い方の行つきの終了 2)。`ci.yml` はオプションなしで呼ぶ。`release.yml` は代わりの一覧の語も試験用の変数 `DIST_SCAN_PY_FOR_TESTS` も持てない (`check-release-workflow.py` の規則 `u-no-stand-ins` が拒む。そのようなモードが戻らないための防護として残す。`stand-in` は語として探すので、`outstanding` や `long-standing` は通る。失敗の表示は一致した行を出す)。**外部の一覧の比較 (R7b2):** アーカイブのステップ (`id: archives`) が書いた外部の一覧を `dist-external` として上げたあと、`dist/external.files.sha256` とバイトごとに比べるステップがあり、違えば `diff -u` と、この実行の `dist-external` を確かめて `dist/` に写すように言う `::error::` を出してジョブを落とす (結果の 1 行は `dist-logs/external-compare.txt` とステップの要約)。走査のステップは `!cancelled() && steps.archives.outcome == 'success'` で、比較の結果に関わらず走り、`dist-external` の上げは `!cancelled()`。R8 の `release.yml` も同じ比較を持つ。成果物は `dist-archives` (アーカイブ・`.sha256`・`SHA256SUMS`、7 日)・`dist-logs` (走査の出力とログ、常に)、ステップの要約に大きさと、スクリプトの `scan-summary.txt` (種類ごとの `pass`・`FAIL` と判定の 1 行)。試験は `tests/cross_build.rs` (`misc`): 計画 (3 つの成果物・足りないものの名指し・`from` の ID の正しい形 (16 桁まで。9007199254740991 は通り、9007199254740992 と 9999999999999999 は拒む) と 12a・空・0・007・17 桁・21 桁・長い s (`archiveſ`) などの拒否・bless と bench 系の拒否・ジョブの枠)、`ci.yml` の静的な検査 (`dist` の権限がちょうど `contents: read` と `actions: read`・`dist` のほかに `permissions` のあるジョブがない・`read-all`・`write-all` の行がない・`permissions:` の行に値 (フローの写像) がない・実行の確かめが取得より前で `workflow_id` と `event` を読む・キャッシュの保存が `!cancelled()` と `steps.pins.outcome == 'success'` の条件で `continue-on-error` がない・`--allow-commit-mismatch` は `dist_run` の条件の下だけ・アクションは SHA で固定)、`Dockerfile.dist-tools` (基底がメインの `Dockerfile` と同じ・apt.llvm.org の llvm-23)、`check-release-workflow.py --ci` が通ること (それが `ci.yml` から読むのは、`uses: <アクション>@<SHA>` の行が示す SHA だけで、ジョブの中身は読まない)。`tests/dist.rs` は `scripts/dist-scan-archives.sh` を、ステップと同じ `bash --noprofile --norc -eo pipefail` の下で、偽の `dist-scan.py` (`DIST_SCAN_PY_FOR_TESTS`) につないで動かす (厳密: 全部 `pass` は 0・1 つの `FAIL` は 3 つ走査してから 1・トレースバックと終了 2 は 2、最上位の外のメンバー (tar.xz と zip)・`.` へのリンクの最上位は `error`、どの種類の `FAIL` も 1・どの種類のどの `error` も 2、`--allow-stand-ins` はブランチ・タグ・`release.yml`・`ci.yml` のどこでも使い方の行つきの 2 で走査しない、試験用の走査のパスがログに残る、一覧がない・1 つ・2 つ、Open SDK の一覧がないときは走査の前に 2 で足りない一覧を名指す) と、`check-release-workflow.py` が `release.yml` の代わりの一覧のオプションを拒み、`ci.yml` もそのオプションを持たないことを見る。R7b2 からは、本物の一覧そのものの試験 (`the_lists_of_r7_agree_with_each_other_and_with_lib_roots`: `tests/dist/check_lists.py` が 3 つの一覧を走査の読み手で読み、互いと `lib_roots()` に合うことを確かめる。`the_real_lists_pass_a_windows_tree_without_z3_and_fail_an_extra_file`: 本物の一覧での、z3 のない Windows の木の走査) と、`tests/cross_build.rs` の比較のステップの試験 (場所・中身・走査と上げの `if:`) もある。`tests/dist.rs`・`cross_build.rs` は実際のジョブを動かさない。最初の本物の実行は `ci-cross: linux,windows-mingw,macos-runtime` と `ci-dist: archives` (または前の実行の ID)。 アーカイブを作るステップは `--external-out` で外部の一覧 (固定した llvm-mingw から来るファイルの SHA-256。23-distribution.md §10.5 の「R7b1」) も書き、ジョブはそれを成果物 `dist-external` (7 日) として上げる (FEAT-0347 R7b1。R7b2 がそれを `dist/external.files.sha256` として入れ、上の比較のステップが毎回それと比べる)。
- **`scripts/dist-local-check.py` (FEAT-0347 R7b1、23-distribution.md §10.5):** 公開するアーカイブに `.env` の `CIRKA_REMOTE_*` の値がないことを数だけで確かめる検査で、公開の前に本物の `.env` のあるホストで調整役が動かし (R8 の手順書が呼ぶ)、CI は本物の値では動かさない。`tests/dist.rs` (`misc`) の `local_check_*` が、偽の env のファイルと偽の木・アーカイブで、数え方・終了コード・出力に値もパスもファイル名もないことを確かめる。
- **Windows の z3 を製品とアーカイブに入れるテスト (FEAT-0347 R6c、すべて `misc`):** `tests/cross_build.rs` は、ステージの 4 つ組と注記 (置換のあとに書き、`built` の枝だけが `/out/` に写す)、抜粋に対して走らせたインラインの Python が書く注記の全文 (数と項目の行)、偽の `docker` での `build-cross.sh windows-z3` (`built` は注記も取り出し、`skipped` は取り出さない)、検査の `--self-test` と注記の拒否、偽の `--from` の木での `dist-products.sh` (`built`・`failed`・`skipped`・`windows-z3/` なし・知らない状態・`windows-z3/commit.txt` の食い違い)、計画 (`ci-z3-windows` のあり・なし・誤った値、`windows-z3` なしの `ci-dist: archives`) と `ci.yml` の静的な検査 (`--allow-missing` と注記、dist の 4 つの取得、ジョブ `z3-windows`) を確かめる。`tests/dist.rs` は、z3.exe と 2 つの文を持つ Windows のアーカイブ、走査の 6 (注記がない・空・記号リンク・ディレクトリ、z3 なしの z3 の文、`libexec/z3` の隣の注記) を確かめる。`tests/driver.rs` の `check_without_z3_is_an_error_that_names_z3_and_cirka_z3` は z3 のないインストールの誤り (23-distribution.md §7) を確かめる。
- 実行ファイルを動かすスモークテスト (`cirka --version`・`check`・`run --interp`) は、遠隔ホスト (`scripts/remote.sh`、§7) で行う。CI・リリース条件には含めない。

### 6.4 速度の比較のジョブ (`ci-bench`、FEAT-1046、ADR-287)

ランタイムや生成コードを変える作業 (P2B/P2C のように、`evloop.rs`・`net.rs`・`poller.rs`・`sys/` を変える) は、**Linux のネイティブ `-O2` の性能が基準のコミットから落ちないこと** を受け入れ条件にする。
§6.2 の IR のゲートは、実行ファイルの IR が同じことは示すが、ランタイムの速さは示さない。ローカルの Docker での計測は、許可があるときだけなので、GitHub の CI の中で動かす。ランナーは揺れるので、揺れに強い方法にする。

```
ci-bench: 7e5b8180... (40 桁の小文字の 16 進数。基準のコミットの完全な SHA)
ci-shards: none              # 比較だけを動かす (任意)
```

- **制御行**: `ci-bench: <sha>` の値は 40 桁の `[0-9a-f]` だけで、`plan` が確かめる (ブランチ名・短い SHA・大文字は拒む。値は `git fetch` とスクリプトに渡るため、あとで別のコミットを指すものは使わない)。
  `none` と空は要求なし。`ci-mode: bless` とは並べない。
  - `ci-shards` がなければ、lint (`fmt`、次に `clippy`) と `bench` だけが動く。テストのジョブもビルドも動かない。
  - `ci-shards: a,b` があれば、テストのジョブが `bench` と並ぶ。テストの並列は 1 つ減る (`ci-parallel` があればその値)。レーンの合計は 3 つに収まる。
  - `ci-cross` とは並べない (`plan` が断る): `bench` は `fmt` のあと、クロスのジョブは `plan` のあとに始まり、どちらも `clippy`・ビルドと並ぶので、レーンの 3 つを超える。別の実行で求める。
  - `ci-shards: none` は `ci-bench` だけを動かす (lint もテストも動かない)。
  - 制御行がなければ、実行は変わらない。
- **ジョブ `bench`** (`fmt` のあと、`clippy`・`build` と並ぶ): テストのイメージを読み込み、基準のコミットだけを `git fetch --no-tags --depth=1 origin <sha>` で取り (GitHub 上で到達できる SHA)、
  `scripts/ci-docker.sh run scripts/bench-compare.sh <sha>` を動かす。キャッシュは cargo のレジストリだけ (テストのジョブの `target/` はデバッグビルドで、リリースのビルドは使えない)。
  上限は 80 分、成果物 `bench-compare` (`report.md`・`report.json`・ログ) を 7 日間残し、`report.md` はジョブの要約にも書く。
- **`ci-bootstrap-measure: 1`** (FEAT-0318、ADR-351): 同じジョブ `bench` で `bootstrap/measure.sh` を動かし、セルフホストの Stage 0 と Stage 1 を
  計測する (17-selfhost.md §10.3)。`ci-bench` があればその比較の後に (この木のリリースビルドを使い回す)、なければこれだけ (取得と比較の手順は飛ばす)。
  値は `1` か `0`。`ci-bench` と同じく bless と `ci-cross` とは並べず、`ci-shards` の扱いとテストの並列を 1 つ減らすことも同じ。このときジョブの上限は
  150 分。成果物は `bootstrap-measure` (`report.md`・hyperfine の JSON・`summary.txt`・ログ) で、`report.md` はジョブの要約にも書く。
- **`ci-dense-bench: 1`** (FEAT-0330、19-dense-simd.md §10.3): 同じジョブ `bench` で `bench/dense/run.sh` を動かし、数値カーネルの 6 つの計測を
  CirkaLang・Rust・C で比べる。`ci-bench` の比較の後、`ci-bootstrap-measure` の計測の前に動き (前のものが失敗しても動く)、単独ならこれだけ。
  値と並べ方の規則は `ci-bootstrap-measure` と同じ。上限は単独で 80 分、`ci-bench` とで 100 分、`ci-bootstrap-measure` とで 170 分。
  成果物は `dense-bench` (`report.md`・`results.json`・CirkaLang の LLVM IR (LLVM の最適化の前と `opt -O2` の後)・ログ) で、`report.md` はジョブの要約にも書く。
  失敗するのは検算の不一致・ビルドの失敗・道具の誤りだけで、基準 (19 §10.3) を下回る行は報告の先頭に出すだけ。
- **`scripts/bench-compare.sh <sha>`** (イメージの中。ローカルでもコンテナ内で動かせる):
  1. 基準のコミットの木を `git archive` で `_build/bench-base` に取り出す。
  2. 2 つの木をリリースでビルドする (`cirka`・`achc`、リリースのランタイム。フラグは各木の `scripts/build-runtime.sh` の `pie=` の行)。**木ごとに別の `target/` を使う。** 1 つの `CARGO_TARGET_DIR` を共有すると、片方のビルドを黙って使い回す。
  3. `bench/` の CirkaLang (`main.cirka`・`direct.cirka`) と aCHC (`own.chs`・`plain.hs`。`-- achc: skip` は除く) を、各木のコンパイラとランタイムで `-O2` で作る。ソースは各木のもの、引数は **この木の** `bench/<name>/args` で両方に同じ。
     作れない木があればその行は「build-failed」、基準の木にないプログラムは「no-base」。手書き MIR (`bench/*/mir*`) と `bench/ffi` (C のドライバが要る。`bench/ffi/run.sh` がある) は測らない。
     - `bench/<name>/cirka.toml` があるディレクトリ (`bench/chess-step`、22-games-2d.md §12.1.2。`bench/bullet-hell`、§12.2.2) は 1 つのプロジェクトで、ディレクトリを `cirka build -O2` で作る (名前は `<name>.cirka`。中のファイルを 1 つずつは見ない)。作るものの一覧は `scripts/bench-compare.sh --list` が 1 行 `NAME IMPL COMPILER SOURCE` で出し (基準のコミットも道具も要らない)、`tests/cross_build.rs` がファイルから求めた一覧と比べる (ほかのベンチは前と同じく作られる)。
     - `bench/<name>/llvm.keep` があれば、この木の LLVM の IR を成果物の `ir/` に残す。`cirka build --emit=llvm` が書くもの (`<label>.ll`) と、ドライバの `-O2` のフラグ (`llvm_opt_args`: `-O3` と順を保つ縮約) で clang が最適化した後のもの (`<label>.opt.ll`) である。測る区間の中身を IR で確かめるため (`bench/sprites`: スプライトを作る計算が、時計の 1 回目と 2 回目の読みの間にあること。22 §8 の 9)。残せなくても失敗にはせず、ログの行で知らせる。
  4. 2 つの実行ファイルを 1 回ずつ動かし、終了コードと標準出力を比べる。違えば「mismatch」とし、時間は測らない。
     - `bench/<name>/expect` があれば、標準出力がそのファイルと同じでなければ「mismatch」とする (引数に依らない出力を持つ題材。`bench/sprites`。FEAT-0338 U1b、22 §8 の 9)。
     - プログラムが標準エラーに出した `bench: ` で始まる行は、木ごとにログに書く (題材自身の測定。`bench/sprites` の 1 フレームの CPU の時間。標準出力に時間を入れると 2 つの木の出力が違って失敗になるため)。ログの行には木と引数を付ける (`(base, arguments 5)`)。最初の実行が長く、時間を短い引数で測るときも、行は全部の引数のものにする: 基準の木の最初の実行の行と、この木を全部の引数でもう 1 回動かした行 (基準の行があるときだけ動かす。時間切れや失敗の実行の行は使わず、理由をログに書く)。基準の木の全部の引数の実行が成功し、この木のものだけが 124 (時間切れ) 以外の終了コードで失敗したときは「run-failed」にする (壊れた head を通さないため。124 は理由の行だけ)。`expect` があれば、この木の全部の引数の出力もそれと同じでなければ「mismatch」(`bench/chess-step`: 5 回と 1 回で出力が同じ)。`scripts/bench-compare.sh --check-outputs` はこの段だけを 2 つの実行ファイルで動かす (`tests/cross_build.rs` の偽のプログラムの試験)。
  5. **時間**: hyperfine を、2 つの実行ファイルを 1 つの呼び出しに入れて、`--warmup 2`・`--min-runs 10`・`--max-runs 20` で動かす。**順を逆にしてもう 1 回** (基準・この木、この木・基準)。
     最初の実行が 2 秒を超えるプログラムは `args.wall` (なければ `args.small`) の引数で測る (binary-trees の深さ 21 は 19 秒かかる)。
  6. **命令数**: (`bench/<name>/ir.skip` がある題材は走らせない。GPU を開く題材で、命令数がドライバの起動で決まる)。`valgrind --tool=callgrind` を実行ファイルごとに 1 回。引数は `args.small` (あれば。ネイティブで 0.2 秒ほど、1〜3 億命令)。`CIRKA_ALLOC=system` で動かす
     (既定のアロケータの 64 GiB の予約は valgrind の下で失敗する。§5)。2 つの実行ファイルは名前の長さが同じディレクトリ (`bin/base`・`bin/head`) に置き、パスや環境が数を動かさないようにする。
     1 回が 240 秒を超えたら「timeout」とし、失敗にはしない。
  7. **HTTP サーバ** (`bench/http-server`): 各木の `server.cirka` を 16 接続・10 万要求の同じ負荷 (`load.rs`) で 6 ラウンド、順を交互にして測る。奇数ラウンドが 1 つ目の、偶数ラウンドが 2 つ目の組。時間は 1 要求あたりの秒 (要求/s の逆数) で扱う。
  8. **コンパイルの時間** (BUG-0069): 長い式の v2 のプログラムを生成し (リストのリテラルの 1,000 要素と 4,000 要素、5,000 項の `+` の列、1,000 段の `else if`)、
     各木のリリースの `cirka check --syntax=v2` で 3 回ずつ、木を交互にして検査する (`CIRKA_BENCH_COMPILE_RUNS`)。経過時間と、`/usr/bin/time` で最大 RSS を記録する
     (イメージの `time` パッケージ)。1 回が 300 秒 (`CIRKA_BENCH_COMPILE_TIMEOUT`) を超えたら「timeout」とし、その木のその入力の残りの回は飛ばす。
     `CIRKA_BENCH_COMPILE=0` で省く。印は付けず、失敗にもしない。生のデータは `_build/bench-compare/compile/` (`inputs.tsv`・`results.tsv`)。
  9. `scripts/bench-compare-report.py` が `report.md`・`report.json` とプログラムごとの 1 行をログに出す。コンパイルの時間は、`report.md` では要約の後の
     見出し「Compile time」の表 (木ごとに、正常に終わった回の中央値・最小〜最大・最大 RSS と、中央値の比)、`report.json` では `compile_time` に入る。
     既存の表・要約の行・フラグは変わらない。
- **結果の読み方** (表の比は すべて この木 / 基準。1 より大きいと遅い):
  - 「base」「head」は 2 回の組を合わせた中央値、「ratio」はその比、「spread」は 2 回の組それぞれの比の最小と最大。命令数は「Ir」の列。
  - **`wall slow`**: 比が 1.05 を超え、**2 回の組の比も両方** 1.05 を超える。順を逆にしても同じ向きなので、ランナーの揺れではなく差がある。
  - **`wall noisy`**: 合わせた比は 1.05 を超えるが、片方の組は超えない (組の間で食い違う)。差とは見なさない。表に出すだけで、要約の「flagged」には入れない。
  - **`Ir slow`**: 命令数の比が 1.01 を超える。命令数は混んだランナーでも変わらないので、時間が揺れても決め手になる。
  - **スレッドで揺れる題材 (ADR-361、BUG-0205)**: スレッドが仕事を受け渡す題材は、待ちの回数が時間で変わるので命令数が実行ごとに揺れる (同じコードで 2〜6%)。
    そうした題材は `bench/<name>/ir.noisy` (空でない 1 つのファイル。題材の全実装に効く) で印を付ける。今は `session` だけ (ほかの題材は 1 つのスレッドで、`http-server` は命令数を測らない)。
    印のある題材は、callgrind を基準・この木とも 3 回ずつ測り (`CIRKA_BENCH_IR_NOISY_RUNS`)、表の「base Ir」「head Ir」は中央値、括弧に最小〜最大の幅を示す。
    **`Ir slow` は、この木の最小が基準の最大の 1.01 倍を超えたときだけ** 付く。幅が重なる、または重ならなくても差が 1.01 倍以内なら付かない。印のない題材は 1 回で、比が 1.01 を超えたら付く。
    callgrind の予算 (`CIRKA_BENCH_CG_BUDGET`) を使い切ったら、追加の回は止め、それまでに測った回で比べる。
    速くなった側の印は報告にない。要約に「noisy instruction counts」の行を出す。追加の時間は、`session.cirka`・`session.cirka-direct` の callgrind が 1 回 2 回分から 3 回 2 回分になるので、各 4 回 (1 回あたり十数秒) で、ジョブ全体で 1 分ほど。
    フラグの規則は `python3 -I scripts/bench-compare-report.py --self-test` で試し、`tests/cross_build.rs` の `the_bench_report_ir_flag_rule_self_test` から動かす。
  - 判定の順は、(1) `Ir` が同じ (比 1.000 前後) なら、時間の `slow` は配置の揺らぎ (§5、FEAT-0085) を先に疑い、IR のゲート (§6.2) の結果と並べる。(2) `Ir` が増えていれば、時間の差と関係なく実際の退行。(3) どちらも出なければ退行なし。
  - 比が 1 付近のプログラムの多い表で、幾何平均 (要約の行) が 1.00 前後なら、全体の退行はない。
  - 印の付いた行は **失敗にならない。** ジョブが落ちるのは、ビルドの失敗 (どちらかの木、どちらかのプログラム)・出力か終了コードの違い・ツールの異常 (hyperfine・callgrind の失敗) だけ。
    時間と命令数の予算 (`CIRKA_BENCH_WALL_BUDGET` 1500 秒・`CIRKA_BENCH_CG_BUDGET` 900 秒) を使い切ったら、残りのプログラムは「skipped」と表に出す (ビルドは止めない)。
- **時間の目安** (4 コアのランナー): 2 つのリリースビルドで 15〜25 分、プログラムのビルドで 3〜6 分、時間の測定で 8〜12 分、callgrind で 5〜8 分、HTTP サーバで 1 分。合わせて約 45 分と見積もった (上限は 80 分)。
  コンパイルの時間は 4 入力 × 2 木 × 3 回で、数分と見込む (修正の前の木が遅い入力でも、1 回 300 秒で打ち切る)。初回の実行 (51770233712) の `bench` のジョブは 10 分だった (FEAT-1046 のメモ)。
- **限界**: GitHub のランナーは共有で、時間の比は数 % 揺れる (§5 の配置の揺らぎは ±8%)。この比較は「5% を超える退行を見つける」ためのもので、小さい差を示すものではない。命令数は、同じバイナリ構成の間でしか比べられない。
  ネットワーク (HTTP サーバ) は、ループバックで 1 台のランナーの中で動く。`bench/ffi`・手書き MIR・`bench/*/check` の小さい引数は測らない。aCHC のビルドの `ACHC_COMMIT` (版の表示) は、基準の木が `git archive` の取り出しなので、現在の HEAD の名前になる (動作には関係しない)。
- **ローカル**: `docker compose run --rm dev scripts/bench-compare.sh <sha>` (許可があるときだけ)。`CIRKA_BENCH_NAMES="n-body binary-trees"` で題材を絞り、`CIRKA_BENCH_REUSE=1` で前のビルドを使い回せる。
- **テスト**: `tests/cross_build.rs` (`misc`): `plan` の出力 (制御行あり・なし・ほかの制御行との組み合わせ・SHA の検査)、ワークフローのゲート、スクリプトの拒否と木の分離、`args.small`・`args.wall` の大きさ、報告のスクリプトの判定 (固定の入力で `slow`・`noisy`・失敗)。ビルドと測定そのものは、このジョブが確かめる。

### 6.5 memcheck とケースの絞り込み (`ci-memcheck`・`ci-cases`、FEAT-1047)

AGENTS.md §7 は、実行テストのネイティブのプログラムが valgrind の memcheck (`CIRKA_ALLOC=system`) でエラー 0 であることを求める。
ローカルの Docker の実行が止まっているので、CI でも動かせるようにした。`scripts/memcheck.sh` はローカルの実行用として残る。

- `ci-memcheck: 1`: 統合テストのジョブ (`test <バイナリ>` を動かすジョブ。`lint`・`unit`・`runtime` は含まない) が、`scripts/memcheck.sh` と同じ設定で動く。
  - 環境変数: `CIRKA_ALLOC=system`、`CIRKA_VALGRIND=1`、`CIRKA_TEST_CASE_TIMEOUT` は既定の 1800 秒の 10 倍 (18000 秒)。これらは計画の表 (`matrix` の `valgrind`) から該当のジョブにだけ付き、動かさないときは設定しない (空の値は `ci-docker.sh` が渡さない)。
  - ジョブの `timeout-minutes` は 10 倍にし、GitHub の上限の 360 分で止める。全ジョブを動かすと長いので、`ci-shards` で絞る。
  - `ci-mode: bless`・`ci-bench`・`ci-bootstrap-measure`・`ci-dense-bench` とは一緒に指定できない (計画が拒む)。`ci-shards`・`ci-filter`・`ci-cases` とは組み合わせられる。
- `ci-cases: <部分文字列>`: 統合テストのジョブの `CIRKA_TEST_FILTER` (ハーネスのケース名の絞り込み) に渡す。文字の種類は `ci-filter` と同じ。完全な実行ではないので、`report` の「各テスト関数がちょうど 1 つのジョブで動いた」照合は `ci-filter` のときと同じく行わない。名前に合うケースがジョブ全体で 1 つもなければ失敗にする (下の「何も走らなかった実行」)。
  例: `ci-memcheck: 1`、`ci-cases: net_tls_`、`ci-shards: cirkalang-run`。
- `-- memcheck: skip` のテスト (`tests/cirkalang/run/v005/os_tool.cirka`・`async.cirka` など。理由は次のコメント行) は、意図して valgrind を通さず、スキップの行も出さない。`Counts` の禁止リストの `memcheck skipped` は apps のハーネス (`tests/apps.rs`: valgrind がないときの行) のためで、変えない。memcheck の実行では、さらに memcheck の自己テスト (`valgrind_wrapper_reports_memory_errors`) の `valgrind cannot run`・`cannot build the probe` のスキップも禁止する。
- valgrind が失敗にしたケースは、失敗の本文 (`=== FAIL` のブロック) に valgrind の報告 (標準エラーの全文) を載せ、同じものを失敗の成果物 `_build/test-failures/<スイート>/<ケース>/valgrind.txt` に残す。
- 何も走らなかった実行は通さない (`Counts` のステップ。`scripts/test-counts.py` の `--require-cases`・`--require-valgrind`):
  - `ci-cases` を付けた実行は (`apps`・`apps-gui-1`〜`apps-gui-3` も対象。apps のハーネスのエントリ (`<ラベル>#fmt`・`#lint`・`#test`・`#cases`・`#build`・`<ラベル>/<ケース>`) はほかのハーネスと同じく `run_suite` から `run_cases` の絞り込みを通り、計画 (`scripts/ci-plan.py`) が apps の組にも `ci-cases` を渡すので、`--require-cases` が効き、絞って 1 件も残らない apps の実行は赤になる。必須のプロジェクトは `check_half` が絞る前に確かめる。FEAT-1054)、ジョブの全体でケースが 1 つも走らなければ (passed + failed が 0)、絞り込みの文字列を示して失敗にする。スイートごとではなくジョブごとに数える (`net_tls_` は cirkalang の run のケースにだけ合い、fail や verify のスイートは 0 件で正しい)。
  - memcheck の実行は、`achc-run`・`achc-diff`・`cirkalang-run`・`misc` のジョブで、valgrind を通ったネイティブの実行が 1 つもなければ失敗にする (すべて `-- memcheck: skip`、インタプリタだけ、TSan のビルドのとき)。`apps` は memcheck の実行の対象にしない (自分のハーネスが常に valgrind を動かす)。
  - ハーネスは、memcheck の実行のスイートごとに `[スイート] memcheck: <n> native runs under valgrind` を出す。valgrind を通らなかった (通ったネイティブの実行が 0 の) 成功のケースには `[スイート] memcheck: left out <ケース>: <理由>` を 1 行出す (理由は `memcheck: skip`・`ThreadSanitizer build`・`no counted native run (interpreter only, or the suite runs its own programs)`。ドライバ・bindgen・targets のスイートが自分で動かすプログラムは数えない。`tests/ffi_examples.rs` は valgrind で動かす 1 件を `note_valgrind_run` で数える)。valgrind を通った実行が 0 のスイートは、ケースごとの行の代わりに `[スイート] memcheck: left out all <n> cases: <理由>` を 1 行だけ出す (構文だけのスイートでログが埋まらないように。`ci-cases` のときはケースごとの行を残す)。要約の一覧は 100 件で切り、残りは `... and <n> more` と出すこれらの行に `skipped` は含めないので、禁止リストには触れない。ジョブの要約が一覧にする。
  - テスト: `tests/cross_build.rs` の `test_counts_fails_a_run_with_no_cases_or_no_valgrind_runs`・`ci_memcheck_requires_runs_under_valgrind_in_the_counted_shards`。
- 限界: シグナルで死んだプログラムは終了コード 97 にならないので、プログラムが死ぬことを期待するケースでは valgrind のエラーが隠れる。今の実行テストが期待する終了コードは 0・1・3 だけである。
- 検出の証明: `tests/harness_selftest.rs` の `valgrind_wrapper_reports_memory_errors` は、解放後の読みを含む C のプログラムを `valgrind_command` で動かし、終了コード 97 と `Invalid read` の報告を確かめる (`misc` のジョブ)。

### 6.6 証明の試験を配る z3 で流す (`ci-z3`、FEAT-0347 R6b、ADR-422)

アーカイブの z3 は 4.8.16 (`dist/pins.toml` の `[z3-4.8.16]`) だが、開発用イメージと CI の z3 は 4.8.12 である。`rlimit` の数え方が 2 つの版で同じかは分かっていない (23-distribution.md §14 の 18)。制御行 `ci-z3: <版>` は、その実行のテストのジョブすべてに、固定した Linux の z3 を使わせる。

- **行と計画:** `ci-z3: 4.8.16`。版は 3 つの数字を `.` でつないだもの (先頭に 0 を付けない)。`dist/pins.toml` に `[z3-<版>.linux-x86_64]` の表がある版だけ通る (計画は計画のジョブのチェックアウトから読む。TOML はドット入りのキーを `z3-4` → `8` → `16` → `linux-x86_64` の入れ子に読む)。開発用の 4.8.12 (グループ `[z3]`) と 4.8.17 (`[z3-complete]`) は形が違うので拒まれる。`ci-mode: bless` とは併せられない (期待出力を別の z3 で作り直してはならない)。実行のテストの組に、z3 を起動する 4 つの組 (`unit`・`misc`・`cirkalang-run`・`cirkalang-rest`。下の「証明の試験はどこか」) が 1 つもない (`ci-shards` がどれも含まない。`ci-shards: none` も) ときも拒む (行が何もしないため)。拒否の文は 4 つの組の名前を挙げる。計画の出力 `z3` は版か空。
- **テストのジョブ:** `plan` の出力 `z3` が空でなければ、最初の `scripts/ci-docker.sh run` の前のステップ `Fetch the pinned z3 (ci-z3)` が `python3 -I scripts/ci-z3.py "$Z3" "$RUNNER_TEMP/cirka-z3"` を動かし、`CIRKA_Z3_DIR` を `$GITHUB_ENV` に書く。`scripts/ci-z3.py` は https だけ (リダイレクトも https だけ) でピンの zip を取り、**zip を開く前に** 大きさ、次に SHA-256 をピンと比べ、`<最上位>/bin/z3` がちょうど 1 つ (通常のファイルで、リンクでない) のときだけ `$RUNNER_TEMP/cirka-z3/z3` (モード 0755) に書く。ほかは何も書かず、拒んだときは `z3` を残さない (終了状態 1。版やピンの誤りは 2)。`--zip <ファイル>` は取る代わりに手元のファイルを使う (同じ検査。試験用)。
- **コンテナ:** `scripts/ci-docker.sh run` は `CIRKA_Z3_DIR` があれば (空でなければ) それを `/opt/cirka-z3` に読み取り専用でマウントし、`CIRKA_Z3=/opt/cirka-z3/z3` を渡す。なければどちらもしない (イメージの `z3` を使う)。CI だけの変数なので `.env.sample` には書かない (`CIRKA_TEST_FILTER` と同じ)。`Run <組>` のステップは、組のコマンドの前に、コンテナの中から `CIRKA_Z3` とソルバーの `--version` を組のログに出す (行がなければイメージの `z3`)。行があるのに動かない、または `Z3 version <版> ` (z3 は `Z3 version 4.8.16 - 64 bit` と出す) を出さなければ、ステップが失敗する。`CIRKA_VERIFY_RLIMIT` には触れない (CI は設定しないので、開発の値のまま)。
- **再コンパイルしない:** `CIRKA_Z3` は実行時にだけ読む。どのソースも `env!`・`option_env!`・`rerun-if-env-changed` でこの名前を指さない (試験が見る)。`Check that nothing is recompiled` のステップは `CIRKA_Z3` を付けて走り、緑のままである。**検証の答えのディスクの記録 (`_build/<名前>/verify/`。`cirka_smt::Solver::prove`、ADR-077) の鍵は問い合わせの文だけ**で、ソルバーの版・パス・`rlimit` は鍵に入らない (`rlimit` はコマンドラインの引数で、文の一部ではない)。保存されるのは決まった答え (証明か反例) だけで、これはどの z3 が見つけても同じ文について成り立つ (代わりに、4.8.12 の「証明できた」が 4.8.16 の `unknown` を隠しうる。比べるときの費用だけである)。ソルバーの識別 (パス・大きさ・更新時刻・inode) を鍵に含むのは、メモリの中だけの `FrontendCache` (`crates/cirka-driver/src/cache.rs`、01-architecture.md §5) の鍵で、ディスクには残らない。CI で比べられるのは、CI が `_build/` を保存も復元もせず、どの実行も空の記録から始まるから (試験は記録を `_build/test-work/<組>/<ケース>/verify/` に置く)。**手元で 2 つの z3 を比べるときは、2 回目の前に `_build/` を消す (または新しいチェックアウトで走らせる)**。消さないと、前の z3 の答えが 2 回目に使われる。
- **z3 を起動する組 (証明の試験はどこか):** `unit` (cirka-smt と cirkalang-check の単体テスト)、`misc` (`tests/bench.rs` とテストの枠組み)、`cirkalang-run` (`cirkalang_run` の `-- requires: z3` のケース 8 つ (v006・v007・v010) と、既定の契約のモード (`Contracts::Verify`) で z3 が `total`・`requires`・`ensures`・`invariant` の義務を決める走らせるケース、`cirkalang_type_errors` の `fail/fixable/contracts.cirka`)、`cirkalang-rest` (`cirkalang_verify` (`tests/cirkalang/verify`)・`cirkalang_verify_libraries` (`lib/cirkalang` を証明する)・手引きの試験)。`ci-z3` の行は、この 4 つのどれかが実行にあるときだけ通る。`tests/achc/verify` はまだない (aCHC の H6 に着手していない)。だから証明の試験は今、CirkaLang のものである。
- **比べ方:** 同じコミットで 2 回走らせる。1 回は `ci-z3: 4.8.16` と `ci-shards: lint,misc,unit,cirkalang-run,cirkalang-rest` を付け、もう 1 回は同じ `ci-shards` でその行なし (4.8.12)。4 つの組 (`unit`・`misc`・`cirkalang-run`・`cirkalang-rest`) の結果 (通った件数・失敗したケース・`.stderr` の差・`rlimit` 由来の `unknown` や失敗) を比べ、違いはメモに書く。違うときに CI を 4.8.16 に移すかは、コーディネータが決める。**アーカイブの z3 そのもの (展開したファイル) での全部の証明の試験は R8 (公開の前)** で、この行は、それより前に、同じピンの zip (同じ SHA-256) で早く測るためのもの。
- **試験:** `tests/cross_build.rs` (計画の `z3` と拒否、`ci.yml` のステップと表示の静的な検査、`ci-docker.sh` を偽の `docker` で動かした結果)、`tests/dist.rs` の `ci_z3_*` (`scripts/ci-z3.py` を偽のピンと偽の zip (`tests/dist/make_z3_inputs.py`) で。大きさ・SHA-256・メンバー・リンク・https・版の拒否)。

## 7. 遠隔環境での GUI 検証 (任意)

- Docker 内では GUI を扱わない (ADR-028)。ウィンドウを使う検証は、利用者が `.env` に設定した macOS / Windows のホストで `scripts/remote.sh` を使って手動で行う ([15-gpu-and-remote.md](15-gpu-and-remote.md), FEAT-0052, 0290)。
- 接続先・作業ディレクトリは `.env` の `CIRKA_REMOTE_*` からのみ読む (ADR-029)。値が空なら何もしない。
- 遠隔ホストで動かす `cirka`・`achc` は、Docker でクロスビルドしたもの (§6.3、ADR-252、[15-gpu-and-remote.md](15-gpu-and-remote.md) §3.2)。遠隔ホストでビルドしない。
- 判定はオフスクリーン描画の画像比較と検証レイヤーのログ。ログ・画像は `docs/artifacts/remote/<mac|win>/` に回収し、結論だけをチケットに記録する。
- `scripts/remote.sh` の実装 (ガード・同期する一覧・コマンドの引用) は、偽のコマンドで `tests/remote_script.rs` が検査する (ADR-241)。本物のホストでの `check` と `sync` は利用者の環境で行う。
- CI・リリース条件には含めない。
