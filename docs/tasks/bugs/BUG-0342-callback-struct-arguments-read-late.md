# BUG-0342: C から呼ばれる関数 (コールバックと輸出) の値渡しの構造体の引数が、C のアドレスを後で読むサンクになる

- 状態: done
- 重大度: critical
- 発見箇所: BUG-0339 (残ったサンクの分類。診断の実行 a59i = 実行 52631732479 で、`tests/cirkalang/run/v006/extern_callbacks.cirka` の `Main.mkPtFn$handler` に残ったサンク)
- 関連: BUG-0339, FEAT-1050

## 現象

C から CirkaLang の関数を呼ぶ handler は 2 つある。`"wrapper"` のコールバックの handler (`{name}$handler`、08-ffi.md §7.2) と、輸出した関数の handler (`{f}$export`、08-ffi.md §10) である。どちらも、C から渡された引数を箱に入れてから CirkaLang の関数を呼ぶ。

値渡しの構造体 (`Base::Agg`) の引数は、C のアドレスから読む (`peek`)。`crates/cirkalang-lower/src/externs.rs` の `callback_handler` (829〜837 行) は、この読む式 (`pass_out(x, p)`) を `let!` で束縛せず、そのまま `App` の引数に置く。Core の `App` の引数は遅延の位置なので、Core → MIR は、アドレスを読む計算をサンクにする。

a59i の診断で見えた式 (`mkPtFn$handler`、変数の番号は省いた) は次のとおり。

```
(let! (u Int# (prim add x 0)) (let! (r Int# (extern cirka_mem_read u 4))
  (let! (u2 Int# (prim add x 4)) (let! (r2 Int# (extern cirka_mem_read u2 4))
    (let ((t Foreign.CInt (con Foreign.MkCInt () r))) …
```

呼ばれた CirkaLang の関数が、引数を使わずに保存することがある (`\p => writeIORef r p` など)。そのとき、サンクは C の呼び出しが終わった後に評価される。その時点で中身が保証されないアドレスを読むので、メモリ安全の違反である。CirkaLang は正格なので、利用者のコードに誤りはない。

読んだ限りで問題がないと見た所:

- 構造体を返す extern の道 (externs.rs の 951 行) は、`let! v = read` で読んでから `free` している。
- aCHC の `$handler` は、引数がスカラーの箱だけである。

## 再現手順

赤の試験で作る。構造体を `IORef` に保存するだけのコールバックを、C から呼ぶ。C は、戻った後に、元の構造体と値渡しに使った領域を別の値で上書きする。その後に CirkaLang が保存した値を読むと、上書きした後の値 (またはでたらめな値) が出る。

## 期待される動作

handler は、C から渡された引数を、呼ぶ前に左から順にすべて評価する (`let!`)。保存した値は、C が後で領域を上書きしても変わらない。

## 原因

`callback_handler` が、`pass_out` の式を `App` の引数に直接置く (`let!` で束縛しない)。

## 修正

- [x] 回帰テストを追加 (ネイティブ、C のファイルつき): レジスタで渡る小さい構造体と、メモリで渡る大きい構造体の両方。輸出した関数でも 1 つ。上書きが元のアドレスに当たらず赤にならないこともありうるので、Core の単体で、handler の呼び出しの引数に `peek` の実行 (`extern cirka_mem_read`) が残らないことも確かめる (af9197ff。単体の試験は c8ade51e・21c6c07c で直した。メモ)
- [x] 修正: `callback_handler` で、引数を左から順に `let!` で束縛してから呼ぶ (スカラーの箱も同じ形でよい) (0c3a281f)
- [x] 同じ型の誤りがほかにないかを調べる: フロントエンドが Core を直接組み立てる所で、効果のある式 (`run_io`・`Extern`) を `App` や `Con` の引数に置く所 (見つからなかった。メモ)

## メモ

- 2026-12-29 BUG-0339 の残ったサンクの分類で見つけた。レビューで、切り替えの後まで待たず、critical として今すぐ起票すると決めた。FEAT-1050 の検証器は、この形のサンク (遅延の位置に置いた値) を拒むので、FEAT-1050 より先に直す。U7a より前に main に入れる。
- 2026-12-29 赤の試験 af9197ff (`tests/cirkalang/run/v010/callback_struct_args_late.{cirka,c,stdout}` と cirkalang-lower の単体 `c_called_functions_read_struct_arguments_before_the_call`。単体は `App` の引数・`Con` のフィールド・遅延の `let` (再帰も) の右辺を遅延の位置として数える)、修正 0c3a281f (`callback_handler` で箱に入れた引数を左から順に `let!` で束縛してから呼ぶ)。フロントエンドの他の所に同じ形は見つからなかった。`I#`/`F#` のフィールドに効果のある呼び出しを置く所 (lib.rs の `cirka_chan_len`・`cirka_region_cell`・`cirka$read_int`・`cirka_argc`・`cirka_bytes_addr`・`dense_int`/`dense_index`・`cirka_dense_dot`) は、どれも式全体がプリミティブの関数本体の末尾 (`IO` なら状態の引数の λ の下、`unbox` の `case` の選択肢の中) にあるので安全。CI で確かめる。
- 2026-12-30 赤の実行 (52658016153、木は af9197ff) で失敗したのは 2 つで、ほかに失敗はなかった。cirkalang-lower の単体 `c_called_functions_read_struct_arguments_before_the_call` (unit は 1328 通過・1 失敗・1 無視) と、実行の試験 `callback_struct_args_late` (cirkalang-run は 243 通過・1 失敗) である。単体は最初の assert (`tests.rs:923` の `handlers.len() == 3`) で落ちていて、遅延の読み込みを見る assert には届いていなかった。handler は `Main.keep$export` の 1 つだけで、試験のプログラムが 2 つの `"wrapper"` を使わないので、その handler が作られていなかった。実行の試験の 5 行のうち、debug のネイティブで違ったのは輸出の 2 行だった: 3 行目 (小さい構造体) が `MkSmall (MkCInt 1476471392) (MkCInt 5352)`、4 行目 (大きい構造体) が `MkLarge (MkCLong 22988141439424) (MkCLong 94841769668774) (MkCLong 33) (MkCLong 34) (MkCLong 94841769775712)`。`"wrapper"` のコールバックの 2 行 (11・22 と 31〜35) と `joined` は、直す前から合っていた。C の上書きが、コールバックでは読む前の値の場所に当たらなかったと見られる。
- 2026-12-30 確認の実行 b342-check (52661088420、5381fef9) は赤だった。単体が同じ assert (`tests.rs:923`) で落ちた (unit は 1328 通過・1 失敗・1 無視)。cirkalang-run は 244 通過・0 失敗で、`callback_struct_args_late` は debug と release のネイティブで期待出力と一致した。misc は 241 通過・9 無視、ICE は 0。単体の試験を直した: c8ade51e (`main` が 2 つの `"wrapper"` を使い、その handler を作らせる)、21c6c07c (遅延の読み込みのある handler をすべて集め、最後に 1 回だけ assert する)。直す前の木に試験の直しを載せた赤の実行 b342-red3 (52666933611、5c20c58b) では、単体が最後の assert (`tests.rs:949`) で落ち、`3 of 3 handlers read C memory lazily: ["Main.mkSmallFn$handler", "Main.mkMixFn$handler", "Main.keep$export"]` を出した (遅延の引数はそれぞれ 1・1・2。unit は 1328 通過・1 失敗・1 無視で、ほかに失敗はない)。直しの上の確認 b342-check3 (52669512803、21c6c07c) は緑だった (unit は 1329 通過・0 失敗・1 無視)。コールバックの形は、この単体の試験が Core で守る。
- 2026-12-30 IR の門 b342-ir (52665397628、5381fef9) を a59d (52610591212。BUG-0342 の基点 7434869f と IR に関わるファイルが同一) と比べた (IRHASH の行だけを数える): 995 → 997、同じ 993、変わった 2 (`v006/extern_callbacks` の release と debug。大きさは 240,120 → 238,827 と 159,185 → 158,486 で、サンクは 1 → 0。消えたのは `Main.mkPtFn$handler` の 1 個)、増えた 2 (`callback_struct_args_late` の release と debug、サンクは 0)。IRFLOATIN-MAX は 989 → 991、IRHASH-TOTAL は 514 → 515 (増えた試験の分)。CirkaLang の release のサンクの合計は 551 → 550。
- 2026-12-30 統合の木 da001165 (BUG-0339 の守り・足すもの・切り替えとこの票の直し) の全体の実行 (52673138333) は緑だった。GHC との比較は 206 件 (achc-diff 133・achc-run 64・bench 6・bindgen-run 3)、dense-simd は 8 組 16 行、ICE は 0。main の前の全体の実行 b338-full (52635763763) と比べて、unit は 1329 → 1340 (cirkalang_lower は 22 → 23)、cirkalang-run は 245 → 251 (`callback_struct_args_late` を含む 6 本)。IR の門 (52673228472) を main の IR (52628210186) と比べて (IRHASH の行だけ): 999 → 1011 版、変わった 108 版のうち `extern_callbacks` の 2 版は hash が b342-ir と一致した。main を b577c502 から da001165 に進めた。
- 2026-12-30 直しを実行で確かめたのは Linux (x86_64) だけである。全体の実行の targets-sweep は、`v010/callback_struct_args_late` を `aarch64-apple-darwin` と `x86_64-pc-windows-msvc` の両方で拒んだ: C の構造体や共用体を値で渡す・返すこと (Apple AArch64 と Microsoft x64 の呼び出し規約) に、その対象のコード生成がまだ対応していない (`Main.mkSmallFn$c` の extern で止まる)。macOS と Windows では、この試験は動いていない。
