# BUG-0250: 型検査が、テストのブロックの閉じた計算を実行して、メモリを使い尽くす

- 状態: todo
- 重大度: major
- 発見箇所: FEAT-0325 (ダンジョン) の CI (games-1、fcab32a5) (2026-12-25)
- 関連: FEAT-0325, BUG-0214, BUG-0116, spec-v0.1.0.md §4.1 (燃料)

## 現象

`cirka lint` と `cirka test` が、ダンジョンのライブラリ (`apps/games-core/dungeon`) とその CUI (`.../dungeon/cui`) で、
CI のコンテナのメモリの上限 (マシンのメモリより 2 GiB 少ない、約 14 GiB。BUG-0214) に達して止められる (終了コード 137)。
同じ木の `cirka build` (テストのブロックを型検査しない) は通り、CUI の 21 のケースも動く。上限のなかった実行 (dungeon-1) では、
ダンジョンを始めて 26 秒でランナーごと落ちた。

`cirka lint` は、ファイルごとに `TestMode::Check` で名前解決し、型検査 (`elaborate_in`) する (`crates/cirkalang-lint/src/lib.rs`)。
差は、テストのブロックを型検査するかどうかだけである。

## 再現手順

ダンジョンのテストは、閉じた引数でゲームを動かす。たとえば CUI の

```
match step (startGame 1 5 False "heart") "ll" False { MkReply g out more => ... }
step (startGame 1 5 False "cell") (S.fromChars (map chr (fill 2500 120))) False
```

と、`Dungeon/Game.cirka` の「320 ターンで飢える」などのテスト。

```sh
cirka lint apps/games-core/dungeon      # メモリを使い尽くす
cirka build apps/games-core/dungeon/cui # 通る
```

## 期待される動作

型検査は、型が依存する所でだけ項を評価する。どの型も依存しない計算 (テストの閉じた引数でのゲームの実行) を型検査中に実行しない。
閉じた引数の呼び出しの検査の費用は、開いた引数の同じ呼び出しと変わらない。評価が要る所では、時間もメモリも燃料で抑えられ、
燃料が尽きれば E1220 になる。

## 原因 (推定。修正の単位で確かめる)

- `cirkalang-elab` の評価器 (`eval.rs`) の `case` は、大域の定義を頭に持つ被検査項を `whnf` で簡約する (`not (primEqInt 2 0)` のため)。
  `unfold` は定義の展開 1 回に燃料を 1 使い、燃料は定義ごとに 1,000,000 (spec §4.1)。
- `elab_let` は束縛の値を評価する。閉じた引数の呼び出しが場合分けに出会うと、定義の展開を燃料の限りまで続ける。
- 燃料は展開の回数だけを数え、評価が作る値 (配列・記録・文字列・閉包の環境の写し) の大きさを数えない。

## 修正

- [ ] 回帰テストを追加
- [ ] 修正

## メモ

- 診断の実行 diag-3 (燃料を 50,000 にした木) の結果を、修正の単位に渡す。
