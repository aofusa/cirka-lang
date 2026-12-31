# BUG-0347: 欄の欄を取り出す形で、再利用 (FBIP) が効かない

- 状態: in-progress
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

- [ ] (A) 前のブロックがただ 1 つ (自分ではない) のブロックは、前のブロックの終わりの既知の構築子を引き継ぐ (`switch` の腕の分は今までどおり足す)。検証器 (`verify.rs` と参照の `verify/reference.rs`) と再利用の解析で同じ規則にする。合流のブロック (ループの入口を含む) は今までどおり空から始める。設計は 06-ir.md §2.3 と ADR-424
- [ ] (B) `drop y` の直前の dup の列に、b (y の欄、構築子) の欄 c の `dup c` があり、b がほかで dup も drop もされず、同じブロックの後に b の大きさの割り当てがあるときは、`dup c; drop y` を `dup b; drop y; dup c; drop b` にしてから組を作る。b の大きさの割り当てがないときは変えない (BUG-0346 の入れ子の drop の特殊化のまま)
- [ ] 試験: 検証器 (前が 1 つのブロックで作るトークンを受け付け、合流のブロックでは今までどおり誤り。2 つの検証器が同じ結果)、再利用の解析の単体 (形と、条件が合わない形を変えないこと)、実行 (y と b の一意・共有の組み合わせ。リーク検査と valgrind)
- [ ] BUG-0346 の上で全体の実行・IR の門・速さの比較。BUG-0344 と合わせた木で、`bench/lazy-nth` の命令数が main + BUG-0346 の 1% 以内

## メモ

- 2026-12-31: 起票。呼び出しの回数は、callgrind の出力 (`--dump-instr=no --dump-line=no`) の `calls=` の行の回数を、呼び元と呼び先の組ごとに足したもの。9 か所は `diag/p5-b0347-mir` の MIR (`mir-opt`) を、`drop y` の直前の dup の列に「y の欄の欄」があるかで数えた。
