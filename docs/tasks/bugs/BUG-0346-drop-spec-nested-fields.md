# BUG-0346: drop の特殊化が、入れ子の欄 (欄の欄) の dup を扱わない

- 状態: done
- 重大度: major (BUG-0344 の統合で `bench/lazy-nth` が 1.37 倍遅くなる原因。性能の門で止まる)
- 発見箇所: BUG-0344 の速さの比較 52836334729 (`bench/lazy-nth`。比較のために診断の枝にだけ置いたベンチ)。Core と IR を出した診断の実行 52839650145 (main) と 52839712027 (BUG-0344)
- 関連: BUG-0344, FEAT-1055

## 現象

- BUG-0344 の木で、`bench/lazy-nth` (v003/lazy_stream.cirka の `nth` を長いストリームで回す) が遅くなった。
  - 壁時計: 691 ms → 949 ms (1.373 倍)。
  - 命令数: 4,204,246,894 → 5,087,245,902 (1.210 倍。1 要素あたり約 441 命令の増)。
- IR の drop の特殊化 (`dspec`) の箇所が 18 → 0 になった。`Main.nth` の worker は、毎回 Cons の頭と `Lazy#` の中身を dup し、Cons を `cirka_free_object` で解放して、子の参照数を減らし直す。
- 同じ減りは、ほかのプログラムにもある (main → BUG-0344)。v003/lazy_stream 13 → 0、v002/vec 10 → 9、v010/net_http_transport 152 → 136。

## 再現手順

`bench/lazy-nth` を含む木で、CI の速さの比較 (`ci-bench`) と `ir_text` (`ci-cases: lazy-nth`) を流す。IR の本文の `dspec.uniq<N>:` の行を数える。

## 期待される動作

- 一意な構築子から欄を取り出して使い終えるときは、欄が入れ子 (欄の欄) でも、dup せずにその場で解放する (04-memory-model.md §2.1)。
- BUG-0344 の木の `bench/lazy-nth` が、main と同じ速さになる。

## 原因

- バックエンドの drop の特殊化 (`try_drop_spec`、crates/cirka-codegen-llvm/src/lib.rs) は、次の形だけを扱う。
  - `x` の欄の `dup` が続き、すぐ後に `drop x` (または `drop_reuse x`) がある。
  - dup する変数は、どれも `x` の欄でなければならない。
- BUG-0344 (FEAT-1055 の WHNF の種) で、worker/wrapper が `Lazy` の箱の仮引数を中身に開くようになった (`nth$w` → `nth$w$w`)。
  - ループは「中身を force → Cons の `case` → Cons の欄の `Lazy#` の `case` → 再帰」になる。
  - 2 つ目の dup は Cons の欄の欄で、1 つ目の dup とは別のブロックにある。なので特殊化されない。
- main の `nth$w` は箱を仮引数で受け取る。箱の `case` と Cons の `case` が、それぞれ「欄の dup → drop」の形になるので、2 回とも特殊化される。
- この制限は main にもある。BUG-0344 が、その形を多く作るようになった。

## 修正

- [x] 入れ子の欄にも drop の特殊化をかける。`x` が一意なら、dup していない欄 `z` は所有に移る。`z` の欄の dup と `z` の drop も特殊化する。dup が別のブロックにある形も扱う
  - MIR (`crates/cirka-mir/src/reuse.rs` の `sink_dups`): 欄の欄の `dup` を、親の `drop` がなければ親の親の `drop` の直前へ下げる。ブロックに持ち主の `drop` がなければ、一直線に続くブロック (ただ 1 つの後続で、そこからだけ入るもの。単一構築子の `switch` を含む。入口を除き 4 段まで) の最初の `drop` の直前へ移す (`sink_dups_across`)。
  - バックエンド (`crates/cirka-codegen-llvm/src/lib.rs` の `try_drop_spec` と `drop_spec_field`): `x` が一意な経路で、`z` の `drop` の代わりに `z` の一意性検査を作る。`z` も dup していれば、`z` の欄の dup は検査の前にそのまま行う。入れ子のない列の IR は変わらない。設計は 04-memory-model.md §2.1・§2.3 (分担の理由)、07-backend.md、16-performance.md。
- [x] 試験: IR の形 (入れ子の形で `dspec` が出る) と、実行 (一意と共有の両方の道。リーク検査と valgrind)
  - IR: `cirka-codegen-llvm` の `specializes_the_drops_of_fields_of_fields` (Perceus の後に 2 段の `dspec.uniq`、両方一意の経路に dup がない、共有の経路の dup の数)。MIR: `cirka-mir` の `dups_of_fields_of_fields_sink_to_the_outer_drop` (ブロックをまたぐ移動と、2 腕の `switch` では動かないこと)。`tests/mir/perceus/sibling_fields.out` の `bump2` を更新。
  - 実行 (MIR。インタプリタ・VM・ネイティブ): `tests/mir/run/nested_fields.mir` (一意・共有・共有の箱)、`nested_fields_reuse.mir` (外側のセルを `drop_reuse` のトークンにして再利用する形。一意・外側が共有・外側が一意で箱が共有)、`nested_fields_other.mir` (内側のセルのほかのポインタ欄 `q`。両方一意なら `q` を drop して解放、箱が共有または外側が共有なら `q` は生きたまま)。
  - 実行 (CirkaLang): `tests/cirkalang/run/v010/drop_spec_nested_fields.cirka` は、一意と共有の入れ子のマッチ (ストリームの 2 度の走査、組を 2 度分解、箱の共有) の結果とリークなしを端から端まで確かめる。`takeApart` は組を再利用しない。worker/wrapper が、分解するだけの積の仮引数を分けることがあり、コンパイルしたプログラムが 2 段の経路に届くとは限らない。2 段の経路そのものは上の MIR の試験と codegen の単体試験が受け持ち、BUG-0344 の統合後は v003/lazy_stream と `bench/lazy-nth` も通る。
- [x] 性能の回帰試験: `bench/lazy-nth` をベンチに加える
  - 7e3588b7 の `main.cirka`・`args`・`args.small` に、`tests/bench.rs` が実行する `check` (引数 10) を加えた。ベンチの一覧はディレクトリから作られる (bench/run.sh・scripts/bench-compare.sh・ir_hashes) ので、10-testing.md の題材の行だけ足した。
- [x] main の上で、全体の実行・IR の門・速さの比較。BUG-0344 と合わせた木で、`bench/lazy-nth` が main と同じ速さになる

## メモ

- 2026-12-30: 起票。数え方は、IR の本文の `dspec.uniq<N>:` の行の数。ir_text の実行の main 側 (52828044878・52829052342・52702738859・52839650145) と、BUG-0344 側 (52825659448・52826311652・52839712027) で数えた。
- 2026-12-30: 修正の 3 項目を実装 (MIR の dup の移動とバックエンドの 2 段の検査、試験、`bench/lazy-nth`)。ビルドと試験は CI で行う。IR が変わる見込みは、欄の欄を取り出して持ち主を落とすプログラム (lazy_stream・net_http_transport・vec など) と `bench/lazy-nth`。
- 2026-12-31 完了。BUG-0347 と一緒に main に入った (b507283b)。全体の実行 52888068097 (b507283b、Windows・macOS を含む) は緑。IR の門は 52858264990 (この票の木) と 52883251608 (b507283b)。速さの比較 (基準 main d7760514) は 52862917442 (この票の木) と 52898074262 (b507283b) で、どちらも印なし。BUG-0344 と合わせた木 00114621 の速さの比較 52887418375 (基準 b507283b) で、`bench/lazy-nth` の命令数は 4,204,246,894 → 4,211,245,903 (1.0017)、壁時計は 1.006。基準の命令数は、main にベンチを足しただけの木 7e3588b7 (速さの比較 52836334729 の基準) と同じ値なので、main と同じ速さである。
