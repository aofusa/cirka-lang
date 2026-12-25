# BUG-0213: 結果が多い (箱なしの組の欄が多い) 関数の末尾呼び出しで、LLVM が `musttail` の末尾呼び出しを作れずに異常終了する

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0319 (シェル `apps/shell`) の CI (run 51822695737、`apps/shell#build`) (2026-12-25)
- 関連: FEAT-0065, ADR-049, FEAT-0319

## 現象

`cirka build --runtime=release apps/shell` が、型検査と Linter を通ったあと、LLVM のバックエンドで止まる:

```
error: clang-23 failed:
fatal error: error in backend: failed to perform tail call elimination on a call site marked musttail
clang-23: error: clang frontend command failed with exit code 70
```

利用者のプログラムでコンパイラの外部ツールが異常終了するので、内部の誤り (ICE) にあたる。

## 原因 (推定。修正のチケットで確かめる)

- 単一構築子の型を返す関数は worker/wrapper で複数の値を返す worker になる (ADR-049、組の CPR。`crates/cirka-core/src/ww.rs` の `prod_of` は欄 8 個まで)。MIR の関数は複数の結果を持ち (FEAT-0065)、LLVM では構造体を返す `tailcc` の関数になる。
- `crates/cirka-codegen-llvm/src/lib.rs` の `try_tail` は、`let (r1, ..) = call g(..); ret (r1, ..)` と `let r = call g(..); ret r` を `musttail call tailcc` にする。結果の型が同じことしか確かめない。
- x86-64 の LLVM は、構造体の戻り値をレジスタで返せる数を超えると (整数とポインタは RAX・RDX・RCX の 3 個、浮動小数点は XMM0・XMM1 の 2 個と思われる)、戻り値を隠れたポインタ (sret) に降格する。降格した戻り値の `musttail` は末尾呼び出しにできず、バックエンドが異常終了する。
- シェルの `(Sh, Out)` などの組は、入れ子の欄も含めると 3 個を超える結果になりうる。

## 再現手順

- `apps/shell` (FEAT-0319、`feat/p3b-shell-calc` の 0cc89e96) を `cirka build --runtime=release` でビルドする。
- 最小の再現は修正のチケットで作る (欄が 4〜8 個の組を返す関数どうしの末尾呼び出し。整数・ポインタ・浮動小数点の混在)。

## 期待される動作

ビルドが通り、末尾呼び出しは今までどおり保証される (相互再帰でスタックが伸びない)。

## 修正

- [x] 回帰テストを追加 (結果の欄の数と型を変えた末尾呼び出し。相互再帰で長く回してスタックが伸びないこと)
- [x] 修正 (案: レジスタで返せない結果を持つ関数は、明示の `sret` の引数で返し、末尾呼び出しでは呼び出し元の `sret` をそのまま渡す。または CPR の欄の数をレジスタで返せる範囲に限る)

## メモ

### 原因 (確認)

- 推定どおり。組の CPR (`crates/cirka-core/src/cpr.rs`、結果は 8 個まで) の worker は、欄の多い記録 (シェルの `Sh` を含む組、麻雀 (`feat/p3b-mahjong`) の `Table` (欄 8)・`Player` (欄 6)・`Ctx` (欄 5)) を
  複数の結果で返す。x86-64 の LLVM は、`tailcc` の構造体の結果を C の規約と同じ RAX・RDX・RCX と XMM0・XMM1 で返す (`RetCC_X86_64_C`)。
  それを超える結果はバックエンドで隠れた sret に降格し、降格した呼び出しは末尾呼び出しにできない (LangRef: musttail の戻り値の型は sret への自動の変換を受けてはならない)。
  `try_tail` と `tailcall` は結果の型が同じことだけを見て `musttail` を付けるので、バックエンドが止まる。
- シェルが `--runtime=debug` で通り `--runtime=release` で止まったのは、両者で最適化の段階は同じ (`-O2`、LLVM の `-O3`) で、違うのはコード生成の `debug_rt`
  (RC・確保の速い経路のインライン化、`switch` の既定の腕) だけだから。関数の大きさが変わると LLVM のインライン化が変わり、`musttail` の呼び出しが
  インライン化で消えるかどうかが変わる。麻雀は `cirka test` でも `--runtime=debug` でも止まるので、降格そのものは版に依らない。

### 修正 (ADR-320)

- `crates/cirka-codegen-llvm/src/lib.rs`: 結果が返却のレジスタに入りきらない関数 (`needs_sret`: 整数とポインタ、浮動小数点を別々に数える。x86-64 は 3 個と 2 個、AArch64 は 8 個と 8 個) は、
  `ptr noalias sret({ … }) %sret` を最初の引数に取って `void` を返す。`ret (..)` は `%sret` の欄への `store`、`let (..) = call` は入口のブロックの `alloca` (型ごとに 1 つ) を渡して欄を `load` する。
  同じ結果の関数への末尾呼び出し (`tailcall`、`let (..) = call; ret (..)`) は `musttail_call` にまとめ、呼び出し元の `%sret` をそのまま渡す。
- 結果のポインタは引数の数に入る (あふれの領域の計算、BUG-0065)。クロージャ・サンク・C の入口・`cirka_apply_N` は複数の結果の関数を呼ばない (MIR の検証器が禁じる) ので変わらない。
- MIR と Core は変えない。

### IR が変わる関数

- 複数の結果が x86-64 で整数とポインタ 4 個以上か浮動小数点 3 個以上の関数 (CPR の worker と和の CPR の worker、FEAT-1008) とその呼び出し元だけ。
  これまで非末尾の呼び出しでは LLVM が同じ降格をしていたので、機械語はほぼ同じ (呼び出し元のスタックの領域に書かれる)。結果が 3 個以下の関数は変わらない。

### テスト

- `crates/cirka-codegen-llvm/src/lib.rs`: `wide_results_go_through_sret` (結果 4 個の定義・返却・非末尾の呼び出し・`tailcall` と `let; ret` の `musttail`、結果 3 個は従来どおり)、
  `sret_past_the_return_registers` (x86-64・Microsoft x64・AArch64 の境界)。
- `crates/cirka-codegen-llvm/src/target_tests.rs`: `wide_result_cycles_forward_sret_per_target` (どの対象でも、整数 4 個・浮動小数点 3 個・整数 9 個の結果の相互の末尾呼び出し。
  x86-64 (Linux・macOS・Microsoft x64) では 3 つとも、AArch64 では整数 9 個だけが `sret` で、`musttail call tailcc void` が呼び出し元の `%sret` を渡して `ret void` が続く)。
- `tests/cirkalang/run/v010/wide_results_tail.cirka`: 欄 3・4・5・7・8 の記録 (Int・String・List・Float の混在) を返す関数の非末尾の呼び出し、再帰しない関数からの末尾呼び出し、
  1 つの関数の中の呼び出しと末尾呼び出し、2 つの関数の間の相互の末尾呼び出し。期待出力は手計算 (確かめに模擬の計算もした)。ネイティブはデバッグとリリースの両方のランタイムで走る。
  - 欄 3・4・5・8 の組は 1 つの関数の自己ループになりうる。箱なしの組を返す worker は確かにインライン化しない (`opt.rs` の `returns_utup` の判定) が、
    それは組の CPR (`cpr::product_results`) の後の話で、その前の簡約の回 (`optimize` の最初の `simplify_rounds`) では ping と pong は普通の関数なので、
    相互再帰の大きい方だけをループの切れ目に残し、小さい方はそこへインライン化する (`opt::loop_breakers`。tests/achc/run/h2/mutual_recursion.hs と同じ)。
    欄 7 の `tick7` と `tock7` はインライン化の上限 (`INLINE_SIZE`) より大きく、`main` からも呼ぶ (呼び出し元が 2 つ) ので、どちらもインライン化されず、2 つの関数の間の末尾呼び出しが残る。
  - スタックの証明: プログラムは既定で 512 MiB のスタックで走るので、`-- runtime-env: CIRKA_STACK_SIZE=1M` で 1 MiB にし、どの組も 20 万回の末尾呼び出しを回す
    (呼び出しごとにフレームが残れば溢れる)。他に 7 回 (もう一方の関数で終わる) も回す。インタプリタと VM の 4 通りの実行は、それぞれ約 100 万回の呼び出し。
- `tests/cirkalang.rs`: `cirkalang_wide_result_cycles_forward_sret` (上のプログラムを -O2 で生成した LLVM IR に、`tick7` から `tock7` へ、`tock7` から `tick7` へ、`%sret` を渡す `musttail` がある)。
- `tests/mir/run/wide_result_cycles.mir`: 整数 4 個・浮動小数点 3 個・整数 9 個の結果の 2 つの関数の相互の末尾呼び出し (手書きの MIR なので最適化で混ざらない) を、1 MiB のスタックで 20 万回と 7 回。
  インタプリタ・VM・ネイティブ (デバッグとリリース) が手計算の出力を出す。
- `tests/targets.rs`: `wide_result_tail_calls_lower_on_every_target` (上の MIR を対象ごとに生成し、`llc` (`CIRKA_LLC`) で IR の最適化を通さずに目的ファイルにする。
  `musttail` と渡した `sret` を各対象の LLVM のバックエンドが受け付けることを確かめる。`llc` を実行できなければ失敗にし、飛ばさない)。
- 2026-12-25: 全体の実行 bugs-1 (5feca0a9) で全ジョブが通り、追補 (b61bc494〜139b28c5) を含めた Phase 3 の候補の全体の実行でも確かめた。独立のレビュー 3 回の指摘はすべて直した。
