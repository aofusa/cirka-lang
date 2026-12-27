# BUG-0318: 面の currentExtent が決まっていると、最小化の 0 × 0 が効かない

- 状態: todo
- 重大度: minor
- 発見箇所: FEAT-0335 (P4-4e2、`Gui.Sdl` の最小化の大きさ)
- 関連: FEAT-0335, 21-gui-input-audio.md §2.3・§4.3

## 現象

`Vulkan.makeSw` の `sideOf` は、面の `currentExtent` が決まっている (`0xFFFFFFFF` でない) と、その値をそのまま使い、面の源の大きさ (`SurfaceSource` の 3 つ目) を見ない。
`Gui.Sdl` は最小化の間 0 × 0 を返すが、`currentExtent` が最小化でも 0 でない面 (X11、macOS の MoltenVK) では、`Minimized` の後の作り直しで元の大きさのスワップチェーンができ、`beginFrame` がフレームを返し続ける。
macOS では隠れたウィンドウへの FIFO の提示が表示まで待つことがあり、最小化の間に繰り返しが止まりうる。

Windows (最小化で `currentExtent` が 0 × 0) と Wayland (`currentExtent` が決まっていない) では起きない。ヘッドレスの面も決まっていないので、CI では再現しない。

## 再現手順

macOS か X11 で `gui_triangle` を動かし、ウィンドウを最小化する (P4-4g の遠隔の確認)。

## 期待される動作

面の源が 0 × 0 を返す間は、`currentExtent` によらず最小化として扱う (スワップチェーンを作らず、`beginFrame` は `Nothing`)。

## 原因

`sideOf cur want lo hi` が `cur` の決まっているときに `want` を見ない (`lib/cirkalang/vulkan/Vulkan.cirka`)。

## 修正

- [ ] 回帰テストを追加 (ヘッドレスでは `currentExtent` が決まらないので、`sideOf` の単体の `test` か、決まった値を渡す内部の関数の試験)
- [ ] 修正: `want <= 0` なら `cur` によらず 0 にする

## メモ

- `Vulkan.cirka` は P4-4e2 の範囲外なので、起票だけした。
