# FEAT-0308: 利用者向けのドキュメント (`docs/guide/`)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2 第二段階 (CirkaLang v0.1.0 以降)
- 優先度: P1
- 依存: FEAT-0307, FEAT-0309
- 設計: [00-overview.md](../../design/00-overview.md), [12-cirkalang.md](../../design/12-cirkalang.md), [10-testing.md](../../design/10-testing.md)

## 概要

設計書 (`docs/design/`) とは別に、初めて CirkaLang と aCHC に触れる利用者と AI エージェントが順に学べる、利用者向けのドキュメントを
`docs/guide/` に作る。構成は Rust のドキュメント (doc.rust-lang.org の The Book・Rust by Example) にならうが、mdBook などの静的な
サイトの生成ツールは使わず、`README.md` から相対リンクでたどる素の Markdown だけで書く (Cargo の依存も増やさない)。
インタプリタと REPL の節は FEAT-0309 を反映する。

追加の要求 (Antigravity、2026-12-20) による。実装は Phase 1-4 (FEAT-0307) のレビューと main へのマージの後の Phase 2A で行う。

## 作業内容

- [x] 次の構成でドキュメントを書く

```text
docs/guide/
├── README.md                          # 入口と目次 (The Book・by Example・aCHC・移行・CLI・チートシートへの相対リンク)
├── 01-overview.md                     # 概要と言語の特徴 (GC なし・所有権と Perceus・QTT の依存型・実行時の費用のない証明・
│                                      #   LLVM による速さ・aCHC と CirkaLang の 2 つの試作)
├── 02-quickstart.md                   # すぐに始める (Docker の環境・Hello World・cirka run / --interp / repl / check / test / fmt・
│                                      #   achc run・cirka.toml)
├── book/                              # The CirkaLang Book に当たるもの
│   ├── 01-basics.md                   # 基本の構文 (fn・型・match・do・モジュール・エラーの扱い)
│   ├── 02-data-and-traits.md          # 代数的データ型 (data)・暗黙の引数 ([implicit ...])・トレイト (trait / impl)
│   ├── 03-ownership-and-borrowing.md  # Rust と比べて学ぶ所有権と借用 (LType・Unique・erased / lin / many・borrow / borrowIO・
│   │                                  #   リージョン・Perceus・Drop / Release)
│   ├── 04-dependent-types-and-proofs.md # 依存型と証明 (QTT の消去・Vect・total / decreasing・refined・requires / ensures /
│   │                                  #   invariant・=== / rewrite / Refl・Z3 による検証・実行時の費用がないこと)
│   ├── 05-effects-caps-sessions.md    # 能力 (Cap k)・効果 (effect / Eff es a / ハンドラ)・セッション型 (Std.Session)
│   ├── 06-ffi-and-interop.md          # C FFI (extern "C"・cirka bindgen・両方向の FFI)
│   └── 07-testing-and-debugging.md    # ソースの中の test / tests・CIRKA_LEAK_CHECK=1・--error-format=json・インタプリタと
│                                      #   REPL でのデバッグ
├── syntax/
│   ├── legacy-vs-v2.md                # legacy (v0.0.x) と v2 (v0.1.0) の対比・cirka fmt --to-v2 による移行
│   └── ai-cheatsheet.md               # AI と利用者向けの 1 ページの早見表 (構文・所有権・証明)
├── achc/
│   └── 01-hs-and-chs.md               # aCHC の案内 (.hs を GC なしで実行する・.chs の所有権・線形型・借用の拡張・
│                                      #   TypeScript と JavaScript の関係・GHC との違い)
└── examples/                          # CirkaLang by Example に当たるもの (写してすぐに実行できる例)
    ├── 01-hello-and-cli.md
    ├── 02-borrowing-and-unique.md
    ├── 03-verified-contracts.md
    └── 04-effects-and-sessions.md
```

- [x] `docs/guide/` の実行できるコードのブロック (v2・legacy・`.chs`) を取り出して検証する doctest を作り、CI に入れる
  (`cirka check`・`cirka run --interp`・`achc check`) (P2A-D2 で作り、P2A-D3 で `--interp` に切り替えた。CI: D2 は統合の run 51629908939 でガイド 92 ブロック成功、
  D3 は run 51644876216・51647636508 で 97 ブロック成功)

## 受け入れ条件

- [x] mdBook などの静的なサイトの生成ツールを使わず、`README.md` から相対リンクでたどる素の Markdown だけで、上の構成の
  ドキュメントが `docs/guide/` に揃い、`tests/workspace.rs` の `doc_links_resolve` が通る
- [x] `docs/guide/` の実行できるコードのブロック (v2・legacy・`.chs`) を自動で取り出して `cirka check` / `cirka run --interp` /
  `achc check` で検証する doctest が CI に入っていて、ドキュメントと実装が食い違わない (完全なプログラムは `--interp` とネイティブの両方で実行する。
  `--interp` が動かせない 3 ブロックは `,native`。CI: run 51647636508 (eeda0ae) で 97 ブロック成功。`,native` の 3 ブロックと REPL の記録 5 つを含む)
- [x] Rust の利用者向けの所有権と借用の対比表、legacy と v2 の対比表、aCHC の拡張の例、証明 (`refined`・`requires`・`ensures`・
  `===`・`rewrite`) の動く例が揃っている
- [x] テストを追加し `scripts/ci.sh` が通る (CI: run 51647636508 (eeda0ae。lint・unit・misc・cirkalang-rest) がすべて成功。
  全ジョブは feat/phase2a への統合の CI で確かめる)

## メモ

- 起票のときに気づいた点 (Phase 2A で確かめる):
  - doctest がコードのブロックの構文を知る方法を決める (例: 情報文字列 `cirka`・`cirka-legacy`・`chs`・`hs`、実行しない例の印)。
  - `--interp` (FEAT-0309) ができるまでは、doctest は `cirka run` (ネイティブ) で実行できる。
  - 実際のホスト名・ssh の別名・パスは書かない (AGENTS.md §4)。遠隔の検証は変数名 (`CIRKA_REMOTE_*`) だけで説明する。

### P2A-D1

- 書いたもの: `docs/guide/` の `README.md`・`01-overview.md`・`02-quickstart.md`・`book/01`〜`07`・`syntax/legacy-vs-v2.md`・`syntax/ai-cheatsheet.md`・
  `achc/01-hs-and-chs.md`・`examples/01`〜`04`。コードのブロックは、通っているテスト (`tests/cirkalang/run`・`test/v2`・`verify`・`fail`・`fmt-to-v2`、
  `tests/achc/run`) から写して作った。設計書に計画があってもテストのない機能 (aCHC の H6 以降、`Data.Lazy` の詳細、スレッド・非同期・ネットワーク・Vulkan など) は載せていない。
- インタプリタと REPL (`cirka run --interp`・`cirka test --interp`・`cirka repl`・`achc repl`・`--watch`、FEAT-0309) の節は、まだない。
  後の単位が `02-quickstart.md`・`book/07-testing-and-debugging.md`・`syntax/ai-cheatsheet.md`・`README.md` に足す。
  そのため、作業内容の 1 つ目のチェックは付けない。2 つ目 (doctest と CI) は P2A-D2 の仕事。
- コードのブロックの規則 (ADR-220): 情報文字列で言語 (`cirka` = v2・`cirka-legacy`・`chs`・`hs`)、コンマの後で扱い (なし = 検査して実行・`check`・`fail=Exxxx` (D2b でコードを必須にした)・`ignore`)、
  直後の `output` のブロックは標準出力の期待値。`sh`・`toml`・`text` などは検査しない。読者向けの説明は `docs/guide/README.md`、実装側の規則は
  [10-testing.md](../../design/10-testing.md) の §1.1。
- ブロックの中の `](` は、`doc_links_resolve` が相対リンクとして読む。空白のない `](x)` を書かない (例: `trait Greet[Named a](a : Type)`)。
  (P2A-D2 で `doc_links_resolve` がフェンスのコードを読まなくなり、P2A-D2b でインラインのコードも読まなくなって、この制約は要らなくなった。)

### P2A-D2

- doctest: `tests/guide.rs` (`tests/Cargo.toml` の `[[test]] guide`、スイート名 `guide`)。`docs/guide/**/*.md` のフェンスのブロックを `tests/markdown.rs` で取り出し、
  情報文字列が `cirka`・`cirka-legacy`・`chs`・`hs` のブロック 1 つをハーネスの 1 ケース (`docs/guide/<ページ>:<開きのフェンスの行>`) にして並列に動かす。
  属性ごとの検査・失敗の報告・1 ページだけを動かす方法 (`CIRKA_TEST_FILTER`) は [10-testing.md](../../design/10-testing.md) の §1.1。決めたこと: ADR-223。
- 完全なプログラムの実行は `run_program` の 1 か所 (ネイティブ。`output` があればそれを期待値にし、なければ MIR インタプリタの出力を基準にする)。
  `cirka run --interp` (FEAT-0309) が main に入ったら、ここだけを切り替える (ADR-223)。コールバックなどネイティブだけのブロック (`book/06` の `qsort`) はネイティブのまま残す。
  そのため、作業内容の 2 つ目 (doctest) のチェックは付けない: CI での確認と、`--interp` への切り替えを待つ。
- 共通の部品: `compile_cirka_with` を `tests/cirkalang.rs` から `tests/lib.rs` に移した (中身は同じ。`tests/guide.rs` が使う)。実行は既存の `check_native_linked`。
  aCHC のブロックは、実行テストと同じ `achc::compile`。新しいプロセスやコンパイラの呼び出しは足していない。
- リンクの検査: `doc_links_resolve` は、フェンスで囲まれたコードを読まない (` ``` `・`~~~`、情報文字列は問わない)。補助の規則 (10-testing §1.1 の 2 つ目の項目) は消した。
  見出しへのリンク (`page.md#anchor`・`#anchor`) の検査も足した (ATX 見出しだけ。GitHub の規則の ID、同じ ID は `-1`・`-2`)。小さく収まった (`tests/markdown.rs` の `slug`・`anchors`・`percent_decode` と単体テスト)。
  今は設計書にもガイドにも `#` つきのリンクがなく、この検査が働くのは、足したときから。下線の見出し (Setext) と HTML の `<a name>` は読まない。
  単体テストは `tests/markdown.rs` (フェンス・見出しの ID・番号づけ)、`tests/guide.rs` (情報文字列・`output` の対応)、`doc_link_check_skips_code_blocks` (`tests/workspace.rs`)。
- CI: `scripts/ci-plan.py` の `cirkalang-rest` に `test guide` を足した (`misc` は約 4 分で `cirkalang-rest` は約 3.5 分。doctest は 1 分ほどの見込み)。
  `scripts/ci.sh` の全体の実行 (`cargo test --workspace`) と `list` は `tests/Cargo.toml` の `[[test]]` をすべて拾うので、変更は要らない (コメントの例に `guide` を足しただけ)。
- 規則で書けないもの・気づいたこと:
  - `output` の比較は正規化なしで完全に一致 (末尾の改行も)。末尾に改行のない出力 (`putStr`) は、ブロックの最後の行の改行と食い違う。必要になれば `output,no-newline` のような属性を足す (ADR-220 の変更になる)。
  - `output` のない完全なプログラム (`book/06` の `libm` の例) は、標準出力が決まらないので、インタプリタとネイティブの一致だけを確かめる。
  - `,check` の aCHC のブロックは `main` が要る (`achc check` が `main` のないモジュールを E0606 で拒否する)。今のガイドに aCHC の `,check` はない。
  - Z3 がない環境では、証明のブロックは skipped (検証のテストと同じ扱い。CI は `CIRKA_Z3` の skipped を失敗にする)。
  - ブロックを実行する構文は言語で決まる (`cirka` = v2、`cirka-legacy` = legacy)。ブロックの先頭に `-- syntax:` を書いても、読む構文は変わらない。
- まだ CI を通していない (このマシンではビルドしない)。失敗するブロックの修正は、ガイドの校閲の修正と一緒に次の回で行う。

### P2A-D2b

2 回の独立した校閲 (ガイドの技術面、doctest とリンクの検査) と、doctest の最初の CI (beedb5f。91 件が通り、1 件が失敗、`doc_links_resolve` が失敗) の指摘を直した。ここでもビルドはしていない。確認は次の CI で行う。

- リンクの検査 (blocker): `10-testing.md` と ADR-223 の行にある、インラインのコードの `](x)` を、`doc_links_resolve` が相対リンクとして読んで失敗した。
  フェンスに加えて、インラインのコード (同じ長さのバッククォートで閉じ、空行をまたがない) も読まないようにした (`markdown::without_code_spans`・`link_targets`)。文面は直していない。
  検査の本体を `markdown::broken_links` に移し、ファイルと見出しの 2 つのリンクを持つ小さなファイルの組で `tests/markdown.rs` の単体テストが動かす (見出しのあるリンク・ないリンク・コードの中のリンク)。
  閉じていないフェンスと引用の中のフェンスは、リンクの検査が失敗にする。バイトオーダーマークは読み飛ばす。GitHub との見出しの ID の違い (強調の記号・下線の見出し・`<a name>`・番号の衝突・結合文字) と、フェンスの読み取りの限界は `10-testing.md` §1.1 に書いた。
- doctest の規約を厳密にした (ADR-223 を拡張): 情報文字列は 1 語・すべてのフェンスに言語 (検査しない言語は許可リスト `sh`・`text`・`toml`・`json`・`rust`・`c`・`diff`・`yaml`・`markdown`。それ以外は失敗)・`,fail=E1234` はコードが必須。
  aCHC の `,check` に `main` が要ること (E0606) を README と 10-testing に書いた。作業用のファイルの名前には、ケース名のハッシュを付けた (大文字小文字や記号だけ違う名前が衝突しない)。
  `CIRKA_TEST_FILTER` は部分文字列のままで、`:64` が `:640` に当たることは書いた (ハーネスは変えていない)。
- CI で失敗したブロック (`book/07-testing-and-debugging.md` の契約の例、`cirka,check`): テストのヘッダが `-- flags: --contracts=check` を持つので、既定の `--contracts=verify` では示せない事前条件
  (`pid + 10 <= 0`・`n % 2 == 0`) が E0501 になった。例の意味を変えず、属性 `flags=` を足して直した (`cirka,check,flags=--contracts=check`)。
  渡せるのは検査・実行の経路が取るフラグだけ (`cirka` は `--contracts=`・`--libraries=`・`--extern-items=`、`achc` は `--ownership=`・`--cycles=`。`--syntax=` は言語が決める)。
- ガイドの校閲 (1 blocker・10 major・20 minor・18 low・6 nit): すべて直した。blocker は `book/03` の `unsafe` の行と `book/06` §5 で、検査されないものを正確に書いた
  (`Foreign` のポインタの操作 `peek`・`poke`・`mallocBytes`・`freeBytes`・`freeFunPtr` など、と `extern` の宣言)。major は、ランタイムは自動では作られない・wc の入力・`lin` は多くて 1 回・`let` の多重度・
  `W0308` の意味・`rewrite` は目標を書き換える・`verify` でも `W0503` の義務は実行時に検査される・`achc build` には引数が要る・契約の例のフラグ。
  `book/06` の libm の例には、テストの標準出力の `output` ブロックを足した (インタプリタとの比較から、正確な比較になる)。
- `achc/01-hs-and-chs.md` の 3 つの `.hs` の例から、ハーネスの先頭の行 (`-- ghc: skip`・`-- max-array-copies: 0`) を除いた。
- 受け入れ条件の 1 つ目 (構成と `doc_links_resolve`) と 3 つ目 (表と例) にチェックを付けた。2 つ目 (doctest) は CI の結果を待つ。
- round 3 (確認の校閲 2 回目): `achc` の `%1` の説明・`book/03` と早見表の「実行時の費用」・概要の `unsafe`・`lin` の 2 回使い・`LType` の導出・クイックスタートの `cirka test`・`achc` のオプション・`cbrt` の出力の前提を直した。`flags=` は値も許可リストにした (`--contracts=check|verify` など。`off` は渡せない)。`fail=` は `E` のコードだけ。`quoted_fences` も BOM を読み飛ばす。spec-v0.0.4.md §4.3 の `off` と `verify` の文に、§5 の関数を使わないときという条件を足した。
- round 4: aCHC のブロックの先頭のコメントの `-- flags:` も `flags=` と同じ許可リストに通す (`header_flags`。単体テストつき。README と 10-testing に書いた)。spec-v0.0.4 §4.3 と book/04 の `off` と `verify` の文に「すべての義務を示したとき」を足した。README の `,fail=` の行に「エラーの `E` のコードだけ」を足した。10-testing の読み取りの限界の文は、CI で分かることだけにした。

### P2A-D1〜D2b の確認 (CI とレビュー、2026-12-24、主セッション)

- CI の記録:
  - run 51609115288 (8377408。D1。lint・misc): 成功。
  - run 51610242235 (beedb5f。D2 の最初の CI): doctest 92 件中 91 件が成功。落ちたのは `book/07` の契約の例 (既定の `verify` で E0501。元のテストは
    `--contracts=check`) と、`doc_links_resolve` (インラインのコードの `](x)`)。どちらも D2b で直した。
  - run 51614553227 (edd9c87。D2b。lint・misc・cirkalang-run・cirkalang-rest): すべて成功、doctest 92 件成功。
  - 全ジョブの run 51617429638 (629d2ac、D2b の round 3): cargo のテスト 1217 件が成功・失敗 0・無視 5、ハーネス 2610 件が成功・失敗 0・スキップ 20、
    doctest 92 件が成功。
  - run 51623790693 (c799df3、round 4、この単位の最後。lint・misc・cirkalang-rest): すべて成功。`header_flags_follow_the_same_allowlist` と
    `doc_links_resolve` が通り、doctest 92 件が成功。
- レビュー: 技術の正確さ (Opus 4 群と反証の検証。blocker 1・major 10・minor 20・low 18・nit 6) と doctest (blocker 1・minor 3・low 2・nit 1) を
  すべて直し、確認のレビューを 2 回 (blocker・major 0) 行った。
- 残り (P2A-D3): `--interp`・REPL・`--watch` の節 (FEAT-0309 の後) と、doctest の実行を `cirka run --interp` に切り替えること (ADR-223)。
  そのため、作業内容の 2 項目と受け入れ条件の 2 つ目・4 つ目は、まだチェックしない。

### P2A-D3

最後の単位。`--interp`・REPL・`--watch` の節を書き、doctest の実行を `--interp` に切り替えた。ここでもビルドはしていない (確認は CI)。

- ガイドの本文:
  - `02-quickstart.md` §3 (`cirka run --interp[=fast|safe]`・`cirka test --interp`・`--watch`・`cirka repl` をコマンドの一覧・表・短い使い分けの文に。ネイティブとの違いは数語と、設計書へのリンク) と §6 (`achc run --interp`・`--watch`・`achc repl`。`achc` には `test` がない)。
  - `book/07-testing-and-debugging.md` に「6. インタプリタと REPL」を足した。モード (`fast`・`safe` が足すもの)・組めないオプション・`--watch` (見るファイル・誤りで止まらない・Ctrl-C と `CIRKA_WATCH_RUNS`)・
    REPL (入力の種類・複数行と `:{ … :}`・定義の置き換え・予約された名前 `it`・`main`・`Show` のない値の `<value> : T`・コマンド `:type :check :verify :load :reload :stats :help :quit`・オプション)・
    ネイティブとの違い (動かせないもの・リークの報告・再帰の深さ・シグナル・メモリの誤り・速さ・`summary`)。主張はすべて `01-architecture.md` §5 と `repl.rs`・`interp.rs`・`watch.rs`・`cli.rs`・`main.rs` の USAGE と照らして書いた。
  - `achc/01-hs-and-chs.md`・`syntax/ai-cheatsheet.md`・`README.md` に短い案内を足した。
- doctest の切り替え (ADR-223 の行を改め、ADR-224 を足した):
  - `run_program` は、完全なプログラムを (1) `cirka_driver::interp::capture` (`cirka run --interp` の `execute_with` の、出力をためる形。既定のモード `fast`) で動かし、終了コード 0・`leak_line` なし・`output` と完全に一致を確かめ、
    (2) 従来どおりネイティブ (`check_native_linked`) で動かす。ネイティブの実行は全ブロックで残した。`output` がなければ `--interp` の出力がネイティブの基準 (今のガイドに `output` のない完全なプログラムはない)。
    確保・解放の回数をインタプリタと比べることはやめた (基準が VM になり、`output` のあるブロックはもとから比べていなかったため。ネイティブ同士は比べる)。
  - 属性 `,native` (`Mode::Native`): `--interp` が `Unsupported` を返すブロックに付ける。`--interp` の実行を「`Unsupported` で拒否されること」の確認にし、動いたら失敗 (印を正確に保つ)、別の誤りで終わっても失敗にした。
    付け忘れは「`,native` を付ける」と案内する失敗。`output` が必須。今の `,native` は 3 ブロック: `book/05` と `examples/04` のセッション型 (`S.connect` のスレッド)、`book/06` の `qsort` (C のコールバック)。
    (`--interp` が `Unsupported` で実行を終えるのは最初の対象の呼び出しに来たところなので、途中で別の形に終わる心配は少ないと見て、動いたら失敗の検査を入れた。CI で食い違えば、検査を外す。)
  - REPL の記録を検査する: `cirka-driver` の `repl.rs` に `Out` (`Arc<Mutex<dyn Write + Send>>`)・`run_session` を足し (`<tool> repl` の `session` が標準の入出力で呼ぶ)、セッションの標準出力と評価するプログラムの標準出力を `Out` に書くようにした。
    診断・リークの報告は標準エラー出力のまま。ブロック `cirka-repl`・`achc-repl`: `> `・`| ` の行が入力、ほかの行が期待する標準出力 (空行は無視)。比べるのは全体の並びで、入力ごとの対応は見ない。
    ガイドの記録は 5 つ (`cirka-repl` が README に 1・book/07 に 3、`achc-repl` が quickstart に 1)。`:load` が要る例とエラーの出力は `text`・文章にした (検査しない)。
  - テスト: `tests/guide.rs` の単体テスト (`native` の情報文字列と不正な組み合わせ・記録の情報文字列・`native` と記録の項目・`transcript` の分け方)、`crates/cirka/tests/repl_cli.rs` の `a_session_runs_in_process_on_the_given_streams`。
    ブロックごとのケースは doctest 自身 (`native` の 3 ブロックと記録 5 つが新しい)。
- 設計書: ADR-223 を改め (切り替え済み・`,native`)、ADR-224 (記録) を足した。`10-testing.md` §1.1 と `docs/guide/README.md` の規約の表を更新した。
- 要 bless のテストはない (期待出力はすべて手で書いた。`output` と記録は既存のテストの出力から写した)。
- 確信が薄い所 (CI で見る): `,native` のブロックの `--interp` が本当に `Unsupported` で終わること。`fast` が `output` のブロックと全ブロックで一致すること。`achc-repl` の記録 (`data T = A | B deriving Show` の後の `B`)。
  `Mutex` つきの `Out` を介した出力が、今までの標準出力への直接の書き込みと同じ順に出ること (`<tool> repl` の既存の統合テストが見る)。
- round 2 (レビューの指摘): 記録の検査を強めた。`run_session_counted` が、セッションが報告した誤り (診断・ツールの誤り・終了コードが 0 でない実行) の数を返し、0 でなければ記録を失敗にする (`,errors` のような印は、誤りを見せる記録がないので足さない)。
  `:{` が閉じていない記録と、最後の入力が続いたままの記録も失敗にする (`finished`)。README に、空行と `> `・`| ` で始まる出力の行は書けないと明記した。`native` の失敗の案内は「info string に `,native` を足す」にした。
  本文: `MVar` の待ちは `--interp` でも動き、止まる場合は `panic` で終わる (book/07・`06-ir.md`)。`native` の例は 3 つを除く、`CIRKA_STACK_SIZE` の既定は `--interp` のもの、`achc repl` の複数行、`achc test` がないこと。
  修正しない: 各ケースの VM の 1 GiB のスタック (`interp::capture` は `CIRKA_STACK_SIZE` を読むので、1 行では変えられない。CI の実行も同じ)。要 bless のテストはない。
- round 2 の確認のレビュー (blocker・major 0) の指摘は主セッションが直した: 機械の stack overflow・メモリの誤り・fault で終わった実行も数える
  (`Session::run` の `Err`。これらは emitter を通らず標準エラー出力に直接書かれる)。回帰テスト `a_session_counts_a_stack_overflow`
  (このテストのバイナリを子プロセスで `CIRKA_STACK_SIZE=1M` にして動かす)。本文: `achc test` は「未対応と診断される」、`native` の例は 3 つ、
  `MVar` の `read` と `Chan` の受信。
- 統合 (主セッション): `feat/phase2a` へのマージは c3fdae1。統合の CI run 51649330440 (c3fdae1) と run 51650186089 (61d9106、全単位の統合) は、
  全 13 ジョブが成功した (ガイド 97 ブロック)。受け入れ条件がそろったので done にした。
