# FEAT-0335: GUI・入力・音声の共通層 (`lib/cirkalang/gui/`) (Phase 4 P4-4)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0332, FEAT-0290, FEAT-1043
- 設計: [21-gui-input-audio.md](../../design/21-gui-input-audio.md) (ADR-384〜387)

## 概要

ウィンドウ・入力 (キーボード・マウス・ゲームパッド)・2D と 3D の描画・音声 (PCM の出力) の、OS をまたぐ最小の抽象。
Linux の CI では、ヘッドレスのバックエンド (オフスクリーンの描画・入力の注入・音声のバッファ) で自動に試す。
Windows (Win32・WASAPI) と macOS (Cocoa・MoltenVK・CoreAudio) はクロスビルドを通す。`.env` に遠隔のホストがあるときだけ、ウィンドウと三角形の表示を任意に確かめる (FEAT-0290 を含む)。

## 作業内容

- [x] Wave 2 の始めに、設計を書き、このチケットの作業を細かく分ける (21-gui-input-audio.md、ADR-384〜387)
- [x] Windows で要るなら、FEAT-1043 (I/O 層) と FEAT-1044 (割り当て器の領域) を先に片付ける → 要らないと決めた (設計 §2.4)。ウィンドウとネットワークを Windows で一緒に使うのは FEAT-1043 の後 (Phase 5)
- [x] P4-4a: Vulkan の WSI (`lib/cirkalang/vulkan/Vulkan.cirka`)。拡張と移植性、`withSurface`・`headlessSurface`、スワップチェーンと作り直し、2 つの枠と提示 (描画先の写し)、退役の印、提示した画像の読み戻し。試験 `vulkan_headless_probe`・`vulkan_wsi_headless`・`vulkan_wsi_resize`・`vulkan_wsi_errors` (設計 §4)。期待出力は手書き。Docker での実行は統合のときに確かめる
- [x] P4-4b: `Gui` の核と `Gui.Headless` のウィンドウ・台本の入力・仮想の時計・故障の注入。ライブラリの根 (`crates/cirka/src/lib.rs` の `lib_roots`)。試験 `gui_headless_frames`・`gui_headless_input`・`gui_headless_errors` (依存: P4-4a)。期待出力は手書き。Docker での実行は統合のときに確かめる
- [x] P4-4c: 音声 (`Audio`・押し込み・統計) とヘッドレスの受け皿、ウィンドウと音声、ウィンドウとネットワーク (`Chan`)。試験 `gui_headless_audio`・`gui_window_audio`・`gui_net_together` (依存: P4-4b)。期待出力は手書き。Docker での実行は統合のときに確かめる
- [x] P4-4d: ランタイムの `cirka_main_thread_call` (`crates/cirka-runtime`)。macOS は最初のスレッドの頼みの繰り返し **[macOS だけの部分は CI ではクロスビルドだけ]**、Linux と Windows はそのまま呼ぶ。ランタイムの単体テストと IR のゲート
- [x] P4-4e: SDL3 の裏方 (`Gui.Sdl`・`Gui.Sdl.Sys`・`Gui.Sdl.Decode`)、`layout_check.c`、見本 (`gui_triangle`・`gui_input_echo`・`gui_audio_tone`) と SPIR-V の語の並び。試験 `gui_sdl_decode`・`gui_sdl_programs_compile` (依存: P4-4c・P4-4d)
- [x] P4-4f: クロスビルド。Windows (SDL3 の取得・`vulkan.lib`・見本のリンク・配置の検査) **[Windows だけ]**、macOS (`sdl3/`・配置の検査・`scripts/mac-gui-smoke.sh`) **[macOS だけ]**、成果物の検査、15-gpu-and-remote.md §3.2 の書き換え (依存: P4-4e)
- [x] P4-4g: 遠隔の任意の確認 (主のセッションが `scripts/remote.sh` で行い、結論を FEAT-0290 に書く) **[Windows・macOS の実機]** (依存: P4-4f)

## 受け入れ条件

- [x] Linux のヘッドレスの試験が CI で通り、リーク 0 (CI の run 52168424786 の cirkalang-run: `cirkalang_run` は 428 ケースが通り、失敗 0、飛ばし 0)
- [x] Windows と macOS のクロスビルドが通る (CI の run 52168424786 の cross (windows)・cross (macos))
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI。run 52168424786、全ジョブ成功)

## メモ

- 2026-12-27: 設計を書いた (21-gui-input-audio.md)。裏方は SDL3 (動的リンク、C のシムなし)。Linux の CI は `VK_EXT_headless_surface` のスワップチェーンに P4-2b の描画先を写す。
  FEAT-0290 の項目のうち GLFW のバインディング (SDL3 にする)・スワップチェーン・オフスクリーンの比較はこのチケットが引き取り、ウィンドウの起動確認と回収は FEAT-0290 に残す (設計 §9)。
- 2026-12-27: P4-4a を feat/phase4 に統合した。CI は 52117525978 (6b40aa81。lint・unit・cirkalang-run 193/0/0・cirkalang-rest) と、IR の比較 52123387860 対 52122243127 (a582ec04): Vulkan の外の 854 は同じ、変わったのは Vulkan の 11 本 (リリースとデバッグで 22。WSI の分だけ IR が約 7〜9% 大きい)、足したのは WSI の試験 4 本 (8)。スワップチェーンの作り直しに失敗する経路を通る試験はまだない。
- 2026-12-27: P4-4b を書いた (`lib/cirkalang/gui/Gui.cirka`・`Gui/Headless.cirka`、試験 3 つ)。実装で決めた細部は設計に書いた:
  型と構成子は同じ名前空間なので `Fault Int Fault` を `FaultAt`、`GuiError` の `Audio` を `AudioFailed` にした (§3.3・§7)。`NativeWindow` は線形な値でなく裏方の関数の表 (§5.2)。
  ヘッドレスの時計は `events` ごとに 1 フレーム進む (§3.2)。`Minimized` も古い印を付ける (§5.2)。最小化の回りの `steps` は `execute` で投入する (§5.3)。誤りは `withWindow` の終わりに `fromVkError` で写す (§7)。
  別のスレッドから使う試験は書けない: `VkIO s` を別のスレッドの `IO` で動かす公開の道がない (§5.2)。検査は守りとして残した。
- 2026-12-27: P4-4c を書いた (`Gui` の音声、`Gui.Headless` の `Sink`、試験 3 つ)。実装で決めた細部は設計に書いた:
  `backend` は純粋な値でウィンドウと音声の共有の状態を作れないので、仮想の装置と受け皿を `Sink` (`newSink`・`sinkBackend`・`advanceAudio`・`sinkSamples`・`sinkDropped`) にした (§3.4)。
  `BackendOps` には音声を開く関数を足し、押し込む・数える・閉じるは開いた流れの表 `AudioOps` に置いた (§5.6)。容量は 1 フレームから 10 秒分 (§5.5)。
  `VkIO` は線形な `Audio` を運べないので、`withWindowAudio` が `Audio` をウィンドウのリージョンに `Sound s` として貸す (§5.5、ADR-386 に追記)。
- 2026-12-27: P4-4d。`cirka_main_thread_call` と頼みの待ち行列を `crates/cirka-runtime/src/main_thread.rs` に置いた。macOS だけ `start.rs` で最初のスレッドが受け持つ (`main` のスレッドを作る前に始め、プロセスが終わるまで止めない。レビューの指摘で、終了の処理の間も最初のスレッドで動くようにした)。Linux と Windows は呼んだスレッドで呼ぶ。単体テストは試験用のスレッドを最初のスレッドに見立てる (別のスレッドからの呼び出し・N×M の同時呼び出し・受け持つスレッドがないとき・受け持つスレッド自身から・止める間に積まれた頼み)。macOS の部分は CI のクロスビルドだけで確かめた。実機の Mac では動かしていない (設計 §6.1、P4-4g の遠隔の確認で見る)。
- 2026-12-27: P4-4d を feat/phase4 に統合した。CI は 52125021363 (2b071d35: unit 1284/0、misc の IR、runtime は試験の誤りで 1 本落ちた) と 52130605195 (b7248820: lint、runtime の debug と optimized が各 165/0/3)。最初の実行で、試験の `mix` が引数の XOR の上位 8 ビット (0x44) にスレッド番号を OR していて、`r >> 56` の比較がスレッド番号によっては外れた (0x44 | 9 = 77)。下位 56 ビットと上位 8 ビットを分けて直した (b7248820、試験だけ)。IR は irbase と比べて 876 本すべて同じ。クロスビルドは 52120576759 (542ecb3d、windows と macos)。待ち行列の TSan は未確認 (CI はランタイムの単体試験を debug と optimized でしか走らせない)。BUG-0322 の枝で TSan の段が入る。
- 2026-12-27: P4-4e1 (P4-4e の前半。ウィンドウを開かない部分)。`Gui.Sdl.Sys` (SDL3 の関数・主スレッドの関数のアドレス・`mainThreadCall`・定数)、純粋な `Gui.Sdl.Decode` (`decodeEvent`、binary32 は整数の計算で正確に作る)、`lib/cirkalang/gui/sdl/layout_check.c` (`CHECK` の 150 行) を書いた。
  試験は `gui_sdl_decode` (期待出力は手書き)、`gui_sdl_layout_check_matches_the_library` (C のファイルとライブラリの定数が両方の向きで一致)、`fail/vulkan/gui_sound_escape` (`Sound s` がリージョンの外に出ない、E1200)。
  `SDL_EVENT_QUIT` も `CloseRequested` にした (設計 §5.1)。SDL3 の位置と番号は本物のヘッダでまだ確かめていない (P4-4f のクロスビルドで `layout_check.c` をコンパイルして確かめる)。`Gui.Sdl`・見本・`gui_sdl_programs_compile` は P4-4e2。
- 2026-12-27: P4-4e2 (P4-4e の後半)。SDL3 の裏方 `Gui.Sdl` (`backend`・`delay`)、見本 3 つ (`tests/cirkalang/gui/`)、試験 `gui_sdl_programs_compile` (Core・MIR・LLVM IR を -O0 と -O2 で作り、`opt -passes=verify`。リンクしない) と `gui_sdl_sample_shaders_match_glslc` を書いた。実装で決めた細部は設計 §2.3・§5.1・§5.5・§8.2 に書いた:
  レビューの要求で、`SDL_Init` の前に `SDL_QUIT_ON_LAST_WINDOW_CLOSE` を切り、1 回の閉じる操作が 1 つの `CloseRequested` になる (`Gui.Sdl.Sys` に `SDL_SetHint` を足した)。最小化の間の大きさは 0 × 0 (事象で追う)。SDL の不足は経過時間と再生したフレームの差の最大で近似する (§5.5)。
  見本の SPIR-V の語は仮の値で、CI の bless の走りで `glslc` の語が入る。SDL3 のある机上と実機ではまだ動かしていない (P4-4f・P4-4g)。
  起票: BUG-0318 (`currentExtent` が決まった面では最小化の 0 × 0 が効かない)、BUG-0319 (`Window` から作り直しの回数を読めないので、`gui_triangle` は大きさの変化の回数を印字する)。
- 2026-12-27: P4-4e3。BUG-0318・BUG-0319 を直し (`sideOf`・`chainSize`、`windowStats`・`windowPresentName`)、レビューの指摘を入れた: `Gui.Sdl` の最小化は `SDL_GetWindowFlags` の `SDL_WINDOW_MINIMIZED` (64 ビットのまま) で読む (事象で追わない)、`gui_audio_tone` の待ちに上限 (5 秒)、`gui_triangle` は PNG を書けなければ終了コード 1。
  設計に書いた: 作り直しの回数の数え方 (§4.3)、不足は 0 にならないことと時計のずれ (§5.5)、`mainError` の既知の問題 (§6.1、BUG-0322 を起票)。試験は `gui_headless_stats`・`vulkan_side_of` (期待出力は手書き)。見本の SPIR-V の語は P4-4e2 のまま仮の値 (bless で入る)。
- 2026-12-27: BUG-0322 を直した。ランタイムに `cirka_main_thread_call_cstr`・`cirka_main_thread_call_copy` を足し、`Gui.Sdl` は誤りの文言 (1024 バイト) と文字入力の事象の文 (ウィンドウの文の領域 65536 バイト、`SDL_PollEvent` と `SDL_WaitEventTimeout` の両方) を、最初のスレッドの上で同じ頼みの中で写す (§6.1)。`gui_audio_tone` は諦めたときと押し込みの失敗で終了コード 1。
- 2026-12-27: P4-4f (クロスビルド)。CI の走り (`ci-cross: windows-tests,macos-runtime`) の結果は主のセッションが確かめる。
  - Windows: `tests` のステージが SDL3 3.2.30 の `SDL3-devel-3.2.30-VC.zip` を取得して大きさと SHA-256 を確かめ (値は最初のダウンロードのもの。別の経路では確かめていない)、`scripts/gen-vulkan-def.sh` が `Vulkan.Sys` の `link "vulkan"` のブロックから作った `.def` を `llvm-dlltool` で `vulkan.lib` にし、3 つの見本を `tests-win/gui/` にリンクして `SDL3.dll` を隣に置く。`layout_check.c` は xwin のヘッダとともに `-fsyntax-only` でコンパイルし、外れればビルドが失敗する。`check-cross-artifacts.py --tests` が 3 つの見本の import (`SDL3.dll` があり、`gui_triangle`・`gui_input_echo` は `vulkan-1.dll` も。`gui_audio_tone` は `vulkan-1.dll` を要らない。C ランタイムはない。`vulkan-1.dll` から import する関数は本体の関数と `VK_KHR_surface`・`VK_KHR_swapchain` の 10 個だけ) と隣の `SDL3.dll` を確かめる。
  - macOS: Ubuntu 24.04 の段 `sdl3` が dmg (37,513,597 バイト、SHA-256 `ec6441cf…`) を確かめ、7-Zip 23 で展開し、`sdl3/SDL3.framework/Versions/A/{SDL3,Headers,Resources}` と `sdl3/libSDL3.dylib` (複製) に置く。**install name は `@rpath/SDL3.framework/Versions/A/SDL3`** (両方のスライス。設計 §8.2 に書いた)。リンクは 1 つも持たない (GitHub の成果物はリンクを残さない)。`check-cross-artifacts.py sdl3` がビルドの中と `macos --runtime` で、install name・arm64 の署名・複製の一致・ヘッダ・リンクのないことを確かめる。`layout_check.c` は builder のステージで aarch64 と x86_64 の macOS 向けにコンパイルする (ベースのイメージの macOS SDK と `Headers/`)。
  - `scripts/mac-gui-smoke.sh WORK ARTIFACT [NAME…]` を足した (POSIX `sh`、作業ディレクトリの中だけ、`VULKAN_SDK` が空なら止まる。`gui_triangle`・`gui_audio_tone` を時間の上限の下で動かし、`gui_input_echo` は名前を渡したときだけ。「不足 0」は合格の条件にしない)。`build-cross.sh` は `--runtime` で `sdl3/` も取り出す (新しいフラグはない)。15-gpu-and-remote.md §3.2 の「遠隔ホストに必要なもの」を書き換え (GLFW → SDL3、遠隔ホストには入れず作業ディレクトリに置く)、§3.2.2・§3.2.4・§3.2.5 に足した。
  - 試験 (`tests/cross_build.rs`、`misc`): `.def` の生成 (偽のソースと本物のソース)、Windows と macOS の Dockerfile の固定値と順序 (取得 → 大きさ → SHA-256 → 展開)、成果物の検査 (見本の import・`SDL3.dll`・install name・署名・複製・リンク)、`build-cross.sh` の `sdl3/` の取り出し、`mac-gui-smoke.sh` の形と偽の `cirka` での実行。
  - 道具: `scripts/gen-vulkan-def.sh` を新しく足した (`.def` の生成を試験するため、`build-win-tests.sh` から分けた)。
- 2026-12-27: P4-4f2 (macOS の成果物に MoltenVK)。P4-4g が使う Mac には Vulkan SDK も `libvulkan` も `libMoltenVK` もなく、Mac には何も入れないので、MoltenVK を SDL3 と同じに扱った。CI の走りは主のセッションが確かめる (P4-4f は CI が通るまで印を付けない)。
  - `docker/Dockerfile.macos` に Ubuntu 24.04 の段 `moltenvk` (`sdl3` の隣、`BUILD_RUNTIME=1` のときだけ) を足し、MoltenVK 1.4.2 の `MoltenVK-macos.tar` (59,563,008 バイト、SHA-256 `f95765a6…`。主のセッションのダウンロードと GitHub の API の `digest` の 2 経路で一致) を確かめ、`libMoltenVK.dylib` (fat、install name `@rpath/libMoltenVK.dylib`) と `LICENSE` (Apache-2.0) だけを実ファイルで `moltenvk/` に置く。`scripts/build-cross.sh` が `--runtime` で `moltenvk/` も取り出す。
  - `check-cross-artifacts.py moltenvk DIR` を足し (両スライスの動的ライブラリと install name・`Apache License`・リンクと余計なファイルのないこと)、`macos --runtime` も成果物の `moltenvk/` に動かす。任意の項目だった「使う Vulkan の関数の輸出をシンボル表で確かめる」は入れなかった (成果物の検査が `lib/` を読むことになる)。
  - `scripts/mac-gui-smoke.sh`: `VULKAN_SDK` があれば変わらない。空で `ARTIFACT/moltenvk/libMoltenVK.dylib` があれば、`WORK/vulkan/lib/` (毎回作り直す) に `libMoltenVK.dylib` と `libvulkan.dylib` の複製を置き、`VULKAN_SDK=WORK/vulkan`・`SDL_VULKAN_LIBRARY` (前者の絶対パス)・`--no-validation` で動かす。引き継いだ `VK_*`・`MVK_*` は外して名前だけ表示する。どちらもなければ 2 通りを挙げて止まる。使った方法は `Vulkan:` の行と `results/vulkan.txt` に書く。
  - 試験 (`tests/cross_build.rs`、`misc`): `the_checker_checks_the_moltenvk_directory_of_the_mac` (良い例と、スライス 1 つ・install name 違い・種類違い・LICENSE の欠け・別のライセンス・リンク・余計なファイル)、`the_macos_image_checks_and_unpacks_the_moltenvk_tar` (固定値と順序・段)、`the_macos_smoke_script_links_moltenvk_from_the_artifact_without_an_sdk` (複製 2 つ・環境変数・`--no-validation`・古い複製の置き換え)。既存の `dockerfiles_have_the_stages_and_pins`・`the_macos_runtime_check_includes_sdl3`・`build_cross_*` ・smoke script の試験は MoltenVK を含むように広げた。
  - 設計: 21 §8.2・§8.3、15 §3.2・§3.2.5。第三者のバイナリは成果物の中だけにあり、リポジトリには置かない (SDL3 は zlib、MoltenVK は Apache-2.0)。実機では未確認 (P4-4g)。
- 2026-12-27: P4-4g の Mac の最初の走り (CI の走り 52150014118 の成果物 `cross-macos`、556312e3。ローダなしの MoltenVK 1.4.2、`--no-validation`)。`gui_audio_tone` は通り、`gui_triangle` は `Invalid the Vulkan instance lacks the extension VK_KHR_portability_enumeration` で止まった (PNG なし)。
  - 原因: macOS の SDL3 は面の拡張に `VK_KHR_portability_enumeration` を返し、`instanceExtensions` は面の拡張をすべて必須にしていた。ローダなしの MoltenVK はこの拡張を列挙しない (ローダの拡張なので、なくてよい)。
  - 直し: この拡張は必須にせず、インスタンスが列挙したときだけフラグと共に 1 回有効にする。`VK_KHR_get_physical_device_properties2` は列挙されればいつも有効にする (ローダなしでもデバイスは `VK_KHR_portability_subset` を見せ、1.0 ではこれが要る)。選び方を純粋な `instanceExtensionsFor` (試験のために公開) に分けた。Linux (ローダあり) で有効にする拡張とフラグは変わらない (21 §4.1・§8.2)。
  - 試験: `tests/cirkalang/run/v010/vulkan_instance_extensions.cirka` (macOS のローダのあり・なし、計算だけ、面の拡張の欠け)。Mac で成果物の `cirka` でビルドし、期待出力と一致した。`cirka fmt --check --syntax=v2` も Mac で通した。
- 2026-12-27: P4-4g を終え、このチケットを閉じた。遠隔の確認の結論は FEAT-0290 に書いた: macOS では gui_triangle と gui_audio_tone が
  ローダなしの MoltenVK (直接リンク)・検証レイヤーなしで通り、描いた PNG が頂点のデータと合う。gui_input_echo はビルドだけ。
  Windows の描画は未確認 (ウィンドウを出すにはタスクスケジューラが要り、作業ディレクトリの外に書くため)。
  受け入れ条件は、16846189 の全体の CI の run 52168424786 で確かめた。ヘッドレスの試験 (`tests/cirkalang/run/v010/gui_*`。
  `requires: vulkan` で、CI では lavapipe) は cirkalang-run の `cirkalang_run` の中で、実行テストの既定どおりリークの検査つきで動く。
