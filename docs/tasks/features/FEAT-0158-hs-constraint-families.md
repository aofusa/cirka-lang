# FEAT-0158: 制約の種の族と制約の変数

- 状態: todo
- トラック: aCHC
- マイルストーン: H5 高度な型システム (CirkaLang v0.0.4 の後)
- 優先度: P3
- 依存: FEAT-0141, FEAT-0142
- 設計: [14-achc-advanced.md](../../design/14-achc-advanced.md) §2.7・§2.8

## 概要

FEAT-0142 の ConstraintKinds は種 `Constraint` と制約のシノニムまでを扱う。種が `Constraint` の型族
(`type family F a :: Constraint`、関連族を含む) と、制約の位置の型変数 (`c a =>`、`MkT :: a => T a`、
`instance (c x, All c xs) => All c (x ': xs)`) は扱わない (パースで E0102、またはシノニムの展開で E0624)。

型族の適用が制約になると、制約の解決が族の簡約を待つ必要があり、制約の変数は辞書の型を抽象する (辞書を持つ値を
`Any` の辞書で受け渡す) 必要がある。

GHC のテストスイートの tcrun043 (`GHC.Exts` も要る)・tcrun044 (`Data.Set` も要る)・tcrun046・T13750 (`UndecidableSuperClasses`
も要る) が使う。

## 作業内容

- [ ] 制約の種の族: 族の適用を含む制約を保留し、簡約してから解く
- [ ] 制約の変数: 文脈の型変数の制約 (辞書の型を抽象する)、GADT の構築子の文脈の制約の変数
- [ ] `Dict`・`Sub` のような、制約を値にする型の例

## 受け入れ条件

- [ ] tcrun046 が GHC と同じ出力で動く (または限った範囲を設計に記録する)
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ
