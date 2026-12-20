# BUG-0121: `impl` の変数の種の精緻化 (部分集合型) が、インスタンスを使う所で証明も検査もされない

- 状態: todo
- 重大度: major
- 発見箇所: FEAT-0307 のレビュー (Phase 1-4 Unit D1)
- 関連: FEAT-0307, FEAT-0305, FEAT-0234

## 現象

`impl` の値の変数の種を部分集合型にすると (v2 の `impl[many n : refined(x : Int | x > 0), …]`、legacy の
`impl {n : {x : Int | x > 0}} -> …`)、メソッドの中では精緻化が成り立つと仮定される (`divNZ 100 n` が通る) が、インスタンスを
使う所では精緻化を証明も検査もしない。`n` が 0 の所でインスタンスを使っても `cirka check` は (`--contracts=verify` でも
`--contracts=check` でも) エラーにならず、実行すると 0 で割る:

```text
$ cirka run --syntax=v2 Main.cirka
Main: divide by zero
```

検証が成り立たない精緻化を受け付けるので、健全性の穴である。未決事項 19 の確定 (FEAT-0307) の前から、legacy でも起きる
(spec-v0.0.6.md §1.2 の `impl {n : Int} ->` に精緻化を書いた場合)。

## 再現手順

```cirka
-- syntax: v2
module Main;

data Tagged(n : Int, a : Type) { MkTagged a; }

trait Width(a : Type) { fn width(a) -> Int; }

fn divNZ(x : Int, d : refined(d : Int | d /= 0)) -> Int { x / d }

impl[many n : refined(x : Int | x > 0), implicit a : Type] Width (Tagged n a) {
  fn width(_) { divNZ 100 n }
}

fn main() -> IO () { print (width (MkTagged 'x' : Tagged 0 Char)) }
```

```sh
cirka check --syntax=v2 Main.cirka                     # exit 0
cirka check --syntax=v2 --contracts=check Main.cirka   # exit 0
cirka run --syntax=v2 Main.cirka                       # divide by zero
```

legacy:

```cirka
data Tagged (n : Int) (a : Type) = MkTagged a

trait Width a where
  width : a -> Int

divNZ : Int -> {d : Int | d /= 0} -> Int
divNZ x d = x / d

impl {n : {x : Int | x > 0}} -> Width (Tagged n a) where
  width _ = divNZ 100 n

main : IO ()
main = print (width (MkTagged 'x' : Tagged 0 Char))
```

## 期待される動作

インスタンスを使う所で、変数に入る値が種の精緻化を満たすことを、関数の精緻化された暗黙引数 (前提条件、FEAT-0305 の
`requires`) と同じく証明し (`--contracts=verify`)、証明できなければ E0501 にするか実行時に検査する (`--contracts=check`)。
上の例では `0 > 0` が成り立たないので E0501。あるいは、それまでは `impl` の変数の種に部分集合型を書くことをエラーにする。

## 原因

(推定) インスタンスの解決 (`cirkalang-elab` の `try_solve`) は、`impl` の変数を、使う所の制約の頭との単一化で解いた値で
埋めるだけで、精緻化された種の値に印 (`primRefine`) を付けない。検査 (`cirkalang-check`) は印のある所だけを義務にするので、
使う所に義務がない。一方、メソッドの本体を辿るときは、変数の型の精緻化を仮定する (`Walker::fresh`)。

## 修正

- [ ] 回帰テストを追加 (v2 と legacy。`--contracts=verify` と `--contracts=check` の両方。成り立つ値で使う所は通る)
- [ ] 修正

## メモ

- FEAT-0307 (未決事項 19・8) の範囲外なので、修正せずに起票した。確かめたのは実行時に渡す変数 (v2 の `many`、legacy の
  種を書いた変数) だけ。消去された変数の精緻化も、メソッドの中の証明が仮定するなら同じ穴になるはずなので、修正のときに
  確かめる。
