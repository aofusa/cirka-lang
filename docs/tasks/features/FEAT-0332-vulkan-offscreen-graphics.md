# FEAT-0332: オフスクリーンの Vulkan グラフィックス (2D スプライト・3D メッシュ・画像の試験) (Phase 4 P4-2b)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0331
- 設計: [15-gpu-and-remote.md](../../design/15-gpu-and-remote.md)

## 概要

Phase 5 のゲームとブラウザの描画の土台。ウィンドウを使わずに画像へ描き、PPM (と PNG) に書き出して、CI でヘッドレスに画像を比べる。スワップチェーンと WSI は、P4-4 で遠隔のホストに合わせて足す。

## 作業内容

- [x] イメージ・イメージビュー・サンプラー。色 (`R8G8B8A8_UNORM`) と深度 (`D32_SFLOAT`) の付属物
- [x] レンダーパス (または動的レンダリング)・グラフィックスパイプライン (頂点とフラグメントのシェーダ)・頂点とインデックスのバッファ・変換行列 (ユニフォームかプッシュ定数)
- [x] 2D のスプライトの一括の描画 (テクスチャ付きの四角形) と、3D のメッシュ (深度と簡単な光源)
- [x] 画像をバッファへ写して、PPM と PNG に書き出す
- [x] 期待の画像との比較 (画素ごとの差の上限と、違う画素の割合)。期待の画像は bless で作り、小さく保つ

## 受け入れ条件

- [x] lavapipe で 2D と 3D の場面を描き、期待の画像と一致する。検証レイヤーの誤り 0、リーク 0
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

### 2026-12-27 設計 (step 1) とレビュー

- 設計は `docs/design/15-gpu-and-remote.md` §2.6 (ADR-378〜380)。レビューの 7 点の修正と 3 点の明記を反映した (EARLY_FRAGMENT_TESTS を src の段に含める、資源の検査を `Uniform`・`StorageBuffer` と `OpTypeImage` まで広げる、能力は `Shader` だけ、属性の位置は 4 の倍数、装置の上限の追加、作業用のステージングの使い回し、試験の追加)。

### 2026-12-27 実装 (step 2、CI 未実行)

- ライブラリ: `lib/cirkalang/vulkan/Vulkan.cirka` (描画先・テクスチャ・サンプラー・頂点とインデックスのバッファ・スプライトの一括・グラフィックスパイプライン・SPIR-V の反映・パスと読み戻しの `Step`・使用中の数を番号で比べる確保)、`Vulkan/Image.cirka` (`Picture`・比較・PPM・PNG)、`Vulkan/Linear.cirka` (4×4 行列)、組み込みのシェーダ `shaders/{sprite,mesh}.{vert,frag}`。
- 試験の基盤: `tests/lib.rs` の `shaders()` が `.vert` / `.frag` を `<name>.vert.spv.inc` / `<name>.frag.spv.inc` にする。シェーダの写しの一致を `vulkan_shader_copies_match_the_library` に足した。
- 試験 (`tests/cirkalang/run/v010/`): `vulkan_image_codecs` (GPU なし)・`vulkan_sprites`・`vulkan_texture`・`vulkan_readback`・`vulkan_mesh` (`Keep` のパスを含む)・`vulkan_graphics_errors`。C ヘルパの記号は試験の名前を頭に付けた (BUG-0290)。
- 期待出力は手で書いた (PNG・CRC の値は Python の `zlib` で計算)。コンパイルと実行はまだしていないので、Docker と CI で型の誤りを直し、期待出力を bless で確かめる必要がある。特に `vulkan_graphics_errors` の誤りの文と順番、`vulkan_mesh` の見える面と中心の画素は、実際の出力で確かめる。
- 立方体の光の値 (回転 Y −0.7・X 0.55、距離 5、視野 0.8、光 (−0.3, −0.5, −0.8)、環境光 0.3) は、見える 3 面のどのチャネルも小数部が 0.5 から 0.1 以上離れ、各面の中心の画素が縁から 3 画素以上内側にあるように選んだ。
- 状態は `in-progress` のまま (受け入れ条件の CI と、描画が期待どおりであることの確認が残る)。

### 2026-12-27 実装のレビューの修正

- `Vulkan.Image.readBytes`: ディレクトリは `fopen` で開け、`ftell` が 2⁶³−1 を返す。`n + 1` が桁あふれする大きさは `Err`、`malloc` の失敗を確かめ (`writeBytes` も)、`fread` が読んだバイトだけを見る。`vulkan_image_codecs` にディレクトリを読む試験を足した。
- プッシュ定数の大きさの反映: `RowMajor` の行列は `MatrixStride` × 行の数。途中の値を 129 に飽和させて桁あふれを防ぎ、構造体の入れ子を 8 段までにした。`vulkan_graphics_errors` に row_major の `mat2x4` のシェーダ (`rowmajor.vert`) の試験を足した。
- PNG の格納ブロックは残りの長さを引数で渡し、バイトの並びを 1 回だけたどる (1920×1080 で約 5 億回たどっていた)。
- `vulkan_graphics_errors` の最後の検査の画素を、三角形の斜めの縁の上にある (6, 6) から (7, 5) に変えた。
- 記録 (今は直さない): テクスチャを使う描画は 1 回ごとにデスクリプタセットを 1 つ使うので、実行中の描画は 64 までである。Phase 5 のゲームでは足りなくなりうる。(テクスチャ, サンプラー) ごとに 1 つのセットを共有するのは後の作業とする。
- 2026-12-27: 閉じる前の確かめ。
  - 期待の画像との比較は、§2.6.10 のとおり、縁から離れた画素の値をプログラムが文字で出し、`.stdout` で比べる形にした (画像のハッシュは使わない)。`comparePictures` は画素ごとの差の上限と違う画素の割合で比べる。
  - 280713f4 の bless (CI run 52094037732): lint・cirkalang-run (162 件が成功、失敗 0)・cirkalang-rest が成功し、期待出力の変化は 0 (手書きのまま合った)。書式の差分 (空白と改行だけ) を 09970dd4 で入れた。
  - 09970dd4 の試験の実行 (CI run 52097820403): fmt・clippy・cirkalang-run (162 件)・cirkalang-rest が成功。検証レイヤーを有効にしたネイティブの実行で誤り 0、リークの検査あり。
  - インタプリタの実行では検証レイヤーの出力を検査しない (BUG-0287)。ほかの群は feat/phase4 に統合した後の全体の実行で確かめる。レビューは合格。
