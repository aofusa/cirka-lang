# BUG-0329: macOS arm64 で、スタック引数を取る `tailcc` 関数が C の関数を末尾で呼ぶと、スタック引数が残る

- 状態: done
- 重大度: critical
- 発見箇所: FEAT-0335 (P4-4g、CI の run 52150014118 (556312e3) の成果物を MoltenVK にリンクした `gui_triangle`)
- 関連: ADR-243, ADR-389, BUG-0065, FEAT-0335

## 現象

arm64 の Mac で、`gui_triangle` とその画面なしの写しが `vkCmdClearColorImage` の中で segfault する。バイナリの逆アセンブル:

- `_C26Vulkan.imageBarrier$io$w$w` は 9 引数を取り、9 番目を入口の `sp` から読む (`sub sp, sp, #0x80` のあと `x29 = sp + 0x70` で `ldr x21, [x29, #0x10]`)。
  出口は 1 つだけで、`ldp x29, x30, ...; add sp, sp, #0x80; b _free` (`free` への兄弟呼び出し)。16 バイトのスタック引数を片付けない。
- 呼び出し元の `_C22Vulkan.recordStep$io$w` は `bl _C26Vulkan.imageBarrier$io$w$w` のあと `sub sp, sp, #0x10` をする。
  `tailcc` の呼ばれた側はスタック引数を片付けるので、呼び出し元は片付けられた分を引いてフレームを戻す。
- 呼び出しのあと `sp` はフレームより 16 バイト下にある (落ちたとき `fp - sp` = 0xd0。前置きでは 0xc0)。
  次の `ldr x25, [sp, #0x58]` はコマンドバッファの枠の 16 バイト下を読み、`vkCmdClearColorImage` はその値をハンドルとして受け取る。

黙ってスタックを壊すので、重大度は critical にした。

影響: main (271c31ee) にもある。アンワインドのモードの外では、AArch64 のターゲット (FEAT-0053) を足したときから `tailcc` 関数がスタック引数を取っており、
それ以来の macOS arm64 のすべてのビルドが当たりうる。x86-64 (Linux・Intel macOS・Windows) には影響しない。

## 再現手順

macOS arm64 (遠隔の確認、P4-4g)。CI の成果物の `gui_triangle` を MoltenVK にリンクして走らせる。
小さな再現は `tests/cirkalang/run/v010/stack_args_c_tail_call.cirka` (修正の前のコンパイラ、CI の run 52150014118 (556312e3) の成果物では、arm64 の macOS で release と debug のランタイムのどちらも exit 139 (SIGSEGV) で落ちた。ほかの環境ではいつも通る)。

## 期待される動作

引数が 8 個を超える `tailcc` 関数の最後の呼び出しが C の関数でも、呼び出し元の `sp` がずれない。

## 原因

LLVM の AArch64 のバックエンドは、入ってきたスタック引数を片付けなければならない `tailcc` 関数から C の関数への `tail` 呼び出しを、
スタックを調整しない兄弟呼び出し (FPDiff 0) に下ろす。C の関数はスタック引数を片付けない。
x86 のバックエンドは、呼び出し元の片付ける量が呼ばれる側と合わない兄弟呼び出しをしないので、x86-64 Linux は無事である。
Windows x64 とアンワインドのモードはすでにスレッドの領域 `@cirka.xargs` を使い、どの `tailcc` 関数もスタック引数を取らない
(ADR-243、BUG-0065) ので、これも無事である。

macOS arm64 で、整数 8 個 (または浮動小数点 8 個) を超える引数を取り、最後の呼び出しが C の関数 (ランタイム・`free`・FFI) である
生成関数はどれも、誤ってコンパイルされうる。

## 修正

- [x] 回帰テスト (単体、`target_tests.rs`): `catch` もアンワインドの指定もないモジュール (`WIDE_ARGS`) で、
  - `aarch64_tailcc_functions_take_no_stack_arguments`: `aarch64-apple-darwin` では、どの `tailcc` の定義と呼び出しも整数 8・浮動小数点 8 の
    レジスタに収まる。整数 9 個・浮動小数点 9 個・両方 9 個ずつ・結果 2 つ (レジスタ)・結果 9 つ (`sret`)・ポインタ 9 個の関数、
    捕捉 1 つのクロージャの入口、`cirka_apply_8` は、入口でレジスタに乗らない引数を `@cirka.xargs` から load する。
    `main`、捕捉 8 つのクロージャの入口、サンクの入口は、呼び出しの直前に領域へ store する
  - `the_overflow_area_outside_the_unwinding_mode_per_target`: ターゲットごとの判断。System V (Linux・Intel macOS) は領域がなく、
    定義が引数をすべて取る (9 個、18 個)。Microsoft x64 は前と同じく領域を使い、AArch64 も使う。Linux の `emit_for` は `emit` と同じ
- [x] 回帰テスト (実行): `tests/cirkalang/run/v010/stack_args_c_tail_call.cirka`。10 個の整数を取る `stamp` が最後に `withCString` の
  `free` を末尾で呼び、呼び出し元の `keep` は 12 個の値を呼び出しをまたいで持って、あとで印字する。`sp` が 16 バイトずれれば、
  印字が狂うか落ちる。`tests/cirkalang/macos-smoke.txt` に足した
- [x] 修正: `generate` (`crates/cirka-codegen-llvm/src/lib.rs`) で、AArch64 でもいつもスレッドの領域を使う
  (`matches!(target.c_abi, CAbi::Win64 | CAbi::DarwinAarch64)`)。領域の使いどころを書いた文書コメント (`ArgRegs`・`arg_places_in`・
  `Gen::overflow`・`ffi::trampoline`) を直した
- [x] 設計: ADR-389 (ADR-243 を広げる)、07-backend.md §6 と BUG-0065 の段落
- [x] Mac で gui_triangle が通る (P4-4g)
- [x] Mac で、修正の前のコンパイラでは `stack_args_c_tail_call` が壊れ、修正の後では通る。前で壊れないときは、前と後の逆アセンブルで
  `b _free` と、`sp` を戻さないことを示す

## メモ

- 採らなかった案 (ADR-389): そのような関数の C の呼び出しに全部 `notail` を付ける (LLVM 自身が出す `memcpy` などの呼び出しに付けられず、
  今後の呼び出しを出す箇所すべてに要る)、`"disable-tail-calls"` 属性 (関数の兄弟呼び出しを全部やめ、各バックエンドが守るかはこちらで決められない)、
  LLVM を直す (こちらのものではない)。
- 代わりに、macOS arm64 ではレジスタに乗らない引数をスタックではなくスレッドの領域 (Mach-O の TLV のアクセス) から読む。Linux x86-64 の IR は変わらない。
  arm64 での性能 (TLS の読み書きになる分) は未計測 (計測は必須にしない)。
  Linux の IR の比較 (CI の Linux IR gate) で差分が 0 であることを確かめる。
- 上流 (LLVM) への報告は未。
- 実行テストの形: `stamp` の最後の文は `withCString` の `free` (`allocaArray` と同じ形で、`Vulkan.imageBarrier` が `b _free` になった形)。
  文字列の写しはランタイム (`cirka_cstring_new`) が返すので、LLVM は malloc と free の組を消せない。`stamp` は 60 節点の
  インライン化の上限より大きく 2 回呼ばれるので、関数のまま残る。`keep` の値は C から戻った数 (`strlen`) から作るので、定数にならない。
- 2026-12-27: 直した。コミット f6a8ba19 (修正と単体テスト)、03bccf3c (テストの追加と実行テスト)、この文書のコミット。ローカルではビルドしていない (CI で確かめる)。残る 2 つの箱 (Mac での確認) は親が P4-4g で行う。
- 2026-12-27 (Mac): 修正の前のコンパイラ (CI の run 52150014118 (556312e3) の成果物) で `v010/stack_args_c_tail_call` を
  `scripts/mac-run-tests.sh` でビルドして動かすと、release と debug のランタイムのどちらも exit 139 (SIGSEGV) で落ち、標準出力も違った。
  修正の後の確認は、この枝の head の CI の成果物で行う。それまで状態は in-progress。
- 影響: main の 2eff3f98 (Phase 4 の第 2 のまとまり) にもある。
- 2026-12-27 (Mac、修正の後): この直しを含む枝の head 16846189 の CI の run 52168424786 の成果物 `cross-macos` で確かめた (checkout も 16846189)。
  `tests/cirkalang/macos-smoke.txt` の 75 本 × release/debug は 150 本とも通った (118 秒)。`v010/stack_args_c_tail_call` は release と
  debug のどちらも exit 0 で、標準出力も期待どおり (修正の前は 2 本とも 139)。`scripts/mac-gui-smoke.sh` では gui_triangle (120 フレーム、
  PNG を書く) と gui_audio_tone が通った (ローダなしの MoltenVK 1.4.2、検証レイヤーなし)。結論は FEAT-0290 に書いた。
  main には 16846189 (2026-12-27) で入った。
- 2026-12-28: arm64 での性能 (スレッドの領域を読み書きする分) の計測は、BUG-0334 として Phase 5 の初めに回した (Phase 4 の報告のレビュー)。
