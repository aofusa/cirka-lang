# FEAT-0331: Vulkan コンピュートの拡張 (転送・非同期・行列積と Attention) (Phase 4 P4-2a)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0251
- 設計: [15-gpu-and-remote.md](../../design/15-gpu-and-remote.md)

## 概要

Phase 6 の LLM の推論に向けて、`lib/cirkalang/vulkan` のコンピュートを広げる。CI では Docker の lavapipe で試す。

## 作業内容

- [x] デバイスローカルのバッファと、ホストから見えるステージングのバッファを通した転送 (`vkCmdCopyBuffer`)。メモリの型の選び方
- [x] 非同期の投入: 投入するとフェンス付きの待ちの値を返し、それを待つか確かめる。複数の投入を同時に持てる
- [x] デスクリプタプールの再利用と、構造を持つプッシュ定数 (整数と f32 の並び)
- [x] 行列積 (共有メモリで区画に分ける) と Attention (QKᵀ・softmax・V、因果のマスクを指定できる) の GLSL コンピュートシェーダ (`glslc` で SPIR-V にする)
- [x] CPU の参照の結果との比較 (許す誤差は設計に書く)

## 受け入れ条件

- [x] lavapipe での実行の試験が通り、検証レイヤーの誤り 0、リーク 0
- [x] 既存の Vulkan のサンプルと試験が変わらず通る
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

設計: 15-gpu-and-remote.md §2.4 (ADR-370〜373)。`Vulkan.cirka` に `DeviceBuffer`・`Step`・`submit`/`wait`/`poll`・`attempt` などを足した。
`dispatch` は `execute` (`submit` + `wait`) の上に作り直し、v006 の試験は変えていない。シェーダの原本は `lib/cirkalang/vulkan/shaders/` (行列積・Attention)。

### 追加した試験 (`tests/cirkalang/run/v010/`、すべて `requires: vulkan`・検証レイヤー有効)

| 試験 | 内容 |
|------|------|
| `vulkan_staging` | device-local への往復 (大きさ 1・63・64・65・1000・4099)、device-local 同士でシェーダ、転送・実行・転送を 1 回の投入で、device-local 間の転送 |
| `vulkan_async` | 2 つの投入を両方の順序で待つ、`poll`、実行中のバッファの保護 (ホストの読み書き・競合する投入・途中で失敗した確保の巻き戻し)、プールとフェンスの再利用 (150 回・40 同時)、`wait` されない `Pending`、途中終了 (`throw`) のあとにデバイスが使えること |
| `vulkan_matmul` | 行列積を CPU (`Float`) と比べる (37×53 · 53×29 ほか。device-local とホストのバッファ) |
| `vulkan_attention` | Attention を CPU と比べる (因果マスクの有無、`t != s`、64 行を超える `t`) |
| `vulkan_errors` | 大きさ・シェーダ・バッファと push 定数の数と種類・ワークグループ数・バッファ数の誤りが `VkError` になる |
| `tests/cirkalang.rs` の `vulkan_shader_copies_match_the_library` | 試験の `.comp` が `lib/cirkalang/vulkan/shaders/` の原本と同じ |

- 期待出力 (`.stdout`) は手で書いた。値は `True`・固定の文字列だけで、生の浮動小数は出さない。
- 検証レイヤーの誤りは標準出力に出るので、ネイティブ実行の出力の比較で失敗になる。インタプリタの実行では、レイヤーの出力は捕まえられない (v006 と同じ)。
- 言語の例外を捕まえる手段がないので、`withGpu` の後始末は例外では走らない (設計 §2.4.4)。

### 残り

- CI での実行 (コンパイルと lavapipe での結果の確認。CI で出た誤りを直す)。
- 壊れた SPIR-V の中身 (先頭の語は正しいが命令が不正) はドライバに渡る。lavapipe での挙動は試していない。

### レビュー後の修正

- バッファの大きさの掛け算の丸め (`maxStorageBufferRange` と掛け算の前に比べる)、フェンスの取得の失敗で確保が残る誤り、`copyDevice` の同じバッファ、デスクリプタプールの数え上げ (`Invalid`)、`robustBufferAccess`。`vulkan_errors` と `vulkan_matmul` に試験を足した。

### CI で見つかったこと

- **C のシンボル名の衝突 (v006 の退行)**: インタプリタは全試験の C ヘルパを 1 つのプロセスへ大域のシンボルで読み込む。`vulkan_matmul` の `matmul_spv` を v006 `vulkan_compute` が見つけ、4 バイトの push の配置に 12 バイトのブロックのシェーダが入って、行列積が 0 になり、検証レイヤーの `VUID-VkComputePipelineCreateInfo-layout-07987` が出た。ライブラリの誤りではない。各試験の C ヘルパは、シンボルに試験の名前を付ける (`vulkan_matmul_matmul_spv`)。
- **ICE**: BUG-0285。`do` ブロックの文の位置の `if` が、暗黙のリージョンを持つ関数を呼ぶと起きる。`if` を別の関数 (`waitInOrder`) に包むと避けられる。
- **検証レイヤーの出力と失敗**: ライブラリは `VK_EXT_debug_utils` のメッセンジャを持たない。レイヤーは誤りをプロセスの標準出力に書く。ネイティブの実行では、インタプリタの結果 (期待出力と比べ済み) との標準出力の比較で失敗になるので、検証の誤りは試験を落とす。インタプリタの実行では、出力がハーネスの標準出力に出て捕まえられない。ネイティブの段階まで進まない場合は、ログを見るしかない。これを直すには `crates/` かハーネスの変更が要るので BUG-0287 に起票した。
- **終了時に残るオブジェクトの数 (`vulkan_async`)**: ネイティブの各実行は、終了時に同じ数のオブジェクトを残さなければならない (CAF も数える)。`poll` が `C.VK_NOT_READY` と比べるのは、GPU が未了のときだけで、定数 (トップレベルの値) は最初の使用で評価されるので、未了だった実行が 1 つ多く残した。フェンスの状態は `code r` の整数 (0・1) で分けるようにして、タイミングによらないようにした。
- 2026-12-27: 02268435 の試験の実行 (CI run 52086546039) で、fmt・clippy・cirkalang-run (156 件)・cirkalang-rest がすべて成功した。レビューは合格。feat/phase4 に統合した。
