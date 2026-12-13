# BUG-0082: 型の別名で書いた洗練型が、値の検査にも仮定にも使われない

- 状態: todo
- 重大度: critical
- 発見箇所: FEAT-0306 (項目 1 のレビュー。`hs : List (nz -> Int); hs = gs`)
- 関連: BUG-0074, BUG-0080, FEAT-0306, FEAT-0232

## 現象

洗練型の別名 (`nz : Type; nz = {d : Int | d /= 0}`) で書いた型は、洗練のない型として扱われる。

- 値を `nz` に照合しても印 (`primRefine`) が付かず、何も検査されない: `x : nz; x = 0` も、`f : nz -> Int` への `f 0` も
  診断なしに通る。
- 逆に、`nz` 型の変数の洗練は検査器が仮定しない: `f d = divNZ 10 d` は「cannot prove the refinement `d /= 0`」になる。
- ところが単一化は別名を展開するので、`nz` は `{d : Int | d /= 0}` と同じ型になる。データ型の引数を通すと、検査されない
  値が洗練された値として通り、受け取った側が洗練を仮定する: 下の 2 つ目の例 (`xs : List nz; xs = [0]` を
  `List {d : Int | d /= 0}` の仮引数に渡す) は `--contracts=check` でも診断なしに通り、0 で除算する (SIGFPE、終了コード 136)。
  洗練型だけで書いたプログラムで、BUG-0080 (`List Int` を洗練型のリストとして渡せる緩さ) とは別に起きる。同じ仕組みで
  `Data.Array.index` の添字は範囲外を読みうる (メモリ安全の違反)。FEAT-0306 の項目 1 の前から (`check_refined` は `force`
  だけで型を見る)。

洗練型を名前で書く利用者には、書いた洗練が検査されないことも分からない。

推敲器の厳密な単一化 (ADR-158) は、関数の型の中の洗練を片方だけ別名で書いたもの (`List (nz -> Int)` と
`List ({d : Int | d /= 0} -> Int)`) を、別名を展開して同じ型とみなしていた。`nz` に照合する値には印が付かないので、洗練
された仮引数を持つ関数が検査なしに `0` を受け取った (FEAT-0306 のレビュー。`hs = gs` の後の `h 0` が 0 で除算)。これは
FEAT-0306 で、別名を展開せず違う型 (E1200。別名の注付き) にして塞いだ (`fail/refine/refined_function_alias`)。

## 再現手順

```cirka
module Main

nz : Type
nz = {d : Int | d /= 0}

f : nz -> Int
f d = divNZ 10 d

x : nz
x = 0

main : IO ()
main = printInt (f 0 + x)
```

```sh
cirka check Main.cirka   # f の本体は E0501 (d /= 0 を仮定しない)。x = 0 と f 0 は検査されない
```

```cirka
module Main

nz : Type
nz = {d : Int | d /= 0}

xs : List nz
xs = [0]

g : List ({d : Int | d /= 0}) -> Int
g ds = sum (map (divNZ 10) ds)

main : IO ()
main = printInt (g xs)
```

```sh
cirka check Main.cirka                   # 診断なしに通る
cirka run --contracts=check Main.cirka   # 0 で除算する (SIGFPE。終了コード 136)
```

## 期待される動作

別名の中の洗練型も、直接書いた洗練型と同じに扱う: `x = 0`・`f 0`・`xs = [0]` は E0501 (成り立たない)、`f` の本体は
`d /= 0` を仮定して通る。

## 原因

洗練型を見つける所 (`Elab::check_refined`、強制子の計画の `Ev::refinement`、検査器の束縛 (`fresh`)) が、`force` だけで型を
見て、別名 (本体を持つ定義) を展開しない (12-cirkalang.md §9.1 の設計判断 27。FEAT-0306 の設計の §7 Q10 の案 a)。

## 修正

- [ ] 回帰テストを追加 (上の 2 つの例。`verify` と `check`、別名を入れ子にしたもの)
- [ ] 修正

案: 洗練型を見つける所で、型の別名を展開してから洗練を探す (FEAT-0306 の設計の §7 Q10 の案 b)。そのうえで厳密な単一化
の別名の展開を戻す。Phase 1-4。

## メモ

- FEAT-0306 の項目 1 のレビューで見つけた。項目 1 では関数の型の中の別名の穴 (上の `hs = gs`) だけを E1200 で塞ぎ、別名を
  見ないことはそのままにした (設計の決定 10: 洗練は `force` だけで探す)。
- 起票の時 (05df8c3) は「どちらの向きでも洗練を使わないので健全性は損なわない」として major にしたが、2 つ目の例のとおり
  データ型の引数を通して検査されない値が洗練された値として通るので critical に直した (レビューの勧めのとおり)。
