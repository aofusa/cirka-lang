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
| `cirka-mir` | lib | MIR・テキスト形式・Core→MIR・Perceus・検証器・インタプリタ | core |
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
| `cirkalang-resolve` | lib | モジュール・名前解決 | cirkalang-syntax |
| `cirkalang-elab` | lib | TT の定義・正規化・双方向型検査・単一化・TT Lint・関数の値の強制子 (`elab/coerce.rs`)・型を実行時に使う所 (適用・`let`・`case`) の検査 (`elab/runtime_types.rs`) | cirkalang-resolve |
| `cirkalang-check` | lib | 全域性・終了性・部分集合型の証明義務 (SMT) | cirkalang-elab, smt |
| `cirkalang-lower` | lib | 消去と TT → 共通 Core | cirkalang-elab, core |
| `cirkalang-fmt` | lib | v2 の構文の正規の整形と legacy → v2 の変換 (`cirka fmt`・`cirka fmt --to-v2`、FEAT-0306、ADR-165〜167)。コメントなどの表層は `cirkalang-syntax` の `parse_with_surface` から受け取る。変換は legacy のモジュールを名前解決し (自動で束縛された型変数)、推敲して種を知る | cirkalang-syntax, cirkalang-resolve, cirkalang-elab |
| `cirka` | bin | CLI (`cirka.toml`。`cirka fmt`・`cirka bindgen` を含む) | 上記 + driver、cirkalang-fmt |

**構文のモードとライブラリ** (FEAT-0307、ADR-169): 構文は `cirkalang-syntax` の `Syntax` (`Legacy`・`V2`) で、モジュールごとに 1 つ。既定は
`Syntax::DEFAULT` (v2) の 1 か所で決め、`cirka`・`cirka fmt`・`cirka bindgen` の既定、`cirkalang-resolve` の `Options` の既定が使う。
ライブラリ (`lib/cirkalang/`) はプログラムの構文によらず `cirkalang-resolve` の `LIBRARY_SYNTAX` (v2) で読むので、legacy のプログラムも v2 の
ライブラリを import する。2 つの構文は同じ AST を作り、推敲以降の段は構文を知らない (診断の文言と型の表記だけが、指すファイルの構文に従う。
ADR-162・178)。そのため、ライブラリを v2 にしても Core・MIR・LLVM IR は変わらない (bench と run テストの `-O2` の LLVM IR で確かめた)。

**依存方向の規則**: 共通基盤のクレートはフロントエンド (`achc-*` / `cirkalang-*`) に依存しない。
aCHC と CirkaLang のフロントエンドは互いに依存しない (整形器の口は上のとおり関数を渡す)。`cirka fmt` はパイプラインの途中で止まる: 整形は構文解析まで、
`--to-v2` は名前解決と推敲まで (検査・lowering は行わない)。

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
cirka check                                 # 型検査・所有権・全域性・証明 (コード生成しない。ソース内のテストも検査)
cirka test [--filter=s] [path]              # ソース内のテストをテストごとに別プロセスで実行 (12-cirkalang.md §11)
cirka bindgen header.h -o foo.cirka         # C ヘッダから extern 宣言を生成 (--syntax=legacy|v2 で構文を選ぶ。既定はコンパイラの既定の構文 (v2)。v2 の出力は `cirka fmt` の形に整形する)
cirka --version                             # 例: CirkaLang v0.0.1
```

フラグ: `-O0|-O1|-O2`、`--runtime=release|debug`、`--contracts=off|check|verify`、`--emit=llvm|obj|exe`、
`--extern-items=used|all` (extern ブロックから展開した項目を使うものだけ検査するか、すべて検査するか。spec-v0.0.6.md §1.10)、
`--syntax=legacy|v2` (プログラム自身のモジュールの表層構文。既定は v2。ビルドするパッケージの `cirka.toml` の `syntax` より優先し、依存する
パッケージとライブラリには効かない。12-cirkalang.md §9.1、FEAT-0304、FEAT-0307)、
`--time-passes` (段階ごとの時間を標準エラーに表示する)。

両 CLI に共通: `--time-passes` は CLI の引数処理 (`cirka-driver`) が受け取り、フロントエンドと Core 以降の各段階の時間を表示する。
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
動かす前に書く (その後の標準エラーはプログラムのもの)。形式は引数を解析する前に読む (`--` より前の最後の正しい値) ので、
使い方の誤りとパニックもその形式になる。値が `human`・`json` でないときは人向けに報告する。`bindgen` では clang の
`FILE:LINE:COL` を持つエラーにその位置のラベルを付ける。読む側は知らない項目とレコードの種類を無視する (項目は加えるだけ)。

`run` は作った実行ファイルの終了コードで終わる。プログラムがシグナルで終わったときは、シェルと同じく 128 + シグナル番号で終わる
(aCHC の `exitWith (ExitFailure (-n))` など。`cirka-mir run` も同じで、MIR インタプリタの終了コードと一致する。05-runtime.md §7、BUG-0050)。
C のライブラリは `-l<名前>`・`-L<ディレクトリ>`・`-Wl,<引数>` (例: `-Wl,-rpath,<ディレクトリ>`) でリンクする。これらは順にリンカ (clang) へ渡る (FEAT-0047)。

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
