# BUG-0055: 診断がインスタンスの頭部を内部の形で表示する (多引数クラスの `#MP3`、括弧のない型の適用)

- 状態: done
- 重大度: minor
- 発見箇所: BUG-0054 の確認 (GHC のテストスイートの typecheck/tcrun028 の W0613)
- 関連: FEAT-0118, FEAT-0143

## 現象

W0613 (実装のないメソッド)・E0612 (重複するインスタンス)・E0608 (GND のスーパークラス) の文言が、インスタンスの頭部を
クラス名と頭部の型を並べて表示する。多引数クラスでは頭部が内部の形 (引数をまとめた型構築子 `#MP3`) のまま出て、1 引数
クラスでは引数を持つ型に括弧が付かない。

```
warning[W0613]: no explicit implementation for `ccat` in the instance `ConcatPS #MP3 Id a a`
warning[W0613]: no explicit implementation for `name` in the instance `Box Either e`
```

## 再現手順

```sh
achc check tests/achc/diff/instance_heads.hs
achc check tests/achc/typeck/fail/instance_heads.hs
```

## 期待される動作

書いた形 (`ConcatPS Id a a`、`Box (Either e)`) で表示する (制約の表示 `show_pred` と同じ)。

## 原因

4 か所の文言が `short(class)` と `show(head)` を並べていた。多引数クラスの頭部はまとめた 1 つの型 (ADR-036) なので
`show` がその内部の形を表示し、1 引数クラスの頭部の型は括弧なしで表示されていた。

## 修正

- [x] 回帰テストを追加 (`tests/achc/diff/instance_heads.hs` と `.warn`、`tests/achc/typeck/fail/instance_heads.hs`)
- [x] 修正

## メモ

- 4 か所 (E0612 の 2 か所、W0613、GND のスーパークラスの E0608) を、制約と同じ表示 (`show_pred`: 多引数クラスの引数を
  並べ、空白を含む型に括弧を付ける) にした。関数従属の E0626 と解決の深さの E0627 は、もとから同じ表示。
- 既存の期待出力 (`gnd_superclass.stderr`、`exc_runtime_texts.warn`) は頭部が型構築子だけなので変わらない。
