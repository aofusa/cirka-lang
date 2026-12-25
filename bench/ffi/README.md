# bench/ffi: C と CirkaLang の間の呼び出しの費用

FEAT-1041。呼び出し 1 回あたりのナノ秒 (5 回のうち最速) を計る。

| ファイル | 内容 |
|----------|------|
| `calls.cirka` | C から呼ぶ書き出し: `ffi_noop` (整数を 1 つ受けて返す)・`ffi_add` (`int64_t` を 2 つ)・`ffi_pair_sum` (構造体のポインタ) |
| `driver.c` | C → CirkaLang の呼び出しを計る。同じ形の C → C の呼び出し (`noinline`、`-O2`) を基準にして、倍率を出す |
| `callee.c` と `cirka_to_c.cirka` | CirkaLang → C の呼び出し (`extern`) を計る。呼び出しのない同じ形のループ (`loopBase`) を基準にする |
| `build.sh` | ビルド (変数は `examples/ffi/README.md` と同じ。`RUNTIME` の既定は `release`) |
| `run.sh` | ビルドして動かす: `bench/ffi/run.sh [N]` (既定は N = 10000000) |

確保の検査 (CI)。`CIRKA_STATS=1` で N = 1000 と 2000 の確保の回数を比べ、等しいことを `tests/ffi_examples.rs` が確かめる。
等しければ、呼び出しごとの確保はない。`checksum` の行が N から計算した値と一致することも確かめる (N が使われていること)。
CI は引数なし (既定の N = 10000000) でも 1 回動かして、時間の行を記録する。時間は CI では検査しない (値はチケット FEAT-1041 のメモに記録する)。

基準の注意。2 つの基準は形が違う。C の基準 (`driver.c`) は `noinline` の関数を呼ぶ。CirkaLang の基準 (`loopBase`) は呼び出しがなく、LLVM が畳み込むことがあるので、「cirka loop, no call」の行は 0 に近くなりうる。この行は、呼び出しの費用の下限の目安として読む。
