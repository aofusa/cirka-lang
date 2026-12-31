# BUG-0347: 欄の欄を取り出す形で、再利用 (FBIP) が効かない

- 状態: done
- 重大度: major (BUG-0344 の統合で `bench/lazy-nth` の命令数が 1.103 倍。性能の門で止まる)
- 発見箇所: main + BUG-0346 + BUG-0344 の木 (857012d1) の速さの比較 52855401631。callgrind の関数ごとの数 52864992728 (診断の枝 `diag/p5-b0346-cg`)。MIR の出力 52868881866 (診断の枝 `diag/p5-b0347-mir`、BUG-0344 の木)
- 関連: BUG-0346, BUG-0344, FEAT-1055

## 現象

- BUG-0346 を載せた BUG-0344 の木で、`bench/lazy-nth` の命令数が main + BUG-0346 の 1.103 倍 (4,204,246,894 → 4,637,245,902)。壁時計は 1.039 倍。
- 増えた命令の約 9 割は割り当てと解放。`cirka_alloc` の呼び出しは 15,000,017 → 17,000,014 回、`cirka_free_raw` は 4,000,000 → 6,000,000 回。増えた分はすべて `mapS` のサンク (`mapS$w$c$w$thk4$thk`) から。main + BUG-0346 の同じサンクは、どちらも 0 回。
- main のサンクは、消費した Cons と `Lazy#` の箱の区画を、結果の Cons (24 バイト) と `Lazy#` (16 バイト) に再利用する (IR に `alloc.reuse` の道がある)。BUG-0344 の形のサンクには再利用の道がない。

## 再現手順

`bench/lazy-nth` を含む BUG-0344 の木で、CI の速さの比較 (`ci-bench`) を流す。callgrind の出力を残す診断の枝で、呼び元ごとの `cirka_alloc` の呼び出しを数える。MIR は `core_text` の診断 (`Stage::MirOpt`) で出す。

## 期待される動作

- 構築子 y を分解し、その欄 b (構築子) の欄 c だけを使うとき、y と b がともに一意なら、後の同じ大きさの割り当てに y と b の区画を再利用する (04-memory-model.md §2.3)。
- BUG-0344 の木の `bench/lazy-nth` の命令数が、main + BUG-0346 の 1% 以内になる。

## 原因

BUG-0344 の木の `mapS` のサンクの MIR (Perceus と再利用の解析の後。52868881866):

```
fn Main.mapS$w$c$w$thk4(x1: ptr @owned, f: ptr @owned) -> ptr {
entry:
  let ev%2 = force x1
  switch ev%2 { Main.Stream.Main.Cons => alt1 }
alt1:
  let x1%3 = proj ev%2 Main.Stream.Main.Cons.f0
  dup x1%3
  let x1%4 = proj ev%2 Main.Stream.Main.Cons.f1
  switch x1%4 { Lazy.Lazy# => alt2 }
alt2:
  let x1%5 = proj x1%4 Lazy.Lazy#.f0
  dup x1%5
  drop ev%2
  let (r, r%1) = call Main.mapS$w$c$w(f, x1%3, x1%5)
  let con%8 = alloc Lazy.Lazy#(r%1)
  let con%9 = alloc Main.Stream.Main.Cons(r, con%8)
  ret con%9
}
```

- (a) 再利用の解析 (`crates/cirka-mir/src/reuse.rs` の `reuse`) は、`drop x` の x の構築子を、同じブロックの `proj`・`alloc` か、そのブロックに入る `switch` の腕で知る。検証器も同じ規則で、辺ごとに既知の構築子を消す (`verify.rs` の `State::known`)。`drop ev%2` は `alt2` にあり、`alt2` では `ev%2` が Cons と分からないので、Cons の割り当てと組にならない。
- (b) `Lazy#` の箱 `x1%4` そのものは drop されない (Perceus は中の `x1%5` を dup して `ev%2` を drop する)。なので `Lazy#` の割り当てと組になる drop がない。
- main の形では箱が仮引数なので、箱の `case` と Cons の `case` が、それぞれ「欄の dup → drop」の形になり、両方の drop が割り当てと組になる。BUG-0344 の 3 段目の worker/wrapper が `Lazy (Stream a)` の仮引数を中身に開いたので、箱を開く `case` が呼び先から呼び元 (サンク) に移り、この形になった。
- 同じ形は v003/lazy_stream に 9 か所ある (`mapS`・`filterS`・`sieve` のサンク 6 か所は割り当てが後に続く。`nth`・`takeS`・`filterS` の worker 3 か所)。`filterS`・`sieve` のサンクは、頭 (`Int` の箱) を `Lazy#` の `case` の後のブロックで借用の `proj` に使うので、`drop y` を前のブロックへ動かすことはできない。

## 修正

- [x] (A) 前のブロックがただ 1 つ (自分ではない) のブロックは、前のブロックの終わりの既知の構築子を引き継ぐ (`switch` の腕の分は今までどおり足す)。検証器 (`verify.rs` と参照の `verify/reference.rs`) と再利用の解析で同じ規則にする。合流のブロック (ループの入口を含む) は今までどおり空から始める。設計は 06-ir.md §2.3 と ADR-424。
  検証器の既知の構築子は所有の数と同じ永続の写像 (`VarMap`) に持ち、長い鎖でも写しは O(1)。再利用の解析は前のブロックがただ 1 つの関係の木 (`reuse::Forest`) を深さ優先でたどる
- [x] (B) `drop y` の直前の dup の列に、b (y の欄、構築子) の欄 c の `dup c` があり、b がほかで dup も drop もされず、同じブロックの後に b の大きさの割り当てがあるときは、`dup c; drop y` を `dup b; drop y; dup c; drop b` にしてから組を作る。b の大きさの割り当てがないときは変えない (BUG-0346 の入れ子の drop の特殊化のまま)。
  実装は `reuse::split_nested`。b の使い道は `proj` の対象と `switch` の被検査値だけで、`drop y` より前 (同じブロックの前か、前のブロックがただ 1 つの鎖の上) に限り、`y` の欄を書き換える `set` がないこと。数の議論は 04-memory-model.md §2.3
- [x] 試験: 検証器 (前が 1 つのブロックで作るトークンを受け付け、合流のブロックでは今までどおり誤り。2 つの検証器が同じ結果)、再利用の解析の単体 (形と、条件が合わない形を変えないこと)、実行 (y と b の一意・共有の組み合わせ。リーク検査と valgrind)。
  検証器: `verify::tests::reuse_token_in_a_block_with_one_predecessor`・`reuse_token_in_a_join_has_no_size`・`known_constructors_do_not_flow_back_into_a_loop_header`・`known_constructor_from_the_predecessor_checks_a_proj` (どれも `verify_module` で参照の検証器と比べる)。
  再利用の解析: `tests::nested_drop_is_split_when_the_box_can_be_reused` (ブロックをまたぐ形。3 つの場合の再利用 5 回、Perceus からやり直しても漏れなし)・`nested_drop_is_split_in_one_block`・`nested_drop_stays_without_an_allocation_of_the_box_size`・`nested_drop_in_a_join_gives_no_token_for_the_cell`。
  実行: `tests/mir/run/nested_fields_split.mir` (分割後の形を手書き。往復の試験は dup/drop を消して Perceus と再利用の解析で作り直す)
  分割しない・別の形に分割する場合 (再利用の解析の単体): b がほかで dup される (`nested_drop_is_not_split_when_the_box_is_dupped`)・y の欄への `set` (`nested_drop_is_not_split_after_a_set_on_the_cell`、形だけ)・b の大きさの唯一の確保を前の drop が取る (`nested_drop_is_not_split_when_an_earlier_drop_takes_the_allocation`)・y と b が同じ大きさで確保が 2 つ (前の確保が y、後が b。`nested_drop_of_the_same_size_gives_the_first_allocation_to_the_cell`)・箱が 2 つで確保が 2 つ・1 つ (dup の順に取る。`nested_drop_with_two_boxes_splits_both`・`nested_drop_with_two_boxes_and_one_allocation_splits_the_first`)・c を 2 回 dup (分割後も検証器を通り漏れなし。`nested_drop_with_a_field_dupped_twice_stays_balanced`)。
  検証器の端の場合 (2 つの検証器を比べる): `switch` の 2 つの腕が同じブロックへ (事実は引き継ぎ、腕の事実はなし。`two_arms_into_one_block_carry_the_facts_but_no_arm_fact`)・入口への `jump` (入口は引き継がない。`a_jump_back_to_the_entry_carries_nothing`)・入口から届かない前が 1 つの鎖と、届かない前を持つ合流 (`single_predecessors_unreachable_from_the_entry`)・前のブロックが別の変数の多腕の `switch` で終わる (各腕がほかの変数の事実を引き継ぐ。`every_arm_of_a_single_predecessor_inherits_the_other_facts`)
- [x] BUG-0346 の上で全体の実行・IR の門・速さの比較。BUG-0344 と合わせた木で、`bench/lazy-nth` の命令数が main + BUG-0346 の 1% 以内

## メモ

- 2026-12-31: (A)・(B) と試験を実装 (ビルドと試験は CI で行う)。`tests/mir/perceus/` の出力 (`.out`) は変わらない見込み: (A) で新たに既知になる `drop` は `sibling_fields` の `bump2` の `drop w` だけで、同じ大きさの確保が後になく、(B) の形もそこだけで `b` の大きさの確保がない。
- 2026-12-31: 起票。呼び出しの回数は、callgrind の出力 (`--dump-instr=no --dump-line=no`) の `calls=` の行の回数を、呼び元と呼び先の組ごとに足したもの。9 か所は `diag/p5-b0347-mir` の MIR (`mir-opt`) を、`drop y` の直前の dup の列に「y の欄の欄」があるかで数えた。
- 2026-12-31 完了。BUG-0346 と一緒に main に入った (b507283b)。全体の実行 52888068097 (Windows・macOS を含む) は緑。IR の門 52883251608 は、BUG-0346 の門 52858264990 と比べて release が −2,862,809 バイト (214 本が小さく、3 本が大きい)、サンクの変化と IRSEEDLOST はない。速さの比較 (基準 main d7760514) は、1 回目の 52885665818 で `spectral-norm.achc-plain` に印 (壁時計 1.099、命令数 1.000) が付いたが、2 回目の 52898074262 では 0.990 で印なし (機械の揺れ)。BUG-0344 と合わせた木 00114621 の速さの比較 52887418375 (基準 b507283b) で、`bench/lazy-nth` の命令数は 1.0017 倍 (BUG-0347 の前の 52855401631 では 1.103 倍)。基準の命令数 4,204,246,894 は main + BUG-0346 (e40a422b、52855401631 の基準) と同じなので、1% 以内を満たす。
