# FEAT-0149: 例外の制限の解消 (型引数を持つインスタンス・ErrorCall の位置・assert・パターンシノニム)

- 状態: todo
- トラック: aCHC
- マイルストーン: H5 高度な型システム (CirkaLang v0.0.4 の後)
- 優先度: P3
- 依存: FEAT-0145
- 設計: [14-achc-advanced.md](../../design/14-achc-advanced.md) §2.2, [02-language-extensions.md](../../design/02-language-extensions.md) §10, ADR-133

## 概要

FEAT-0145 の `Control.Exception` で、GHC が受け付けるのに aCHC が拒む、または GHC と違う結果になる形を減らす。
どれも健全性には関係しない (GHC より狭い側の差)。

## 作業内容

- [ ] 型引数を持つ型の `Exception` のインスタンス (`instance Show a => Exception (E a)`。今は E0625)。型の名前だけでは `E Int` と
      `E Bool` を区別できないので、型の引数の鍵も要る: すべての型について自動で解く隠れたクラス (`Typeable` の最小の部分) を
      設計し、インスタンスの鍵に引数の鍵を含める
- [ ] 例外の階層 (`toException`・`fromException` を上書きして親の型に入れる GHC の書き方)。上のクラスで `cast` を作る
- [ ] パターンシノニム (少なくとも双方向の単純な形) と、GHC と同じ `ErrorCallWithLocation` / `ErrorCall`。`ErrorCall` として捕まえた値の
      `show` と投げ直しが位置 (`CallStack` の行) を持つようにする
- [ ] `assert` と `AssertionFailed` (GHC の `-fignore-asserts` が `-O` で既定になる挙動に合わせるかを決める)
- [ ] 捕まらなかった例外の `show` が投げた例外を、GHC と同じく最上位の処理にもう一度通す (今はランタイムの書式。02 §10)

## 受け入れ条件

- [ ] 各項目の GHC との差分テストと、まだ扱わない形の型エラーテスト
- [ ] 既存の例外のテスト (FEAT-0145) の出力が変わらない
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- FEAT-0145 の設計の中で切り出した。照合の失敗の文言と位置 (GHC は `<位置>: Non-exhaustive patterns in function f` と末尾の改行) は
  BUG-0005 で扱う。
