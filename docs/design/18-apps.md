# 18. CUI のアプリ (Phase 3B)

Phase 3B (FEAT-0319〜0325) で、CirkaLang の v2 構文だけで書く CUI のアプリ。
GUI (Phase 5A) を待たずに、標準ライブラリ (`Std.Os`・`Std.Fs`・`Std.Process` など) と `extern "C"` で実用のプログラムを書き、言語とライブラリを試す (ドッグフーディング)。
セルフホストコンパイラ (`selfhost/`、17-selfhost.md) も、テストの仕組みはここと同じものを使う。

## 1. 共通

### 1.1 置き場所

| パス | 内容 | チケット |
|---|---|---|
| `apps/shell/` | `sh` ベースのシェル `cirka-sh` | FEAT-0319 |
| `apps/calc/` | 電卓 `cirka-calc` | FEAT-0320 |
| `apps/editor/` | Vim 風のテキストエディタ `cirka-vim` | FEAT-0321 |
| `apps/games-core/chess/` | チェスのコア | FEAT-0322 |
| `apps/games-core/mahjong/` | 麻雀のコア | FEAT-0323 |
| `apps/games-core/solitaire/` | ソリティア (クロンダイク) のコア | FEAT-0324 |
| `apps/games-core/dungeon/` | 2D のダンジョン探索 (ローグライク) のコア | FEAT-0325 |

- どのアプリも、利用者の誤り (不正な入力・ないファイル・不正なコマンド) で異常終了しない。案内を出し、0 でない終了コードで終える。
- テストが比べる出力は決定的にする (アドレス・時刻・シードのない乱数を出さない)。
- ボードゲームは、規則と状態のモジュールを入出力のモジュールから分ける。Phase 5A の GUI 版は、規則と状態のモジュールをそのまま呼ぶ。
- ゲームの名前・登場するもの・見た目は独自のものにし、既存の作品のものを使わない。

### 1.2 テスト

`apps/` と `selfhost/` のプロジェクトは、統合テスト `tests/apps.rs` (FEAT-0326、ADR-291・292) が CI のシャード `apps` で検査する。
各単位 (アプリ・セルフホスト) は、この仕組みにファイルを足すだけで、ハーネスを書かない。

#### プロジェクト

- `apps/` か `selfhost/` の下で `cirka.toml` のあるディレクトリがプロジェクトである。`_build`・`target`・隠しディレクトリと、プロジェクトの `tests/` の中は探さない (入力用のパッケージが置ける)。パスの順に処理する。
- `src/Main.cirka` があれば app、なければライブラリ。ライブラリに `tests/cases/` があるのは誤りである。
- 依存は `cirka.toml` の `[dependencies]` の path で書く (ゲームの CUI のパッケージがコアのパッケージに依存する、など)。整形・Linter は `src/` から各ファイルを読み、そのファイルに最も近い `cirka.toml` で依存を解くので、path の依存があっても同じ指定でよい。
- プロジェクトがまだ 1 つもなければ、テストは「見つからなかった」と表示して通る。

#### 検査

プロジェクトごとに、テストの項目が次の名前で並ぶ。失敗は項目の名前と差分で報告し、出力は `_build/test-failures/apps/` に残る。

| 項目 | 内容 |
|---|---|
| `<プロジェクト>#fmt` | `cirka fmt --check` を `src/` に、`lib/` があればそれにも (セルフホスト自身のライブラリ `selfhost/lib/`、ADR-294。Stage 0 が読まず Prelude の名前を定義するので Linter は通さず、整形だけを検査する)。差があれば整形が要るファイルの差分を示す。テストの入力 (`tests/` の下) は、わざと誤ったものがあるので検査しない |
| `<プロジェクト>#lint` | `cirka lint --error-format=json` を `src/` に。要約の誤り 0・警告 0 を求める (警告だけでは終了コードが 0 なので、数を読む) |
| `<プロジェクト>#test` | ソースに `test` があるときだけ `cirka test`。各テストが別のプロセスでリーク検査つきで動く |
| `<プロジェクト>#build` | app を debug ランタイムでビルドする。valgrind のケースがあり、valgrind が入っていれば release ランタイムでもビルドする |
| `<プロジェクト>#cases` | `tests/cases/` に、`.args` のない `.stdout` など、持ち主のないファイルや知らない拡張子がないこと。`.setup`・`.files` はディレクトリ、ほかは普通のファイルであること |
| `<プロジェクト>/<ケース>` | app のケース。下に書く |

#### ケース

ケースは `<プロジェクト>/tests/cases/` にあり、`<名前>.args` があれば存在する。

| ファイル | 内容 |
|---|---|
| `<名前>.args` | 引数。1 行に 1 つ (UTF-8、引用符なし)。空のファイルは引数なし。**これがケースの印** |
| `<名前>.stdin` | 標準入力に渡すバイト列。なければ空の入力 (端末ではない) |
| `<名前>.stdout`・`<名前>.stderr` | 期待する出力 (UTF-8 の文字列として読み、そのまま比べる)。なければ空 |
| `<名前>.exitcode` | 期待する終了コード。なければ 0 |
| `<名前>.environ` | 足す環境変数。1 行に `KEY=VALUE` |
| `<名前>.setup/` | 実行の前に作業ディレクトリへ写すディレクトリ (実行権限も写る) |
| `<名前>.files/` | 実行の後に作業ディレクトリにあるべきファイル。同じ相対パスのファイルを、バイト単位で比べる (ほかのファイルは見ない) |
| `<名前>.opts` | `key: value` の行。`timeout: <秒>` (既定 60)、`memcheck: skip`、`signal: ok` (異常終了してよい。下を見よ) |

- 各ケースは新しい作業ディレクトリ (`_build/test-work/apps/` の下) をカレントディレクトリにして動く。環境は空にしてから `PATH=/usr/local/bin:/usr/bin:/bin`・`HOME=<作業ディレクトリ>`・`LANG=C.UTF-8`・`TERM=dumb`・`CIRKA_LEAK_CHECK=1` と `.environ` だけを置く。
- 引数・`.environ` の値・`.setup/` のファイル名の `${PROJECT}`・`${REPO}`・`${WORK}` は、プロジェクト・リポジトリ・作業ディレクトリの絶対パスになる。`${RUNTIME_DIR}` はアプリがリンクするランタイムのディレクトリ (`CIRKA_RUNTIME_DIR` の形: 直下に release の `libcirka_rt.a`、`debug/` の下に debug のもの。`CIRKA_RUNTIME_DIR` がなければ、見つけたライブラリを写したディレクトリ)、`${CLANG}` はビルドが使う clang (`CIRKA_CLANG`、なければ `clang`) を、ハーネス自身の `PATH` から探した絶対パス (ケースの `PATH` は短く、clang を含まないことがある。見つからなければ `${CLANG}` を使うケースが、そう書いて失敗する)。セルフホストのコンパイラが clang を自分で動かすケースで使う。標準出力・標準エラー・`.files/` の中のそれらのパスは、比べる前にこの印へ戻す (期待のファイルにマシンのパスを書かない)。戻すのは、パス全体と一致するものだけ (`/work` で `/workspace` の前半は戻さない。`.` の後に英数字が続かなければ `.` はパスの終わり)。絶対パスでない clang は戻さない。
- app は `--runtime=debug` で 1 回ビルドする (プロジェクトの全ケースが同じ実行ファイル)。標準エラーに `objects leaked` の行があればケースは失敗する。`.stderr` に何を書いても、bless でも同じである。
- 既定では、同じケースを release ランタイムのプログラムで `CIRKA_ALLOC=system` + valgrind (`valgrind_command`) でも 1 回動かし、valgrind のエラー 0 (`-q` なしで動かし、`ERROR SUMMARY: N errors` の N を読む。シグナルで死んでも要約は出る。要約がなければ失敗。警告とその続きの行は誤りに数えない) と、終了コード・標準出力が debug の実行と同じことを求める。時間のかかるケースは `memcheck: skip` にする。valgrind が入っていなければ、この確認だけを飛ばして `memcheck skipped` のスキップの行を出す (CI はこの行を禁止している)。
- 異常終了 (クラッシュ) は失敗にし、bless しない。クラッシュは 2 つある。(1) シグナルで死んだ (`ExitStatus::signal()` が値を持つ。`exit 255` のような 128 以上の終了コードは、プログラムが返したただのコードでクラッシュではない)。(2) ランタイムが続けられずに終えた旨を標準エラーに 1 行で書いた (`stack overflow` (終了コード 2)・`segmentation fault`・`out of memory`・`internal error: …`・`cirka debug runtime: …`・`cannot create a thread` など、`io::fatal` のメッセージ。ランタイムが自分で `_exit` するので、シグナルにならない)。異常終了を期待するケースだけ、`.opts` に `signal: ok` と書く (valgrind は異常終了を誤りと数えるので `memcheck: skip` も要る)。
- タイムアウトを超えたケースは、プロセスを止めて失敗にする (valgrind の実行は 5 倍まで待つ)。
- ハーネスは、1 つのプロセスの標準出力と標準エラーを、それぞれ 16 MiB までしか受け取らない。超えたらプロセスを止めて失敗にする (終わらないループの出力でハーネスのメモリを使い切らないため。BUG-0214)。`cirka` の実行 (`#build`・`#test` など) も同じ。

**リーク検査の注意**: リークは debug ランタイムがプログラムの終わりに数える。`main` から返るときも、`exit`・`Std.Process.exitWith`・panic で終わるときも数える (ランタイムの `exit_sequence`)。`exit` の時点で呼び出し元に生きているオブジェクトもリークとして報告されるので、`exit` は `main` の最後に 1 回だけ、ほかの値をすべて解放した状態で呼ぶ (エラーの経路も同じ。`ok` の見本の `fail` がその形である)。
スレッドが動いたままだとリーク検査が飛ばされ、`cirka: leak check skipped: N threads still running` が標準エラーに出る。何も確かめていないので、これもリークと同じく失敗にする (bless もしない)。終わる前にスレッドを join する。

#### bless

`CIRKA_BLESS=1` (GitHub の CI では `ci-mode: bless`。変更はパッチで返る) では、ハーネスが次を書く。

- `.stdout`・`.stderr` を実行の出力で書く (空なら、あるファイルを消す)。`.exitcode` は 0 でなければ書き、0 なら消す。
- `.files/` に**すでにある**ファイルを、実行で書かれた内容で書き直す。作業ディレクトリにないファイルは失敗のままである。
- `src/` に `cirka fmt` をかける (`--check` なし)。
- リークは bless しない。リークするケースは bless でも失敗する。

期待のファイルを手で書くのは、バイト列に自信があるときだけにして、そうでなければ bless で作り、差分を読んでからコミットする。

#### 自己テストと見本

ハーネス自身を、`tests/apps-harness/` の見本 (`apps/` の外にあるので、プロジェクトとして見つからない) で確かめる。

- `ok`: 全部が通る小さなアプリ。`.args`・`.stdin`・`.environ`・`.setup/`・`.files/`・`${WORK}`・`${PROJECT}`・0 でない `.exitcode` を使う。
- `bad_format` (整形の違反)・`bad_lint` (使わない局所変数の W1402)・`bad_stdout` (出力と終了コードの違い。bless で直る)・`leak` (コールバックを解放せず、`objects leaked` が出る): それぞれ 1 つの項目だけが、期待した理由で失敗する。
- ケースの規則 (引数・標準入力・環境・`.setup/`・`.files/`・プレースホルダ・終了コード・リーク・bless・タイムアウト) は、アプリの代わりの shell スクリプトでも確かめる。

実行は `scripts/ci.sh test apps` (Docker の中)。GitHub の CI では `ci-shards: lint,apps` で、整形・clippy とこのシャードだけが動く (`ci-shards: apps` だけでは fmt と clippy が動かず、書式の違反が後の実行まで見つからない)。
Linux 以外 (macOS・Windows) では、アプリが POSIX の呼び出しを使うので、テストはスキップの行を出して通る。

## 2. シェル (`apps/shell/`)

(FEAT-0319 で書く)

## 3. 電卓 (`apps/calc/`)

(FEAT-0320 で書く)

## 4. エディタ (`apps/editor/`)

(FEAT-0321 で書く)

## 5. チェス (`apps/games-core/chess/`)

(FEAT-0322 で書く)

## 6. 麻雀 (`apps/games-core/mahjong/`)

(FEAT-0323 で書く)

## 7. ソリティア (`apps/games-core/solitaire/`)

(FEAT-0324 で書く)

## 8. ダンジョン探索 (`apps/games-core/dungeon/`)

(FEAT-0325 で書く)
