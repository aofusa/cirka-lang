# BUG-0204: クロスビルドの検査が、スライスが自分のプログラムであることまでは確かめない

- 状態: in-progress
- 重大度: minor
- 発見箇所: BUG-0203 の修正の独立レビュー (2026-12-25、a9051907)
- 関連: FEAT-0053, BUG-0203

## 現象

`scripts/check-cross-artifacts.py` の Mach-O の検査 (BUG-0203 で足した `program_problem`) は、`cirka` (`achc`) のスライスが
もう一方の使い方の文 (`usage: achc <` / `usage: cirka <`) を持てば失敗にするが、次のものは通す。

- どちらの文も持たないスライス (たとえば、第 3 のプログラムが入ったスライス)。
- fat の項の長さがファイルの終わりを超えるスライス。`data[off : off + length]` は黙って切り詰めるので、切り詰めた部分に
  もう一方の文があっても見つからない (`macho_slice` は開始位置を確かめるので、例外にはならない)。

試験 (`tests/cross_build.rs` の `the_checker_finds_a_slice_of_the_other_compiler`) は fat32 の arm64 のスライスだけで、fat64 と
thin のファイルの経路を通らない。

## 再現手順

```sh
# 自分の文もほかの文も持たない 2 つのスライスの universal2 を `cirka` という名前で置く
python3 -I scripts/check-cross-artifacts.py macos <dir>   # 「ok」になる
```

## 期待される動作

各スライスが自分のプログラムの使い方の文を持ち、もう一方の文を持たないこと。fat の項がファイルの外を指せば失敗にする。

## 原因

BUG-0203 の修正は、実際に起きた入れ替わり (もう一方の文を持つ) だけを確かめた。

## 修正

- [ ] 回帰テストを追加 (自己試験と `tests/cross_build.rs`: 文のないスライス、ファイルを超える fat の項、fat64、thin)
- [ ] 修正 (`program_problem` が自分の文も求める。`off + length <= len(data)` を確かめる)

## メモ

- 2026-12-25 統合の前に直さなかった理由: 自分の文を求めると、`tests/cross_build.rs` の Mach-O の部品 (`macho()`) と自己試験の
  部品がプログラムの名前を知る必要があり、検査を通す部品をすべて直すことになる。入れ替わり (実際に起きた不具合) は今の検査で見つかり、
  作り直した成果物は Mac で 118 実行すべて通った (BUG-0203)。直すときは、実際の成果物 (CI の `cross-macos`) で、両方のスライスが
  自分の文を持つことも確かめる。
