# FEAT-0156: transformers / mtl の部分集合 (cirka-base)

- 状態: done
- トラック: aCHC
- マイルストーン: H5 高度な型システム (CirkaLang v0.0.4 の後)
- 優先度: P2
- 依存: FEAT-0143
- 設計: [14-achc-advanced.md](../../design/14-achc-advanced.md) §2.3・§2.5、[09-libraries.md](../../design/09-libraries.md)、ADR-142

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

- [x] ライブラリのモジュール (書き下ろし。GHC 9.4 に同梱の transformers 0.5.6.2・mtl 2.2.2 の公開 API に合わせた)
- [x] 足りないクラスの機能 (`(->) r` のインスタンス、FlexibleContexts のスーパークラス、要求のスーパークラスを通した改良)
- [x] 費用の計測 (`tests/achc/run/zerocost/statet.hs`。簡約器の規則を 1 つ足した)

## 受け入れ条件

- [x] mtl を使うプログラム (状態・読み取り・書き込み・例外の組み合わせ) が `import` を変えずに GHC と同じ出力
      (`tests/achc/diff/mtl_stack.hs`)
- [x] 1 層の `StateT s IO` のループが、手書きの状態の受け渡しと同じ費用 (`same-cost-as`)
- [x] テストを追加し `scripts/ci.sh` が通る

## メモ

- ライブラリ (書き下ろし。GHC 9.4 に同梱の transformers 0.5.6.2・mtl 2.2.2 の公開 API に合わせた):
  `Data.Functor.Identity`・`Data.Monoid`・`Control.Monad.IO.Class`・`Control.Monad.Trans.{Class,State(.Lazy/.Strict),Reader,
  Writer(.Lazy/.Strict),Except,Maybe}`・`Control.Monad.{State,Reader,Writer,Error}.Class`・`Control.Monad.{State(.Lazy/.Strict),
  Reader,Writer(.Lazy/.Strict),Except,Identity,Trans}`。まとめのモジュールは mtl 2.2.2 と同じく `Control.Monad` を、Writer は
  `Data.Monoid` も再エクスポートする。transformers 0.6 で足された `hoistMaybe` などは置かない (GHC 9.4 で自分で定義する
  プログラムが曖昧にならないように)。
- コンパイラ:
  - Core: 部分適用の `(->)` を型構築子 `->` (種 `Type -> Type -> Type`) とし、`mk_app` が 2 つ目の引数で関数型に正規化する
    (前は `instance Functor ((->) r)` が Core Lint の ICE)。
  - 型検査: スーパークラスの制約の引数にクラスの変数で作った型を書ける (前は E0001)。要求された制約のスーパークラスも
    関数従属の改良に使う (食い違いは、どの要求のスーパークラスかを注記する E0601)。
  - 簡約器: 遅延の `let` に束縛した辞書を分解する `case` があるとき、辞書のフィールドを束縛して既知の構築子にする。
- 費用: `tests/achc/run/zerocost/statet.hs` (1 層の `StateT Int IO` のループ、`get`・`put`・`lift`・`when`) が
  `statet_hand.hs` (状態を手で受け渡すループ) と同じ費用。簡約器の規則の前は、`MonadState Int (StateT Int IO)` の辞書
  (文脈を持つインスタンスなので、特殊化の前の簡約で使う所にインライン化される) がループの中で組み立てられ、`put` の選択が
  静的にならなかった (最適化した MIR が 2.4 倍)。`Monad (StateT Int IO)` の辞書は再帰的なのでインライン化されず、
  特殊化で定数の辞書になっていた。

