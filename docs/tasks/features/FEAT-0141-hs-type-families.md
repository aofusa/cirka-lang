# FEAT-0141: 型族 (TypeFamilies)

- 状態: done
- トラック: aCHC
- マイルストーン: H5 高度な型システム (CirkaLang v0.0.4 の後)
- 優先度: P1
- 依存: FEAT-0140
- 設計: [14-achc-advanced.md](../../design/14-achc-advanced.md)

## 概要

open / closed / 関連型族とデータ族。制約ソルバでの簡約。

## 作業内容

- [x] 型族の宣言と簡約 (`crates/achc-typeck/src/families.rs`。単一化で簡約し、止まった適用を含む等式は保留して後で簡約し直す)
- [x] closed 型族の重なり判定 (apart と compatible。GHC と同じく、先の式が apart か compatible のときだけ後の式で簡約する)
- [x] 関連型族 (既定を含む。関連族のインスタンスの引数とインスタンスの頭部の照合)
- [x] データ族 (データインスタンスを表現の型を持つふつうのデータ型にする。関連データ族、導出を含む)
- [x] 型シグネチャ・インスタンスの文脈の等式の制約 `~`
- [x] Core: 族の適用を `Any` にし、具体化した参照・構築子の構築と照合・部分適用に `cast` を置く
- [x] 族に関わるクラスの GND を E0628 で拒む (メモ)

## 受け入れ条件

- [x] 型族を使う例の run / fail テスト (`tests/achc/diff/type_families.hs`、`tests/achc/run/h5/families/`、
  `tests/achc/typeck/fail/tyfam_*.hs`)
- [x] テストを追加し `scripts/ci.sh` が通る

## メモ

- GeneralizedNewtypeDeriving には GHC の役割 (role) の検査がない (03-type-system.md §7.2、BUG-0049)。メソッドは表現型のものを
  `cast` するので、メソッドの型がクラス変数を型族に渡すと (`F Int` と `F N` が違う表現になりうる) 健全でなくなる。型族を入れるときに、
  そういうクラスの GND を GHC と同じく拒む (クラス変数の役割が nominal)。今は newtype が Core で消去され、GADT の添字でも表現は同じ。
- 設計は 14-achc-advanced.md §2.7・ADR-144。エラーは E0628 (宣言の誤り)・E0629 (簡約が 200 段を超えた)。
- 与えられた等式は、片方がシグネチャ (またはインスタンス) の型変数のものだけを代入で解く。`F a ~ Int` のような等式は E0624
  (GHC の局所的な等式の仮定と書き換えが要る)。クラスの文脈の `~` も E0624。
- 未対応: 単射性の注釈と改良、制約の種・演算子の名前の族 (FEAT-0142)、GADT 構文のデータインスタンス、等式の推論 (保留した等式に
  現れるメタ変数は一般化しない)。
- GADT の構築子の添字が族の適用のとき、照合で族の適用を分解しない (型族は単射でない)。分解していたので、`F Char` と `F Int`
  が同じ型の族で `MkG :: c -> (c -> Int) -> G (F c)` を `G (F Int)` で照合すると `c ~ Int` になり、`Char` を `Int` として
  足せた (健全でない。`tests/achc/typeck/fail/tyfam_gadt_index.hs`、`tests/achc/diff/type_family_gadt_index.hs`)。
- データインスタンスの構築子とフィールドは族の子として `D(..)` でエクスポート・インポートする (族を別のモジュールで宣言していても。
  `tests/achc/run/h5/families/`)。互換計測では型族を使う T3500a・T3500b が通るようになった。
