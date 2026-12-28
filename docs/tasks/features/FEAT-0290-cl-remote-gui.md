# FEAT-0290: 遠隔環境での GUI サンプル (ウィンドウ + 描画)

- 状態: done
- トラック: CirkaLang
- マイルストーン: CX 遠隔環境での GUI 検証 (任意)
- 優先度: P2
- 依存: FEAT-0052, FEAT-0053, FEAT-0054, FEAT-0253
- 設計: [15-gpu-and-remote.md](../../design/15-gpu-and-remote.md)

## 概要

遠隔の macOS (MoltenVK) / Windows で、ウィンドウを開いて Vulkan で三角形を描画する。可能な範囲で行う任意のチケット。

## 作業内容

- [x] ウィンドウの束縛: GLFW ではなく SDL3 で行った (`Gui.Sdl`、FEAT-0335、21-gui-input-audio.md)
- [x] スワップチェーンと描画パイプライン (P4-4a の WSI、P4-2b の `meshPipeline`、FEAT-0335・FEAT-0332)
- [x] オフスクリーン描画と参照画像の比較 (P4-2b、FEAT-0332。CI の Linux で lavapipe)
- [x] ウィンドウ起動確認: macOS (ログインセッション)
- [ ] ウィンドウ起動確認: Windows (対話セッションへの起動) — 未確認。今の遠隔の規則では行えない (理由はメモ)
- [x] 結果を docs/artifacts/remote/ に回収

## 受け入れ条件

- [x] 少なくとも一方のホストで描画を確認し、結果をチケットに記録 (macOS)
- [x] テストを追加し `scripts/ci.sh` が通る (FEAT-0335 の試験。CI の run 52168424786)

## メモ
- 2026-12-27: P4-4g (FEAT-0335) の結論。CI の run 52168424786 (16846189) の成果物で、主のセッションが `scripts/remote.sh` で行った。
  - macOS (arm64、Apple M4): `scripts/mac-gui-smoke.sh` で、SDL3 の見本 3 本をビルドし、gui_triangle と gui_audio_tone を動かした。
    Vulkan は成果物の MoltenVK 1.4.2 を直接リンクし (ローダなし)、検証レイヤーなし (`--no-validation`) で確かめた。検証レイヤーでは確かめていない。
    - gui_triangle: ウィンドウを開いて 120 フレーム描き (スワップチェーンの作り直し 1 回)、終了コード 0。書いた PNG (1280×960) には、
      暗い背景に、頂点の色 (左上が赤、右上が緑、下が青) を補間した三角形が 1 つあり、頂点のデータ (Vulkan のクリップ空間は y が下向き) と合う。
    - `otool -L` は libSystem、`@rpath/libMoltenVK.dylib`、`@rpath/SDL3.framework/Versions/A/SDL3` の 3 つ。`DYLD_PRINT_LIBRARIES=1` で
      読み込まれた libMoltenVK は 1 つ (libvulkan は 0)。MoltenVK の記録では、Vulkan 1.0 のインスタンスで
      `VK_KHR_get_physical_device_properties2` が、デバイスで `VK_KHR_portability_subset` が有効になり、`vkCreateDevice` は成功した。
    - gui_audio_tone: 48000 フレームを押し込み、48000 フレームを再生して終了コード 0 (underrun 1838 フレームは測った値で、合否の条件ではない)。
    - gui_input_echo はビルドだけ (対話の見本で、閉じるまで終わらないので動かしていない)。
    - 同じ成果物で、`tests/cirkalang/macos-smoke.txt` の 75 本 × release/debug は 150 本とも通った。
  - Windows: 描画は未確認。ssh から起こしたプロセスは対話セッションに出ないので、タスクスケジューラ (`schtasks`) で起こす必要があるが、
    タスクの登録は作業ディレクトリの外に書く (AGENTS.md の遠隔の規則)。GPU のドライバもキャッシュを外に書きうるので、`gui/*.exe` は
    動かしていない。`scripts/win-run-tests.ps1` では、CirkaLang のプログラム 30 本 × release/debug が全部通り、`runtime-cirka_rt` は
    110 本のうち 1 本が落ちた (BUG-0331、テストの子の準備の不足)。
  - ログと PNG は docs/artifacts/remote/mac/ と docs/artifacts/remote/win/ に回収した (git 管理外)。
