# FEAT-0143: FunctionalDependencies と制約ソルバの改良

- 状態: todo
- トラック: aCHC
- マイルストーン: H5 高度な型システム (CirkaLang v0.0.4 の後)
- 優先度: P1
- 依存: FEAT-0110
- 設計: [14-achc-advanced.md](../../design/14-achc-advanced.md)

## 概要

MPTC の関数従属による improvement、RankNTypes の完全対応。

## 作業内容

- [ ] 関数従属の検査と improvement
- [ ] RankNTypes (注釈による検査モードの拡充)

## 受け入れ条件

- [ ] mtl 風の型クラスを使う例のテスト
- [ ] `Control.Exception` の `mask (\restore -> restore act)` と、ランク 2 の型注釈を持つ関数を `mask` に渡す形が型検査を通る
      (FEAT-0145 の手順 6 で E0601 になった。どちらも `(forall a. IO a -> IO a) -> IO t` の照合で、型の中にメタ変数があると
      一致しない。誤りの文言は同じ型を 2 回表示する)
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

