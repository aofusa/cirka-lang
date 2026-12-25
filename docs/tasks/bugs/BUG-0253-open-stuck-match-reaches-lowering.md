# BUG-0253: 実行時の変数で止まった場合分けを型の引数に書くと、降ろす段が内部の誤り (case on a non-variable) で止まる

- 状態: todo
- 重大度: minor
- 発見箇所: BUG-0250 の 4 回目の修正の独立レビュー (2026-12-25)
- 関連: BUG-0250, BUG-0026, ADR-322

## 現象

- インスタンスの多重度のある引数 (`impl[many n : Int, …]`) が、実行時の変数で止まった場合分けを受け取ると、推敲の結果にその場合分けが
  そのまま入る。場合分けの対象が変数でないので、降ろす段 (`crates/cirkalang-lower/src/lib.rs` の 929 行付近) が
  `internal compiler error: lowering: case on a non-variable in lowering` で止まる。
- BUG-0250 の 4 回目の修正は、閉じた呼び出しで止まった場合分けだけを選ぶ (`Ev::quote`)。開いた (変数を含む) 場合分けは選べないので残る。
  BUG-0250 より前からある。

  ```
  data Tagged(n : Int, a : Type) { MkTagged a; }
  trait Width(a) { fn width(a) -> Int; }
  impl[many n : Int, erased a : _] Width (Tagged n a) { fn width(_) { n } }

  fn f(k : Int) -> Int { width (MkTagged True : Tagged (if k < 5 then 1 else 2) Bool) }
  ```

## 再現手順

上のプログラムに `main` を足して `cirka build` する。

## 期待される動作

- 型の検査を通るプログラムはコンパイルできる。降ろす段は、変数でない対象の場合分けを、新しい変数に束縛してから照合する
  (または推敲が結果に入れる前に束縛する)。
- 回避: `let m = if k < 5 then 1 else 2` と束縛してから `Tagged m Bool` と書く。

## 原因

値を項に読み戻すとき、止まった場合分けの対象 (変数でない式) がそのまま `case` の対象になる。降ろす段は対象が変数の `case` しか受け付けない。

## 修正

- [ ] 回帰テストを追加
- [ ] 修正

## メモ
