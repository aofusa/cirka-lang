# FEAT-0335: GUI・入力・音声の共通層 (`lib/cirkalang/gui/`) (Phase 4 P4-4)

- 状態: in-progress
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
- [ ] P4-4b: `Gui` の核と `Gui.Headless` のウィンドウ・台本の入力・仮想の時計・故障の注入。ライブラリの根 (`crates/cirka/src/lib.rs` の `lib_roots`)。試験 `gui_headless_frames`・`gui_headless_input`・`gui_headless_errors` (依存: P4-4a)
- [ ] P4-4c: 音声 (`Audio`・押し込み・統計) とヘッドレスの受け皿、ウィンドウと音声、ウィンドウとネットワーク (`Chan`)。試験 `gui_headless_audio`・`gui_window_audio`・`gui_net_together` (依存: P4-4b)
- [x] P4-4d: ランタイムの `cirka_main_thread_call` (`crates/cirka-runtime`)。macOS は最初のスレッドの頼みの繰り返し **[macOS だけの部分は CI ではクロスビルドだけ]**、Linux と Windows はそのまま呼ぶ。ランタイムの単体テストと IR のゲート
- [ ] P4-4e: SDL3 の裏方 (`Gui.Sdl`・`Gui.Sdl.Sys`・`Gui.Sdl.Decode`)、`layout_check.c`、見本 (`gui_triangle`・`gui_input_echo`・`gui_audio_tone`) と SPIR-V の語の並び。試験 `gui_sdl_decode`・`gui_sdl_programs_compile` (依存: P4-4c・P4-4d)
- [ ] P4-4f: クロスビルド。Windows (SDL3 の取得・`vulkan.lib`・見本のリンク・配置の検査) **[Windows だけ]**、macOS (`sdl3/`・配置の検査・`scripts/mac-gui-smoke.sh`) **[macOS だけ]**、成果物の検査、15-gpu-and-remote.md §3.2 の書き換え (依存: P4-4e)
- [ ] P4-4g: 遠隔の任意の確認 (主のセッションが `scripts/remote.sh` で行い、結論を FEAT-0290 に書く) **[Windows・macOS の実機]** (依存: P4-4f)

## 受け入れ条件

- [ ] Linux のヘッドレスの試験が CI で通り、リーク 0
- [ ] Windows と macOS のクロスビルドが通る
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

- 2026-12-27: 設計を書いた (21-gui-input-audio.md)。裏方は SDL3 (動的リンク、C のシムなし)。Linux の CI は `VK_EXT_headless_surface` のスワップチェーンに P4-2b の描画先を写す。
  FEAT-0290 の項目のうち GLFW のバインディング (SDL3 にする)・スワップチェーン・オフスクリーンの比較はこのチケットが引き取り、ウィンドウの起動確認と回収は FEAT-0290 に残す (設計 §9)。
- 2026-12-27: P4-4a を feat/phase4 に統合した。CI は 52117525978 (6b40aa81。lint・unit・cirkalang-run 193/0/0・cirkalang-rest) と、IR の比較 52123387860 対 52122243127 (a582ec04): Vulkan の外の 854 は同じ、変わったのは Vulkan の 11 本 (リリースとデバッグで 22。WSI の分だけ IR が約 7〜9% 大きい)、足したのは WSI の試験 4 本 (8)。スワップチェーンの作り直しに失敗する経路を通る試験はまだない。
- 2026-12-27: P4-4d。`cirka_main_thread_call` と頼みの待ち行列を `crates/cirka-runtime/src/main_thread.rs` に置いた。macOS だけ `start.rs` で最初のスレッドが受け持つ (`main` のスレッドを作る前に始め、プロセスが終わるまで止めない。レビューの指摘で、終了の処理の間も最初のスレッドで動くようにした)。Linux と Windows は呼んだスレッドで呼ぶ。単体テストは試験用のスレッドを最初のスレッドに見立てる (別のスレッドからの呼び出し・N×M の同時呼び出し・受け持つスレッドがないとき・受け持つスレッド自身から・止める間に積まれた頼み)。macOS の部分は CI のクロスビルドだけで確かめた。実機の Mac では動かしていない (設計 §6.1、P4-4g の遠隔の確認で見る)。
- 2026-12-27: P4-4d を feat/phase4 に統合した。CI は 52125021363 (2b071d35: unit 1284/0、misc の IR、runtime は試験の誤りで 1 本落ちた) と 52130605195 (b7248820: lint、runtime の debug と optimized が各 165/0/3)。最初の実行で、試験の `mix` が引数の XOR の上位 8 ビット (0x44) にスレッド番号を OR していて、`r >> 56` の比較がスレッド番号によっては外れた (0x44 | 9 = 77)。下位 56 ビットと上位 8 ビットを分けて直した (b7248820、試験だけ)。IR は irbase と比べて 876 本すべて同じ。クロスビルドは 52120576759 (542ecb3d、windows と macos)。待ち行列の TSan は未確認 (CI はランタイムの単体試験を debug と optimized でしか走らせない)。BUG-0322 の枝で TSan の段が入る。
