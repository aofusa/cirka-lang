# FEAT-0140: GADTs と存在型

- 状態: done
- トラック: aCHC
- マイルストーン: H5 高度な型システム (CirkaLang v0.0.4 の後)
- 優先度: P1
- 依存: FEAT-0132, FEAT-0235
- 設計: [14-achc-advanced.md](../../design/14-achc-advanced.md) §2.1, [03-type-system.md](../../design/03-type-system.md) §7.3, ADR-129

## 概要

構築子ごとの型の精密化と存在型。局所的な型等式制約 (OutsideIn(X) の簡易版)。Core では Any/cast で表す。

## 作業内容

- [x] GADT 構文と型検査 (マッチには型注釈を要求)
- [x] ExistentialQuantification
- [x] 型等式の Core への落とし方 (Any/cast)

## 受け入れ条件

- [x] 型付き式言語の評価器などの GADT 例が run テストで動く (`tests/achc/run/h5/` の gadt_eval・gadt_refine・gadt_columns・
      gadt_do・gadt_cover・existential・exist_scoping・gadt_syntax・existential_own.chs、`tests/achc/diff/` の gadt_stack・
      existential_shapes。.hs は GHC の出力と比べ、-O0 と -O2、リーク 0)
- [x] 型エラーテスト (`tests/achc/typeck/fail/` の gadt_*・exist_*、`tests/achc/fail/compile/` の gadt_left_column・gadt_arity・
      exist_leftdict・exist_followup、`tests/achc/fail/syntax/` の 4 件)
- [x] テストを追加し `scripts/ci.sh` が通る

## メモ

- 設計は 14-achc-advanced.md §2.1 と ADR-129。実装は 4 段階: 構文と名前解決 (541bf3a)、存在型 (e21776c)、GADT の等式・証拠・網羅性
  (f8b8a66)、GHC との差分テストと費用 (60f8061)。拡張を使わないプログラムの .ast・.rn・.tc・.core は、どの段階でも変わっていない。
- 費用: `tests/achc/run/zerocost/gadt.hs` (型付きの評価器) は、添字のない評価器 gadt_hand.hs と同じ費用 (割り当て・RC 操作・ステップ・
  大きさ。`same-cost-as`、余裕 0)。等式の `cast` は MIR で消える。
- 互換性 (scripts/compat.sh): GHC のテストスイートの 8 本が `extension` から移った。tcrun004・tcrun011・tcrun039・simplrun009・
  T18638・T5712 は pass、T16208 は `GHC.Exts` がなく module、Defer01 は `-fdefer-type-errors` の意図的な型エラーで type。
  合計は pass 111 / extension 143。
- レビュー: 段階ごとに探査のプログラムで GHC と比べた (docs/artifacts/feat0140/review*、git 管理外)。見つかった問題はすべて回帰テスト付きで
  直した。存在型: 左の列の制約を詰めた辞書で解いて ICE になる、パターンの型注釈が存在型を束縛しない、など 5 件。GADT: 左の列の制約を右の
  列の等式で解いて Core Lint の ICE や不正なコードになる (健全性)、後続の列の `cast` が精密すぎて照合に失敗する、`do`・内包の中の精密化が
  E0620 になる、種の食い違う等式を受け付ける、など。最後の探査 116 本のうち GHC と判定が違うのは、含意制約を遅延しない 3 本だけ
  (設計どおり。FEAT-0146)。
- 残る制限 (02 §10): 含意制約を遅延しない (E0620)、パターンガードの中の照合 (E0622)、vanilla でない構築子のレコード・高階の種の存在型の
  変数 (E0624)、列をまたぐ網羅性、vanilla の節でのパターンの型注釈の型変数。これらは FEAT-0146、シグネチャの `~` は FEAT-0141 で扱う。

