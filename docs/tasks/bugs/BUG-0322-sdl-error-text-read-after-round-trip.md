# BUG-0322: macOS で最初のスレッドが持つ文字列 (`SDL_GetError` の文言・文字入力の事象の文) を往復のあとに読む

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0335 (P4-4e2 のレビュー、`Gui.Sdl` の `mainError`)
- 関連: FEAT-0335, 21-gui-input-audio.md §6.1

## 現象

macOS で `Gui.Sdl` の `mainError` は、`SDL_GetError` を `mainThreadCall` の 1 回の往復で呼んで、返ったポインタを受け取る。文字列はそのあと、呼んだスレッドで読む。
そのポインタが指す緩衝域は最初のスレッドの誤りの文言である。往復と読みの間に、ほかのスレッドの SDL の呼び出し (たとえば音声を開く) が最初のスレッドで失敗すると、次のことが起こりうる。

- 文言が別の呼び出しの文言に変わる。
- SDL が最初のスレッドの誤りの緩衝域を取り直すと、読む先が解放された領域になりうる。

2 つ目は SDL 3.2.30 のソースで確かめた (メモ)。

文字入力の事象の文 (`SDL_TextInputEvent.text`) も同じ形である。`readEvent` は `SDL_PollEvent` を往復で呼んだあと、事象の中のポインタが指す文を呼んだスレッドで読む。
その文は最初のスレッドの一時領域にあり、最初のスレッドで次に事象を汲み上げる呼び出しが解放する (メモ)。往復と読みの間に、ほかのスレッドが最初のスレッドで汲み上げる呼び出しをすると (別のスレッドのウィンドウの事象の取り出し、macOS の `SDL_SyncWindow` など)、解放済みの場所を読みうる。

Linux と Windows では往復がなく、呼んだスレッドで呼んで読むので、起きない (一時領域も誤りの文もスレッドごとである)。

## 再現手順

macOS (遠隔の確認、P4-4g)。ウィンドウを開く失敗の直後に、別のスレッドで音声を開く失敗を起こす。実際に起きるかは未確認。

## 期待される動作

誤りの文言は、失敗した呼び出しの文言を、そのスレッドで読み終えてから返す。

## 原因

`mainError` が往復でポインタだけを受け取り、読みは往復の外で行う (`lib/cirkalang/gui/Gui/Sdl.cirka`)。

## 修正

- [x] ランタイムに、最初のスレッドで呼んだ関数の結果の文字列を、同じ 1 回の頼みの中で呼び手の領域へ写す汎用の関数を足す (SDL の名前を入れない)。長さの上限を受け取り、必ず NUL で終え、書いた長さを返す。null は空にする。上限で切るときは UTF-8 の文字の途中で切らない。最初のスレッドが受け持っていないときは、今の `cirka_main_thread_call` と同じくその場で実行する
- [x] `mainError` と、文字入力の事象の文 (`readEvent`) を、それで最初のスレッドの上で写す
- [x] 回帰テスト (ランタイムの単体と TSan): 最初のスレッド役の上で、文字列を返す関数と、その領域を解放して取り直す関数を別々のスレッドから交互に呼び、写した文がいつも完全な 1 つの文であること。null・空・上限ちょうど・多バイト文字の途中の切り方も入れる
- [x] 設計 21 §6.1 に、規則 (最初のスレッドが持つ文字列は同じ頼みの中で写す) と残る限界を書く: 失敗した呼び出しと文言の取り出しは別の頼みなので、間にほかの失敗が入れば、ほかの失敗の文言になりうる (メモリ安全の問題ではない)

## メモ

- 設計 §6.1 に既知の問題として書いた。重大度は minor (文言は診断のためだけに使い、誤りの値は変わらない)。
- 2026-12-27 (親): SDL3 3.2.30 のソース (`SDL3-3.2.30.tar.gz`、SHA-256 `4c3b09330d866dc52eb65b66259a6684ad387252ca8c57901b3a2b534eb42e3d`) で前提を確かめた。誤りの文は各スレッドの領域 (`SDL_GetErrBuf`) にあり、`SDL_GetError` はその `str` を指す。`SDL_SetErrorV` は文が領域より長いと `realloc_func` で取り直す (`src/SDL_error.c` の 52〜58 行)。したがって、最初のスレッドで受け取ってから呼び出し側で読むまでの間に、最初のスレッドで長い誤りが起きると、解放済みの場所を読みうる (短い誤りなら文が変わるだけ)。SDL3 の誤りの関数は `SDL_SetError`・`SDL_SetErrorV`・`SDL_OutOfMemory`・`SDL_GetError`・`SDL_ClearError` だけで、SDL2 の `SDL_GetErrorMsg` (呼び手の領域へ写す) はない。直すなら、最初のスレッドの上で写してから返す (ランタイムの補助) ことになる。
- 2026-12-27 (親): 重大度を major に上げた (レビューの判断)。起きるのは macOS で呼び出しが重なったときだけだが、解放済みの読みは不変の原則 3 (メモリ安全) に反する。Phase 4 の中 (P4-4g の前) に直す。
- 2026-12-27 (親): SDL 3.2.30 のソースで、事象の文と拡張の名前の寿命を確かめた。
  - 事象の文: 積むときに事象へ結び付け (`SDL_TransferTemporaryMemoryToEvent`)、`SDL_PollEvent` が取り出すときに、取り出したスレッドの一時領域 (TLS) へ移す (`SDL_TransferTemporaryMemoryFromEvent`、`src/events/SDL_events.c`)。そのスレッドの一時領域を解放するのは `SDL_FreeTemporaryMemory` で、呼ぶのは `SDL_PumpEventsInternal` (`SDL_PumpEvents` と、`SDL_PollEvent`・`SDL_WaitEvent*` の取り出しの一巡の始め (見張りの事象が積まれていないとき))、`SDL_FlushEvents`、macOS の `Cocoa_SyncWindow`・`Cocoa_SetWindowFullscreenSpace` (待つとき)・`Cocoa_WaitForMiniaturizable` (中で `SDL_PumpEvents` を呼ぶ)、スレッドの終わり (TLS の後始末) である。したがって、同じスレッドが次に SDL を呼ぶ前に写せば安全だが、ほかのスレッドの頼みが間に入ると安全でない。公開の API に一時領域を引き取る関数 (`SDL_ClaimTemporaryMemory`) はない。
  - `SDL_Vulkan_GetInstanceExtensions`: どの裏方 (Cocoa・X11 の XCB と Xlib・Win32・Wayland) も、関数の中の `static const char *const` の配列と文字列の定数を返す。プログラムの終わりまで解放されないので、往復のあとに読んでよい。
- 2026-12-27: 直した。ランタイム (`main_thread.rs`) に `cirka_main_thread_call_cstr(f, dst, cap)` と `cirka_main_thread_call_copy(f, a0..a3, tag, want, slot, dst, cap)` を足した。どちらも `Queue` の 1 つの頼みの道を通り、`f` を呼んだスレッドで、次の頼みの前に写す。`dst` は必ず NUL で終え、読むのは先頭の最大 `cap` バイトだけ、切るときは整った UTF-8 の文字の始めまで戻す。`Gui.Sdl` は `mainError` を 1024 バイトの緩衝域へ写し、`SDL_PollEvent` と `SDL_WaitEventTimeout` を `takeEvent` (種類の語を先に 0 にする) で呼んで、文をウィンドウの領域の後ろの文の領域 (65536 バイト) へ写す。`readEvent` は事象の中のポインタをたどらない。拡張の名前は SDL の静的な定数なので往復の後に読む (変えない)。回帰テストは `a_copied_string_is_copied_within_its_request`・`a_tagged_string_is_copied_within_its_request` (システムの割り当てで取って解放する)、`copy_rules`、`copy_calls_run_in_place_when_nothing_serves`。設計 21 §6.1・05-runtime.md §7 に規則と残る限界を書いた。あわせて `gui_audio_tone` は諦めたときと押し込みの失敗で終了コード 1 にした (レビューの任意の指摘)。
- 2026-12-27: ランタイムの単体テストは、それまで CI で ThreadSanitizer の下では動いていなかった。`runtime` のジョブに `scripts/ci.sh runtime-tsan` を足し、`main_thread::` の単体テスト (P4-4d の待ち行列のものと、この修正のもの) を `-Zsanitizer=thread` と `-Zbuild-std` で動かす (10-testing.md)。テストを 1 つも通さない実行は失敗にする。ほかの同期の部分は FEAT-1048。
- 2026-12-27 (親): 試験が古い形を捕まえることを、赤の実行で確かめた (CI の実行 52146850723、bddef3ad の古い形を動かす実行に、TSan の段の直し de3f450a を足した 969169a2)。
  - 最初の実行 (52141553590) は TSan の段の建て直しで止まった (`duplicate lang item in crate core: sized`)。`-Zbuild-std` と dev の `panic = "abort"` で core が 2 通り建っていた。de3f450a で建て直しを unwind にした (`CARGO_PROFILE_DEV_PANIC=unwind`)。
  - 2 回目は建て直しが通り (43 秒)、`main_thread::` の 12 本 (古い形を含む) を動かしたところで、ThreadSanitizer が `heap-use-after-free` を報告した (終了状態 66)。読みは `old_form_reads_the_string_after_the_round_trip` (main_thread.rs 1059 行の `CStr::from_ptr`)、その前の解放は待ち行列を受けるスレッドの `owned_free` (962 行。`owned_replace` の 941 行から)。
  - 直した形での TSan の結果 (`[tsan]` の件数と段の時間) は、TSan の段の直しを含む全体の実行で確かめる。
- 2026-12-27: 直した形の TSan の結果 (batch 2、2eff3f98 の全体の run 52153325939): `[tsan]` は 11 passed、0 failed、0 ignored、
  段の時間は 42.8 秒 (18:47:08.6–18:47:51.4)、報告 0 件。TSan で確認済み。
