# BUG-0129: 長いリストのリテラルで、Core から MIR への変換の時間とメモリが大きい

- 状態: todo
- 重大度: major
- 発見箇所: BUG-0069 の計測 (2026-12-24、BUG-0069 の修正 3e8769a と修正の前 bb451a2 のリリースビルド、Docker)
- 関連: BUG-0069, BUG-0128

## 現象

- 20,000 要素のリストのリテラルの `cirka check --time-passes` で、「Core to MIR」が 25.0 s かかる (BUG-0069 の修正の後)。
  修正の前の実行でも 18.5 s。同じ入力の推敲は 1.2 s。
- 40,000 要素のリストの `cirka build -O2` は 60.7 s で、最大 RSS が 7.1 GB。
  - Core の最適化は、大きすぎるので省かれた (警告が 1 つ)。
  - 「Core to MIR」が 49 s。
  - 修正の前は 300 s で打ち切った。
- 7 GB を超えるメモリは、普通の開発の計算機の記憶を使い切りうる。

## 再現手順

```sh
n=40000
{ echo "module Main;"; echo
  echo "fn f() -> List Int { [$(yes 1 | head -n $n | paste -sd,)] }"; echo
  echo "fn main() -> IO () { printInt (sum f) }"; } > list.cirka
cirka build -O2 --emit=llvm --time-passes -o list.ll list.cirka
```

## 期待される動作

Core から MIR への変換が、リストの長さにほぼ比例する時間とメモリで終わる。

## 原因

未調査。`cirka-mir` の Core から MIR への変換 (`lower.rs`) が、入れ子の深い式で 2 乗の仕事をしているか、大きな写しを
作っていると見る。

## 修正

- [ ] 回帰テストを追加 (仕事の量か、作る値の数を数えるテスト。時間では確かめない)
- [ ] 修正

## メモ

- 計測の生の数字は BUG-0069 の「計測 (修正後)」にある。
