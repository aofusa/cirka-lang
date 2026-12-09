# FEAT-0146: GADT と存在型の制限の解消

- 状態: todo
- トラック: aCHC
- マイルストーン: H5 高度な型システム (CirkaLang v0.0.4 の後)
- 優先度: P2
- 依存: FEAT-0140
- 設計: [14-achc-advanced.md](../../design/14-achc-advanced.md) §2.1, [02-language-extensions.md](../../design/02-language-extensions.md) §10

## 概要

FEAT-0140 の GADT と存在型の実装で、GHC が受け付けるのに aCHC がエラーにする (または警告する) 形を減らす。
どれも健全性には関係しない (GHC より厳しい側の差)。型シグネチャのない GADT の照合と、構築子の文脈の外の `~` は対象外
(前者は設計 (ADR-129)、後者は FEAT-0141 で型族とともに扱う)。

## 作業内容

- [ ] 含意制約の一部の遅延: 分岐の外で決まる外側のメタ変数 (`let y = case e of { I _ -> x; _ -> 0 } in y`) を、分岐を出た後に
      σ なしで単一化する。今は E0620
- [ ] パターンガード (`| I n <- e`) の中の存在型・GADT の構築子。今は E0622
- [ ] vanilla でない構築子のレコード構文 (フィールドの選択子と更新は、存在型の変数を含まないフィールドだけ)。今は E0624
- [ ] 高階の種の存在型の変数 (`forall f. Functor f => MkF (f Int)`)。今は E0624。文脈だけに現れる変数の種を、クラスの種から決める
- [x] 網羅性の検査で、列をまたぐ等式を使う (`f (I _) (I _)` のあとの `f (B _) (B _)` で不要な W0610 が出ない)。
      FEAT-0142 で解決 (GADT の構築子の等式による精密化を他の列にも適用する。achc-desugar の単体テスト
      `gadt_refinement_across_columns`)
- [ ] パターンの型注釈が型変数を束縛するのを、vanilla の節にも広げる (今は分岐のスコープを開く節だけ。既存のプログラムの型検査が変わるので、
      既存の .tc が変わらないことを確かめる)

## 受け入れ条件

- [ ] 各項目の run テスト (GHC と同じ出力) と、まだ扱わない形の型エラーテスト
- [ ] 既存の typeck / desugar のゴールデンが変わらない
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

FEAT-0140 のレビューの探査 (docs/artifacts/feat0140/review-gadt、fix-gadt) のうち、GHC と結果が異なったのは含意制約の遅延の 3 例だけ
(u08_let, u14_outermeta, d05_untouch_msg)。
