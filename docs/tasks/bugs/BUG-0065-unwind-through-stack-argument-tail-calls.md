# BUG-0065: 引数がスタックに渡る関数への末尾呼び出しを通ると例外のアンワインドが壊れる

- 状態: done
- 重大度: major
- 発見箇所: BUG-0061 (`tests/achc/diff/io_handles` の `-O2` のネイティブ実行)
- 関連: FEAT-0040, FEAT-1015, BUG-0061

## 現象

アンワインドの様式 (`catch` のあるプログラム) で、レジスタに入りきらない引数 (x86_64 の `tailcc` で整数 7 個目以降・浮動小数点 9 個目以降)
を取る関数へ、それより少ない (多い) 引数の関数から末尾呼び出し (`musttail`) で入り、その先で例外が投げられると、アンワインダが
呼び出し元のフレームを読み違える。`-O1`/`-O2` ではアンワインダの中のセグメンテーション違反、`-O0` では
`internal error: an exception could not be unwound` になる。

BUG-0061 で `hGetContents` などの変更により、`io_handles` の閉じたハンドルへの `hGetContents` の例外が 8 引数の関数を通るようになって表面化した
(main の同じテストでは起きない、潜在的な不具合)。

```
Thread 2 "ioh" received signal SIGSEGV, Segmentation fault.
#0  0x00007ffff7eb9a10 in ?? () from /lib/x86_64-linux-gnu/libgcc_s.so.1
#1  0x00007ffff7ebb0aa in _Unwind_RaiseException () from /lib/x86_64-linux-gnu/libgcc_s.so.1
#2  0x000055555555a65e in cirka[raise] ()
#3  ... in _C35Main.main$init$lam320$thk426$lam919 ()
#4  ... in _C28Main.main$init$lam320$lam427$clo1 ()
#5  0x0302000000000001 in ?? ()
```

## 再現手順

```sh
cirka-mir run -O2 tests/mir/run/exc_stack_args.mir
```

8 引数の `cold fn eight` を捕捉 7 個のクロージャにし (入口 `eight$clo7(env, a0)` が 8 引数で `musttail` する)、末尾でない位置で
適用する再帰関数 `mid` を `catch` の中で呼ぶ。

## 期待される動作

インタプリタと同じく `catch` が例外を捕まえる (`1`・`8` を出力する)。

## 原因

`tailcc` では呼ばれた側がスタックの引数を片付ける。スタックの引数の量が違う関数への `musttail` は、引数の領域の大きさを変えるために
戻り番地をずらしてから飛ぶ (LLVM の FPDiff)。普通に戻るときは片付けの量も一緒に変わるので釣り合うが、アンワインダは呼ばれた側の
フレームの CFA (戻り番地の直上) を呼び出し元のスタックポインタとみなすので、呼び出し元のスタックポインタがずれた分だけ違って見える。
フレームポインタのない呼び出し元 (`-O1` 以上) では CFA を読み違えて戻り番地にゴミ (上の `0x0302000000000001` はオブジェクトのヘッダ) を読み、
`-O0` でも landing pad の検索が途切れる。フレームポインタを付けても、landing pad に入ったときのスタックポインタはずれたままになる
(エピローグが `add rsp` で戻すので壊れる)。

## 修正

- [x] 回帰テストを追加 (`tests/mir/run/exc_stack_args`、`cirka-codegen-llvm` の
      `arguments_past_the_registers_go_to_the_overflow_area`・`unwinding_passes_no_arguments_on_the_stack`)
- [x] 修正

アンワインドの様式では、生成するどの `tailcc` 関数もスタックに引数を取らないようにする (07-backend.md §2、ADR-148)。
レジスタに入りきらない引数 (整数 6 個・浮動小数点 8 個の後。結果をメモリで返す構造体の関数は整数レジスタを 1 つ少なく数える) は
スレッドごとのあふれ領域 `@cirka.xargs` (モジュールの `internal thread_local(localexec)` の `[N x i64]`、N は使う語数の最大) の語に置く。
呼ぶ側は呼び出しの直前に store し、呼ばれる側は入口の最初の命令で load する (間に別の呼び出しがないので領域を共有できる)。
引数を変えずに渡すとき (`cirka_apply_N` の速い経路) は load と store が同じ語なので LLVM が消す。末尾呼び出しが戻り番地を
動かさなくなるので、アンワインダは正しいフレームを読む。C からのコールバックの入口も同じ規約でハンドラを呼ぶ。
中止の様式 (アンワインドしない) のコードは変えない。

## メモ

- `io_handles` は修正後 `-O0`/`-O1`/`-O2` でネイティブの出力が GHC と一致した。
- ホストでの確認: `cirka-codegen-llvm` の単体テスト、`tests/mir/run/exc_*` (ネイティブ、debug/release ランタイム)。
