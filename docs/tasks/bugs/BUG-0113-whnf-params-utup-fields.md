# BUG-0113: Core の `whnf_params` が、積の合流 (UTup) の欄を評価済みと見なさない

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0306 (D12、392994a の性能の調査。`run/v007/string_search_paths`)
- 関連: FEAT-0306, FEAT-0066, FEAT-0075, FEAT-1009, BUG-0112

## 現象

積の合流 (FEAT-1009、`crates/cirka-core/src/join.rs`) は、`MkStr a b c` を返す合流を、`UTup3 a b c` を返す形に変える。
その後、元の構成子の正格な欄に入っていた値も、評価済みとは扱われなくなる。

`run/v007/string_search_paths` では、D12 によって `Data.String.slice` の周りで積の合流が働くようになった (0 → 2 回)。
その結果、`MkStr` のバイト列の欄が `UTup3` を通るようになった。

- `cirka$bytes_find_loop` (`crates/cirkalang-lower/src/support.core` 236 行) の引数 `s` が、評価済みの仮引数
  (`whnf_params`) から外れた。
- MIR は `s` に `force` を入れ、FEAT-0075 の一意化 (`crates/cirka-mir/src/uniq.rs`) が次を作る。
  - 入口の `is_value(s)` の判定
  - `cirka$bytes_find_loop$u`
  - 冷たい `$slow` と `$slow$u`

実行時には、検索 1 回ごとに、タグの判定 1 つと分岐 1 つが増える。関数は 3 つ増える。

D12 の前 (c0e4928) は、合流が働かない代わりに `slice` ごとに `I#` の箱を確保していた。全体では HEAD の方が速い
(確保 −24.7%、CPU 時間 −6.8%。FEAT-0306 のメモ)。ここに残っているのは、その上でさらに削れる分。

## 再現手順

```sh
cirka build -O2 --dump=mir-opt --build-dir=out -o ssp tests/cirkalang/run/v007/string_search_paths.cirka
grep -n 'fn cirka\$bytes_find_loop' out/*.opt.mir   # $u・$slow・$slow$u ができている
```

## 期待される動作

`cirka$bytes_find_loop` の `s` は、評価済みの仮引数のままになる。一意化の変種 (`$u` / `$slow` / `$slow$u`) は作られない。

## 原因

- `whnf_params` (`crates/cirka-core/src/ww.rs` 896 行) は `params_at_calls` で呼び出しを見る。
- `case` の選択肢で評価済みになる束縛子は、`CallWalk::expr` (1243-1257 行) が `evaluated_binders`
  (782-797 行) から得る。
- `evaluated_binders` は構成子のデータ宣言 (`p.ctor(c)`) から、正格な欄と非ボックス型の欄を選ぶ。
  `UTup<n>` にはデータ宣言がないので、空を返す。
- そのため、`UTup3` で受け取ったボックス型の欄は、元が正格な欄でも評価済みと分からない。
  MIR の下ろし (`crates/cirka-mir/src/lower.rs` 530-535・610 行) がこれに `force` を入れる。

## 修正

- [x] 回帰テストを追加する (`string_search_paths` の MIR のスナップショット、または `$slow` の数)。
- [x] 修正する。候補:
  - 積の合流が `UTup<n>` を作るとき、元の構成子の正格な欄の位置を覚え、`case .. of UTup<n> ..` の束縛子を
    評価済みとして扱えるようにする (選択肢の束縛子の印、または `UTup` の欄ごとの正格さ)。
  - 合流の各返り値が、評価済みの値 (正格な欄の値、リテラル、構成子) だけを `UTup` に入れていることを
    `params_at_calls` 自身が確かめる。

## メモ

- D12 の調査の生データ (MIR・LLVM IR のダンプ、静的・動的な数) は、`docs/artifacts/` 相当の作業領域にある。
  結論は FEAT-0306 のメモに転記した。
- **決定 (FEAT-0307 の項目 5): v0.1.0 では直さず、v0.1.X に送る。状態は `todo` のまま。**
  - minor で、安全に直せるが効果が小さい。費用は検索 1 回ごとにタグの判定 1 つと分岐 1 つ (関数が 3 つ増える) で、その経路は D12 の前より
    すでに速い (確保 −24.7%、CPU 時間 −6.8%。FEAT-0306 のメモ)。
  - 共通基盤の解析 (`cirka-core`、aCHC も使う) の変更として小さくなく、評価済みでない欄を評価済みと見なすと健全でなくなるおそれがある。
    v2 への移行の最中に入れると、移行の前後の性能と IR の差の出どころが分からなくなる。BUG-0112 と合わせて扱う方がよい。
  - 13 題材の `main` とのゲートで、直さなくても後退していないことを確かめる: 結果は、13 題材のゲート (7e20677 で計測) はすべて通り、時間を測った行は出力が `main` と一致し、LLVM IR の差分が 0 行だった (http-server は要求/s だけを比べた)。直さなくても `main` から後退していない。
  - 評価の詳細は FEAT-0307 のメモ「項目 5: BUG-0112・BUG-0113 の評価」。

- 2026-12-30 BUG-0344 の修正 (fix/p5-b0344、ADR-421) の部分 B の規則 R1 (積の結合) が、この票の症状を直す見込み: MIR の事実は結合解析 (`whnf_params_and_results_counted`) から取るので、`cirka$bytes_find_loop` の `s` が評価済みのまま残り、MIR が `force` を足さず、uniq.rs が `$u`・`$slow`・`$slow$u` の写しを作らない。回帰の試験 `string_search_loop_keeps_its_bytes_evaluated` を tests/cirkalang.rs に足した (CI の `cirkalang-rest` の分割で走る。ビルドしていない)。`whnf_params` 自身 (投機・CPR) の規則は変えない。それは FEAT-1056 である。IR の門で `string_search_paths` が小さくなるのを確かめ、CI で症状が消えたら親が閉じる。未解決: 試験が R1 に頼る前提 (MIR の関数名が `cirka$bytes_find_loop` で始まる) は CI で初めて確かめる。
- 2026-12-30 BUG-0344 の結合解析の規則 R1 (積の結合) で直した (統合の木 3e75301b)。回帰試験は `tests/cirkalang.rs` の `string_search_loop_keeps_its_bytes_evaluated`。IR の門 52830575011 で string_search_paths は 280,042 → 262,337 バイト (release)、189,949 → 176,048 (debug)。
