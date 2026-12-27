# FEAT-0331: Vulkan コンピュートの拡張 (転送・非同期・行列積と Attention) (Phase 4 P4-2a)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0251
- 設計: [15-gpu-and-remote.md](../../design/15-gpu-and-remote.md)

## 概要

Phase 6 の LLM の推論に向けて、`lib/cirkalang/vulkan` のコンピュートを広げる。CI では Docker の lavapipe で試す。

## 作業内容

- [ ] デバイスローカルのバッファと、ホストから見えるステージングのバッファを通した転送 (`vkCmdCopyBuffer`)。メモリの型の選び方
- [ ] 非同期の投入: 投入するとフェンス付きの待ちの値を返し、それを待つか確かめる。複数の投入を同時に持てる
- [ ] デスクリプタプールの再利用と、構造を持つプッシュ定数 (整数と f32 の並び)
- [ ] 行列積 (共有メモリで区画に分ける) と Attention (QKᵀ・softmax・V、因果のマスクを指定できる) の GLSL コンピュートシェーダ (`glslc` で SPIR-V にする)
- [ ] CPU の参照の結果との比較 (許す誤差は設計に書く)

## 受け入れ条件

- [ ] lavapipe での実行の試験が通り、検証レイヤーの誤り 0、リーク 0
- [ ] 既存の Vulkan のサンプルと試験が変わらず通る
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ
