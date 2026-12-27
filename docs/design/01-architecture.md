# 01. コンパイラアーキテクチャ

二つの試作 (aCHC と CirkaLang) は **フロントエンドだけが異なり、消去後の共通 Core 以降をすべて共有** する (ADR-020)。

## 1. パイプライン

```
┌─ aCHC フロントエンド (achc-*) ───────────────────────────────────────────────┐
│ .hs / .chs                                                                   │
│   │ achc-syntax    字句解析 → レイアウト規則 (Haskell 2010 §10.3) → 構文解析 │
│   │ achc-rename    モジュール・import/export・名前解決・fixity の再結合       │
│   │ achc-typeck    HM + 型クラス + 多重度 + 種 Type/LType、一意性・借用・Drop │
│   │                → 辞書渡しへの elaboration                                │
│   │ achc-desugar   do / ガード / where / パターンマッチの決定木 → 共通 Core   │
└───┼──────────────────────────────────────────────────────────────────────────┘
    │
┌─ CirkaLang フロントエンド (cirkalang-*) ─────────────────────────────────────┐
│ .cirka                                                                       │
│   │ cirkalang-syntax  字句解析 → レイアウト → 構文解析                        │
│   │ cirkalang-resolve モジュール・名前解決                                    │
│   │ cirkalang-elab    双方向型検査 (QTT 依存型・宇宙 Type/LType・トレイト)    │
│   │                   → TT (依存型付きコア、TT Lint で検証)                   │
│   │ cirkalang-check   全域性・終了性検査、部分集合型の証明義務 → cirka-smt    │
│   │ cirkalang-lower   多重度 0 の消去・依存型の Any/cast 化 → 共通 Core       │
└───┼──────────────────────────────────────────────────────────────────────────┘
    ▼
┌─ 共通基盤 (cirka-*) ─────────────────────────────────────────────────────────┐
│ 共通 Core (System F + 多重度 + ADT + Any/cast)       ← Core Lint で常に検証    │
│   │ cirka-core   簡約・インライン・特殊化・worker/wrapper・unboxing・case-of-case │
│   │              (aCHC のみ: 正格性解析)                                       │
│   │ cirka-mir    Core→MIR: A 正規形化・クロージャ変換・サンク・表現の決定・    │
│   │              自動 Drop/Release → Perceus (dup/drop・借用推論・再利用)       │
│ MIR (所有権・RC 明示)                                ← MIR 所有権検証器        │
│   │ cirka-codegen-llvm  MIR → LLVM IR (テキスト)                               │
│   ▼                                                                           │
│ .ll ─clang─► .o ─clang/lld + libcirka_rt.a + libc + libm─► 実行ファイル        │
└──────────────────────────────────────────────────────────────────────────────┘
```

MIR には **インタプリタ** (`cirka-mir::interp`) を用意し、コード生成の参照実装・テストのオラクルとする。
ビルドなしで速く実行するために、同じ機械の上で動く **バイトコード VM** (`cirka-mir::vm`、06-ir.md §2.6) も置く。

## 2. 参考にした実装との対応

| 参考 | aCHC | CirkaLang | 備考 |
|------|------|-----------|------|
| GHC Parser / Renamer | `achc-syntax` / `achc-rename` | `cirkalang-syntax` / `cirkalang-resolve` | 手書き再帰下降 + Pratt |
| GHC Typechecker | `achc-typeck` (HM + 型クラス) | — | |
| Idris 2 の elaborator / QTT | — | `cirkalang-elab` (TT) | 双方向型検査・NbE・単一化 |
| Idris 2 / Lean 4 の全域性検査 | — | `cirkalang-check` | |
| GHC Core (System FC) | 共通 Core | 共通 Core | `Any`/`cast` で依存型の消去結果を表す |
| GHC Simplifier 等 | `cirka-core::opt` | 同左 | |
| GHC STG + Cmm | **MIR** | 同左 | 所有権・RC・サンク・クロージャを明示 |
| Koka / Lean 4 の Perceus・RC 最適化 | `cirka-mir::perceus` | 同左 | |
| GHC RTS (GC あり) | `cirka-runtime` (**GC なし**) | 同左 | |

## 3. クレート構成 (Cargo ワークスペース)

| クレート | 種別 | 役割 | 主な依存 |
|----------|------|------|----------|
| **共通基盤** | | | |
| `cirka-diagnostics` | lib | ソース位置 (`Span`, `FileId`)、診断の構築と表示 (人向けと JSON Lines。`json`、FEAT-0306) | |
| `cirka-core` | lib | 共通 Core・Core Lint・プリティプリンタ・最適化パス | diagnostics |
| `cirka-mir` | lib | MIR・テキスト形式・Core→MIR・Perceus・検証器・インタプリタ・バイトコード VM (06-ir.md §2.6) | core |
| `cirka-codegen-llvm` | lib | MIR → LLVM IR テキスト | mir |
| `cirka-runtime` | staticlib (`#![no_std]`) | オブジェクト表現・RC・アロケータ・サンク・I/O・スレッド・起動 | `libc` のみ |
| `cirka-bigint` | lib (`#![no_std]`) | 多倍長整数の演算 (加減乗除・10 進変換・`f64` との正確な変換)。確保をせず呼び出し側のバッファに書く。ランタイムと MIR インタプリタが共有 | なし |
| `cirka-smt` | lib | SMT-LIB2 生成・Z3 呼び出し・キャッシュ・反例 | diagnostics |
| `cirka-bindgen` | lib | libclang (実行時に読み込む) による C ヘッダ取り込みと、aCHC / CirkaLang のプリンタ (CirkaLang は legacy と v2 の構文。v2 の構文は自前の `Syntax` で選び、CirkaLang のクレートに依存しない。FEAT-0306)。v2 の出力の整形は CLI の口 `cli::main_with_format(…, format_v2)` で受け取る関数が行い、`cirka` の `main` が `cirkalang-fmt` の `cirka::format_bindgen_v2` を渡す (FEAT-0307、ADR-179。共通基盤が整形器に依存しないため)。`achc bindgen` / `cirka bindgen` の本体 | core (レイアウトの確認)、diagnostics (`--error-format`) |
| `cirka-driver` | lib | Core 以降のパイプライン実行・外部ツール起動・`_build/`・`.env` 設定 | core, mir, codegen |
| **aCHC** | | | |
| `achc-syntax` | lib | Haskell のトークン・レイアウト・AST・パーサ | diagnostics |
| `achc-rename` | lib | モジュールグラフ・スコープ・fixity | achc-syntax |
| `achc-typeck` | lib | 型・種・多重度・型クラス・一意性・借用 | achc-rename, core |
| `achc-desugar` | lib | Typed AST → 共通 Core | achc-typeck, core |
| `achc` | bin | CLI (`achc.toml`) | 上記 + driver |
| **CirkaLang** | | | |
| `cirkalang-syntax` | lib | トークン・レイアウト・AST・パーサ | diagnostics |
| `cirkalang-resolve` | lib | モジュール・名前解決。`export "C" fn` の記号の検査 (E1274) が使う、生成するモジュールの C の記号の一覧 (`GENERATED_SYMBOLS`) は手で写して持ち、`tests/workspace.rs` の `generated_symbols_match` が codegen の `module_symbols()` と照合する (FEAT-0313) | cirkalang-syntax |
| `cirkalang-elab` | lib | TT の定義・正規化・双方向型検査・単一化・TT Lint・関数の値の強制子 (`elab/coerce.rs`)・型を実行時に使う所 (適用・`let`・`case`) の検査 (`elab/runtime_types.rs`) | cirkalang-resolve |
| `cirkalang-check` | lib | 全域性・終了性・部分集合型の証明義務 (SMT)。ソルバを使わない検査 (`check_without_solver`、言語サーバの編集中の診断。ADR-203) も持つ | cirkalang-elab, smt |
| `cirkalang-lower` | lib | 消去と TT → 共通 Core | cirkalang-elab, core |
| `cirkalang-fmt` | lib | v2 の構文の正規の整形と legacy → v2 の変換 (`cirka fmt`・`cirka fmt --to-v2`、FEAT-0306、ADR-165〜167)。コメントなどの表層は `cirkalang-syntax` の `parse_with_surface` から受け取る。変換は legacy のモジュールを名前解決し (自動で束縛された型変数)、推敲して種を知る | cirkalang-syntax, cirkalang-resolve, cirkalang-elab |
| `cirkalang-lint` | lib | Linter (`cirka lint`、FEAT-0310、ADR-190〜199、[cirkalang/lint.md](cirkalang/lint.md))。誤りのないモジュールの名前解決の結果を読み、未使用の import・局所の束縛・非公開の定義と隠す変数、冗長な書き方 (到達しない `if` の枝・自明な `requires`・不要な括弧・冗長な `do`) を警告する。安全な修正案 (`suggestions`) とその適用 (`apply_fixes`)、`-- cirka-lint: allow(…)` による抑止 | cirkalang-syntax, cirkalang-resolve, cirkalang-elab (cirkalang-check まで許す) |
| `cirkalang-lsp` | lib | Language Server (`cirka lsp`、FEAT-0311、ADR-200〜209、[cirkalang/lsp.md](cirkalang/lsp.md))。stdio の上の JSON-RPC 2.0 (`Content-Length` の枠と自前の JSON)、LSP のライフサイクル、開いた文書の保持、`textDocument/publishDiagnostics`、エディタの要求 (`hover`・`definition`・`documentSymbol`・`formatting`・`codeAction`)。文書の読み方 (パッケージ・ライブラリ) は `Host` で `cirka` から受け取り、整形は cirkalang-fmt を使う | cirkalang-syntax, cirkalang-resolve, cirkalang-elab, cirkalang-check, cirkalang-fmt, cirkalang-lint |
| `cirka` | bin | CLI (`cirka.toml`。`cirka fmt`・`cirka lint`・`cirka lsp`・`cirka bindgen` を含む) | 上記 + driver、cirkalang-fmt、cirkalang-lint、cirkalang-lsp |

**構文のモードとライブラリ** (FEAT-0307、ADR-169): 構文は `cirkalang-syntax` の `Syntax` (`Legacy`・`V2`) で、モジュールごとに 1 つ。既定は
`Syntax::DEFAULT` (v2) の 1 か所で決め、`cirka`・`cirka fmt`・`cirka bindgen` の既定、`cirkalang-resolve` の `Options` の既定が使う。
ライブラリ (`lib/cirkalang/`) はプログラムの構文によらず `cirkalang-resolve` の `LIBRARY_SYNTAX` (v2) で読むので、legacy のプログラムも v2 の
ライブラリを import する。2 つの構文は同じ AST を作り、推敲以降の段は構文を知らない (診断の文言と型の表記だけが、指すファイルの構文に従う。
ADR-162・178)。そのため、ライブラリを v2 にしても Core・MIR・LLVM IR は変わらない (bench と run テストの `-O2` の LLVM IR で確かめた)。

**依存方向の規則**: 共通基盤のクレートはフロントエンド (`achc-*` / `cirkalang-*`) に依存しない。
aCHC と CirkaLang のフロントエンドは互いに依存しない (整形器の口は上のとおり関数を渡す)。`cirka fmt` はパイプラインの途中で止まる: 整形は構文解析まで、
`--to-v2` は名前解決と推敲まで (検査・lowering は行わない)。`cirka lint` も名前解決と推敲までで止まる。`cirkalang-lint` はフロントエンドだけに依存し
(`tests/workspace.rs` の `LINT_DEPS`)、使ってよいのは `cirka` と `cirkalang-lsp` だけ (`LINT_USERS`)。整形器を使ってよいのも
`cirka` と `cirkalang-lsp` だけ (`FMT_USERS`)。`cirkalang-lsp` はフロントエンド・整形器・Linter だけに依存し (`LSP_DEPS`)、使ってよいのは
`cirka` だけ。
CirkaLang のフロントエンド (検査器まで) と、それだけで作る道具 (`cirkalang-syntax`・`-resolve`・`-elab`・`-check`・`-fmt`・`-lint`・`-lsp`) は、
`cirka-codegen-llvm`・`cirka-driver`・`cirka-runtime` に、直接にも他のクレートを通しても依存しない (`tests/workspace.rs` の
`front_end_does_not_reach_the_back_end`。ワークスペースのクレートの依存を推移的にたどる。たどった先のクレートの dev-dependencies は数えない)。
コード生成器を直しても、フロントエンドを作り直さないためである (FEAT-0313)。

## 4. 主要データ構造の方針

- **アリーナ + インデックス**: AST/IR ノードは `Vec` に格納し `u32` ID で参照。
- **名前**: `Name { id: u32, text: Symbol }`。文字列はインターン化。
- **Span** はすべてのノードに付け、TT・Core・MIR にも保持する。
- **パスは純関数的に**: 各パスは入力 IR を受け取り新しい IR を返す。検証器 (TT Lint / Core Lint / MIR 検証器) をデバッグビルドでは各パス後に実行。
- **ダンプ**: `--dump=<段階>` で各段階を出力 (aCHC: `rn,tc`、CirkaLang: `ast,rn,tt,erased`、共通: `core,core-opt,mir,mir-opt,llvm`)。スナップショットテストに使う。
- **入れ子の深さとスタック**: パスはプログラムの式・パターン・型を再帰でたどるので、入れ子の深さだけスタックを使う。
  コンパイルは 512 MiB のスタック (遅延で確保) のスレッドで行い、そのスレッドが `cirka_diagnostics::stack::set_budget` で
  大きさを宣言する。フロントエンドの再帰は `stack::exhausted()` を見て、半分を使い切った位置で止まり、診断 (aCHC は E0003) を
  1 回報告する (スタックのあふれはプロセスを中止させ、診断を出せない)。Core 以降の段は検査しないが、フロントエンドが通した
  入れ子をフロントエンドの 2 倍の余裕でたどる (長いリストのリテラルは Core で初めて入れ子になる)。テストの実行器も同じ大きさを
  宣言する (BUG-0070)。ただし Core の最適化は 1 段あたりのスタックがフロントエンドの 2 倍を超える (デバッグビルドで 1 段
  16〜32 KiB) ので、2 倍の余裕の前提が成り立たない。そこで共通のドライバ (`pipeline::compile_core`) は、Core の後始末の後に
  各束縛の入れ子の深さを (再帰せずに) 測り、今のスレッドで最適化がたどれる段数 (`opt::levels_in_place`: 残りのスタック
  `stack::room()` の 2 倍を 1 段あたり 64 KiB (`opt::STACK_PER_LEVEL`) で割った数。512 MiB のスレッドで約 8,000 段) を超える
  束縛があれば、最適化とその後の段 (Core → MIR・Perceus・MIR の検証器・LLVM IR) を、深さから決めた大きさのスタック
  (深さ × 64 KiB × 2。インライン化で深くなる分と後の段の余裕。確保するのはアドレス空間だけ) のスレッドで動かし、そのスレッドも
  予算を宣言する。生成するコードは今のスレッドで最適化した場合と同じ。`cirka`・`achc`・テストの実行器はどれもこのドライバを
  通る。そのスタックが上限 (`Options::max_stack`、既定 8 GiB、約 65,000 段) を超えるか、スレッドを作れないときだけ、
  プログラム全体を最適化せずに `-O0` と同じ道 (`io::split_actions`) で続け、ドライバが警告 (コードなし。共通基盤には
  コードの範囲がない) で束縛の名前と深さを報告する (`opt::Stats::too_deep`、BUG-0069)。今のスレッドに収まるプログラムは
  前と同じ道を通る。1 回の最適化の中でインライン化が 2 倍を超えて深くする場合は扱っていない (BUG-0125)。

## 5. CLI

### aCHC

```
achc build [--release] [-o out] [Main.hs]   # achc.toml があればそれに従う
achc run Main.hs [-- args...]
achc run --interp[=fast|safe] Main.hs [-- args...]   # ビルドなしで VM・インタプリタで実行 (後述、FEAT-0309)
achc run --interp --watch Main.hs           # 保存するたびに検査と実行をやり直す
achc repl [--interp[=fast|safe]] [Mod.hs]   # 対話的な REPL (後述「REPL」)
achc check Main.hs                          # 型・所有権検査のみ
achc verify Main.hs                         # (後期 H6) 洗練型・契約の検証 (FEAT-0151, 0152)
```

フラグ: `-O0|-O1|-O2`、`--ownership=off|warn|strict` (`achc.toml` より優先)、`--cycles=warn|error|collect`、`--runtime=release|debug`、`--emit=llvm|obj|exe`、`--time-passes`。

```toml
# achc.toml (tsconfig に相当)
[package]
name = "hello"
main = "src/Main.hs"
source-dirs = ["src"]

[dependencies]
cirka-base = { path = "../lib/cirka-base" }

[compiler]
ownership = "warn"        # off | warn | strict : .hs に対する所有権関連の診断レベル (02 §1.3)
cycles = "warn"           # warn | error | collect
default-extensions = []
```

### CirkaLang

```
cirka build [--release] [-o out]            # cirka.toml に従う
cirka run [file.cirka] [-- args...]
cirka run --interp[=fast|safe] [file.cirka] [-- args...]   # ビルドなしの実行 (後述、FEAT-0309)
cirka check                                 # 型検査・所有権・全域性・証明 (コード生成しない。ソース内のテストも検査)
cirka test [--filter=s] [path]              # ソース内のテストをテストごとに別プロセスで実行 (12-cirkalang.md §11)
cirka test --interp[=fast|safe] [--filter=s] [path]   # 同じテストをビルドなしで、プロセスを作らずに実行
cirka run|test --interp --watch [path]      # ソースを保存するたびに検査と実行をやり直す (後述、FEAT-0309)
cirka repl [--interp[=fast|safe]] [file.cirka]       # 対話的な REPL (v2 の構文。後述「REPL」、FEAT-0309)
cirka lint [--fix] [--syntax=legacy|v2] FILES...    # Linter の警告 (cirkalang/lint.md。FILES はファイルかディレクトリ。--error-format=json では修正案つき、--fix で安全な修正を書く。警告だけなら終了コード 0)
cirka lsp [--stdio]                         # Language Server (cirkalang/lsp.md。stdin と stdout で LSP を話す。標準出力にはメッセージだけを書く)
cirka bindgen header.h -o foo.cirka         # C ヘッダから extern 宣言を生成 (--syntax=legacy|v2 で構文を選ぶ。既定はコンパイラの既定の構文 (v2)。v2 の出力は `cirka fmt` の形に整形する)
cirka --version                             # 例: CirkaLang v0.0.1
```

フラグ: `-O0|-O1|-O2`、`--runtime=release|debug`、`--contracts=off|check|verify`、`--emit=llvm|obj|exe`、
`--extern-items=used|all` (extern ブロックから展開した項目を使うものだけ検査するか、すべて検査するか。spec-v0.0.6.md §1.10)、
`--syntax=legacy|v2` (プログラム自身のモジュールの表層構文。既定は v2。ビルドするパッケージの `cirka.toml` の `syntax` より優先し、依存する
パッケージとライブラリには効かない。12-cirkalang.md §9.1、FEAT-0304、FEAT-0307)、
`--time-passes` (段階ごとの時間を標準エラーに表示する)。

両 CLI に共通: `--time-passes` は CLI の引数処理 (`cirka-driver`) が受け取り、フロントエンドと Core 以降の各段階の時間を表示する。
段階は、CirkaLang が `parse and resolve` (構文解析は名前解決が読み込みながら行うので分けない)・`elaborate`・`totality and refinements`
(その中で Z3 のプロセスを待った時間を `SMT solver (part of totality and refinements)` として別に出す。`cirka-smt` の `stats` はプロセス全体の
累計なので、並行するコンパイルの分も混ざる)・`lower to Core`、aCHC が `parse and rename`・`type inference`・`desugar to Core`、
両方に共通で `frontend (total)`・`Core cleanups`・`Core optimizations` (`-O0` では `IO actions`)・`Core to MIR`・`Perceus`・`MIR verifier`・
`LLVM IR` (`--interp` では作らない)・`LLVM and linking`。`--interp` の実行 (バイトコードへの変換を含む) は段階に含めない (実行の時間はプログラムによるので)。
`Core optimizations` の中は、パスごと (後に続く単純化を含む) に `Core opt: <パス>` として出す (`cirka_core::opt::optimize_reporting`)。
フロントエンドの Core 全体 (ライブラリを含む) の Core Lint はデバッグビルドだけで `Core lint (whole program)` として行い、どのビルドでも
`Core cleanups` の後に実行されるものだけを `Core lint (after cleanups)` で検査する (ADR-214。判断は `pipeline::frontend_lints` の 1 か所)。
同じ時間を、プロセスの中で受け取ることもできる: `pipeline::Options::timings` に `Timings` を入れると、各段階の (名前, 秒) をその順に記録する
(`--time-passes` と同じ `pipeline::timed`・`report_time` が書く)。`tests/bench.rs` の `edit_run` がこれで編集から実行までの時間を段階ごとに計る (FEAT-0309、10-testing.md §5)。
`--unwind` (`cirka-mir` にもある) は、`catch` のないプログラムにもアンワインドの様式のコードを作る (その費用の計測と試験のため。07-backend.md §2、FEAT-0040)。
`check` はコード生成しないので、`-O` を明示しなければ Core を最適化しない (Core から LLVM IR までは作り、検証器を通す。FEAT-0255)。
`--error-format=human|json` (FEAT-0306、ADR-161) は診断の形式を選ぶ。`json` では標準エラーに 1 行 1 レコードの JSON を書く:

```
{"type":"diagnostic","code":"E1101","severity":"error","message":"`nat` is not defined",
 "labels":[{"file":"Main.cirka","line":6,"col":15,"end_line":6,"end_col":18,"byte_start":188,"byte_end":191,
            "message":"not in scope","primary":true}],"notes":[],"help":["did you mean `Nat`?"],"suggestions":[]}
{"type":"timing","stage":"frontend (total)","seconds":0.015310}
{"type":"summary","errors":1,"warnings":0}
```

(1 つのレコードは 1 行。ここでは折り返した。) `severity` は `error`・`warning`・`note`・`ice` (内部エラー。パスが報告する
ものはエラーに数え、ほかの診断と同じく後に `summary` が続く。パニックのフックが書くものだけは `summary` が続かない)。`labels` の位置は人向けの表示の `-->` と同じ (行・列は 1 から、列は Unicode のスカラー値で数え、
タブも 1。終わりは含まない) で、ファイルのない範囲のラベルは省く。`suggestions` は正確な編集 (`file` から `byte_end` までの
範囲と `replacement`) だけで、同じ診断の編集を全部当てはめると 1 つの修正になる。ツール自身のエラー (使い方の誤り・書けない
ファイル) はラベルのない診断で、使い方は `help` に入る。`summary` は報告の最後に 1 回書き、`run`・`test` ではプログラム・テストを
動かす前に書く (その後の標準エラーはプログラムのもの。`run --interp` だけは実行の後に書く。下の「ビルドなしの実行」)。形式は引数を解析する前に読む (`--` より前の最後の正しい値) ので、
使い方の誤りとパニックもその形式になる。値が `human`・`json` でないときは人向けに報告する。`bindgen` では clang の
`FILE:LINE:COL` を持つエラーにその位置のラベルを付ける。読む側は知らない項目とレコードの種類を無視する (項目は加えるだけ)。

`run` は作った実行ファイルの終了コードで終わる。プログラムがシグナルで終わったときは、シェルと同じく 128 + シグナル番号で終わる
(aCHC の `exitWith (ExitFailure (-n))` など。`cirka-mir run` も同じで、MIR インタプリタの終了コードと一致する。05-runtime.md §7、BUG-0050)。
C のライブラリは `-l<名前>`・`-L<ディレクトリ>`・`-Wl,<引数>` (例: `-Wl,-rpath,<ディレクトリ>`) でリンクする。これらは順にリンカ (clang) へ渡る (FEAT-0047)。

#### ビルドなしの実行 (`--interp`、FEAT-0309、ADR-210〜212)

`run` と `test` は `--interp` で、リンクもプロセスの起動もせずに、ネイティブと同じ MIR を `cirka_mir::execute_with` (06-ir.md §2.7) で動かす。
`--interp` は `--interp=fast` (バイトコード VM) の略で、`--interp=safe` は参照インタプリタ (解放後の使用・二重解放・リークを検査する)。
引数の解析 (`cirka-driver` の `parse_args`) が受け取るので、`cirka` と `achc` の両方が持つ。次は何も作らない・ネイティブのためのものなので
使い方の誤り (終了コード 2) で、メッセージが理由を言う: `build`・`check`、`-o`・`--emit=llvm`、`-l`・`-L`・`-Wl,`・`--runtime=`・`--unwind`
(C のライブラリはソースの `extern` の宣言が名指すものだけを読み込む)。`-O` と `--error-format=` などは受け付ける。`--` より後はプログラムの引数なので、
`--interp` もプログラムのものになる。

- **流れ**: フロントエンドと `compile_core` (Core の整理・最適化・MIR・Perceus・検証器) は `run` と同じ。違うのは、そこから先で
  LLVM IR を作らず (`Options::skip_llvm`。`--dump=llvm` を頼めば作る)、`link` もしないこと。型と証明は MIR の前に消えているので、
  `--interp` が動かすのもそれらを消した後のコードである (AGENTS.md §1 の原則 5)。最適化の段階 (`-O`) は `run` と同じで、既定は `-O2`。
- **標準入出力**: `run` は `Io::Streamed` に本物の stdin・stdout・stderr と、それぞれが端末かどうかを渡す。出力はネイティブのランタイムが書き出す
  時点で書き出され (06-ir.md §2.7)、端末なら行、そうでなければブロックのバッファで始まる。燃料は無制限。診断の報告の終わり
  (`--error-format=json` の `summary`) は実行の後に書く: ツールの誤りの記録 (ネイティブのビルドが要るなど) が `summary` の前に来て、数に入るため。
  `summary` はプログラム自身の標準エラーの後に来る (ネイティブの `run` は前に書く)。
- **プログラムの名前**: 捕まえなかった誤りは `<名前>: <メッセージ>` で標準エラーに書かれ、`getProgName` も同じ名前を返す。名前は `run` が作る実行ファイルの
  ファイル名 (入力のファイル名から拡張子を除いたもの。パッケージではそのディレクトリの名前) で、`execute_with` に渡す。
- **終了コード**: プログラムの終了コード。シグナルで終わるプログラムは 128 + シグナル番号 (`program_status` と同じ規則で、VM が
  `RunResult::exit_code` に入れる)。`RunError` (型のある誤り) の種類ごとに、ネイティブがその場合に終わる状態に合わせる:
  - `StackOverflow` (再帰が深すぎる。実行のスレッドのスタックのうち、64 MiB か 4 分の 1 の小さい方を残して止める): それまでの出力を書き出し、標準エラーに
    `stack overflow` を書いて終了コード 2 (ネイティブの `on_segv`)。スタックの大きさは `CIRKA_STACK_SIZE` (ネイティブと同じ読み方: 数と `k`・`m`・`g`、
    1M 以上) で、既定は 1 GiB (ネイティブの 512M の 2 倍。機械のフレームの方が大きいため)。
  - `Fault` (機械が見つけたプログラムのメモリの誤り: 解放後の使用・二重解放・C へのヌルポインタ): 標準エラーに `cirka debug runtime: <内容>` を書いて終了コード 3
    (デバッグのランタイムの `io::fatal(msg, 3)`)。ネイティブが見つけない誤り (C へのヌルポインタはネイティブでは 139 の SIGSEGV) も同じに報告する。
    VM は解放した枠を再利用するので、解放後の使用を必ずは検出できない (06-ir.md §2.6)。検査は `safe` で行う。
  - `Unsupported` (インタプリタの経路で動かせないもの: スレッド・イベントループ・`Std.Net`・C のコールバックなど、06-ir.md §2.7): ネイティブの
    ビルドを案内する診断 (`` `名前` cannot be called without a native build: …; build the program natively ``) を出して終了コード 1。
  - `Library` (`extern` の `link` が名指すライブラリを読み込めない。環境の誤り): ライブラリの名前を含む診断を出して終了コード 1 (リンクの失敗と同じ)。
    ライブラリは動的ローダの既定の探索 (`LD_LIBRARY_PATH` など) だけで探す。`-L` は `--interp` では使えない。
  - `OutOfMemory` (C の文字列の `malloc` が失敗した): 標準エラーに `out of memory` を書いて終了コード 251 (ネイティブの `cirka_cstring_new` の `io::fatal(b"out of memory", 251)`。`malloc` がヌルを返したときも同じ)。
  - `Thread` (`CIRKA_STACK_SIZE` が大きすぎるなどで、実行のスレッドを作れない): `cannot create the thread of the run (…)` の診断を出して終了コード 2
    (ネイティブの `cannot create the main thread`)。パニックしない。
  - `Internal` (機械そのものの失敗: 不正な MIR・ホストのパニック・`main` がない): `internal compiler error: …` の診断 (コンパイラ自身の内部の誤りと同じ前置き) を出して終了コード 101。
- **リークの報告**: `safe` は常に、`fast` は `CIRKA_LEAK_CHECK=1` のときだけ、標準エラーに `cirka: N objects leaked` を 1 行出す。終了コードは変えない。
  ネイティブは、デバッグのランタイム (`--runtime=debug`。`test` の既定) が `CIRKA_LEAK_CHECK=1` のときだけ報告し (`run` の既定の release のランタイムは何も報告しない)、
  漏れたオブジェクトごとの行 (20 まで) と `cirka: N objects leaked` を出し、`exit`・`panic` で止まった場所のオブジェクトも報告する。
  `--interp` はこの試験の判定 (`cirka test` と `tests/cirkalang.rs`) と同じに絞る: 件数の 1 行だけで、終了コードが 0 のとき、または終わりが順当
  (`main` が返った、または捕まえなかった例外が巻き戻った) のときだけ報告する。`panic`・`exit` で止まった場所のオブジェクトはリークに数えない (05-runtime.md §6.1)。
- **`test --interp`**: `run_tests` と同じ報告 (`running N tests`・`test <module> "<name>" ... ok|FAILED`・`failures:`・`test result: …`)
  と終了コード (全部通れば 0、失敗があれば 1)。違うのは、テスト用のモジュールを `execute_with` で `--list` と各テストの番号 (`N`) の引数で
  動かし (プロセスを作らない)、入力は空で出力をためること。`--filter=` は同じ (名前に含まれるテスト)。テストはどちらのモードでも
  リークの検査つきで、リークがあれば `cirka: N objects leaked` が失敗の詳細に入る。スタックの溢れとメモリの誤りは、ネイティブの
  テストの実行ファイルがその状態で終わったときと同じ詳細 (出力・`stack overflow` または `cirka debug runtime: …`・`exit code 2|3`) になる。
- **スタックの大きさを読むのは `execute_with` だけ**: `--interp` が使う `execute_with` は `CIRKA_STACK_SIZE` を読むが、試験が同じプロセスの中で使う `execute` (`interp::run`・`vm::run`)
  は読まず、既定の 1 GiB で動かす (開発者の `.env` で試験の結果が変わらないように)。
- **ネイティブとの残る違い**:
  1. リークの報告は上のとおり (オブジェクトごとの行がなく、`panic`・`exit` の後は出さない。release のランタイムの `run` は報告しないが、`--interp=safe` は報告する)。
  2. シグナルで終わるテストは、ネイティブでは `terminated by a signal` だが、`--interp` では `exit code 128+N` (終了コードとシグナルを区別しない)。
  3. 再帰の深さ: インタプリタと VM のフレームはネイティブより大きいので、溢れる深さはネイティブより浅い (同じ `CIRKA_STACK_SIZE` でも)。
     既定の大きさがネイティブの 2 倍なのはこのため。溢れる深さはモード (`fast`・`safe`) と、コンパイラのビルド (debug・release) でも違う。
  4. `cirka debug runtime:` の後の文言は、機械の誤りの文 (`use after free of object #N`・`double free of object #N`・ヌルポインタの文) で、ネイティブのデバッグの
     ランタイムの文 (`object was already freed (use after free / double drop)` など) とは違う。ネイティブが見つけない誤り (C へのヌルポインタは SIGSEGV の 139) も
     終了コード 3 になる。VM は解放後の使用を必ずは検出しない。
  5. 作業ディレクトリはインタプリタの中だけで変わる・子プロセスの出力は集めて渡すなど、OS 層の違いは 06-ir.md §2.7 のとおり。
  6. 動かせないもの (上の `Unsupported`)。ライブラリは動的ローダの既定の探索だけで探す (`-L`・`-Wl,-rpath` は使えない)。
  7. 診断の報告の終わり (`--error-format=json` の `summary`) は、プログラム自身の標準エラーの後に来る。
  8. 速さ (ネイティブより遅い。P2A-I2 とキャッシュは別)。

- **最適化の段階** (ADR-215): `--interp` (と REPL・`--watch`) の既定は、ネイティブと同じく Core の最適化をすべて行う段階。`-O0` を付けると最適化を省き、
  編集から実行までは短くなるが (計測: cirka-std 157.6 → 105.4 ms、achc-base 474.8 → 313.0 ms)、VM での実行は 6.5〜94 倍遅くなる
  (`vm_speed` のプログラム。n-body は 384 ms → 36 s)。`-O1` は Core では `-O2` と同じなので、`--interp` では同じ。

#### ファイルの監視 (`--watch`、FEAT-0309、ADR-219)

`run --interp --watch` と `test --interp --watch` は、実行が終わると、ソースのファイルの更新時刻と長さを標準ライブラリだけで約 200 ms ごとに読み
(`cirka-driver` の `watch.rs`。OS の通知の API は使わない)、変わったら、1 回の読み取りの間変わらなくなるのを待ってから、検査と実行をやり直す。

- **見るファイル**: フロントエンドが読んだファイル (`SourceMap` のファイルのうちディスクにあるもの。ライブラリも含む)、入力のファイル、パッケージなら
  そのディレクトリの `cirka.toml`・`achc.toml`。入力のファイルと前の実行で読んだファイルの時刻は、フロントエンドが読む前に記録する (読んだ後に保存した変更は
  次の読み取りで見つかる)。その実行で初めて読んだファイルの時刻は、フロントエンドが終わったとき (プログラムが動く前) に記録するので、出力を見てから保存した変更を逃さない。
  見つからなかったモジュールのファイルは、まだ読んでいないので、作っても再実行にならない (ほかのファイルを保存すれば再実行になる)。
- **実行の間**: 標準エラーに `--- <tool>: a source file changed, running again ---` を 1 行書く (`--error-format=json` では `{"type":"watch","event":"rerun"}`)。
  実行ごとに 1 つの報告で、JSON では実行ごとに `summary` が来る。誤り (診断・失敗したテスト・プログラムの終了コード) では止まらない。
- **使える組み合わせ**: `--interp` を付けた `run` と `test` だけ。`build`・`check` や `--interp` のない `run`・`test` では使い方の誤り (終了コード 2)。
- **止める**: 普段は Ctrl-C まで続く。`CIRKA_WATCH_RUNS=N` (`.env.sample`。空か 0 なら止めない) なら N 回目の実行の後に、その実行の終了コードで終わる。
  試験 (`crates/cirka/tests/watch_cli.rs`・`crates/achc/tests/watch_cli.rs`) はこれで自分で終わり、待ちはすべて 60 秒で打ち切る。

#### REPL (`cirka repl`・`achc repl`、FEAT-0309、ADR-217・218)

`<tool> repl [--interp[=fast|safe]] [-O0|-O1|-O2|-O3|--release] [--time-passes] [--error-format=…] [--NAME=VALUE] [FILE]` は標準入力から入力を読み、定義を足し、式を評価する。
`build` やネイティブの実行のオプション (`--runtime=`・`--build-dir=`・`--dump=`・`--emit=`・`--filter=`・`-o`・`-l`・`--unwind` など) は使い方の誤り (終了コード 2)。
知らない `--NAME=VALUE` は `run` と同じくフロントエンドが誤りにする (セッションの開始で終了コード 1)。
`FILE` を渡すと最初に `:load` する。プログラムは `--interp` と同じく MIR を VM (既定) かインタプリタで動かし、LLVM IR は作らない。検査が書くファイルは
一時ディレクトリ (`<tool>-repl-<pid>`) に置き、終わりに消す。共通のループ・コマンド・セッションは `cirka-driver` の `repl.rs`、言語ごとの部分は
`Language` (`crates/cirka/src/repl.rs`・`crates/achc/src/repl.rs`) にある (共通基盤はフロントエンドに依存しない。AGENTS.md の原則 6)。

- **セッション**: 入力をテキストのまま持つ: `:load` したファイル (読んだときのテキスト)、import、定義。入力のたびに、それらから 1 つのモジュールを生成して
  全体をコンパイルする: 言語のヘッダ (CirkaLang は `module ReplSession;`、aCHC は `module Main where`) と読んだファイルの import、import、定義、
  生成した `main`。差分のコンパイルはしないので、古い結果が残ることはない (下の「プロセスの中のコンパイルのキャッシュ」は、入力のたびにモジュールが変わって
  当たらないので使わない。速さはモジュールごとの検査 (FEAT-0312) で補う)。フロントエンドを呼ぶのは
  `Session::compile` の 1 か所だけ。
- **入力の種類**: 言語が最初の語で分ける。CirkaLang: `fn`・`data`・`trait`・`effect`・`impl`・`extern`・`test "…"` など (前に `private`・`total` など) は定義、
  `import` は import、`let x = e` (`let x : T = e`) は値、ほかは式。aCHC: `data`・`newtype`・`type`・`class`・`instance` などと、最上位に `=` のある入力、
  `::` の前が名前の並び (`f, g :: T`・`(<+>) :: T`) だけの入力は宣言、`let x = e` (`in` のないもの) は束縛 `x = e`、ほかは式。
  `read "5" :: Int` のように `::` の前が式の入力は式 (名前 1 つだけの `x :: Int` は型の宣言とみなす)。aCHC の宣言の名前は、中置の定義
  (`x <+> y = …`、``a `op` b = …``) では演算子、パターンの束縛では中の変数。
- **定義**: 定義を足したモジュールがフロントエンドの検査を通れば足し、誤りがあれば足さずに誤りを示す (セッションは元のまま)。
  定義・import・`:load`・`:reload` は、ソースの `test` も検査する (`check` と同じ。実行する式は検査しない)。壊れた `test "…" { … }` は足さずに誤りを示すので、
  足したものは後の `:check`・`:verify` を壊さない。
  1 つの入力が定義する名前は全部数える (`:{ … :}` の中の最上位の宣言、`mutual { … }` の中の宣言、aCHC の `f, g :: T`・`data` と `class` など。aCHC は型・クラスの名前に加えて、`data`・`newtype` のコンストラクタとフィールド、`class` のメソッド、GADT 形式のコンストラクタも数え、`hiding` に並べる。
  演算子のコンストラクタ (`a :+: b`) は `hiding` に書けないので数えない)。
  新しい定義は、同じ名前を 1 つでも定義する入力を、その入力ごと置き換える。置き換えられた入力がほかの名前も定義していたら、
  `note: `a`, `b` (line 2) is replaced: the same input defined `b`, which is removed too` と知らせる (その名前も消える)。名前のない宣言 (`impl`・`instance` など) は名前で置き換えられないが、置き換えられる入力の中にあれば、入力ごと一緒に消える (`note` には名前のあるものだけを並べる)。
  置き換えたとき、新しい定義のもとで検査を通らなくなった定義 (誤りの主な位置がその定義の中にあるもの) は取り除き、
  `note: `g` (line 2) is removed: it does not check with the new definition` と知らせる (取り除いた後にもう一度検査する)。
  `it` と `main` は生成するモジュールの名前なので、定義できない (`cirka: `it` cannot be defined in the repl`。どちらの言語も同じ。aCHC は型のフィールドやメソッドの名前でも同じ)。
  生成する `main` が使うライブラリの関数 (`print`・`pure`・`return`・`seq`・`fmap`・`const`) は、セッションの同名の定義に取られないよう、修飾した名前で呼ぶ
  (CirkaLang は `Prelude.print`・`Prelude.pure`、aCHC は `import qualified Cirka.Base as ReplPrelude` の `ReplPrelude.print` など。`Prelude` 自身を修飾して import すると暗黙の Prelude が無効になるので、定義の場所の `Cirka.Base` を使う)。
  セッションが定義した名前は、`:load` したモジュールや Prelude の同じ名前を隠す (CirkaLang は名前の解決が自分のモジュールを先に見る。aCHC は生成したヘッダが
  `import Prelude hiding (…)` と、`:load` したモジュール自身の名前での `import <モジュール名> hiding (…)` に、定義した名前を並べる。輸出していない名前を hiding に書いてもよい)。CirkaLang の `let x = e` は、
  `e` の型 (書いてなければ推論した型) で `fn x() -> T { e }` にする (最初に使うときに 1 回だけ評価する値)。推論した型の文字列がソースとして読めないとき
  (自由な型変数や未解決のメタ変数が残るとき) は、生成したコードの誤りではなく、入力への誤り「the inferred type … cannot be written as a type」と、型を書く助言を出す。
- **式**: まず式を探り (probe) の変数に束縛した `main` (CirkaLang は `let it = (e);`、aCHC は最上位の `it = (e)`) を型まで検査し、推論した型を得る。
  型が `IO …` なら実行して結果を捨てる。そうでなければ `print (e)` で表示する。`print` が検査を通らない (`Show` がない) ときは、探りの変数を強制する
  モジュールを実行して、終わったら `<value> : T` を表示する。強制は、aCHC は ``ReplPrelude.seq it (ReplPrelude.return ())`` (head normal form まで)、CirkaLang は最適化なし (`-O0`) で動かす
  (不要な束縛として消されないため)。式が失敗する・終わらないときは、`<value> : T` を表示せずにそのとおりになる。プログラムの入力は空 (REPL の標準入力を読まない)、出力は本物の stdout・stderr。
- **コマンド** (1 行): `:type e` (`:t`。推論した型を `e : T`、aCHC は `e :: T`)、`:check` (`check` と同じ: ソースのテストも検査し、最適化しない。誤りがなければ `ok`)、
  `:verify` (`--contracts=verify` を足した `:check`。Z3 がなければ `cirka check` と同じ診断。aCHC にはまだない)、`:load FILE` (`:l`。ファイルを基にし、import と定義を捨てる。
  検査を通らなければ元のまま)、`:reload` (`:r`。基のファイルを読み直し、定義は残す。通らなければ前のテキストのまま)、`:stats` (最後の評価の確保数・解放数・
  同時に生きていた最大数・リーク・ステップ数)、`:help`、`:quit` (`:q`)。知らないコマンドは誤りを示して続ける。
  `:load`・`:reload` は、ファイルの `test` の検査が通らないときも (定義と同じく、ソースの `test` も検査する) 誤りを示し、そのファイルを基にしない。
- **入力の終わり**: 行の終わりで終わる。ただし、文字列・文字・コメントの外で `(`・`[`・`{` が閉じていないとき、またはコメントを除いた最後の文字が `=` のときは
  次の行に続く。続いている入力は空行で終わる (閉じ忘れから抜けるため)。`:{` と `:}` の間の行は 1 つの入力。コマンドと空行は 1 行で終わる (空行は何もしない)。
- **診断**: いつもどおり `cirka-diagnostics` で標準エラーに書く (`--error-format=json` も同じ)。各入力はソースマップの中の自分のファイル `<repl>` で、
  標準入力の行の位置に置く (前を空行で埋める) ので、位置は `<repl>:3:5` (3 行目の 5 列目) になる。生成したモジュールの位置は入力に戻す。
  生成したコードだけを指す警告は出さない。警告は今の入力のものだけを出す (`:load`・`:reload`・`:check`・`:verify` ではすべて)。
- **プロンプト**: 標準入力が端末のときだけ、標準出力にバナーとプロンプト (`> `、続きは `| `) を書く。パイプでは書かないので、試験の出力は決まる。行の編集と履歴はない。
- **終了コード**: `:quit` と入力の終わりで 0。オプションの誤りは 2、オプションやライブラリが検査を通らないときは 1。入力がコンパイラの内部の誤り (パニック) を起こしたときは、
  パニックフックが ICE を報告し、プロセスが終わる (ワークスペースは `panic = "abort"` でビルドするので、巻き戻して続けることはない。セッションは失われる)。
- **構文**: CirkaLang の REPL は v2 だけを読む。`:load` したファイルは自分の構文のまま読む (`--syntax=` がなければ、v2 で読めず legacy で読めるファイルは legacy)。
  そのディレクトリのほかのモジュールも同じ構文で読む。
- **制限**: CirkaLang の REPL のモジュール名は `ReplSession` なので、その名前のモジュールは `:load` できない。セッションの `main` は生成するので、`fn main` の定義は
  重複の誤りになる。aCHC はヘッダのないファイルを `:load` できない (`module NAME where` が要る)。`module Main` のファイルは `ReplBase` という名前で読む
  (ヘッダの名前だけを書き換える)。輸出の並びがあれば、REPL から見えるのもその名前だけ。aCHC の式は 1 行で書く (`:{ :}` の中でも、2 行目からは字下げする)。
  `it` と `main` は定義できない (上の「定義」)。1 行に宣言を続けて書いたときの 2 つ目以降 (`fn a() … fn b() …`) の名前は数えない (行の頭の宣言だけを数える)。

#### プロセスの中のコンパイルのキャッシュ (`cirka_driver::cache`、FEAT-0309、ADR-213)

同じプロセスで同じプログラムを何度もコンパイルするものは、`FrontendCache` を自分で作って持ち、それを通してコンパイルする。今使うのは
`tests/bench.rs` の `edit_run` だけ。REPL と `--watch` は、入力や編集のたびにプログラムが変わり、まるごとの結果では当たらないので、まだ使わない
(モジュールごとの検査 (FEAT-0312) の後に使う)。1 回だけの `run --interp` は持たない (いつも冷えた状態から始める)。

- **使い方**: `FrontendCache::new(spec)` (`spec` はフロントエンドが渡す `FrontendSpec`: `cirka::cache_spec()`・`achc::cache_spec()`)、
  `cache.compile(&mut sm, file, &opts)` が `Option<Result<Compiled, Vec<Diagnostic>>>` を返す (`None` はフロントエンドが扱わないファイル)。
  `Compiled` は警告と `pipeline::Output` (検証済みの MIR。`skip_llvm` でなければ LLVM IR も)。`sm` は当たりでも外れでも、そのコンパイルのソースの表
  (結果の警告と誤りが指すもの) に置き換わる。呼び出し側が入れていたものは捨てるので、1 つの表を持ち続ける REPL・`--watch` でも表は育たず、
  古いソースが次のコンパイルの入力になることもない。中身はフロントエンドと `compile_core` を CLI と同じ順で動かしたもの。
  ほかに `stats()` (`hits`・`misses`・`uncached`)・`len()`・`clear()`。
- **何を持つか**: 成功したコンパイルの結果をまるごと (ソースの表・警告・MIR)。鍵ごとに最後の 1 つで、全部で 8 つまで (最も前に使ったものから捨てる)。
- **鍵**: 作業ディレクトリ、主ファイルのパス、結果を変えるオプション (`tests`・`opt_level`・フロントエンドのフラグ (`--syntax=`・`--contracts=`・
  `--ownership=` など)・`runtime`・`unwind`・`skip_llvm`・`build_dir`)、検証器の環境変数 (`CIRKA_Z3`・`CIRKA_VERIFY_TIMEOUT`・`CIRKA_VERIFY_RLIMIT`)、
  検証器が動かすソルバー (`CIRKA_Z3` か、`PATH` で最初に見つかる実行できる `z3` のパス・大きさ・更新時刻・モード・inode)。鍵は `Options` をすべて名指しで分解して作るので、
  新しいフィールドは鍵に入れるか外すかを決めるまでコンパイルできない (外しているのは `link_args`・`time_passes`・`timings`・`error_format`。
  `--dump=` があるときは持たない)。
- **無効になる条件**: 前のコンパイルが読んだソースのファイルのどれかの中身が違う、またはモジュールを探すディレクトリ (`FrontendSpec::roots`:
  主ファイルのディレクトリとライブラリ) の下のモジュールのファイルの一覧か、そのどれかの大きさ・更新時刻・モード・inode が違う。
  一覧に入るのは、名前がモジュール名の形 (大文字で始まる識別子) のディレクトリだけを下りて見つけた、`<モジュール名>.<拡張子>` (`module_exts`) のファイル。
  `_build`・`target`・`node_modules`・隠しディレクトリには下りず、エディタのロックファイル (`.#Main.cirka`) も入らない。新しいファイルはライブラリの
  モジュールを隠しうる。大きさなどを比べるのは、ローダが読めなかったファイル (文字コード・権限・切れたリンク。ローダは次のルートのモジュールを使う)
  が読めるようになったことを見るため。一覧を読めないディレクトリ (読む権限がない) は、ディレクトリ自身の大きさ・更新時刻・モード・inode を比べる
  (項目を足すか消すと更新時刻が変わる)。ないルートは、ないこととして記録する (作られれば違いになる)。どれかが違えば、全部をコンパイルし直す。
- **持たないもの**: パッケージ (ディレクトリと `cirka.toml`・`achc.toml`)、`--dump=` があるとき、失敗したコンパイル (その鍵の古い結果も捨てる)、
  主ファイルかルートのパスが UTF-8 でないとき、読んだソースが記録した名前 (`Path::display`) で開けないとき (その間に消えたなど)、
  ルートの下を歩くときに読むディレクトリの項目 (モジュールのファイルでないものも数える) が 20,000 を超えるとき。
- **見逃すもの**: 読めなかったモジュールのファイルが、大きさ・更新時刻・モード・inode を変えずに読めるようになったとき (親のディレクトリの権限を変えた
  ときなど)。ソルバーが、同じパスで大きさと更新時刻と inode を変えずに置き換わったとき。
- **どこにあるか**: `cirka-driver` (共通基盤)。フロントエンドについては `FrontendSpec` (コールバック・拡張子・ルート) だけを知る (AGENTS.md §1 の原則 6)。
- **限界**: 両方のフロントエンドはプログラム全体を一度に検査するので (推敲・型推論が段階ごとに全モジュールを通る)、編集したのが主ファイルだけでも、
  変わっていないモジュールの結果は使えない。それにはモジュールを 1 つずつ検査するフロントエンドが要る (ADR-213、FEAT-0312)。

```toml
# cirka.toml
[package]
name = "hello"
version = "0.1.0"
edition = "0.1.0"          # 対象とする CirkaLang の版 (完全一致。版間の非互換を検出するため)
syntax = "v2"              # 省略可: legacy | v2。このパッケージのソースの構文 (既定 v2。v0.0.7 の構文のソースは "legacy"。12-cirkalang.md §9.1)

[dependencies]
util = { path = "../util" }  # パス依存。モジュールは名前空間 `Util` の下 (spec-v0.0.2.md §4)

[verify]
smt = true                 # 部分集合型の証明義務を SMT で解く (false なら手動証明のみ)
contracts = "verify"       # off | check | verify
```

外部ツールのパス (`clang`、`z3` 等) は設定ファイルではなく環境変数 (`.env`) から読む。

## 6. 中間生成物

`_build/<入力ファイル名>/` (`--build-dir=` で変更可) 以下に `.ll`、`.o`、ダンプ (`<名前>.core` / `.opt.core` / `.mir` / `.opt.mir` / `.ll`)、`run` 用の実行ファイルを出力する。SMT のキャッシュは `_build/verify/`。
共通部分 (Core Lint 以降・CLI の引数処理) は `cirka-driver` の `pipeline` / `cli` にあり、両 CLI はフロントエンド (ソース → Core) だけを差し替える。`.core` ファイルはどちらの CLI でも直接入力できる (FEAT-0032)。
全体プログラムコンパイルのため、モジュール単位のキャッシュ (型検査結果) は性能が問題になってから追加する。

## 7. 版の表示

- `cirka --version` は `CirkaLang v<版>` を表示する。版はワークスペースの `cirkalang-*` クレートと `cirka` の `version` に一致させ、
  リリースチケットで更新する。開発中は `v0.0.N-dev`。
- `achc --version` は `aCHC <コミットハッシュ>` を表示する (aCHC には版を付けない: ADR-024)。
