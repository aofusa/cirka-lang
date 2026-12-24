# FEAT-0308: 利用者向けのドキュメント (`docs/guide/`)

- 状態: in-progress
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

- [ ] 次の構成でドキュメントを書く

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

- [ ] `docs/guide/` の実行できるコードのブロック (v2・legacy・`.chs`) を取り出して検証する doctest を作り、CI に入れる
  (`cirka check`・`cirka run --interp`・`achc check`)

## 受け入れ条件

- [ ] mdBook などの静的なサイトの生成ツールを使わず、`README.md` から相対リンクでたどる素の Markdown だけで、上の構成の
  ドキュメントが `docs/guide/` に揃い、`tests/workspace.rs` の `doc_links_resolve` が通る
- [ ] `docs/guide/` の実行できるコードのブロック (v2・legacy・`.chs`) を自動で取り出して `cirka check` / `cirka run --interp` /
  `achc check` で検証する doctest が CI に入っていて、ドキュメントと実装が食い違わない
- [ ] Rust の利用者向けの所有権と借用の対比表、legacy と v2 の対比表、aCHC の拡張の例、証明 (`refined`・`requires`・`ensures`・
  `===`・`rewrite`) の動く例が揃っている
- [ ] テストを追加し `scripts/ci.sh` が通る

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
- コードのブロックの規則 (ADR-220): 情報文字列で言語 (`cirka` = v2・`cirka-legacy`・`chs`・`hs`)、コンマの後で扱い (なし = 検査して実行・`check`・`fail[=Exxxx]`・`ignore`)、
  直後の `output` のブロックは標準出力の期待値。`sh`・`toml`・`text` などは検査しない。読者向けの説明は `docs/guide/README.md`、実装側の規則は
  [10-testing.md](../../design/10-testing.md) の §1.1。
- ブロックの中の `](` は、`doc_links_resolve` が相対リンクとして読む。空白のない `](x)` を書かない (例: `trait Greet[Named a](a : Type)`)。
