# BUG-0318: 面の currentExtent が決まっていると、最小化の 0 × 0 が効かない

- 状態: done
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

- [x] 回帰テストを追加 (ヘッドレスでは `currentExtent` が決まらないので、判断の関数 `sideOf`・`chainSize` を公開し、実行試験 `vulkan_side_of` で値を渡す)
- [x] 修正: `want <= 0` なら `cur` によらず 0 にする。片方の辺だけが 0 でも面全体を最小化にする (`chainSize`)

## メモ

- `Vulkan.cirka` は P4-4e2 の範囲外なので、起票だけした。
- 2026-12-27 (P4-4e3): 直した。`sideOf` は `want <= 0` を先に見て 0 を返す。`makeSw` の判断を `chainSize` に出し、幅か高さのどちらかが 0 なら (0, 0) にする。呼び出しは `makeSw` だけ (`sideOf` は `chainSize` から)。ヘッドレスの面は `currentExtent` を決めないので、既存の試験の出力は変わらない。規則は設計 §4.3。
  逆の場合 (源は正で `currentExtent` が 0 × 0。Windows の復帰の途中): `beginFrame` の復帰の判断は源の大きさだけを見るので、毎フレーム作り直しを試み、スワップチェーンはできない。作り直しの回数 (`swapchainStats`) はそのたびに増える。数え方は設計 §4.3 に書いた (回数は診断用で、作った回数ではない)。
