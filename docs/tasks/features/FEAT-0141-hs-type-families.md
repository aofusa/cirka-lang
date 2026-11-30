# FEAT-0141: 型族 (TypeFamilies)

- 状態: todo
- トラック: aCHC
- マイルストーン: H5 高度な型システム (CirkaLang v0.0.4 の後)
- 優先度: P1
- 依存: FEAT-0140
- 設計: [14-achc-advanced.md](../../design/14-achc-advanced.md)

## 概要

open / closed / 関連型族とデータ族。制約ソルバでの簡約。

## 作業内容

- [ ] 型族の宣言と簡約
- [ ] closed 型族の重なり判定
- [ ] 関連型族
- [ ] データ族

## 受け入れ条件

- [ ] 型族を使う例の run / fail テスト
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- GeneralizedNewtypeDeriving には GHC の役割 (role) の検査がない (03-type-system.md §7.2、BUG-0049)。メソッドは表現型のものを
  `cast` するので、メソッドの型がクラス変数を型族に渡すと (`F Int` と `F N` が違う表現になりうる) 健全でなくなる。型族を入れるときに、
  そういうクラスの GND を GHC と同じく拒む (クラス変数の役割が nominal)。今は newtype が Core で消去され、GADT の添字でも表現は同じ。
