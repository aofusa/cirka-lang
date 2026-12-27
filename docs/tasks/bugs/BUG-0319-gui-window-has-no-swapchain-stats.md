# BUG-0319: `Gui` のウィンドウから作り直しの回数を読めない

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0335 (P4-4e2、見本 `gui_triangle`)
- 関連: FEAT-0335, 21-gui-input-audio.md §5.2・§8.2

## 現象

設計 §8.2 の `gui_triangle` は「作り直しの回数」を印字する。ところが `Window s` のスワップチェーンは非公開で、`Gui` に `Vulkan.swapchainStats`・`presentModeName` に当たる関数がない。
`gui_triangle` は代わりに、フレームの大きさが変わった回数を数えて印字している。最小化と復帰 (大きさが同じ) や `OUT_OF_DATE` による作り直しは数えられない。

## 再現手順

`tests/cirkalang/gui/gui_triangle.cirka` で `Vk.swapchainStats` を呼ぼうとすると、`Window s` から `Swapchain s` を得る公開の関数がない。

## 期待される動作

`Gui` が `windowStats : Window s -> VkIO s (Int, Int)` (作り直しの回数・生きている描画先の数) と `windowPresentMode : Window s -> VkIO s String` を公開し、見本と試験が読める。

## 原因

P4-4b の `Gui` の API (§5.2) に入れていない。

## 修正

- [x] 回帰テストを追加 (新しい実行試験 `gui_headless_stats`: 最初・大きさの変化・最小化・最小化のまま・復帰の後の回数と提示の方式。期待出力は手書き)
- [x] 修正: 2 つの関数を `Gui` に足し、`gui_triangle` を作り直しの回数の印字に戻す

## メモ

- `Gui.cirka` は P4-4e2 の範囲外なので、起票だけした。
- 2026-12-27 (P4-4e3): 直した。`windowStats : Window s -> VkIO s (Int, Int)` と `windowPresentName : Window s -> VkIO s String`。`windowPresentMode` は `WindowOptions` の欄の取り出しが既に使っているので、名前の関数は `windowPresentName` にした。注入できる `OUT_OF_DATE` はヘッドレスにないので、試験は大きさの変化・最小化・復帰だけ。
