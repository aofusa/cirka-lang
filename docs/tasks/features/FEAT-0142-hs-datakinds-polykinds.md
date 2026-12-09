# FEAT-0142: DataKinds・PolyKinds・型演算子

- 状態: done
- トラック: aCHC
- マイルストーン: H5 高度な型システム (CirkaLang v0.0.4 の後)
- 優先度: P1
- 依存: FEAT-0140
- 設計: [14-achc-advanced.md](../../design/14-achc-advanced.md)

## 概要

構築子の昇格、型レベルのリスト・タプル、種多相、TypeOperators、ConstraintKinds。

## 作業内容

- [x] 昇格と種検査 (LType は昇格しない)
- [x] 種多相
- [x] TypeOperators / ConstraintKinds

## 受け入れ条件

- [x] 型レベルリストを使う例 (HList 等) のテスト (`tests/achc/diff/hlist.hs`)
- [x] テストを追加し `scripts/ci.sh` が通る

## メモ

- 設計は 14-achc-advanced.md §2.8・ADR-145。種は型と別の言語で表し、型レベルの宣言の種を強連結成分ごとに推論する
  (`crates/achc-typeck/src/kinds.rs`)。ユーザーが書いた型の種を検査し、誤りは E0630 (BUG-0057 の内部エラーを直した)。
- 昇格した構築子は `'M.C` という名前の型構築子で、Core では `Any`。表現の種が `Type` の位置の矢印の種の型の引数も `Any`
  (`Proxy Maybe`)。種の変数を含む矢印の種の引数を表現の種の違う型で具体化することは E0624 (脱糖)。
- 網羅性の検査は GADT の構築子の等式による列の型の精密化を他の列にも適用する (`vzip VNil VNil` の W0610 を出さない)。
- GADT の構築子の種の食い違いの検査 (E0603) は種の推論の E0630 にまとめた。
- 制約の種の族と制約の変数は FEAT-0158 に分けた。互換性の計測では tcrun034 (型演算子) が通るようになった。T13750・tcrun046 は
  制約の変数、TcTypeNatSimpleRun などは型レベルのリテラル (FEAT-0144) で止まる。
- 昇格・型レベルのリストとタプル・データ型の種は GHC と同じく DataKinds を要る (ないと E0001。昇格しない構築子の名前は
  E0201 に DataKinds の案内を付ける)。ExplicitNamespaces の `type (++)` で同じ名前の型族と値を別々に輸出入できる。
- テスト: `tests/achc/diff/{data_kinds,hlist,type_operators,constraint_kinds,poly_kinds,higher_kinds}.hs`
  (いずれもデバッグのランタイムのリークの検査で 0)、`tests/achc/run/h5/type_namespaces/` (名前空間付きの輸出入)、
  `tests/achc/typeck/fail/kind_{errors,promoted,no_datakinds}.hs`、`tests/achc/fail/compile/kind_var_arrow.hs`、
  `tests/achc/parse/data_kinds.hs`、achc-typeck の単体テスト (種の推論・PolyKinds なしの既定・昇格した構築子の表示・LType)、
  achc-desugar の単体テスト (Core での `Any` と高階の種の引数)。
