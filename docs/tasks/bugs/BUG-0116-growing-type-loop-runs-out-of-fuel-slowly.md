# BUG-0116: 引数が育つ型の計算の無限ループが、燃料切れ (E1220) を報告するまでに 150 秒を超える

- 状態: todo
- 重大度: minor
- 発見箇所: FEAT-0307 Phase 1-4 Unit S2 のレビュー指摘 (インスタンスの型の検査が残りの燃料で動く) を確かめたとき
- 関連: BUG-0114, FEAT-0307

## 現象

型の計算が終わらず、再帰のたびに引数が大きくなる (`spin (S n) = spin (S (S n))`) と、`cirka check` は E1220 (燃料切れ) を
報告しないまま動き続ける (Docker の中で、legacy は 150 秒、v2 は 40 秒の時間切れで止めた)。引数が大きくならないループ
(`spin (S n) = spin (S n)`) は、どちらの構文でも約 2 秒で E1220 になる。トレイトの制約は関わらない (ふつうの型注釈
`x : spin (S Z)` でも、制約 `Dflt (spin (S Z))` でも同じ)。

## 再現手順

`q1.cirka`:

```cirka
-- syntax: legacy
module Main

spin : Nat -> Type
spin Z = Int
spin (S n) = spin (S (S n))

x : spin (S Z)
x = 1

main : IO ()
main = printInt 0
```

`q1v.cirka`:

```cirka
-- syntax: v2
module Main;

fn spin(n : Nat) -> Type {
  match n {
    Z => Int;
    S m => spin (S (S m));
  }
}

fn x() -> spin (S Z) { 1 }

fn main() -> IO () { printInt 0 }
```

```sh
timeout 150 cirka check --syntax=legacy q1.cirka   # 時間切れ (終了コード 124)
timeout 40 cirka check --syntax=v2 q1v.cirka       # 時間切れ (終了コード 124)
```

## 期待される動作

引数が大きくならないループと同じく、数秒で E1220 (`evaluation during type checking ran out of fuel`) を報告する。

## 原因

推定: 燃料 (`FUEL` = 1,000,000) は定義を展開する回数を数えるが、展開 (`Ev::unfold`) は引数の並び (`sp.clone()`) を写し、
`Val::Con` は引数を `Vec<Val>` で持つので、写しは値の深さに比例する。展開のたびに引数が構成子一つ分深くなると、燃料を
使い切るまでの仕事は燃料の二乗に比例する (約 5×10^11 個の構成子の写し)。深さ 10^6 の値の再帰的な写しと解放は、
スタックも深く使う。

## 修正

- [ ] 回帰テストを追加 (legacy と v2。数秒で E1220 になること)
- [ ] 修正

案: 値の引数を共有する (`Rc`) か、燃料を写した値の大きさに応じて減らす。評価器の値の表現を変えるので、Unit S2 の範囲の外。

## メモ

- Unit S2 のレビューの修正 (インスタンスの型ごとに燃料を満たす) の前 (e142055、制約 `Dflt (spin (S Z))` で時間切れ) と
  後 (上の再現手順) で同じ。原因と推定した写し (`Ev::unfold` の `sp.clone()`、`Val::Con` の `Vec<Val>`) は main にもある。
- 引数が大きくならないループは、制約の中でも制約の書かれた位置で E1220 になる (単体テスト
  `instance_types_have_their_own_fuel`)。
