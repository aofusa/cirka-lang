# BUG-0129: 長いリストのリテラルで、Core から MIR への変換の時間とメモリが大きい

- 状態: done
- 重大度: major
- 発見箇所: BUG-0069 の計測 (2026-12-24、BUG-0069 の修正 3e8769a と修正の前 bb451a2 のリリースビルド、Docker)
- 関連: BUG-0069, BUG-0128, BUG-0193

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

`lower.rs` そのものではなく、変換が最初に呼ぶ解析 `cirka_core::ww::whnf_params` (`params_at_calls` の `CallWalk`) が 2 乗だった。

- CirkaLang の Core では、リストのリテラルの各セルの欄が `let!` で束縛される (`cirkalang-lower` の `con_app` と `wrap`)。
  後ろのセルは前のセルの `let!` の右辺に入るので、n 要素のリテラルは n 段の入れ子の `let!` になる。
- `CallWalk::expr` は、`let!`・値の `let`・unboxed の仮引数のラムダ・`case` のたびに、評価済みの変数の集合 `env` を写して
  (`env.clone()`) 束縛子を足していた。k 段目の写しは約 k 要素。
  n 要素で写す要素は合わせて約 n² (1 段に `let!` が 2 つ)。右辺を歩く間に残る写しは約 n²/2 要素で、40,000 要素では
  8 億要素になる。7.1 GB の最大 RSS はこの写しと見る。
- `whnf_results` は中で `whnf_params` をもう一度計算していたので、変換は同じ歩きを 2 回していた。
- `lower.rs` の各段の仕事は、この形の入力では定数だった (読んで確かめた):
  - `let!` の鎖は 1 つの関数の中で `whnf` と `let_` が順に下り、`Env` は写さずに足すだけ。
  - 述語 (`builds_now`・`safe_now`・`builds_value`) は、遅延の欄が 1 つでもあれば部分木を歩かない (`Cons` の欄は遅延)。
    `I#` の欄はリテラルだけを見る。
  - 遅延の `let` (aCHC の形) では各段がサンクになる。自由変数 (`raw_fv`) は BUG-0070 の覚えで 1 回だけ歩き、
    `lifted_env` が写すのはその関数の小さな `Env` だけ。`type_of` は `let` の本体だけを下る。
  - ただし正格の `let!` の鎖で要素が関数やサンクになるとき (`[\x => x + 1, …]` など) は、`lifted_env` が外側の段の
    束縛をすべて持つ 1 つの `Env` を歩くので、時間だけが 2 乗になる (写すのは `Known` の要素だけで、記憶は増えない)。
    独立レビューで見つけ、BUG-0193 に加えた。
  - 名前 (`fresh_name`) は BUG-0070 で長さが抑えてある。
- 別の形 (深い `case` の鎖) の 2 乗は BUG-0193 に起票した。

## 修正

- [x] 回帰テストを追加 (仕事の量か、作る値の数を数えるテスト。時間では確かめない)
- [x] 修正

- `CallWalk` は集合を 1 つだけ持ち、束縛子を足して歩き、出るときに取り除く (`expr_with`。もとからあった要素は残す)。
  元のコードは要素を足すだけなので、どの部分木で見える集合も前と同じで、結果の表は変わらない。
  `whnf_params` と `evaluated_params` (Core の最適化の worker/wrapper も使う) の両方に効く。
- `whnf_results_with` を加え、変換は計算済みの `whnf_params` を渡す (歩きは 1 回)。
- 仕事の数 (`Lowerer::work`、`lower_program_counted`): 変換の述語と自由変数の歩きが訪ねた節、写した `Env` の要素、
  `whnf_params` の歩きが訪ねた節と集合に足した要素。テストだけが読む。
- テスト (`cirka-mir` の `tests.rs`):
  - `list_literals_lower_in_linear_work`: 2,000 要素と 4,000 要素のリテラル (`let!` の形と遅延の `let` の形) を変換し、
    仕事が 2.2 倍以下であることを確かめる。
  - `long_list_literal_lowers`: 20,000 要素のリテラルを変換し、かかった時間と仕事を CI のログに出す (時間は確かめない)。
- 出力の MIR は変わらない: 変えたのは解析の歩き方だけで、`whnf_params` と `whnf_results` の表は同じ。

## メモ

- 計測の生の数字は BUG-0069 の「計測 (修正後)」にある。
- 数えた仕事 (読んで数えた値。CI の実行で確かめる):

  | 入力 | 修正の前 | 修正の後 |
  |------|------|------|
  | `let!` の形、2,000 要素 | 4,014,002 (n² + 7n + 2) | 18,002 (9n + 2) |
  | `let!` の形、4,000 要素 | 16,028,002 (比 4.0) | 36,002 (比 2.0) |
  | 遅延の `let` の形 | 約 n²/2 の写しが乗る (比 約 4) | 線形 (比 約 2) |

  修正の前の数は、数えた `whnf_params` の 1 回分だけ。`whnf_results` の中のもう 1 回は数えていない。
- 時間とメモリは、Docker のリリースビルドで測り直す (20,000 要素の `cirka check` と 40,000 要素の `cirka build -O2`)。
