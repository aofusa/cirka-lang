# BUG-0114: インスタンスの解決が洗練型を基の型として照合し、洗練された実装が洗練のない目標に答える

- 状態: todo
- 重大度: critical
- 発見箇所: FEAT-0307 Phase 1-4 Unit S1 (BUG-0080・BUG-0082 の修正) のレビュー
- 関連: BUG-0081, BUG-0121, BUG-0080, FEAT-0307

## 現象

トレイトの実装の頭に洗練型を書くと (`impl Consume ({d : Int | d /= 0})`)、その実装は洗練のない目標 (`Consume Int`) にも
選ばれる。メソッドの本体は仮引数の洗練 (`d /= 0`) を仮定するので、洗練を満たさない値が検査なしにメソッドに渡る。
`--contracts=verify` (Z3 あり) でも `check` でも診断なしに通り、`divNZ` の証明済みの除算 (`primDivProved`、検査なし) が
0 で除算する。下の 1 つ目は未定義の値を印字して終了コード 0 で終わる (実行ごとに値が変わる):

```text
$ cirka run Main.cirka
12653242089488
$ cirka run --contracts=check Main.cirka   # 実行時の検査も入らない
14850788950032
```

逆向きも同じ: 制約の引数に洗練型を書くと (`Dflt (List {d : Int | d /= 0})`)、洗練のない実装 (`impl Dflt (List Int)`) が
その目標を解き、受け取った側は要素の洗練を仮定する。下の 2 つ目は `verify` でも `check` でも SIGFPE で終わる (終了コード
136)。効果の `Has` の解決 (`effect_rel`) も同じ仕組みで、読んだ
範囲では `Has (Reader {d : Int | d /= 0}) es` が `Reader Int` の handler の `here` で解かれる。

## 再現手順

```cirka
module Main
trait Consume t where
  consume : t -> Int
impl Consume ({d : Int | d /= 0}) where
  consume d = divNZ 10 d
main : IO ()
main = printInt (consume 0)
```

```cirka
module Main
trait Dflt t where
  dflt : t
impl Dflt (List Int) where
  dflt = 0 :: Nil
firstNZ : Dflt (List ({d : Int | d /= 0})) => List ({d : Int | d /= 0})
firstNZ = dflt
main : IO ()
main = case firstNZ of
  Nil => printInt 1
  (d :: _) => printInt (divNZ 10 d)
```

```sh
cirka check Main.cirka                   # どちらも診断なしに通る
cirka run --contracts=check Main.cirka   # どちらも 0 で除算する
```

(FEAT-0307 Phase 1-4 の 677ccba で確かめた。)

## 期待される動作

インスタンスの照合で洗練を比べる。洗練のない目標に洗練された実装を選ばず、洗練された目標を洗練のない実装で解くのは、
トレイトのメソッドが型の値を作らない (`Eq`・`Ord`・`Show` のように受け取るだけの) 場合に限る。案:

- 当面: 実装の頭と、型に書いた制約の引数に、洗練型 (別名で書いたものも) を書くことを、位置付きの診断で拒む。
- 本来: インスタンスの照合 (`match_val`・`effect_rel`・`head_key`・`overlaps`) で、whnf の前に洗練の層
  (`Ev::refinement`) を比べる。両側に洗練があれば基の型と述語を比べ、片側だけなら一致しないとする (照合の変数は除く)。
  BUG-0081 の「基の型だけを取るメタ変数」(メタ変数を通る目標は洗練を持たなくなる) と合わせて設計する。単に厳密にすると、
  洗練された値を受け取るだけのメソッド (`show`) の目標が解けなくなるので、トレイトが型の値を作るかどうかで分ける必要がある
  (§9.1 の未決事項 28)。

## 原因

`{x : A | p}` は `A` に簡約される型 `subsetOf A p` (spec-v0.0.4.md §3) で、インスタンスの解決は照合の前に型を whnf する:

- `search` (`crates/cirkalang-elab/src/elab/traits.rs`) が目標の引数をすべて whnf する。
- `head_key`・`impl_key` は whnf した頭で目標と実装を引き、`match_val` は照合の各段で両側を whnf する。`effect_rel` も同じ。
- whnf は `subsetOf A p` を `A` にする (`eval.rs` の `prim_reduce`、`(Prim::Subset, 2) => args[0]`)。
- `impl_sig` は実装の頭の洗練を拒まない。

検査器 (`cirkalang-check`) は印 (`primRefine`) からしか義務を作らず、実装が分かっているメソッドの呼び出しは呼び出しとして
記録するだけ (`walk.rs`)。推敲器はメソッドの仮引数の型を `Int` と見るので、呼び出す所に印を付けない。

## 修正

- [ ] 回帰テストを追加 (上の 2 つと `Has` のもの。legacy と v2、`verify` と `check`)
- [ ] 修正

## メモ

- FEAT-0307 Phase 1-4 Unit S1 のレビュー (独立した 2 本のうちの 1 本) で見つけた。S1 の前から (S1 は `traits.rs` を整数
  リテラルの既定 (`Goal::Int`) の所しか変えていない)。S1 の修正の範囲外 (インスタンスの解決の設計の変更) なので分けた。
- BUG-0081 の修正 (制約を持つ暗黙の引数のメタ変数を基の型だけにする) は、メタ変数を通らない洗練 (実装の頭、型に書いた制約の
  引数) を塞がない。
- BUG-0121 (`impl` の変数の種の洗練を、インスタンスを使う所で示さない。FEAT-0307 Phase 1-4 の Lane D のブランチで起票)
  とは別の仕組み。
- BUG-0080 の「緩く比べるもの」の前提 (検査器の仮定する洗練はどこかで示されたか検査されたもの) は、これが直るまで成り立た
  ない。
