# CirkaLang / aCHC ユーザーガイド

このガイドは、初めて CirkaLang と aCHC に触れる人と AI エージェントのための、利用者向けのドキュメントです。
Rust の [The Book](https://doc.rust-lang.org/book/) と [Rust by Example](https://doc.rust-lang.org/rust-by-example/) にならい、
順に読めば書けるようになる「ブック」と、写してすぐに動かせる「例」に分けています。

設計の理由や規則の細部は、設計書 ([docs/design/](../design/00-overview.md)) と各版の言語仕様
([v0.1.0](../design/cirkalang/spec-v0.1.0.md)) にあります。このガイドは、その中の**テストで動くことを確かめてある部分だけ**を書きます。
設計書にあってもまだ動かない機能は載せていません。

## どこから読むか

| 読みたいこと | ページ |
|--------------|--------|
| CirkaLang と aCHC は何か、何が特別か | [01-overview.md](01-overview.md) |
| 環境を作って Hello World を動かす | [02-quickstart.md](02-quickstart.md) |
| 言語を順に学ぶ (The Book に当たる) | [book/01-basics.md](book/01-basics.md) から [book/07-testing-and-debugging.md](book/07-testing-and-debugging.md) |
| Rust の所有権と比べて学ぶ | [book/03-ownership-and-borrowing.md](book/03-ownership-and-borrowing.md) |
| 証明と検証を書く | [book/04-dependent-types-and-proofs.md](book/04-dependent-types-and-proofs.md) |
| 古い構文 (legacy) から v2 へ移る | [syntax/legacy-vs-v2.md](syntax/legacy-vs-v2.md) |
| 1 ページの早見表 (AI エージェント向け) | [syntax/ai-cheatsheet.md](syntax/ai-cheatsheet.md) |
| 既存の Haskell を GC なしで動かす (aCHC) | [achc/01-hs-and-chs.md](achc/01-hs-and-chs.md) |
| 写して動かせる例 (by Example に当たる) | [examples/01-hello-and-cli.md](examples/01-hello-and-cli.md) から [examples/04-effects-and-sessions.md](examples/04-effects-and-sessions.md) |

## 目次 (順に読む順序)

1. [01-overview.md](01-overview.md): 概要と言語の特徴
2. [02-quickstart.md](02-quickstart.md): すぐに始める (Docker・Hello World・`cirka` と `achc` のコマンド・`--interp`・REPL・`cirka.toml`)
3. The CirkaLang Book
   1. [book/01-basics.md](book/01-basics.md): 基本の構文 (`fn`・型・`match`・`do`・モジュール・エラーの扱い)
   2. [book/02-data-and-traits.md](book/02-data-and-traits.md): 代数的データ型・暗黙の引数・トレイト
   3. [book/03-ownership-and-borrowing.md](book/03-ownership-and-borrowing.md): 所有権と借用 (Rust との対比表)
   4. [book/04-dependent-types-and-proofs.md](book/04-dependent-types-and-proofs.md): 依存型・証明・洗練型・契約
   5. [book/05-effects-caps-sessions.md](book/05-effects-caps-sessions.md): 能力・効果・セッション型
   6. [book/06-ffi-and-interop.md](book/06-ffi-and-interop.md): C との連携
   7. [book/07-testing-and-debugging.md](book/07-testing-and-debugging.md): テストとデバッグ (インタプリタ `--interp`・`--watch`・REPL を含む)
4. 構文
   1. [syntax/legacy-vs-v2.md](syntax/legacy-vs-v2.md): legacy (v0.0.x) と v2 (v0.1.0) の対比と移行
   2. [syntax/ai-cheatsheet.md](syntax/ai-cheatsheet.md): 早見表
5. aCHC
   1. [achc/01-hs-and-chs.md](achc/01-hs-and-chs.md): `.hs` と `.chs`
6. CirkaLang by Example
   1. [examples/01-hello-and-cli.md](examples/01-hello-and-cli.md): Hello World と CUI ツール
   2. [examples/02-borrowing-and-unique.md](examples/02-borrowing-and-unique.md): 借用と一意な配列
   3. [examples/03-verified-contracts.md](examples/03-verified-contracts.md): 検証された契約
   4. [examples/04-effects-and-sessions.md](examples/04-effects-and-sessions.md): 効果とセッション型

どのページも、先頭か末尾にこの README と前後のページへのリンクがあります。

## このガイドのコードの書き方 (ADR-220)

ガイドのコードのブロックは、あとで取り出して自動で検査します (doctest)。そのため、情報文字列 (` ``` ` の直後の文字) を次の決まりで書きます。

**言語:**

| 情報文字列 | 意味 |
|------------|------|
| `cirka` | v2 の構文の CirkaLang (`.cirka`) |
| `cirka-legacy` | legacy の構文 (v0.0.x) の CirkaLang |
| `chs` | aCHC の Cirka モードのファイル (`.chs`) |
| `hs` | aCHC の Haskell モードのファイル (`.hs`) |
| `cirka-repl` | `cirka repl` の会話の記録 (下の「REPL の記録」)。入力を流し込んで、標準出力を比べます |
| `achc-repl` | `achc repl` の会話の記録 |

`sh`・`text`・`toml`・`json`・`rust`・`c`・`diff`・`yaml`・`markdown` のブロックは検査しません。
すべてのブロックに言語を書きます。ここにない名前 (綴りの誤りを含む)・言語のないブロック・`cirka check` のように語が 2 つ以上の情報文字列は、テストの失敗になります。

**属性** (言語の後にコンマで続けます。空白は入れません):

| 属性 | 意味 |
|------|------|
| なし | 完全なプログラム (`main` のあるモジュール)。検査して、`--interp` (ビルドなしの実行) と、ネイティブの 2 通りで実行し、どちらも終了コード 0・リーク 0 で終わること。直後に情報文字列 `output` のブロックがあれば、どちらの標準出力もそれと一致すること |
| `,native` | 完全なプログラムのうち、ネイティブの機械語が要るもの (スレッド・イベントループ・`Std.Net`・C のコールバック。`--interp` が動かせないもの)。ネイティブだけで実行します。`--interp` で動いてしまう例に付けると失敗するので、印は正確に保たれます。標準出力を決めるので、直後の `output` のブロックが必要です |
| `,check` | 検査だけして実行しない。`main` のないモジュールや、入力・ファイル・ネットワーク・引数が要るプログラム。ただし aCHC (`hs`・`chs`) のブロックには `main` が要ります (`main` がないと E0606) |
| `,fail=E1234` | `cirka check` (`achc check`) が拒否すること。`=` の後は期待する診断のエラーのコード (`E`。警告の `W` は不可) で、必ず書きます (コードのない `,fail` はテストの失敗です)。検査器が捕まえる誤り (所有権・証明の失敗) を見せるのに使う |
| `,ignore` | 検査しない。同じ節の近くに完全な例がある断片と、擬似コードだけ |
| `,flags=--contracts=check` | コンパイラのフラグを渡す (テストのヘッダ `-- flags:` と同じ)。例: `cirka,check,flags=--contracts=check`。完全なプログラム・`check`・`fail=…` と組にでき、何度でも書けます。渡せるのは、`cirka` では `--contracts=check\|verify`・`--libraries=verify\|trust`・`--extern-items=all\|used`、`achc` では `--ownership=warn\|strict`・`--cycles=warn\|error\|collect` です (検査を弱める `off` は渡せません。aCHC のブロックの先頭のコメントの `-- flags:` も、同じ許可リストに従います) |

たとえば、完全なプログラムとその出力は次のように書きます。

```cirka
module Main;

fn main() -> IO () do {
  putStrLn "Hello, CirkaLang!"
}
```

```output
Hello, CirkaLang!
```

**REPL の記録** (`cirka-repl`・`achc-repl`): 端末で REPL を動かしたときと同じ形で書きます。プロンプト `> ` で始まる行が入力で、`:{` と `:}` の間のように入力が続く行は `| ` で始めます。それ以外の行は、REPL が標準出力に書くはずの出力です。
doctest は入力の行を `cirka repl` (`achc repl`) の 1 回のセッションに流し込み、標準出力が出力の行と (並びも含めて) 一致するかを比べます。
入力ごとの対応は見ず、全体の並びだけを比べます。診断 (標準エラー出力) は比べないので、記録には載せません。空行は無視します。出力の行を `> ` や `| ` で始めてはいけません。
このため、記録は空行の出力 (`print ""` など) と、`> ` や `| ` で始まる出力の行を書けません。そういう出力を見せたいときは、完全なプログラムと `output` のブロックで書きます。
記録は、セッションが誤りを 1 つでも報告する (検査に通らない入力・知らないコマンド・終了コードが 0 でない実行) と失敗します。誤りを見せる記録は書けません。誤りの例は、`fail=E…` のブロックと本文で見せます。
また、`:{` を `:}` で閉じていない記録と、最後の入力が括弧の閉じ忘れや行末の `=` で続いたままの記録も失敗します (空の入力 `>` で終えれば、続きの入力を終えられます)。

```cirka-repl
> fn double(x : Int) -> Int { x * 2 }
> double 21
42
```

実装の側の取り決め (取り出しの規則と CI の仕事) は [10-testing.md](../design/10-testing.md) の §1.1 にあります。

証明が入ったプログラムの検査には SMT ソルバ Z3 が要ります (Docker のイメージには入っています)。

## 前提と現在の範囲

- 対象は x86_64 Linux だけです。ビルドは Docker の中で行います ([02-quickstart.md](02-quickstart.md))。
- CirkaLang は v0.1.0 (第二段階の最初の版) です。v1.0.0 で仕様を固定するまで、版の間の互換性は保証しません。
- aCHC は第一段階の試作で、前期 (H1–H4) と後期の H5 (GADT・型族・関数従属・型レベルの数など) までが動きます。
  H6 以降 (洗練型・契約・効果など、Haskell への検証機能の取り込み) はまだなので、このガイドでは扱いません。
- ウィンドウを使う GUI の遠隔での確認は任意で、環境依存の値は `.env` の `CIRKA_REMOTE_*` だけに書きます。ガイドでは扱いません。
