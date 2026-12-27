# BUG-0204: クロスビルドの検査が、スライスが自分のプログラムであることまでは確かめない

- 状態: done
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

- [x] 回帰テストを追加 (自己試験と `tests/cross_build.rs`: 文のないスライス、ファイルを超える fat の項、fat64、thin): 自己試験に fat32/fat64/thin の良い・文なし・他方の文・項が末尾を超える場合を足した。
- [x] 修正 (`program_problem` が自分の文も求める。`off + length <= len(data)` を確かめる): `program_problem` が自分の文を求め、fat の項は長さ 0 とファイル超えを `macho_slice` の前に断る。

## メモ

- 2026-12-25 統合の前に直さなかった理由: 自分の文を求めると、`tests/cross_build.rs` の Mach-O の部品 (`macho()`) と自己試験の
  部品がプログラムの名前を知る必要があり、検査を通す部品をすべて直すことになる。入れ替わり (実際に起きた不具合) は今の検査で見つかり、
  作り直した成果物は Mac で 118 実行すべて通った (BUG-0203)。直すときは、実際の成果物 (CI の `cross-macos`) で、両方のスライスが
  自分の文を持つことも確かめる。
- 2026-12-27 修正: `scripts/check-cross-artifacts.py` (`program_problem`、`check_macho`) と自己試験。`tests/cross_build.rs` は
  Mach-O の部品に `macho_text`・`macho_of`・`fat64` を足し、成功を期待する既存の試験もすべて各スライスに自分の文を入れた。
  新しい試験: `the_checker_finds_a_slice_with_no_usage_text`、`the_checker_finds_a_fat_entry_past_the_end_of_the_file`、
  `the_checker_accepts_fat64_and_thin_files_with_their_own_text` (`the_checker_finds_a_slice_of_the_other_compiler` も自分の文を持つ部品に直した)。
  未了: CI の misc シャードと `cross-macos` (実際の universal2 の成果物が新しい規則を通ること) の確認、状態を `done` にすること。
- レビュー (review 35) の指摘で、長さ 0 の項とファイルを超える項を別の文にした (bfebffbd)。
- 実際の成果物: CI の `cross-macos` (run 51787384315、2026-12-25) の `cirka`・`achc` を新しい検査に通した。どちらも通り、4 つのスライスが
  どれも自分の使い方の文だけを持つ (もう一方の文はない)。fat の項はすべてファイルの中にある。コンパイラは変えていないので、
  クロスビルドはやり直していない。
- CI (2026-12-27):
  - run 52052227818 (bfebffbd、lint・misc): fmt・clippy が通り、misc は 170 件が通って 1 件が失敗した。書き直した
    `the_checker_finds_a_slice_of_the_other_compiler` が両方のスライスを入れ替えていたので、検査が先に x86_64 のスライスを報告した。
    BUG-0203 と同じく arm64 のスライスだけを入れ替える形に戻した (c7ff849c)。
  - run 52054958667 (c7ff849c、lint と misc の `the_checker`): fmt・clippy・検査の試験 11 件が通る。
