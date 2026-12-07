# FEAT-0156: transformers / mtl の部分集合 (cirka-base)

- 状態: todo
- トラック: aCHC
- マイルストーン: H5 高度な型システム (CirkaLang v0.0.4 の後)
- 優先度: P2
- 依存: FEAT-0143
- 設計: [14-achc-advanced.md](../../design/14-achc-advanced.md) §2.3、[09-libraries.md](../../design/09-libraries.md)

## 概要

関数従属と多引数クラスのスーパークラス (FEAT-0143) で mtl 風のクラスを書けるようになった (`tests/achc/diff/mtl_classes.hs` は
クラスと変換子をプログラムの中で定義している)。GHC に同梱の transformers / mtl のよく使う部分を `cirka-base` に置き、
`import Control.Monad.State` などをそのまま使えるようにする。

- transformers: `Control.Monad.Trans.Class`・`Data.Functor.Identity`・`StateT`・`ReaderT`・`WriterT`・`ExceptT`・`MaybeT`
  (`State` は GHC と同じく遅延の版を既定にし、正格の版も置く)。
- mtl: `MonadState`・`MonadReader`・`MonadWriter`・`MonadError`・`MonadIO` (関数従属つき) と持ち上げのインスタンス。
- クラスの機能の残り: `(->) r` のインスタンス (`MonadReader r ((->) r)`)、クラスの変数でないスーパークラスの制約の引数
  (`FlexibleContexts`。今は E0001)、要求のスーパークラスを通した改良 (GHC は使う)。
- 変換子を重ねたときにクラスの特殊化が最後まで届くかを確かめ、1 層の費用を `zerocost` の組で固定する。
- transformers / mtl は BSD-3。写さずに書くか、写すならライセンスの表記を残す。

## 作業内容

- [ ] ライブラリのモジュール
- [ ] 足りないクラスの機能
- [ ] 費用の計測

## 受け入れ条件

- [ ] mtl を使うプログラム (状態・読み取り・書き込み・例外の組み合わせ) が `import` を変えずに GHC と同じ出力
- [ ] 1 層の `StateT s IO` のループが、手書きの状態の受け渡しと同じ費用 (`same-cost-as`)
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

