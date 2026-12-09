# FEAT-0146: GADT と存在型の制限の解消

- 状態: done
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

- [x] 含意制約の一部の遅延: 分岐の外で決まる外側のメタ変数 (`let y = case e of { I _ -> x; _ -> 0 } in y`) を、分岐を出た後に
      σ なしで単一化する。今は E0620。
      → σ なしでなく、等式を σ とともに遅延して囲む含意を閉じるときに σ のもとで検査する形にした (ADR-147。σ なしでは後の選択肢の
      等式と食い違う)
- [x] パターンガード (`| I n <- e`) の中の存在型・GADT の構築子。今は E0622
- [x] vanilla でない構築子のレコード構文 (フィールドの選択子と更新は、存在型の変数を含まないフィールドだけ)。今は E0624
- [x] 高階の種の存在型の変数 (`forall f. Functor f => MkF (f Int)`)。今は E0624。文脈だけに現れる変数の種を、クラスの種から決める
- [x] 網羅性の検査で、列をまたぐ等式を使う (`f (I _) (I _)` のあとの `f (B _) (B _)` で不要な W0610 が出ない)。
      FEAT-0142 で解決 (GADT の構築子の等式による精密化を他の列にも適用する。achc-desugar の単体テスト
      `gadt_refinement_across_columns`)
- [x] パターンの型注釈が型変数を束縛するのを、vanilla の節にも広げる (今は分岐のスコープを開く節だけ。既存のプログラムの型検査が変わるので、
      既存の .tc が変わらないことを確かめる)。BUG-0053 で解決

## 受け入れ条件

- [x] 各項目の run テスト (GHC と同じ出力) と、まだ扱わない形の型エラーテスト
      (diff: gadt_deferred・gadt_guards・gadt_records・exist_type_constructors。typeck/fail: gadt_untouchable・gadt_guards・
      gadt_records・exist_ltype・exist_letpat)
- [x] 既存の typeck / desugar のゴールデンが変わらない (変わったのは、受け付けるようになった形を拒んでいたテストだけ:
      typeck/fail/gadt_unsupported → typeck/ok/gadt_forms、fail/compile/exist_followup のパターンガードの E0622)
- [x] テストを追加し `scripts/ci.sh` が通る

## メモ

FEAT-0140 のレビューの探査 (docs/artifacts/feat0140/review-gadt、fix-gadt) のうち、GHC と結果が異なったのは含意制約の遅延の 3 例だけ
(u08_let, u14_outermeta, d05_untouch_msg)。

- 遅延した等式 (14-achc-advanced.md §2.1): 単一化 1 回分の期待する型と実際の型を、その時点の σ と外側のメタ変数のレベル
  とともに記録する。再検査では分岐の中で生まれたメタ変数を束縛してよい (`B b -> (0, x && b)` の `0` の型が外で決まる結果の型から
  決まる。GHC と同じ)。そのため、分岐の終わりの既定化は遅延した等式のメタ変数の制約を外へ出す (先に `Integer` にすると食い違う)。
- レビューの探査の 3 例 (u08_let・u14_outermeta・d05_untouch_msg) は GHC と同じく受け付ける。FEAT-0144 のメモの
  「`do` の最後の文の `case` が GADT の等式を与えると E0620」も解消した (gadt_deferred の `report`)。
- 外のコードが決めないメタ変数は E0620 のまま (GHC も拒む)。最初は最初の等式の型にする案を試したが、GHC が拒むプログラムを
  受け付けたうえ、`Num a` のない誤りが離れた所に出たのでやめた。
- 高階の種の存在型の変数: Core の `Any` を種多相にした (Core Lint の型の引数の種の検査で `Any` は期待する種を持つとみなし、
  `Any` の適用は `Any`)。文脈だけに現れる変数 (`forall f. (Functor f, …) => Wit (Proxy f) Int`) の種もクラスの種から決まる。
- レコード: 型を変える GADT のレコード更新 (`{ arg1 = IsZero … }` で結果の型の等式が変わるもの) は GHC と同じく対応しない (E0601)。
- 作業中に見つけたバグ (この版より前から): E0621 の型の表示で、存在型でない剛体変数と同じ名前の存在型の変数が区別されない
  (`Maybe a` と `Maybe a`。BUG-0059)。共有フィールドの型が構築子ごとに違う Haskell 98 のレコード (`data Q = Q1 { b :: Int } |
  Q2 { b :: Bool }`) が Core Lint の内部エラーになる (BUG-0060)。
