# 15. GPU (Vulkan compute) と遠隔環境での GUI 検証

## 1. 方針

| 環境 | 対象 | 位置づけ |
|------|------|----------|
| **Docker (x86_64 Linux)** | **Vulkan のコンピュートシェーダによる計算のみ** (ウィンドウなし) | CirkaLang v0.0.6 の必須範囲 |
| 遠隔の macOS / Windows (ssh) | ウィンドウを開いて描画する GUI | **任意** (可能であれば行う)。v0.0.6 のリリース条件には含めない |

- ターゲットは引き続き x86_64 Linux。Docker 内には GPU も表示装置もないため、GUI は扱わない (ADR-028)。
- 遠隔ホストの接続先 (ssh のホスト名・別名) と作業ディレクトリは **環境依存の情報なので `.env` だけに書き、git で管理しない** (ADR-029)。
  設計書・チケット・スクリプト・コミットメッセージには変数名だけを書き、実際のホスト名やパスを書かない。

## 2. Vulkan compute (Docker 内、CirkaLang v0.0.6)

### 2.1 実行環境

- Mesa の **lavapipe** (CPU で動くソフトウェア Vulkan 実装) を使い、GPU なしで Docker 内でテストできるようにする。
- ホストに GPU がある場合は、デバイス (`/dev/dri`) をコンテナに渡して実機の Vulkan ドライバでも動かせる
  (任意。`CIRKA_VULKAN_ICD` で ICD を選ぶ。`scripts/env.sh` が `VK_DRIVER_FILES` / `VK_ICD_FILENAMES` にする)。
- Docker イメージへの追加パッケージ: `libvulkan-dev` (ヘッダとローダ。bindgen のテストが使うので FEAT-0048 で追加済み)。
  FEAT-0251 で `mesa-vulkan-drivers`、`vulkan-tools`、`vulkan-validationlayers`、`glslc` (GLSL → SPIR-V)、`spirv-tools` を加えた
  (Ubuntu 24.04 では lavapipe は `llvmpipe (LLVM 20.1.2)`、Vulkan 1.4)。`scripts/ci.sh` はこれらがあることを確かめる。

### 2.2 構成

| 層 | 内容 |
|----|------|
| `Vulkan.Sys` (`lib/cirkalang/vulkan/Vulkan/Sys.cirka`) | `cirka bindgen --module=Vulkan.Sys --link=vulkan` で `vulkan_core.h` から生成した extern 宣言 (FEAT-0048, 0250)。v0.1.0 (FEAT-0307) では `--syntax=v2` で作り直し、`cirkalang-fmt` で整形した v2 の出力 (30,826 行) を置く (既定の構文が v2 なので既定でも同じ)。生成物をコミットし、テストで生成し直した結果と比べる。legacy の出力とは宣言ごとに比べる (`bindgen_system_headers`) |
| `Vulkan` (安全なラッパ) | `withGpu` が作るリージョン `s` に資源 (`Gpu s` / `Buffer s e` / `Pipeline s`) の型を結び付け、作った資源の破棄の処理をリージョンの中の一覧に積んで、終わりに作った逆順に実行する (ADR-097)。構成子は非公開 (ADR-096)。バッファは host-visible・coherent のメモリを作成時からマップしておく。`dispatch` は同期 |
| シェーダ | GLSL で書き、`glslc` で SPIR-V にする。実行時にファイルから読む (`spirvFile`) か、`glslc -mfmt=c` の配列を C のファイルでリンクして埋め込む (`spirv`)。CirkaLang から SPIR-V を生成することは対象外 (第二段階で検討) |

当初の案は各ハンドルを `LType` + `Release` で包み、破棄の順序を所有関係で、マップを借用で表すものだった。
バッファがデバイスより先に破棄されることを線形型で表すには、子が親の借用を持ち続ける入れ子が要り、`Release` は親のハンドルを受け取れない。
リージョンと破棄の一覧なら、順序は積んだ順で自動的に正しく、使用後の破棄と破棄漏れは v0.0.3 のリージョンの型規則 (E1200) で防げる (ADR-097)。
API と規則の詳細は [spec-v0.0.6.md](cirkalang/spec-v0.0.6.md) §3。

### 2.3 サンプルと検証

- ベクトル加算、SAXPY、行列積、リダクション (`tests/cirkalang/run/v006/vulkan_compute.cirka`)。CPU (CirkaLang) で計算した結果と完全に一致することを確認する
  (値は整数か 2 進で正確に表せる数にして、浮動小数の誤差がないようにしている)。
- 検証レイヤー (`VK_LAYER_KHRONOS_validation`) を有効にして実行し、その出力 (標準出力) がないことを期待出力との比較で確かめる。
- ワークグループ数を部分集合型で表し (`{x : Int | 1 <= x && x <= 65535}`)、v0.0.4 の検証機能が実用 API に使えるかを評価した
  (spec-v0.0.6.md §3.5: 静的に決まる制約には向き、他の値に依存する制約は実行時の検査にした)。

### 2.4 コンピュートの拡張: 転送・非同期の投入・行列積と Attention (FEAT-0331、Phase 4 P4-2a)

Phase 6 の LLM 推論 (重みを VRAM に置き、行列積と Attention を何度も投入する) のために、`Vulkan` を次のように広げる。既存の API (`buffer`・`fromList`・`write`・`read`・`arg`・`pipeline`・`dispatch`) は変えず、`tests/cirkalang/run/v006/vulkan_compute.cirka` は期待出力も含めてそのまま通す。

#### 2.4.1 メモリと転送 (ADR-370)

| 型 | メモリ | ホストから |
|----|--------|-----------|
| `Buffer s e` (既存) | host-visible・coherent。作成時からマップする。**ステージング用**としても使う | `write` / `read` |
| `DeviceBuffer s e` (新規) | device-local。マップしない | 見えない。`copyToDevice` / `copyFromDevice` の転送だけ |

- どちらも usage は `STORAGE | TRANSFER_SRC | TRANSFER_DST`。シェーダへは `arg` / `deviceArg` で渡せる。
- **大きさの上限 (ADR-373)**: バッファの大きさは、デバイスの `maxStorageBufferRange` (保証される最小は 128 MiB。`withGpu` が物理デバイスから読む) までに限る。
  デスクリプタの範囲はバッファ全体なので、これを超えるバッファはシェーダに渡せないからである。
  要素数 `n` と要素の大きさ `size` は、**掛け算の前に** `n > maxStorageBufferRange / size` を比べる (掛けると 64 ビットで丸められ、`2^62 + 1` 個の `CFloat` が 4 バイトになって、`write` の要素数の検査が確保した大きさを超える書き込みを許してしまう)。
  `n < 1`、要素の大きさが 1 未満、上限を超える場合は `Invalid` で、Vulkan を呼ばない。`Buffer` も `DeviceBuffer` も同じ検査を通る。
  Phase 6 の重みで 128 MiB を超えるテンソルは、複数のバッファに分ける (デバイスが大きい上限を持てばそのまま使える)。
- メモリの型の選び方 (`vkGetBufferMemoryRequirements` の `memoryTypeBits` に含まれる型から、先頭の合うもの):
  - `DeviceBuffer`: `DEVICE_LOCAL` を持ち `HOST_VISIBLE` を持たない型を先に探す。なければ `DEVICE_LOCAL` を持つ型。
  - `Buffer` (ステージング): `HOST_VISIBLE | HOST_COHERENT` を持ち `DEVICE_LOCAL` を持たない型を先に探す。なければ `HOST_VISIBLE | HOST_COHERENT` を持つ型。
- lavapipe は 1 種類のメモリ (device-local かつ host-visible) しか持たないので、上の「先に探す」は外れて 2 番目の探索になる。**それでも転送は省略しない**:
  `DeviceBuffer` はマップせず、`vkCmdCopyBuffer` を必ず通す。実機 (device-local と host-visible が別の型) と同じ経路を lavapipe で試すためである。
- 転送は `Step` の 1 つ (`copyToDevice` / `copyFromDevice` / `copyDevice`)。バッファ全体を写し、両者のバイト数が違えば `Invalid` (実行前に検査し、Vulkan を呼ばない)。
  便宜として、ステージングを作って写して待つ `upload` / `download` も置く (呼ぶたびにステージングを作り、`withGpu` の終わりまで残る。繰り返すなら自分でステージングを持って `Step` を使う)。
- 同期 (`vkCmdPipelineBarrier`): 各 `Step` の後に、シェーダと転送の書き込みを、シェーダ・転送・ホストの読み書きへ見えるようにする全体の障壁を 1 つ入れる。
  ホストが書いたステージングは、`vkQueueSubmit` の暗黙の保証で見える (coherent)。最後の障壁がホストへの可視化を兼ねるので、`wait` の後に `read` できる。

#### 2.4.2 非同期の投入 (ADR-371)

```
submit  : Gpu s -> List (Step s) -> VkIO s (Pending s)   -- 投入して、すぐ返る
wait    : Gpu s -> Pending s -> VkIO s ()                -- 終わるまで待つ (何度呼んでもよい)
poll    : Gpu s -> Pending s -> VkIO s Bool              -- 終わっていれば True (待たない)
execute : Gpu s -> List (Step s) -> VkIO s ()            -- submit して wait
run     : Pipeline s -> List (Arg s) -> List Push -> Int -> Int -> Int -> Step s
```

- 1 回の `submit` は 1 つのコマンドバッファと 1 つのフェンスで、`Step` の列を順に実行する (行列積 → Attention のように、途中を CPU に戻さずに並べられる)。
  1 回の `submit` の中の `Step` どうしは、障壁で順序が付く。
- `Pending s` は、フェンス・コマンドバッファ・デスクリプタセット・使用中のバッファの一覧を持つ。複数の `Pending` を同時に持てる (別々のバッファを使う限り)。
  `wait` / `poll` が終わりを見つけると、コマンドバッファとデスクリプタセットを返し、フェンスを再利用のために戻し、バッファの使用中の印を外す。2 回目以降の `wait` は何もしない。
- `dispatch` (同期) は `execute` に 1 つの `run` を渡すものとして作り直す。

#### 2.4.3 実行中のバッファの保護 — 静的に検査すること・実行時に検査すること (ADR-371)

静的 (型):

- `Gpu s`・`Buffer s e`・`DeviceBuffer s e`・`Pipeline s`・`Step s`・`Pending s` はどれもリージョン `s` の型で、`withGpu` の外へ持ち出せない (E1200)。
  したがって、**バッファの解放は `withGpu` の終わりにしか起きず**、プログラムが実行中のバッファを解放する操作は存在しない (個別の解放関数を作らない)。
- `DeviceBuffer` に `read` / `write` はない (型が合わない)。ホストが device-local のメモリを直接さわる誤りは型で防ぐ。
- 構成子はすべて非公開 (ADR-096) なので、`Pending` を偽造して `wait` を飛ばすことも、ハンドルを作ることもできない。

**この保護の前提**: `argRead` / `deviceArgRead` は、シェーダがそのバッファを読むだけだという**利用者の宣言**で、シェーダが本当に書かないかは検査しない (SPIR-V の読み取りだけの印は見ない)。
2.4.3 の「データ競合が起きない」は、宣言が正しいときに限る。読み取りと宣言して実際には書くシェーダを、同時に走らせた別の投入が読めば競合する。
確実にしたい場合は `arg` / `deviceArg` (書き込みの宣言) を使う。

実行時 (各バッファが持つ使用中の数。リージョンの可変参照 `RefIn s Int`):

- 値は 0 (空き)、n > 0 (読み手 n 個)、-1 (書き手 1 つ)。`submit` は、その中で使うバッファを一度に確保する。
  書き込みに使う引数 (`arg`・`deviceArg`、転送の宛先) は空きを要し、読み取り専用の引数 (`argRead`・`deviceArgRead`、転送の元) は読み手として共有できる。
  確保できなければ何も変えずに `Invalid` で止める。同じ `submit` の中で同じバッファを何度使ってもよい (最も強い使い方に統合する)。
  ただし、`copyDevice` の元と先が同じバッファなら、領域が重なる `vkCmdCopyBuffer` (Vulkan の規則に反する) になるので、統合ではなく `Invalid` にする。
  `submit` は、フェンスが得られない (`vkCreateFence` が失敗する) ときも、確保した使用中の印を外してから失敗する (確保の前にフェンスを得ようとはしない。確保したあとの失敗はすべて同じ経路で巻き戻す)。
- `read` はバッファに書き手がいないとき、`write` は空きのときだけ成功し、そうでなければ `Invalid "the buffer is in use by a submission in flight"`。
- 確保した印は `wait` / `poll` が終わりを見つけたときに外す。印を外す前に別の `submit` が同じバッファを書くことはできない。
  これは Vulkan の規則 (同じバッファへの重なる書き込みはキューの順序だけでは保証されない) を、確保の規則に置き換えたものである。
- 静的に防げないのは、「待つ前に読む」の誤り (`Pending` の値と結果のバッファは別の値であるため、型は両者の関係を持たない)。依存型で `Pending` の中に使用するバッファの集合を持つ案は、`submit` ごとに型が変わり API が重くなるため採らなかった (spec-v0.0.6.md §3.5 と同じ判断)。誤りは実行時の `Invalid` で、GPU を壊さず、データ競合も起きない。

#### 2.4.4 待たれなかった `Pending` と途中終了 (ADR-372)

選択肢:

- (a) `Pending` を線形型にして、`wait` で消費しなければならないようにする。
- (b) バッファ・リージョンを解放する前に、未了のフェンスを必ず待つ。

**(b) を採る。** 理由:

- `VkIO` はふつうの (非線形の) モナドで、`throw` による途中終了や `attempt` の中の失敗は、手元にある線形値を消費できない。
  (a) にすると、早期終了の経路ごとに `Pending` を待つコードを利用者に書かせるか、`VkIO` を線形モナドに作り直すことになり、`Gpu` の API 全体が変わる。
- 安全に必要なのは「GPU が使っている間は解放しない」だけで、「待つ」ことそのものではない。待ち忘れは性能の問題 (結果を読まないなら、待たなくてもよい) であって、安全性の問題ではない。
- (b) は 1 か所 (`withGpu` の終わり) の保証で、すべての経路 (正常終了・`throw`・`attempt` で捨てた失敗・`wait` を忘れた `Pending`) に効く。

実装: `withGpu` は計算が終わると (成功でも失敗でも)、破棄の一覧を実行する**前**に `vkDeviceWaitIdle` を呼ぶ。その後で、作った逆順に壊す。

- フェンスは `Pending` が持たずに、`Gpu` の再利用の一覧 (`RefIn`) から借りる。作ったフェンスは作成時に破棄の一覧へ入れる。
  待たれなかった `Pending` のフェンスも破棄され、二重に破棄されることも、破棄されずに残る (検証レイヤーの誤り) こともない。
- コマンドバッファとデスクリプタセットは、待たれなかった場合はコマンドプール・デスクリプタプールの破棄とともに解放される (デバイスが空いた後なので有効)。
- 言語の例外 (`panic`・`exit`) はプロセスを終えるので、`withGpu` の後始末は走らない。OS がデバイスとメモリを回収する (ライブラリ側に例外を捕まえる手段はまだない。FEAT-0332 以降で例外の捕捉が入ったら、同じ `settle` を `finally` で包む)。

#### 2.4.5 デスクリプタプールの再利用と構造を持つプッシュ定数 (ADR-373)

- デスクリプタプールは `dispatch` ごとに作るのをやめ、`Gpu` が `withGpu` の中で 1 つ持つ。`FREE_DESCRIPTOR_SET_BIT` を付け、最大 64 セット・1024 記述子。
  `Step` ごとにセットを 1 つ取り、終わりに `vkFreeDescriptorSets` で返す。1 つのパイプラインのバッファは 16 まで (`pipelineWith` が検査する)。
  `Gpu` は、実行中の (`wait` / `poll` に見届けられていない) 投入が持つセットと記述子の数を数え、新しい `submit` が 64 セットか 1024 記述子を超えるときは、Vulkan を呼ぶ前に `Invalid` で止める (ドライバの失敗や検証レイヤーの誤りには頼らない)。
  1 回の `submit` が 65 以上の `run` を持つときも同じ。待たれなかった `Pending` は `withGpu` の終わりまで数に残る。
- プッシュ定数は 32 ビット語の並び (`PushInt Int` / `PushFloat Float`。`Float` は f32 に落として書く) で、128 バイト (32 語) まで。
  `pipelineWith g shader buffers kinds` は語ごとの種類 `WordInt` / `WordFloat` / `WordAny` (どちらも受ける) の並びで宣言し、`submit` は個数と種類を検査する (違えば `Invalid`)。
  `pipeline g shader buffers n` は `n` 個の `WordAny` で、既存の使い方を変えない。
- ワークグループ数の部分集合型 (`dispatch`) は残す。計算で決まる数を受ける新しい `run` は、普通の `Int` を受けて `submit` が 1 以上 65535 以下を検査する (Z3 なしで使えるように)。
- SPIR-V は `pipeline` の前に、先頭の語 (0x07230203) と大きさ (4 の倍数で 20 バイト以上) を検査し、違えば `Invalid`。ドライバの誤りや異常終了に頼らない。

#### 2.4.6 シェーダ

どれも GLSL 450 で、`glslc --target-env=vulkan1.0` で SPIR-V にする。原本は `lib/cirkalang/vulkan/shaders/` に置き、試験は同じ内容の写しを使う (`tests/cirkalang.rs` が一致を確かめる)。

- **行列積** `matmul.comp`: `C[M×N] = A[M×K] · B[K×N]` (行優先)。16×16 のワークグループが 16×16 の区画を共有メモリ (`shared float tileA[16][16], tileB[16][16]`) に読み込み、区画ごとに `barrier()` を挟んで積和する。端 (M・N・K が 16 の倍数でない) は、範囲外を 0 として読む。
  バッファ: A・B・C。プッシュ: `M N K` (uint)。ワークグループ数: `(ceil(N/16), ceil(M/16), 1)`。
- **Attention (1 ヘッド)** `attention.comp`: `O = softmax(Q·Kᵀ·scale (+ マスク)) · V`。`Q[T×D]`・`K[S×D]`・`V[S×D]`・`O[T×D]`、`D ≤ 64`。1 つの呼び出しが問い合わせの 1 行を担当する。
  行ごとに、スコアの最大値 → 指数の和 → 重み付きの和の 3 回走査 (安定な softmax。スコアは再計算する)。
  因果マスク (`causal != 0`): 行 `i` (0 起算) は、キーの位置 `j <= i + (S - T)` だけを見る (キャッシュの後ろの `T` 個が問い合わせの位置)。見えるキーが 0 個の行は 0 を書く。
  バッファ: Q・K・V・O。プッシュ: `T S D` (uint)、`scale` (float。普通は `1/sqrt(D)`)、`causal` (uint)。ワークグループ数: `ceil(T/64)`。

**範囲外のアクセス (ADR-373)**: `matmul` や `attention` に、バッファが持つより大きい `m`・`n`・`k`・`t`・`s` を渡すと、シェーダはバッファの外を読み書きする。
`Step` を作る側 (ライブラリ) はシェーダの意味を知らないので、大きさを検査できない。そこで、デバイスを作るときに **`robustBufferAccess`** (Vulkan 1.0 の必須機能) を有効にする:
範囲外の読み取りは 0 (または、そのバッファに結び付いたメモリの中の値) になり、範囲外の書き込みは捨てられる (または、そのバッファのメモリの中に収まる)。バッファの外のメモリには触れない。
範囲外の行の内容は仕様で決まらないので、試験は異常終了しないことだけを見る。範囲検査のぶん、アクセスは少し遅くなりうる。性能が要る利用者には、大きさを検査してから `Step` を作る関数を上に作ってもらう (Phase 6 の層)。
機能が使えないデバイスでは `vkCreateDevice` が失敗し、`Failed "vkCreateDevice"` になる。

#### 2.4.7 CPU の参照との許容誤差

参照は CirkaLang の `Float` (f64) で書く。GPU は f32。

| 計算 | 入力 | 許容 |
|------|------|------|
| 転送の往復 | 任意の f32 | 一致 (ビットが同じ) |
| 行列積 | 1/8 の倍数 (積は 1/64 の倍数で、和は f32 で正確) | 絶対誤差 1e-5 (実際は一致する) |
| 行列積 (一般の入力) | — | 相対誤差 `K × 2⁻²³` の程度。試験には使わない |
| Attention | 1/8 の倍数。\|o\| < 1 | 絶対誤差 2e-4 (f32 の `exp` と除算・長さ ≤ 64 の和) |

試験は、期待出力に生の浮動小数を載せない (和の順序や `exp` の実装に依存するため)。許容に収まるかどうかの `True` と、CPU 側で決まる丸めた整数だけを出す。

#### 2.4.8 検証レイヤーと試験

- 試験は検証レイヤーを有効にして走らせる。検証レイヤーの誤りは標準出力に出るので、ネイティブ実行の出力の比較で失敗になる (v006 と同じ)。
  `submit` / `wait` / 転送 / プールの使い方が Vulkan の規則に反すると、期待出力と合わなくなる。
- 試験は `tests/cirkalang/run/v010/vulkan_*.cirka`: 転送の往復 (作業グループの大きさの倍数でない大きさを含む)、2 つの非同期の投入 (待つ順序の入れ替え・poll・使用中の保護)、行列積 (37×53 と 53×29)、Attention (因果マスクの有無)、誤りの経路 (`VkError` で、異常終了しない)、`wait` されない `Pending` と途中終了。

### 2.5 オフスクリーンのグラフィックス (FEAT-0332 の概要。P4-2b が詳しくする)

Phase 5 のゲームとブラウザのために、ウィンドウなしの描画を足す。lavapipe で CI が自動で試す。

- 描画先は `VkImage` (カラー + 深度)。スワップチェーンは使わず、描いたあとに画像をバッファへ `vkCmdCopyImageToBuffer` で写し、`read` で PPM / PNG にして比べる。
- 資源の型は 2.4 と同じ方針 (リージョン `s` の型・非公開の構成子・破棄の一覧)。`Image s`・`RenderTarget s`・`GraphicsPipeline s`・`VertexBuffer s v`・`IndexBuffer s`。頂点バッファ・インデックスバッファは 2.4.1 の `DeviceBuffer` と転送で作る。
- パイプラインは動的レンダリングを使わず、レンダーパス (カラー・深度) とフレームバッファを使う (Vulkan 1.0 の範囲で、MoltenVK でも動く)。シェーダは頂点・フラグメントを GLSL から SPIR-V にする。
- `submit` / `wait` / `Pending` と、実行中の資源の保護 (2.4.3・2.4.4) は、描画のコマンドにもそのまま使う (`Step` に描画を足す)。
- 試験は、2D のスプライト (テクスチャ付きの四角形。色だけの四角形は 1×1 の白いテクスチャに頂点の色を掛ける)・3D のメッシュ (深度の前後と簡単な光) を描き、プログラムが印字する画素ごとの検査で合否を決める。PPM のハッシュは合否に使わない。
- 詳しい設計は 2.6。

### 2.6 オフスクリーンのグラフィックス: 描画先・パイプライン・読み戻し・画像の試験 (FEAT-0332、Phase 4 P4-2b)

2.5 の概要を詳しくする。ウィンドウ・スワップチェーン・WSI は扱わない (2.6.11)。2.4 の API と試験は変えずにそのまま通す。

#### 2.6.1 モジュールの分け方

| モジュール | ファイル | 内容 |
|-----------|----------|------|
| `Vulkan` | `lib/cirkalang/vulkan/Vulkan.cirka` | 描画先・テクスチャ・サンプラー・頂点とインデックスのバッファ・グラフィックスパイプライン・描画の `Step`。`Gpu`・`Step`・`Pending` の非公開の構成子を使うので、同じモジュールに置く |
| `Vulkan.Image` | `lib/cirkalang/vulkan/Vulkan/Image.cirka` | CPU 側の画像 `Picture`・色 `Rgba`・PPM と PNG の符号化・画像の比較・バイト列のファイルへの書き出し。`Vulkan.Sys` を読み込まないので、Vulkan なしで使え、試せる |
| `Vulkan.Linear` | `lib/cirkalang/vulkan/Vulkan/Linear.cirka` | 4×4 行列 (`Mat4`、列優先の 16 個の `Float`)。`perspective` (Vulkan のクリップ空間: y は下向き、z は 0..1)・`translation`・`rotationX` / `rotationY`・`mul`・`pushes` (`Push` の並びにする) |

`Picture` は幅・高さと `Array Int` (画素ごとに `r | g<<8 | b<<16 | a<<24`。`R8G8B8A8_UNORM` の 1 画素を `CUInt` で読んだ値と同じ) を持つ。構成子は非公開で、`picture w h f` (画素ごとの関数) と `pictureFrom w h xs` (要素数が `w*h` でなければ `Err`) で作る。`pixel pic x y : Maybe Rgba` は O(1)。

#### 2.6.2 資源と型 (ADR-378)

| 型 (公開) | 持つ Vulkan の物 | 作り方 |
|-----------|------------------|--------|
| `RenderTarget s` | カラーの `VkImage` (`R8G8B8A8_UNORM`、用途 `COLOR_ATTACHMENT \| TRANSFER_SRC \| TRANSFER_DST`)・深度の `VkImage` (`D32_SFLOAT`、用途 `DEPTH_STENCIL_ATTACHMENT \| TRANSFER_DST`)・それぞれのメモリとイメージビュー・フレームバッファ・幅と高さ・通し番号・使用中の数 | `renderTarget g w h` |
| `Texture s` | `VkImage` (`R8G8B8A8_UNORM`、`SAMPLED \| TRANSFER_DST`)・メモリ・イメージビュー・幅と高さ・通し番号・使用中の数 | `texture g pic` (`Picture` から。作るときに転送して待つ)・`whiteTexture g` (1×1 の白) |
| `Sampler s` | `VkSampler` (`CLAMP_TO_EDGE`、ミップマップなし、異方性なし) | `sampler g Nearest` / `sampler g Linear` |
| `GraphicsPipeline s v` | `VkPipeline`・パイプラインレイアウト・デスクリプタセットレイアウト (テクスチャを使うときだけ)・2 つのシェーダモジュール・テクスチャの数・プッシュ定数の種類 | `graphicsPipeline g desc` (2.6.3) |
| `VertexBuffer s v` | device-local の `VkBuffer` とメモリ・頂点の数・通し番号・使用中の数 | `vertexBuffer g xs` (`List v` から。ステージングで転送して待つ) |
| `IndexBuffer s` | device-local の `VkBuffer` (`UINT32`)・インデックスの数・最大のインデックス・通し番号・使用中の数 | `indexBuffer g is` (`List Int` から) |
| `SpriteBatch s` | `VertexBuffer s SpriteVertex` (頂点は host-visible・coherent のメモリに置き、バッチがある間マップしたまま。マップした指し先を `VertexBuffer` の中に持つ。BUG-0337)・`IndexBuffer s`・容量・今の数 (`RefIn s Int`) | `spriteBatch g capacity`・`setSprites g batch sprites` |

- `v` は利用者の頂点の型で、`Storable` な構造体 (`extern "C" { struct … }` で宣言する。配置が C と同じ)。ライブラリは 2 つを公開する:
  `SpriteVertex` (`x y u v : CFloat`、`color : CUInt`。20 バイト) と `MeshVertex` (`px py pz nx ny nz : CFloat`、`color : CUInt`。28 バイト)。`color` は `Rgba` を 1 語に詰めた値。
- `VkImage` を包む内部の型 `Image s` (イメージ・メモリ・ビュー・形式・大きさ) を `RenderTarget` と `Texture` が共有する。`Image s` は公開しない (利用者が触るのは用途の決まった型だけ)。
- どれも 2.4 と同じく、リージョン `s` の型で `withGpu` の外へ出せず (E1200)、構成子は非公開 (ADR-096)、作った物は作った直後に `Gpu` の破棄の一覧に積む。
- バッファの用途 (`bufferUsage`) に `VERTEX_BUFFER | INDEX_BUFFER` を足す。2.4 のバッファも頂点・インデックスに使えるようになるが、ほかの振る舞いは変わらない。
- 描画先とテクスチャのメモリは、2.4.1 の `DeviceBuffer` と同じ規則で選ぶ (`vkGetImageMemoryRequirements` の型から、`DEVICE_LOCAL` かつ `HOST_VISIBLE` でない型、なければ `DEVICE_LOCAL`)。タイリングは `OPTIMAL`。

**`Gpu` の変更**:

- キューの族は、`GRAPHICS` と `COMPUTE` の両方を持つ族を先に探し、なければ今までどおり `COMPUTE` を持つ族にする (lavapipe・MoltenVK・普通の GPU は族 0 が両方を持つ)。
- `open` は、グラフィックスの族が選ばれ、`R8G8B8A8_UNORM` が `COLOR_ATTACHMENT | SAMPLED_IMAGE` を、`D32_SFLOAT` が `DEPTH_STENCIL_ATTACHMENT` を `optimalTilingFeatures` に持つとき (`vkGetPhysicalDeviceFormatProperties`)、レンダーパスを 2 つ作る (2.6.4)。
  そうでないときは理由の文字列を持ち、グラフィックスの関数は `Invalid "the device cannot draw: …"` で止める (計算だけの利用者は今までどおり動く)。`D16_UNORM` への切り替えはしない (深度の精度が変わり、試験の結果が環境で変わるため)。
- 物理デバイスから `maxImageDimension2D` (保証の最小は 4096)・`maxFramebufferWidth` / `maxFramebufferHeight`・`maxViewportDimensions`・`maxDrawIndexedIndexValue` を読む。描画先の幅と高さの上限は、前の 3 つの小さい方にする。
- ライブラリの中で使うステージング (`texture`・`vertexBuffer`・`indexBuffer`・`readPixels`) は、`Gpu` が持つ 1 つの作業用のバッファを使い回す。`setSprites` はステージングを使わない (頂点を直接書く。2.6.3、BUG-0337)。足りないときは、要る大きさと今の 2 倍の大きい方 (`maxStorageBufferRange` まで) で作り直す。
  古いものは `withGpu` の終わりまで残るが、倍々で大きくなるので、合計は最大の要求の 2 倍程度に収まる。`readPixels` を毎フレーム呼んでも、バッファの数は増えない。中の転送はどれも同期 (`execute`) なので、返るときには作業用のバッファは空いている。
- 資源の通し番号の数 (`RefIn s Int`) と、画像のデスクリプタの使用数 (`RefIn s Int`) を `Budget` に足す。

**型で検査すること**:

- 頂点バッファの要素の型とパイプラインの頂点の型が同じ (`VertexBuffer s v` と `GraphicsPipeline s v`)。違う型の頂点を描こうとすると型の誤りになる。
- 描画先・テクスチャ・サンプラー・パイプラインはどれも `withGpu` の外へ出ない。個別の破棄の関数はない。
- device-local の頂点・インデックス・画像には `read` / `write` がない。読み戻しは `Buffer s CUInt` へ写してからだけ。

**実行時に検査すること** は 2.6.6 にまとめる (長さ・最大のインデックス・頂点の形式とシェーダの入力・画像の大きさ)。

#### 2.6.3 グラフィックスパイプライン (ADR-379)

```
data Blend   { Opaque; AlphaBlend; }
data Depth   { NoDepth; DepthTest; }          -- DepthTest: LESS、書き込みあり
data AttrKind { F32 Int; Unorm8x4; }           -- F32 n: n 個 (1..4) の f32。Unorm8x4: 4 バイトを 0..1 の vec4 に
data Attr    { Attr Int AttrKind Int; }        -- location・種類・構造体の中のバイトの位置
data GraphicsDesc { MkGraphicsDesc Shader Shader (List Attr) (List PushKind) Int Blend Depth; }
                                               -- 頂点・フラグメントのシェーダ・属性・プッシュ定数・テクスチャの数 (0 か 1)・混合・深度
graphicsPipeline : Gpu s -> GraphicsDesc -> VkIO s (GraphicsPipeline s v)
spritePipeline   : Gpu s -> Shader -> Shader -> VkIO s (GraphicsPipeline s SpriteVertex)
meshPipeline     : Gpu s -> Shader -> Shader -> VkIO s (GraphicsPipeline s MeshVertex)
```

- 頂点・フラグメントのシェーダは GLSL 450 で書き、`glslc --target-env=vulkan1.0` で SPIR-V にする (2.6.9)。入口は `main`。
- 頂点の入力は 1 つの束縛 (binding 0、`VERTEX` 単位) で、間隔は `sizeOf v`。属性は `Attr` の並びで書く。`F32 n` は `R32_SFLOAT` .. `R32G32B32A32_SFLOAT`、`Unorm8x4` は `R8G8B8A8_UNORM` (どちらも頂点の入力として Vulkan 1.0 で必須の形式)。
- 三角形の並び (`TRIANGLE_LIST`)・面の間引きなし・塗りつぶし・標本 1・`R8G8B8A8_UNORM` へ 1 つのカラーの付属物。
- ビューポートとシザーは動的状態 (`VK_DYNAMIC_STATE_VIEWPORT` / `SCISSOR`、Vulkan 1.0 の範囲) にして、パスの始めに描画先の大きさで設定する。パイプラインは描画先の大きさに依存しない。
- レンダーパスは `Gpu` が持つ (2.6.4)。描画先の形式は決まっているので、どのパイプラインもどの描画先とも互換になる。
- 混合: `Opaque` は混合なし。`AlphaBlend` は `src·αs + dst·(1−αs)` (色)、`αs + dst_α·(1−αs)` (α)。スプライトは `AlphaBlend`、メッシュは `Opaque`。
- 深度: `DepthTest` は `LESS` で書き込みあり、`NoDepth` は深度を読まず書かない。
- テクスチャ: テクスチャの数が 1 のとき、set 0・binding 0 の `COMBINED_IMAGE_SAMPLER` (フラグメント段) を持つ。
- **変換はプッシュ定数で渡す** (段は `VERTEX | FRAGMENT`、128 バイトまで)。ユニフォームバッファにしない理由:
  - デスクリプタも、バッファの確保も、使用中の印もいらない。描画ごとに違う行列をコマンドバッファに直接書ける。
  - 実行中のユニフォームバッファを次のフレームのために書き換える競合 (2.4.3 の使用中の検査に当たる) が、そもそも起きない。
  - 128 バイトはどのデバイスでも保証される。メッシュの 1 回の描画に要るのは 128 バイトちょうど (下)。これを超えるインスタンスごとのデータは Phase 5 で扱う (2.6.11)。

組み込みのシェーダ (原本は `lib/cirkalang/vulkan/shaders/`):

| シェーダ | 入力 | プッシュ定数 | 出力 |
|----------|------|-------------|------|
| `sprite.vert` | `vec2 pos` (画素の座標)・`vec2 uv`・`vec4 color` | `vec2 size` (描画先の幅と高さ。2 語、`WordFloat`) | `ndc = pos / size * 2 − 1` (y は下向きで、画像の行の順と同じ)。`uv` と `color` を渡す |
| `sprite.frag` | `uv`・`color` | — | `color * texture(tex, uv)` |
| `mesh.vert` | `vec3 pos`・`vec3 normal`・`vec4 color` | `mat4 mvp` (16 語)・`vec4 n0, n1, n2` (法線の回転、12 語)・`vec4 light` (xyz は光の向き、w は環境光、4 語)。std430 で 0・64・80・96・112 バイト、計 128 | 頂点ごとの光: `color.rgb * (w + (1 − w) * max(0, dot(N, −L)))`、α はそのまま |
| `mesh.frag` | 色 | — | 色 |

**スプライトはテクスチャ付きの四角形にする** (2.5 の「テクスチャなし」は改めた)。Phase 5 のゲームとブラウザは画像を貼る必要がある。色だけの四角形も同じパイプラインで描く: `whiteTexture` (1×1 の白) に頂点の色を掛ける。

```
data Sprite { MkSprite Float Float Float Float Float Float Float Float Rgba; }  -- x y w h (画素) と u0 v0 u1 v1、色
sprite     : Float -> Float -> Float -> Float -> Rgba -> Sprite    -- テクスチャ全体 (uv は 0..1)
spriteUV   : Float -> Float -> Float -> Float -> Float -> Float -> Float -> Float -> Rgba -> Sprite
```

`setSprites g batch sprites` は、1 つのスプライトを 4 頂点にして (左上・右上・右下・左下)、バッチの host-visible な頂点のメモリへ直接書く (BUG-0337)。`i` 番目のスプライトの頂点は `4i` から `4i+3` で、頂点の列は作らず、末尾で自分を呼ぶ繰り返しで書く (スタックは伸びない)。複写・`submit`・待ち・ステージングはない。書く前に使用中の数を見て (2.4.3 の書き手の規則)、バッチを描く投入が実行中なら `Invalid "the buffer is in use by a submission in flight"` で止める (前の数と前の頂点のまま)。書けてから「今の数」を書き換え、`submit` はその時点の数を読んで描画のインデックスの数にする。数が 0 のスプライトの描画は、記録しない (パスの消去は行う)。インデックスは `spriteBatch` が作るときに `4i, 4i+1, 4i+2, 4i+2, 4i+3, 4i` を書いておき、変えない。容量を超えると `Invalid`。

#### 2.6.4 レンダーパス・描画の `Step` と同期 (ADR-378)

```
data Clear { ClearTo Rgba; Keep; }
data Draw(s : Region) { private … }
pass        : RenderTarget s -> Clear -> List (Draw s) -> Step s
drawSprites : GraphicsPipeline s SpriteVertex -> Texture s -> Sampler s -> SpriteBatch s -> Draw s
drawIndexed : GraphicsPipeline s v -> List (TextureArg s) -> VertexBuffer s v -> IndexBuffer s -> List Push -> Draw s
drawVertices: GraphicsPipeline s v -> List (TextureArg s) -> VertexBuffer s v -> List Push -> Draw s
textureArg  : Texture s -> Sampler s -> TextureArg s
copyFromTarget : RenderTarget s -> Buffer s CUInt -> Step s     -- 画素の数 w*h の要素
copyToTexture  : Buffer s CUInt -> Texture s -> Step s          -- 同じ大きさで写し直す
readPixels  : Gpu s -> RenderTarget s -> VkIO s Picture         -- ステージングを作り、写して待ち、Picture にする
```

- 1 つの `pass` は 1 つのレンダーパスの実行で、描画を並びの順に記録する (同じパスの中の混合は、Vulkan の基本形の順序の保証で順に効く)。
  `ClearTo c` は色を `c`、深度を 1.0 に消してから描く。`Keep` は前の内容を読み込んで (`LOAD`) 重ねて描く。
- `drawSprites` は `drawIndexed` に、スプライトの数の 6 倍のインデックスと `size` のプッシュ定数を与えるもの。
- 描画は 2.4 の `submit` / `wait` / `poll` / `execute` / `Pending` にそのまま入る (`Step` の構成子 `StepPass`・`StepReadback`・`StepUpload` を足す)。1 回の `submit` に計算・転送・描画・読み戻しを混ぜてよい。

**画像の配置 (レイアウト) は「休む配置」で決める**。ライブラリが配置の移行と障壁を決め、利用者は書かない。どの `Step` も、始めと終わりで画像を次の配置にしておく:

| 画像 | 休む配置 | 作るとき |
|------|---------|---------|
| 描画先のカラー | `TRANSFER_SRC_OPTIMAL` | `UNDEFINED → TRANSFER_DST`、`vkCmdClearColorImage` で (0,0,0,0)、`→ TRANSFER_SRC` |
| 描画先の深度 | `DEPTH_STENCIL_ATTACHMENT_OPTIMAL` | `UNDEFINED → TRANSFER_DST`、`vkCmdClearDepthStencilImage` で 1.0、`→ DEPTH_STENCIL_ATTACHMENT` |
| テクスチャ | `SHADER_READ_ONLY_OPTIMAL` | `UNDEFINED → TRANSFER_DST`、`vkCmdCopyBufferToImage`、`→ SHADER_READ_ONLY` |

作るときの移行は、作る関数の中で 1 回 `execute` する。そのため、利用者の手に渡る画像はいつも休む配置にある。

- **パス**: レンダーパスのカラーの付属物は `initialLayout = finalLayout = TRANSFER_SRC_OPTIMAL`、サブパスの中は `COLOR_ATTACHMENT_OPTIMAL`。深度は 3 つとも `DEPTH_STENCIL_ATTACHMENT_OPTIMAL`。
  `loadOp` が `CLEAR` のものと `LOAD` のものの 2 つを `Gpu` が持つ (`loadOp` が違ってもレンダーパスは互換なので、パイプラインとフレームバッファは共通)。`storeOp` は色が `STORE`、深度も `STORE` (`Keep` で次のパスが読む)。
  消す値は `VkClearValue` (共用体) の構成子を使わず、`CFloat` 8 個の配列に色 4 つと深度を書いて `Ptr C.VkClearValue` にする。
- **読み戻し**: カラーは休む配置 (`TRANSFER_SRC_OPTIMAL`) のまま `vkCmdCopyImageToBuffer` で写す。`bufferRowLength = 0`・`bufferImageHeight = 0` (詰めた行。1 画素 4 バイトなので、幅が奇数でも行の間に隙間はない)、`bufferOffset = 0`、色の面だけ。
- **テクスチャの写し直し**: `SHADER_READ_ONLY → TRANSFER_DST` (前の読み取りとの書き込み後の読み取りでない競合 (WAR) なので、実行の依存だけ)、写す、`TRANSFER_DST → SHADER_READ_ONLY`。

休む配置にする理由:

- 配置の状態を `RefIn` で追わなくてよい。記録したが投入に失敗したコマンドバッファ (2.4.3 の巻き戻し) で、追った状態と実際がずれることがない。
- 読み手を共有する投入 (同じテクスチャを読む 2 つのパス) が、配置を変えずに並行できる。
- 代わりに、パスごとにレンダーパスの暗黙の移行が 2 回入る。描画の費用に比べて小さい。

**障壁**: 2.4.1 の「`Step` の後の全体の障壁」を、デバイスがグラフィックスの族を持つときは次に広げる (計算だけのデバイスでは今までどおり。グラフィックスの段の印を計算だけの族で使うのは Vulkan の規則に反するため)。

| | 段 | アクセス |
|-|----|---------|
| 前 (src) | `COMPUTE_SHADER \| TRANSFER \| COLOR_ATTACHMENT_OUTPUT \| EARLY_FRAGMENT_TESTS \| LATE_FRAGMENT_TESTS` | `SHADER_WRITE \| TRANSFER_WRITE \| COLOR_ATTACHMENT_WRITE \| DEPTH_STENCIL_ATTACHMENT_WRITE` |
| 後 (dst) | 上に `HOST \| VERTEX_INPUT \| VERTEX_SHADER \| FRAGMENT_SHADER` を足したもの | 書き込み全部と `SHADER_READ \| TRANSFER_READ \| HOST_READ \| VERTEX_ATTRIBUTE_READ \| INDEX_READ \| COLOR_ATTACHMENT_READ \| DEPTH_STENCIL_ATTACHMENT_READ` |

アクセスはそれぞれ、それを行う段と組にして書く (検証レイヤーが段とアクセスの組を検査する)。アクセスの印は段の印に書いた段にしか効かない。深度の書き込みと `loadOp = CLEAR` は早い段 (`EARLY_FRAGMENT_TESTS`) でも起きるので、src に `LATE_FRAGMENT_TESTS` だけでは足りず、両方を書く (全体の障壁とサブパスの依存の両方)。
サブパスの依存のうち `0 → EXTERNAL` の src はグラフィックスの段だけ (`COLOR_ATTACHMENT_OUTPUT \| EARLY_FRAGMENT_TESTS \| LATE_FRAGMENT_TESTS`)、どちらの依存も `HOST` を含めない (ホストへの可視化は `Step` の後の全体の障壁が行う)。
全体の障壁 (`VkMemoryBarrier`) は画像のメモリにも効くが、配置の移行はしない。移行は上の画像の障壁 (`VkImageMemoryBarrier`) と、レンダーパスのサブパスの依存 (`VK_SUBPASS_EXTERNAL → 0` と `0 → VK_SUBPASS_EXTERNAL`、段とアクセスは上の表と同じ) で行う。
したがって:

- 転送で書いた頂点・インデックス・テクスチャは、次の `Step` のパスで読める。
- パスが書いたカラーは、次の `Step` の `copyFromTarget` で読める (`COLOR_ATTACHMENT_WRITE → TRANSFER_READ`)。
- 読み戻しの転送の書き込みは、最後の全体の障壁で `HOST_READ` へ見えるようになり、`wait` の後に `read` で読める。
- 前のパスの読み戻し (`TRANSFER_READ`) と次のパスの書き込みの競合 (WAR) は、外部のサブパスの依存の実行の依存で順が付く。

**メモリの可視化 (コヒーレントでないメモリ)**: 読み戻しの宛先は 2.4 の `Buffer` で、そのメモリの型は必ず `HOST_COHERENT` を持つ (2.4.1 の選び方が要求する)。
そのため `vkInvalidateMappedMemoryRanges` は要らず、フェンスの待ちと上の障壁 (`HOST_READ`) で十分である。
読み戻しを速くするために `HOST_CACHED` でコヒーレントでない型を使うようにするときは、`wait` の後、`read` の前に、`nonCoherentAtomSize` にそろえた範囲で `vkInvalidateMappedMemoryRanges` を呼ぶ (Phase 5 以降の性能の項目。2.6.11)。

#### 2.6.5 実行中の資源の保護 (ADR-378)

2.4.3 と 2.4.4 の仕組みをそのまま広げる。2 つ目の仕組みは作らない。

- **破棄**: 描画先・イメージ・イメージビュー・サンプラー・フレームバッファ・頂点とインデックスのバッファ・パイプライン・シェーダモジュールは、どれも作った直後に `Gpu` の破棄の一覧に積む。個別に破棄する関数はない。
  破棄は `withGpu` の終わりだけで、その前に `vkDeviceWaitIdle` を呼ぶ (2.4.4)。したがって、描画が終わる前にどれかが破棄されることはない。
- **デスクリプタ**: テクスチャを使う描画は、`submit` のときに共有のプールからセットを 1 つ取り (2.4.5 と同じ)、`wait` / `poll` が終わりを見つけたときに返す。待たれなかったセットは、デバイスが空いた後にプールとともに解放される。
  プールに `COMBINED_IMAGE_SAMPLER` の大きさ 256 を足す。`submit` は、計算のセット・描画のセットの合計が 64、記憶域バッファの記述子が 1024、画像の記述子が 256 を超えるとき、Vulkan を呼ぶ前に `Invalid` で止める。
- **使用中の数**: `RenderTarget`・`Texture`・`VertexBuffer`・`IndexBuffer` は 2.4.3 と同じ使用中の数 (`RefIn s Int`) を持つ。`submit` は次のように一度に確保する:

  | `Step` | 書き手 (空きが要る) | 読み手 (共有できる) |
  |--------|-------------------|-------------------|
  | `pass` | 描画先 (カラーと深度をまとめて 1 つ) | 描画が使うテクスチャ・頂点バッファ・インデックスバッファ |
  | `copyFromTarget` | 宛先の `Buffer` | 描画先 |
  | `copyToTexture` | テクスチャ | 元の `Buffer` |

  作るときの転送も、この確保を通る (中で `execute` する)。`setSprites` は投入せずにホストが頂点を直接書くので、2.4.3 の書き手の規則で調べる: バッチを描く投入が実行中なら `Invalid "the buffer is in use by a submission in flight"` (BUG-0337。前は中の複写の `submit` が `Invalid "submit: a buffer is in use by a submission in flight"` にした)。描画先を `pass` で書いている間に、別の投入がそれを読み戻すことも書くこともできない。
  ホストが読み戻しの `Buffer` を待つ前に `read` すると、2.4.3 どおり `Invalid` になる。
- **同一性**: 確保をまとめる (同じ資源を 2 回使えば 1 回の確保にする) とき、今は `VkBuffer` のアドレスで比べている。非ディスパッチのハンドルは型をまたいで (仕様上は同じ型の中でも) 一意とは限らないので、
  資源ごとに `Gpu` の数から通し番号を振り、番号で比べるように改める (`Mem` に番号を足す。2.4 の振る舞いは変わらない)。
- サンプラーは書き換えられない不変の物で、使用中の数を持たない (破棄が終わりだけなので、それで足りる)。

#### 2.6.6 範囲の検査 (ADR-379)

どれも Vulkan を呼ぶ前に検査し、違えば `Invalid` で止める。

| 何を | どこで | 規則 |
|------|-------|------|
| 頂点バッファの長さ | `vertexBuffer` | 1 個以上。バイト数は 2.4.1 の `bufferBytes` (掛け算の前に割り算で上限と比べる) |
| インデックスバッファ | `indexBuffer` | 1 個以上、3 の倍数 (三角形の並び)、各インデックスは 0 以上 `maxDrawIndexedIndexValue` 以下 (`fullDrawIndexUint32` を有効にしないので、保証は 2²⁴−1 まで。2³²−1 は基本形の再開の値で使わない)。最大のインデックスを覚える |
| 最大のインデックス | `submit` (`pass` の描画ごと) | 最大のインデックス < 頂点バッファの頂点の数。`drawVertices` は頂点の数が 3 の倍数 |
| 描画の数 | `drawIndexed` / `drawVertices` | 範囲はいつもバッファ全体で、利用者は数も始まりも渡さない (範囲外を指せない) |
| 頂点の形式と構造体 | `graphicsPipeline` | 属性は 16 個まで (`maxVertexInputAttributes` の最小)、location は 0..15 で重ならない、`位置 + 属性の大きさ ≤ sizeOf v`、各属性の位置と `sizeOf v` は 4 の倍数、`sizeOf v ≤ 2048` (`maxVertexInputBindingStride` の最小)、位置 ≤ 2047 |
| 頂点の形式とシェーダの入力 | `graphicsPipeline` | SPIR-V の反映 (下) で頂点のシェーダの入力を読み、location ごとに種類 (f32) と成分の数が属性と一致する。シェーダが読む location に属性がない、または属性に入力がない場合も `Invalid` |
| 2 つのシェーダのつながり | `graphicsPipeline` | 頂点のシェーダの段は `Vertex`、フラグメントは `Fragment` (入口 `main` の実行モデル)。フラグメントの入力の各 location は、頂点の出力に同じ型である。フラグメントの出力は location 0 の `vec4` 1 つ |
| シェーダの資源 | `graphicsPipeline` と `submit` | 両方の段で、記憶域が `UniformConstant` (0)・`Uniform` (2)・`StorageBuffer` (12) の変数をすべて調べる。テクスチャの数が 1 なら、フラグメントのシェーダにちょうど 1 つ、set 0・binding 0 の `OpTypeSampledImage` があり、その画像は 2D・f32・配列でない・マルチサンプルでない・標本を取る (`Sampled = 1`)。それ以外の資源 (別の set や binding、`Uniform`・`StorageBuffer`、頂点の段のサンプラー) は宣言にないので `Invalid`。テクスチャの数が 0 なら資源は 0。描画の `TextureArg` の数がパイプラインの数と一致する |
| プッシュ定数 | `graphicsPipeline` と `submit` | 32 語まで、シェーダのプッシュ定数のブロックの大きさ (反映で、メンバの `Offset` と型の大きさから求める。行列は `MatrixStride` × 列の数、`RowMajor` (4) の行列は `MatrixStride` × 行の数 (列のベクトルの成分の数)、配列は `ArrayStride` × 長さ。途中の値は 128 バイトを超えたところで止めて (129 に飽和させて) 桁あふれさせない。構造体の入れ子は 8 段まで (自分を含む壊れた構造体で止まらなくならない)) ≤ 4 × 宣言した語の数。`submit` は 2.4.5 の個数と種類の検査 |
| 画像の大きさ | `renderTarget` / `texture` | 幅と高さは 1 以上で、`maxImageDimension2D`・`maxFramebufferWidth` / `Height`・`maxViewportDimensions` 以下。読み戻しの要素の数 `w*h` は、掛け算の前に `h > (maxStorageBufferRange / 4) / w` を比べる (2.4.1 と同じ) |
| 読み戻し・写し直し | `submit` | `Buffer` の要素の数が `w*h` と等しい |
| スプライト | `spriteBatch` / `setSprites` | 容量は 1 以上で、`4 × 容量` 個の頂点がバッファの上限に収まる。`setSprites` の数は容量以下で、バッチを描く投入が実行中でない (頂点を直接書くため。BUG-0337) |
| `Picture` | `pictureFrom` / 符号化 | 幅と高さは 1 以上 2²⁴ 以下、要素の数は `w*h` |

**SPIR-V の反映**: SPIR-V の語の並びを 1 回走査して、`OpCapability` (17)・`OpEntryPoint` (15)・`OpDecorate` (71: `Location` 30・`Component` 31・`BuiltIn` 11・`DescriptorSet` 34・`Binding` 33・`ArrayStride` 6)・`OpMemberDecorate` (72: `Offset` 35・`MatrixStride` 7・`RowMajor` 4・`BuiltIn` 11)・`OpVariable` (59: 記憶域 `UniformConstant` 0・`Input` 1・`Uniform` 2・`Output` 3・`PushConstant` 9・`StorageBuffer` 12)・`OpTypePointer` (32)・`OpTypeFloat` (22)・`OpTypeInt` (21)・`OpTypeVector` (23)・`OpTypeMatrix` (24)・`OpTypeImage` (25)・`OpTypeSampledImage` (27)・`OpTypeArray` (28)・`OpTypeStruct` (30)・`OpConstant` (43) を読む。
能力は `Shader` (1) と、それが含む `Matrix` (0) だけを受け、ほかは `Invalid` にする (受ける書き方を狭くするほど安全である)。
入力と出力は、入口のインタフェースにあり、`Location` を持つ変数。`Location` のない変数は組み込み (`BuiltIn` か、`BuiltIn` のメンバを持つブロック) でなければならない。成分は f32・i32・u32 の 1..4 個だけを受け、行列・配列の入力と `Component` を持つ入出力は `Invalid "unsupported shader input"`。
語の数が 0 の命令、終わりを越える命令は `Invalid "the shader is not valid SPIR-V code"` で、配列の範囲外を読まない (壊れた SPIR-V で異常終了しない)。
これで、**インタフェースの不一致 (頂点の形式・2 つの段のつながり・資源・プッシュ定数) は `VkError` になる**。反映は命令の本体を検証しないので、SPIR-V の本体の正しさは利用者の責任である (`glslc` が作ったコードを渡す前提)。反映が受けない書き方 (上にない型や能力) は `Invalid` にして、ドライバに渡さない。

範囲の外を読む誤りの最後の守りとして、2.4.6 の `robustBufferAccess` は頂点の読み込みにも効く (範囲外の頂点の属性は 0 などになる)。

#### 2.6.7 2D と 3D

- **2D**: `spriteBatch` に `setSprites` で四角形を入れ、`pass target (ClearTo c) (drawSprites pl tex smp batch :: Nil)` で描く。座標は画素で、左上が (0, 0)。
  テクスチャは `Nearest` で標本を取れば、テクセルの中心が画素の中心に正確に対応する (2.6.8)。アトラスの一部は `spriteUV` で指す。
- **3D**: `MeshVertex` の並びとインデックスから `vertexBuffer` / `indexBuffer` を作り、`meshPipeline` で `DepthTest` の描画をする。面ごとに法線を持たせるため、立方体は 24 頂点・36 インデックス (面ごとに頂点を分ける)。
  光は頂点ごと (グーロー) で、面の 4 頂点の法線と色が同じなので、面の内側の色は一様になる。
  行列は `Vulkan.Linear` で作り、`pushes` で 32 語のプッシュ定数にする (`mvp`、法線の回転の 3 列、光)。

#### 2.6.8 読み戻しと PPM・PNG (ADR-380)

- `readPixels g target` は、ライブラリの作業用のステージング (2.6.3、`Gpu` ごとに 1 つを使い回し、足りなければ倍にする) へ `copyFromTarget` と同じ写しを `execute` して読み、`Picture` にする。何度呼んでもバッファは増えない (`stagingCount` で確かめる)。自分のバッファに写すなら `copyFromTarget` を使う (2.4.1 の `download` と同じ)。
- `Vulkan.Image` の符号化は、純粋な関数でバイト (0..255 の `Int`) の並びを作る。`writeBytes path bytes` が C の `fopen` / `fwrite` / `fclose` で書く (`String` は UTF-8 なので、バイナリを `Std.Fs.writeFile` で書けない)。
  - `ppm pic`: P6 (バイナリ)。`ppmText pic`: P3 (ASCII の `String`。小さい画像を期待出力に載せたいとき)。α は捨てる。
  - `png pic`: 8 ビットの RGBA (色の型 6)・インタレースなし。各行の先頭にフィルタ 0 (なし) を置き、zlib の流れ (`78 01`) の中を**格納 (無圧縮) の deflate ブロック** (1 ブロック 65535 バイトまで、最後のブロックだけ `BFINAL = 1`) にし、終わりに Adler-32、各チャンクに CRC-32 を付ける。
  - 読み戻し (`readPixels`)、符号化 (`png` / `ppm`)、ファイルへの書き込みと読み込み (`writeBytes` / `readBytes`) は、画素やバイトごとに末尾呼び出しで進み、絵の大きさによらない一定のスタックで終わる (BUG-0338)。
- **PNG を CirkaLang の最小の符号器で作る理由**: 新しい依存 (libpng・zlib) を足さない。CI のイメージ (Dockerfile) も遠隔のホストも変えずに済む。
  格納ブロックなら圧縮の実装が要らず、正しさを仕様と少ない試験で確かめられる。大きさは生のデータとほぼ同じだが、試験の画像は小さく、画像を見るのは人の確認のためだけである。
  CRC-32 は 256 要素の表 (`Array Int`、多項式 0xEDB88320) で、`primAndInt` / `primXorInt` / `primShrInt` で 32 ビットに収めて計算する。

#### 2.6.9 シェーダのビルド

- `tests/lib.rs` の `shaders()` を広げる: `<test>.<name>.comp` は今までどおり `<name>.spv.inc` に、`<test>.<name>.vert` は `<name>.vert.spv.inc` に、`<test>.<name>.frag` は `<name>.frag.spv.inc` にする。
  オプションは同じ (`--target-env=vulkan1.0 -O -Werror -mfmt=c`)。段は glslc が拡張子から決める。
- C ヘルパの記号は試験の名前を頭に付ける (`vulkan_sprites_sprite_vert_spv`。BUG-0290 が直るまで)。
- 組み込みのシェーダの原本は `lib/cirkalang/vulkan/shaders/` の `sprite.vert`・`sprite.frag`・`mesh.vert`・`mesh.frag`。試験の写しとの一致を `vulkan_shader_copies_match_the_library` (`tests/cirkalang.rs`) に足す。

#### 2.6.10 画像の試験 (ADR-380)

**合否は、プログラムが印字する画素ごとの検査で決める**。PPM のハッシュは合否に使わない (縁の画素が Mesa の版やドライバで変わると、理由の分からない失敗になるため)。期待の画像のバイナリのファイルは持たない (bless の流れは期待出力をテキストの差分で返す)。

- 検査する画素は、形の縁から 2 画素以上離れた内側と、背景だけにする。
- テクスチャは `Nearest` で標本を取り、色はおもに 0 と 255 にする。これらの検査は**一致** (差 0) を求める。
- **軸にそろい、縁が整数の画素の座標にある四角形** (スプライト) は、画像全体を CPU の参照と比べられる: 画素の中心は x + 0.5 にあり、縁 (整数) から 0.5 離れているので、ラスタライズの規則 (左上の規則・副画素の精度) によらず、どの画素が覆われるかが決まる。
  テクスチャの大きさと四角形の大きさが同じなら、補間した `u = (x + 0.5) / w` はテクセルの中心にあり、隣のテクセルとの境まで半テクセルの余裕がある。したがって、画像全体で差 0、違う画素 0 を求める。
  `Vulkan.Image.comparePictures a b tol` は、差が `tol` を超える画素の数と最大の差を返す (ticket の「画素ごとの差の上限と、違う画素の割合」)。スプライトの試験は `tol = 0` (α の混合をする画素だけ `tol = 1`) で、違う画素の数 0 を求める。
- **許容を付けるのは、光の計算を通る色と α の混合だけ**:
  - 光: チャネルごとに差 2 まで (255 段階)。理由: シェーダは f32、参照は f64 で計算するので、`UNORM` への丸め (最も近い値) が 0.5 の境の近くで 1 違いうる (1)。頂点の色の補間 (重心の重みの和の f32 の誤差 1e-6 程度) と `normalize` の精度で、さらに境をまたぎうる (1)。
    期待の値が 0.5 の境に近くならないように、光の向きと環境光を選ぶ (試験の中で CPU の値の小数部が 0.5 から 0.1 以上離れていることも確かめて印字する)。
  - α の混合 (α = 128): 差 1 まで。混合は浮動小数で計算されて `UNORM` に丸められ、丸めの方向が実装で 1 違いうる。
- **深度**: 2 つの重なる四角形 (z = 0.25 の手前と z = 0.75 の奥、色は違う) を、手前 → 奥と奥 → 手前の両方の順で描き、重なりの内側の画素がどちらも手前の色であることを確かめる。重ならない部分は、それぞれの色。
- **lavapipe が十分に安定である理由**: llvmpipe は画素の中心を (x + 0.5, y + 0.5) とし、左上の規則と固定小数の副画素で三角形を覆う (Vulkan の規則どおり)。上の検査はどれも、縁から離れた画素か、縁が画素の中心から 0.5 離れた形だけを見るので、副画素の精度や規則の細部の違いに依存しない。
  `Nearest` の標本と 0・255 の色の変換は、浮動小数の丸めをまたがない。
- **検証レイヤーの誤り 0 を試験の条件にできるか**: できる。レイヤーは誤りを標準出力に書き、ネイティブの実行の標準出力はインタプリタの結果 (期待出力と比べ済み) と比べられるので、誤りが 1 行でもあれば失敗になる (2.4.8)。
  インタプリタの段階はレイヤーの出力を捕まえない (BUG-0287) が、ネイティブの段階は必ず走るので、誤りはそこで捕まる。描画の試験は `skip-backend: interp` を付けず、両方の段階で期待出力と比べる。
  タイミングで変わる経路 (`poll`) を使わず、ネイティブとインタプリタで残る物の数が同じになるようにする (FEAT-0331 の教訓: C の列挙の定数を時間で変わる経路でだけ評価しない)。
  レイヤーの既定の設定は誤りだけを報告する。CI のイメージのレイヤーの版が変わって新しい誤りが出れば、それは本当の不具合として扱う。CI は `vulkan` の不足を飛ばしにせず失敗にする (2.4.8)。
- 描画先は小さくする: 2D は 64×48、3D は 64×64、読み戻しは 1×1・3×5・37×23・127×1。

**試験の一覧** (step 2 で作る。どれも `tests/cirkalang/run/v010/`、リークの検査あり、`-- requires: vulkan` のものは検証レイヤーあり):

| 試験 | 内容 |
|------|------|
| `vulkan_image_codecs` (Vulkan なし) | 3×2 の決まった画像の P3 (そのまま印字) と P6・PNG (16 進で印字)。CRC-32 (`"123456789"` → `CBF43926`、`"IEND"` → `AE426082`) と Adler-32 (`"Wikipedia"` → `11E60398`)。行が 65535 バイトを超える 200×110 の画像で、格納ブロックが 2 つになることと長さ。`compare` の結果。`writeBytes` で `TMPDIR` に書いて長さを読み直す |
| `vulkan_sprites` | 色付きの四角形の一括の描画 (`whiteTexture` × 頂点の色)、重なり (描く順)、α の混合。画像全体を CPU の参照と比べる (`tol` 0、混合は 1、違う画素 0) と、代表の画素の印字 |
| `vulkan_readback` | `readPixels` を 100 回呼び、毎回同じ画像が返ることと、作業用のステージングの数が増えないこと (`Gpu` の内部の数を返す `stagingCount` で確かめる) |
| `vulkan_texture` | 4×4 の市松のテクスチャを 8 倍に引き伸ばしたスプライト (各升の中心)。アトラスの一部 (`spriteUV`)。奇数の大きさ (1×1・3×5・37×23・127×1) で、描画先と同じ大きさのテクスチャを 1 枚のスプライトで描いて読み戻し、テクスチャと完全に一致すること (行の詰め方の検査)。読み戻した画像の PPM と PNG の先頭のバイト |
| `vulkan_mesh` | 深度: 2 つの四角形を両方の順で描き、手前が勝つ。光の当たる立方体 (回転と透視): 見える 3 面の内側の色が CPU の値と差 2 以内、背景は一致。`Keep` のパス: 前のパスの深度が残り、奥の四角形を後から描いても手前の色が残る (障壁の `EARLY_FRAGMENT_TESTS` の検査) |
| `vulkan_graphics_errors` | 誤りの経路 (どれも `VkError` で、異常終了せず、レイヤーは黙る): 頂点の形式とシェーダの入力の不一致、フラグメントのシェーダを頂点の段に渡す、SPIR-V でない、属性が構造体をはみ出す、最大のインデックス ≥ 頂点の数、3 の倍数でないインデックス、読み戻しの `Buffer` の大きさの違い、大きさ 0 や上限を超える描画先、`pictureFrom` の要素の数の違い、容量を超える `setSprites`、テクスチャの数・プッシュ定数の違い、宣言にない資源 (頂点の段のサンプラー・別の binding・ユニフォームバッファ)、4 の倍数でない属性の位置、`maxDrawIndexedIndexValue` を超えるインデックス、実行中の描画先を別の投入が書く、実行中に読むテクスチャを写し直す、待つ前の `read`。最後に正しい描画が今までどおり動く |

#### 2.6.11 Phase 5 以降に残すこと

- ウィンドウ・スワップチェーン・WSI (`VK_KHR_surface` など)。ticket どおり、P4-4 で遠隔のホスト (`CIRKA_REMOTE_*`) に合わせて足す。動的レンダリングも使わない (MoltenVK と Vulkan 1.0 の範囲を保つ)。
- 資源の個別の解放 (長く動くゲームが毎フレーム作る物を返す)。使用中の数が 0 のときだけ解放し、解放済みの印を使うたびに検査する形を考える。今は `withGpu` の終わりまで残るので、Phase 5 は資源を作り直さずに使い回す (`setSprites`・`copyToTexture`)。
- 描画先をテクスチャとして読む (render to texture)、ミップマップ、`Linear` の標本の画素の試験、複数のテクスチャ (デスクリプタセットの使い回し)、インスタンス描画とユニフォームバッファ、MSAA、sRGB の形式、文字の描画。
- コヒーレントでない (`HOST_CACHED`) メモリでの読み戻し (2.6.4)。
- PNG の圧縮 (固定ハフマンなど)。

## 3. 遠隔環境での GUI 検証 (任意)

### 3.1 `.env` の変数

| 変数 | 内容 |
|------|------|
| `CIRKA_REMOTE_MAC_HOST` | macOS の ssh 接続先 (`ssh <値>` で接続できる名前) |
| `CIRKA_REMOTE_MAC_WORKDIR` | macOS 上の作業ディレクトリ (指定された親ディレクトリの中に本プロジェクト用のディレクトリを作る) |
| `CIRKA_REMOTE_WIN_HOST` | Windows の ssh 接続先 |
| `CIRKA_REMOTE_WIN_WORKDIR` | Windows 上の作業ディレクトリ (同上) |

値が空なら、その遠隔検証は行わない (スキップ)。実際の値は利用者の `.env` にのみ書く。

### 3.2 前提: ターゲットの移植とクロスビルド

aCHC / CirkaLang のランタイムは x86_64 Linux でしか動かないため、GUI を遠隔で検証するには対象 OS への移植が必要になる。
コード生成は `--target` で macOS と Windows のオブジェクトを出せる ([07-backend.md](07-backend.md) §6、ADR-242)。

| 対象 | 必要な作業 | チケット |
|------|------------|----------|
| macOS | Mach-O 出力・ターゲットトリプル (ホストの CPU に合わせる)、ランタイムの POSIX 移植 (`mmap`・pthread はそのまま、epoll の代わりに kqueue)、Vulkan は MoltenVK (Vulkan SDK) | FEAT-0053 |
| Windows | PE/COFF 出力 (x86_64-pc-windows-msvc を第一候補)、ランタイムの Win32 移植 (`VirtualAlloc`・スレッド・コンソール I/O・スタックサイズ)、アンワインドは SEH (当面 abort) | FEAT-0054 |

- **移植はクロスコンパイルで進める** (Phase 2C、ADR-245)。遠隔ホストでのネイティブのビルドはやめ、遠隔ホストは実行の確認だけに使う。
  1. **Linux 上でのオブジェクトのクロスコンパイル** (FEAT-0053・FEAT-0054 の第 1 段): `cirka build --emit=llvm --target=<triple>` (`achc` も同じ) で
     対象の LLVM IR を書き、`clang --target=<triple> -c` でオブジェクトにする。CI (`tests/targets.rs`) が run テストのプログラムで
     Mach-O (x86-64・AArch64) と COFF (x86-64) のオブジェクトを作り、ヘッダを確かめる。まだ生成できない機能 (System V 以外での
     C の構造体の値渡し、AArch64 でのコールバック、Windows での例外の捕捉) は診断で止める。既定以外のターゲットのリンクは、
     ランタイムの移植まで誤りにする。
  2. **ランタイムの OS 層** (同じチケットの第 2 段): `sys/{linux,macos,posix}` に分け (05-runtime.md §12、ADR-258)、TLS・コールバックのスタブ・
     スタックの切り替え・イベントループ (kqueue、IOCP または `WSAPoll`) を移植する。macOS の核 (メモリ・スレッド・TLS・I/O・時計・乱数・
     環境・シグナルとスタック・errno・例外) と kqueue は済んだ (FEAT-0053)。CI は macOS の 2 つのターゲット向けにランタイムをコンパイルする (ADR-262)。
     Mac ではネイティブにビルドしてリンクできる (ホストのターゲットだけがリンクする)。
  3. **Docker でのツールチェーンのクロスビルド** (P2C-3): §3.2.1・§3.2.2。Windows のプログラムのリンクも Docker で行う (FEAT-0054)。
     ドライバは `CIRKA_WINDOWS_SDK_DIR` (xwin の CRT と SDK) があれば Linux の上で Windows の実行ファイルをリンクする
     ([07-backend.md](07-backend.md) §4.2、ADR-283)。テストのバイナリは §3.2.4 で作る。
  4. **遠隔ホストでの実行の確認** (P2C-4、`scripts/remote.sh`): クロスビルドした実行ファイルを送って動かす。
- 遠隔ホストに必要なもの (FEAT-0335、ADR-384):
  - Vulkan: macOS は **何も入れない** (Vulkan SDK は要らない。あれば `VULKAN_SDK` で今までどおり使える。なければ成果物の `moltenvk/` の MoltenVK を直接リンクする、§3.2.5)、
    Windows は GPU のドライバか Vulkan のランタイムが入れる `vulkan-1.dll`。
  - **SDL3 (ウィンドウ・入力・音声) と MoltenVK は遠隔ホストに入れない。** クロスビルドが公式の配布物を取得して SHA-256 を確かめ、成果物に入れる
    (Windows は `tests-win/gui/SDL3.dll`、Mac は `sdl3/` と `moltenvk/`)。遠隔ホストでは作業ディレクトリの中に置くだけで、何もインストールしない。
    第三者のバイナリは成果物の中だけにあり、リポジトリには置かない (SDL3 は zlib、MoltenVK は Apache-2.0)。
  - clang: Mac は Apple のもの (Command Line Tools。見本を Mac の上でビルドする、§3.2.5)。Windows は要らない (リンクまで Docker で済む、§3.2.4)。
    Rust は要らない。LLVM と Rust は、クロスビルドが揃うまでの確認に使う場合だけ要った。

#### 3.2.1 ビルドの方法 (ADR-252)

**ツールチェーン (`cirka`・`achc`) は、遠隔ホストではなく Docker (Linux) でクロスビルドする。** 遠隔ホストには、できあがった実行ファイルと、`scripts/remote.sh` が同期したリポジトリのファイル (標準ライブラリ `lib/`・テスト) だけを置く。遠隔ホストに Rust は要らない。

- 以前の判断は「macOS 向けの Docker からのクロスビルドは SDK とリンカの問題で現実的でない」だった。これを次の 2 つの理由で改める。
  - macOS: cargo-zigbuild は zig をリンカに使い、イメージに macOS の SDK が同梱されている。x86_64 と arm64 を 1 回で作り、universal2 (fat バイナリ) にまとめられる。
  - Windows: cargo-xwin が Microsoft の CRT と Windows SDK を取得し (xwin)、MSVC ABI の PE を `lld-link` でリンクする。C ランタイムは静的にリンクする (`-C target-feature=+crt-static`) ので、`VCRUNTIME140.dll` に依存しない。
  - どちらも利用者の veil-proxy で使っている (同じイメージ、同じダイジェストの固定)。
- 遠隔ホストでのネイティブビルドをやめる実際の理由は、Windows ホストに clang がないこと、macOS ホストの空きディスクが少ないこと、ビルドの再現性 (Docker のイメージは固定できる) である。ネイティブビルドは、`scripts/remote.sh <mac|win> build` で今も使える代わりの手段として残す。
- ネイティブコードを作る (`cirka run` / `build` の既定の経路) には、遠隔ホストに clang とランタイムが要る。ランタイム (`libcirka_rt.a`・`cirka_rt.lib`) の移植 (FEAT-0053 / 0054、P2C-2 の 2 回目) が終わるまでは、遠隔ホストで動かせるのは、clang もランタイムも使わない次のものだけである。
  - `cirka --version`、`cirka check <ファイル>`、`cirka run --interp <ファイル>` (バイトコード VM)。`achc` も同じ。
  - 標準出力・算術・データ型・文字列だけを使うプログラム。ディレクトリ・子プロセス・C の関数の呼び出しは、下の表のとおり動かない。
- ランタイムのステージは同じ Dockerfile の中にあり、`scripts/build-cross.sh <os> --runtime` (`BUILD_RUNTIME=1`) のときだけ動く。Windows では
  release と debug の `cirka_rt.lib` を `rt/x86_64-pc-windows-msvc/` と `rt/x86_64-pc-windows-msvc/debug/` に作る (`CIRKA_RUNTIME_DIR` の配置、ADR-283)。
  macOS では aarch64-apple-darwin と x86_64-apple-darwin のそれぞれで release と debug の `libcirka_rt.a` を `rt/<triple>/` と `rt/<triple>/debug/` に作る (ADR-286)。

#### 3.2.2 Docker ファイルと成果物

| ファイル | 内容 |
|----------|------|
| `docker/Dockerfile.windows` | `messense/cargo-xwin` (ダイジェストで固定)。ステージは `tool-builder` → `cacher` → `builder` → `tests` → `artifact` (`FROM scratch`)。`cacher` は空のクレートを 1 度ビルドして、CRT と SDK を `/xwin-cache` に取得する (ソースを変えても取り直さない)。成果物は `cirka.exe`・`achc.exe` (`--runtime` で `rt/`、`--tests` で `tests-win/` と SDL3 の見本 `tests-win/gui/`、§3.2.4) |
| `docker/Dockerfile.macos` | `messense/cargo-zigbuild` (ダイジェストで固定)。同じステージ。`cacher` は zig のキャッシュを温める。成果物は universal2 の `cirka`・`achc` (パッケージごとに 1 回ずつ作る。両方を 1 回で作ると、2 つのバイナリのスライスを作り終えた順に組み合わせ、arm64 のスライスが入れ替わった: BUG-0203。`--runtime` で `rt/<triple>/libcirka_rt.a` と `rt/<triple>/debug/libcirka_rt.a`、SDL3 の `sdl3/`、MoltenVK の `moltenvk/`、§3.2.5。ステージは `tool-builder` → `cacher` → `sdl3` → `moltenvk` → `builder` → `artifact`) |
| `scripts/build-cross.sh <windows\|macos> [--out DIR] [--runtime] [--tests]` | `docker build --target artifact` の後、`docker create`・`docker cp`・`docker rm` で取り出す (`--output type=local` は snap 版 Docker で `lchownat` が失敗するため)。このスクリプトが付けたタグのイメージだけを消す (prune はしない)。既定の出力先は `docs/artifacts/cross/<os>/` (git 管理外) |
| `scripts/check-cross-artifacts.py` | 成果物の検査 (標準ライブラリだけの Python)。PE は machine 0x8664・コンソール・`VCRUNTIME`・`MSVCP`・`api-ms-win-crt-*` の import がないこと。Mach-O は fat の x86_64 + arm64 (または 1 つの 64 ビットのスライス) の実行ファイルで、arm64 のスライスにコード署名 (`LC_CODE_SIGNATURE`) があること。`cirka`・`achc` のどのスライスも、自分の使い方の文 (`usage: cirka <`・`usage: achc <`) を持ち、もう一方の文を持たないこと (BUG-0203、BUG-0204。どちらの文もないスライスは第 3 のプログラムとして断る)。fat の各項は長さが 0 でなく、`オフセット + 長さ` がファイルの中に収まること (fat32・fat64 とも。超えると読み取りが黙って切り詰められる)。`.lib` は x86-64 の COFF のオブジェクトだけを持つこと。`libcirka_rt.a` (macOS) は triple の CPU の 64 ビットの Mach-O のオブジェクトだけを持ち、ELF・COFF がなく、目次 (`__.SYMDEF*`) がランタイムの入口 `_main`・`_cirka_panic` を載せること (`--runtime` で 4 つのアーカイブを求める)。`--tests` で `tests-win/` のマニフェストと各 `.exe` (デバッグの CRT の DLL も断る)、`tests-win/gui/` の 3 つの見本と `SDL3.dll`。`macos --runtime` で `sdl3/` と `moltenvk/` (配置とインストール名、§3.2.5)。`sdl3 DIR`・`moltenvk DIR` は `DIR` が `sdl3/`・`moltenvk/` そのものの検査 (Docker のビルドが展開の後で使う) |

- Rust のバージョンは `rust-toolchain.toml` の `channel` から読む (Dockerfile に書き写さない)。
- ツールチェーンのクレートは標準ライブラリだけを使う (外部のクレートがない) ので、依存だけを先にビルドする `cacher` の本来の役割はない。このため `cacher` は、取得に時間のかかる CRT / SDK と zig のキャッシュを担う。
- CI では、先頭コミットのメッセージに `ci-cross: windows,macos` を書いたときだけ動く ([10-testing.md](10-testing.md) §6.3、ADR-254)。

**ライセンス**

- xwin は Microsoft の Visual C++ CRT と Windows SDK を Microsoft のサーバーから取得し、Microsoft の条件の下で使う。cargo-xwin がライセンスへの同意を代行する (veil-proxy のイメージと同じ)。取得したファイルはビルドのキャッシュにあり、成果物 (`cirka.exe`) には含まれない。ただし `+crt-static` により、CRT のコードの一部が実行ファイルに静的に入る。再配布の条件は Microsoft の再頒布可能コードの規定に従う。
- cargo-zigbuild のイメージは macOS の SDK (MacOSX11.3.sdk) を同梱する。Apple の条件の下にあり、リンカがシステムライブラリのスタブを読むために使う。成果物には含まれない。
- CirkaLang はいずれも配布しない (Docker のイメージをレジストリに載せない。CI の成果物は `cirka`・`achc` の実行ファイルだけ)。

#### 3.2.3 コンパイラの移植 (ADR-253)

`cirka`・`achc` と使うクレートは `x86_64-pc-windows-msvc`・`x86_64-apple-darwin`・`aarch64-apple-darwin` でもビルドできる。Unix だけの部分は `cfg(unix)` / `cfg(windows)` で分け、Windows に `std` の代わりがあれば使い、なければ「このプラットフォームではまだ対応していない」と実行時に報告する (パニックしない)。Linux の動作は変えない。

| 機能 | Linux | macOS | Windows |
|------|-------|-------|---------|
| `check`・`fmt`・`lint`・`lsp`・REPL | 動く | 動く | 動く (LSP のクラッシュの印は `%LOCALAPPDATA%` の下、ファイルの権限ビットは使わない) |
| `run --interp` の出力・算術・データ型・文字列・ファイル (記述子) | 動く | 動く | 動く |
| インタプリタの C 関数呼び出し (`extern`) | x86-64 System V | x86-64 は動く。arm64 は報告 (BUG-0166) | 報告 |
| インタプリタのディレクトリ・作業ディレクトリ・ホスト名・子プロセス (`Std.Fs` の一部・`Std.Process`) | 動く | 動く (`EAGAIN`・ホスト名 (`gethostname`)・エラーの文 (`strerror_r`) は macOS の値。残りは BUG-0169) | 報告 (BUG-0165) |
| 乱数・環境変数 | `/dev/urandom`・`environ` | 同じ | システムの乱数 (`BCryptGenRandom`)・UTF-8 に直した環境変数 |
| `bindgen` (libclang の動的な読み込み) | 動く | `libclang.dylib` を探す | 報告 |
| ネイティブの実行ファイル (`run`・`build`) | 動く | 動く (Docker で作ったランタイムと Apple の clang、§3.2.5) | Linux の上でリンクして動く (§3.2.4) |

**標準ライブラリの場所** (遠隔ホストで、リポジトリの checkout から動かすとき)

- `cirka` は `CIRKA_LIB_DIR`、`achc` は `ACHC_LIB_DIR` で場所を指定できる。
- 指定がなければ、実行ファイルの隣の `../lib/cirkalang` (`../lib/cirka-base`)、ビルドしたときのソースの場所 (Docker でビルドした実行ファイルでは存在しない)、の順に探し、最後に、実行ファイルのディレクトリと現在のディレクトリのそれぞれの祖先を順にたどって `lib/cirkalang` (`lib/cirka-base`) を探す。
- `scripts/remote.sh` で同期した作業ディレクトリは checkout なので、その中 (例: `docs/artifacts/cross/windows/cirka.exe` に置いた実行ファイル、または作業ディレクトリでの起動) なら、環境変数なしで標準ライブラリが見つかる。

**モジュールのファイル名の大文字と小文字** (BUG-0179)

- macOS (APFS) と Windows (NTFS) のファイルシステムは、既定で大文字と小文字を区別しない。両フロントエンドはモジュールのファイルを
  大文字と小文字まで完全に一致する名前でだけ探す (`read_dir` の一覧と比べる) ので、`prelude.hs` や `linalg.cirka` が隣にあっても
  `Prelude`・`Linalg` を隠さない。Linux の CI では起きないので、`cirka_diagnostics::exact_case::FoldCaseFs` で模して試験する。

#### 3.2.4 Windows のテストのバイナリ (FEAT-0054、ADR-284)

Windows のホストには MSVC も LLVM もないので、テストのプログラムも Docker の中でリンクし、1 つのディレクトリにまとめて送る。

```sh
scripts/build-cross.sh windows --tests     # --runtime を含む。出力は docs/artifacts/cross/windows/tests-win/
```

- `docker/Dockerfile.windows` の `tests` のステージ (`BUILD_TESTS=1`) が、開発イメージの LLVM (`./Dockerfile` の `ARG LLVM_VERSION`。
  `build-cross.sh` が読んで `LLVM_VERSION` で渡す) の clang・lld を apt.llvm.org (ベースイメージの `/etc/os-release` の codename) から入れ、
  Linux の `cirka` をビルドし、`scripts/build-win-tests.sh` を動かす。`CIRKA_WINDOWS_SDK_DIR` は `XWIN_CACHE_DIR` の下の
  `crt/lib/x86_64/libcmt.lib` を持つディレクトリ、`CIRKA_RUNTIME_DIR` は前のステージの `rt/`。ログに clang・lld-link・rustc の版と、
  `find "$XWIN_CACHE_DIR" -maxdepth 4 -type d` を出す (パスが違うときに CI のログで分かる)。
- 同じステージが SDL3 の見本をビルドする (FEAT-0335、[21-gui-input-audio.md](21-gui-input-audio.md) §8.2。`build-win-tests.sh` の続き):
  - SDL3 の MSVC 用の開発パッケージ `SDL3-devel-3.2.30-VC.zip` を GitHub のリリースから取得し、大きさと SHA-256 (Dockerfile の `ARG` に固定。値は
    最初にダウンロードしたときのもので、別の経路では確かめていない) を確かめる。合わなければビルドを止める。展開した `include/SDL3/` と
    `lib/x64/SDL3.dll`・`SDL3.lib` を使う。
  - `vulkan.lib` (`vulkan-1.dll` の取り込みライブラリ) は `llvm-dlltool` (apt の `llvm-<版>`) で作る。xwin の SDK に Vulkan はない。
    `.def` は `scripts/gen-vulkan-def.sh` が `lib/cirkalang/vulkan/Vulkan/Sys.cirka` の `link "vulkan"` のブロックの関数から作る (関数が増えても書き足さない)。
    取り込みライブラリは名前を並べるだけで、リンカが取り込みを記録するのはプログラムが呼ぶ関数だけである。ローダが輸出しない拡張の関数は
    名前が `.def` にあっても、その関数を呼ぶ呼び出しが 1 つでもプログラムにあると、Windows ではそのプログラムが起動しない (PE の import は読み込み時に結ばれる)。
  - ソリティアの SDL3 のプログラム (`apps/games-core/solitaire/gui/sdl`、FEAT-0338) も、見本と同じ `-L` で `tests-win/gui/solitaire_sdl.exe` にリンクする。`check-cross-artifacts.py --tests` は、見本と同じに取り込みの表を確かめる (22 §10。Windows の窓は確かめない)。
  - 3 つの見本を `tests-win/gui/<name>.exe` に `-L` で `SDL3.lib` と `vulkan.lib` のディレクトリを渡してリンクし、`SDL3.dll` を隣に置く。
    ウィンドウを開くので `manifest.tsv` には載せない (主のセッションが対話のセッションで起動する、21 §8.3)。引数は `gui_triangle.exe [フレーム数] [--no-validation]`。
  - `lib/cirkalang/gui/sdl/layout_check.c` を `clang --target=x86_64-pc-windows-msvc -fsyntax-only` で SDL3 のヘッダに対してコンパイルする
    (xwin の `crt/include`・`sdk/include/{ucrt,um,shared}` を `-isystem` で渡す)。`_Static_assert` が外れればビルドが失敗する。
- `tests-win/` の中身:
  - `bin/<name>.exe` (release のランタイム) と `bin/<name>-debug.exe` (debug のランタイム): `tests/cirkalang/windows-smoke.txt` の
    プログラム (run テストから 15〜30。移植していないもの・`/tmp` を使うもの・Z3 などを外し、分類をファイルに書く)。名前は
    `v001/fib` なら `v001_fib`。
  - `bin/runtime-cirka_rt.exe`: cirka-runtime の単体テスト (`cargo xwin test --no-run --release`、`+crt-static`)。
  - `gui/<name>.exe` (`gui_triangle`・`gui_input_echo`・`gui_audio_tone`) と `gui/SDL3.dll`。
  - `expected/<name>.stdout` (run のハーネスと同じく `<name>.windows.stdout` があればそれ)、`stdin/<name>.stdin`。
  - `manifest.tsv`: 名前・実行ファイル・期待する標準出力・終了コード・標準入力・引数 (タブ区切り、ないものは `-`、`#` で始まる行は注釈)。
    run のハーネスと同じく引数は渡さない。単体テストの引数は `--test-threads=1`。
- CI: 先頭コミットに `ci-cross: windows-tests` を書くと、クロスのジョブが `--tests` で作り、`check-cross-artifacts.py --tests` で検査して
  (各 `.exe` が x86-64 のコンソールの PE で、`VCRUNTIME140.dll`・`MSVCP140.dll`・デバッグの CRT を import しない。`gui/` の `gui_triangle`・`gui_input_echo` は `SDL3.dll` と
  `vulkan-1.dll` も import する。`gui_audio_tone` は `SDL3.dll` だけを要り、`vulkan-1.dll` を import するかは検査の行に出すだけ。`SDL3.dll` が隣にある。`vulkan-1.dll` から import する関数は、拡張の接尾辞のない本体の関数か `VK_KHR_surface`・`VK_KHR_swapchain` の 10 個だけで、他の名前と序数は失敗にする: 21 §8.2)、成果物
  `cross-windows-tests` に置く ([10-testing.md](10-testing.md) §6.3)。CI は動かさない。

#### 3.2.5 Mac のテスト (FEAT-0053、ADR-286)

Mac には Apple の clang (Command Line Tools) がある。LLVM も Rust もないので、ツールチェーンは Docker でクロスビルドしたものを使い、
プログラムのビルドとリンクは Mac の上で、利用者が行うのと同じ手順でする。Windows のようにリンクまで Docker で行う (§3.2.4) ことはしない:
Apple の SDK は Docker に持ち込めない。

```sh
scripts/build-cross.sh macos --runtime     # 出力は docs/artifacts/cross/macos/ (cirka・achc・rt/)
```

- 成果物 `cross-macos` (`ci-cross: macos-runtime`、CI の run の成果物) の中身:
  - `cirka`・`achc`: universal2 (x86_64 と arm64)。
  - `rt/<triple>/libcirka_rt.a` と `rt/<triple>/debug/libcirka_rt.a`: `<triple>` は aarch64-apple-darwin と x86_64-apple-darwin。
    `docker/Dockerfile.macos` の `BUILD_RUNTIME` のステージが、`scripts/build-runtime.sh --target` と同じフラグ (空) で、release と
    `--features debug-rt` を別のターゲットのディレクトリに作る。`CIRKA_RUNTIME_DIR=rt/<triple>` のとき、ドライバは
    `$CIRKA_RUNTIME_DIR/libcirka_rt.a` と `debug/libcirka_rt.a` を探す (`native.rs`)。
  - `sdl3/` (FEAT-0335、[21-gui-input-audio.md](21-gui-input-audio.md) §8.2): SDL3 の公式の dmg (`SDL3-3.2.30.dmg`。大きさと SHA-256 を `docker/Dockerfile.macos` に固定) を
    取得して確かめ、Ubuntu 24.04 の段で 7-Zip 23 (`7zip`。p7zip は読めない) で展開し (dmg の中の HFS の像を、もう 1 度)、次の配置にする:
    `sdl3/SDL3.framework/Versions/A/{SDL3,Headers/,Resources/}` と、`-lSDL3` が見つけられる `sdl3/libSDL3.dylib` (`SDL3` の複製)。
    リンクは 1 つも持たない (CI の成果物のアップロードはシンボリックリンクを残さないため)。`SDL3` の install name は
    `@rpath/SDL3.framework/Versions/A/SDL3` なので、`-L<sdl3> -lSDL3 -Wl,-rpath,<sdl3>` でリンクしたプログラムは実行時に `<sdl3>/SDL3.framework/...` を読む。
    `check-cross-artifacts.py sdl3` がビルドの中で、x86_64 と arm64 (署名あり) の両方の install name・複製の一致・ヘッダ・リンクのないことを確かめる
    (違う SDL3 ならビルドが失敗する)。`macos --runtime` も成果物の `sdl3/` に同じ検査をする。
  - `moltenvk/` (P4-4f2、[21-gui-input-audio.md](21-gui-input-audio.md) §8.2): Mac に Vulkan SDK がなくても見本が動くよう、MoltenVK の公式のリリースの tar
    (`MoltenVK-macos.tar`、v1.4.2。大きさと SHA-256 を `docker/Dockerfile.macos` に固定。2 つの経路で値が一致した) を Ubuntu 24.04 の段 `moltenvk` で取得して確かめ、
    実パスの 2 つだけを取り出す: `moltenvk/libMoltenVK.dylib` (x86_64 と arm64 の fat の動的ライブラリ。install name `@rpath/libMoltenVK.dylib`、macOS 12.0 以上) と
    `moltenvk/LICENSE` (Apache-2.0)。リンクも他のファイル (`MoltenVK_icd.json` など) も持たない。
    **MoltenVK を使う (Mac で Vulkan を使う) プログラムの下限は macOS 12.0** で、GPU を使わないプログラムの下限 11.0 より高い ([23-distribution.md](23-distribution.md) §5.4、BUG-0350)。検査は各スライスの `minos` を 12.0 と比べる。
    `check-cross-artifacts.py moltenvk` がビルドの中と `macos --runtime` で、両方のスライスの種類と install name・`LICENSE` の `Apache License`・リンクと余計なファイルのないことを確かめる。
    ローダは使わない: MoltenVK は Vulkan の API を自分で輸出するので、見本は直接リンクする。
  - `layout_check.c` は builder のステージが、aarch64 と x86_64 の macOS 向けに `-fsyntax-only` でコンパイルする (ベースのイメージの macOS SDK と
    フレームワークの `Headers/` を `SDL3` の名前で見せたディレクトリ)。
  - CI の検査 (`check-cross-artifacts.py macos --runtime`): 各アーカイブのメンバーが triple の CPU の 64 ビットの Mach-O のオブジェクトで、
    ELF・COFF がないこと。目次 (`__.SYMDEF`・`__.SYMDEF SORTED`・`__.SYMDEF_64`。ld64 が要る) があり、ランタイムの入口 `_main`・`_cirka_panic` を
    載せていること (別のものを作ったビルドや、小さなオブジェクト 1 つのアーカイブを通さない)。4 つがそろっていること。
- SDL3 の見本 (FEAT-0335): `scripts/mac-gui-smoke.sh WORK ARTIFACT [NAME…]` (POSIX `sh`。作業ディレクトリは `_remote/` の下だけ、ネットワークを使わない)。
  Mac の上で Apple の clang と成果物の `cirka` で 3 つの見本をビルドし (`-L` と rpath に成果物の `sdl3/` と、Vulkan のライブラリのディレクトリ)、`gui_triangle` (120 フレーム、制限 90 秒、PNG が要る) と `gui_audio_tone` (30 秒) を動かす。`gui_input_echo` は対話なので、
  名前を渡したときだけ動かす。合格は終了コードと PNG だけで、「不足 0」は条件にしない (21 §5.5)。結果は `WORK/results/` (標準出力・標準エラー・終了コード・
  `gui_triangle.png`・`vulkan.txt`・`summary.tsv`) に書き、最後の 1 行は `mac-gui-smoke: built B of 3; N run: P passed, F failed`。
  Vulkan は 2 通り (使った方は `mac-gui-smoke: Vulkan: …` の行と `vulkan.txt` に書く)。`VULKAN_SDK` があれば今までどおりその `$VULKAN_SDK/lib` を使う (Vulkan SDK のある Mac)。
  `VULKAN_SDK` が空で成果物に `moltenvk/libMoltenVK.dylib` があれば、`WORK/vulkan/lib/` (毎回作り直す) にその複製を `libMoltenVK.dylib` (dyld が rpath から探す名前) と
  `libvulkan.dylib` (`-lvulkan` のため) の名前で 2 つ置き、`VULKAN_SDK=WORK/vulkan` と `SDL_VULKAN_LIBRARY` (前者の絶対パス。SDL もプログラムと同じ像を開く) を設定し、
  `--no-validation` で動かす。Mac の環境に左右されないよう、引き継いだ `VK_` と `MVK_` で始まる変数 (`VK_ICD_FILENAMES`・`VK_DRIVER_FILES`・`VK_LAYER_PATH` を含む) はすべて外し、
  名前だけを表示する。どちらもなければ、2 通りの方法を挙げて止まる。
  ログイン中のセッションで動かす (ウィンドウを開く)。CI は動かさない。
- 一覧 `tests/cirkalang/macos-smoke.txt`: run テストの 59 のプログラム。Windows の一覧 (30) を含み、Windows にないソケット (TCP・UDP、
  ループバックのアドレスのポート 0)・イベントループ (kqueue)・セッションのチャネルと、配列・文字列・C の呼び出し (libc、システムの zlib) を足す。
  外すもの (分類とプログラム名はファイルの先頭に書く): AArch64 で codegen が断るもの (C のコールバック、構造体の値渡し。実行する Mac が
  arm64 のことがあるため)、`/tmp` や `/proc` に書くもの (プロセスとシグナルの `v005/os_tool` を含む。ホストの規則で作業ディレクトリの外に
  書かない)、Z3 や OpenBLAS・Vulkan を要るもの、フロントエンドだけの試験。プロセスとシグナルは、ランタイムの単体テスト (`os::tests`・
  `evloop::tests`) が Mac で動かす。
- ランナー `scripts/mac-run-tests.sh WORK ARTIFACT LIST [FILTER]` (macOS の `/bin/sh` = bash 3.2 の POSIX モードで動く。連想配列・`mapfile`・
  GNU の `date`・`stat`・`sed -i`・`timeout` を使わない。時間の上限は `perl` の監視で、コマンドを自分のプロセスグループで動かし、時間を過ぎると
  グループごと SIGKILL。`cirka build` の起動した clang・ld も止まり、監視が HUP・INT・TERM を受けたときも同じ):
  - ターゲットは `uname -m` から (arm64 は aarch64-apple-darwin、x86_64 は x86_64-apple-darwin) 決め、表示する。
  - 一覧の各プログラムを、release と debug (`--runtime=debug`) のランタイムで、`cirka build` する。`CIRKA_RUNTIME_DIR` はターゲットの `rt/<triple>`、
    `CIRKA_CLANG` は `clang` (Apple の。先に環境に置けば別のものにできる)、`CIRKA_LIB_DIR` はチェックアウトの `lib/cirkalang`。
    プログラムの `-- syntax:` は `--syntax=` で渡す。`-- requires:`・`-- runtime-env:` と C のヘルパーは、ランナーが扱えないので失敗にする。
  - 作業ディレクトリ `<WORK>/runs/<name>` で、`<name>.stdin` を標準入力に (なければ空)、引数なしで、`CIRKA_LEAK_CHECK=1`・`CIRKA_STATS=1`、
    `TMPDIR=<WORK>/tmp` で動かす (上限は 60 秒、ビルドは 600 秒)。run のハーネスと同じく、`<name>.macos.stdout` (なければ `<name>.stdout`、
    それもなければ空) とバイトごとに比べ (`cmp`)、終了コード (`<name>.macos.exitcode`、なければ `.exitcode`、なければ 0) を比べる。
    期待する終了コードが 0 のときは、標準エラーに漏れの報告 (`objects leaked`・`cirka debug runtime`・`leak check skipped`) があれば失敗にする
    (run のハーネスが解釈器なしで比べるときと同じ。`panic`・`exit` は巻き戻さずに終わるので、そのとき生きているオブジェクトは漏れではない。
    ランタイムは報告するので、`v001/panic`・`v001/exit`・`v002/array_bounds` は報告を見ない)。
  - ビルドが codegen の「`a limit of the code generator`」の診断 (`check_target`) で断られたものは **飛ばし** (理由を書く)。それ以外のビルドの失敗は
    失敗にする。Apple の clang が IR を読めない (新しい LLVM の機能) ときも失敗で、飛ばさない。これは見つけたいことである。
    ランタイムの `... is not supported on macOS yet` で終わったものも失敗にする。
  - 結果: `<WORK>/results/<name>.build.out`・`.build.err`・`.stdout`・`.stderr`・`.exit` と `summary.tsv` (名前・終了コード・pass/fail/skip・理由)。
    通ったプログラムの `bin/`・`build/`・`runs/` の中身は消す。最後に `mac-run-tests: N run: P passed, F failed, S skipped` を出し、失敗があれば終了コード 1、
    使い方の誤り・道具がないときは 2。
  - 一覧の項目に空白・引用符・`..` があれば、その項目を失敗にする (Windows のランナーの引数の規則と同じ)。フィルタがあれば、合う項目だけを確かめて動かす。作業ディレクトリは
    `<チェックアウト>/_remote/` の下だけ。読み書きするのは作業ディレクトリ・成果物のディレクトリ (`cirka` の実行ビットだけ)・チェックアウトだけで、
    何も入れず、ネットワークを使わない。プログラムはループバックのアドレスだけに触れる。

Mac の実行 (ホストで。パスは作業ディレクトリからの相対):

```sh
tar -cf docs/artifacts/cross/macos.tar -C docs/artifacts/cross macos       # または CI の cross-macos を docs/artifacts/cross/macos/ に展開して
scripts/remote.sh mac sync                                                 # scripts/mac-run-tests.sh・tests/・lib/ を含む追跡されたファイル
scripts/remote.sh mac put docs/artifacts/cross/macos.tar                   # _remote/in/ へ
scripts/remote.sh mac run tar -xf _remote/in/macos.tar -C _remote/in       # _remote/in/macos/ (fetch は in/ を戻さない)
scripts/remote.sh mac run sh scripts/mac-run-tests.sh _remote/mac-tests _remote/in/macos tests/cirkalang/macos-smoke.txt
scripts/remote.sh mac fetch                                                # docs/artifacts/remote/mac/mac-tests/results/
```

- CI の成果物の zip は実行ビットを落とす。ランナーが `cirka` に `chmod u+x` をする (成果物のディレクトリの中だけ)。
- ランナーは `cirka` を実行するので、macOS の Gatekeeper は `tar` や `rsync` で届いたファイルを止めない (検疫の属性が付かない)。arm64 のスライスは
  リンカが ad hoc に署名している (`check-cross-artifacts.py` が確かめる)。

### 3.3 手順 (`scripts/remote.sh`、FEAT-0052)

```
scripts/remote.sh [--dry-run] <mac|win> check              # 接続・ツールの版・作業ディレクトリの空き (何も変えない)
scripts/remote.sh [--dry-run] <mac|win> sync               # git 管理下のファイルだけを作業ディレクトリへ同期し、前の同期のうち消えたファイルを消す
scripts/remote.sh [--dry-run] <mac|win> build [cargo の引数]  # 遠隔で cargo build (既定は --workspace)
scripts/remote.sh [--dry-run] <mac|win> run <コマンド...>    # 作業ディレクトリの中でコマンドを実行
scripts/remote.sh [--dry-run] <mac|win> fetch              # ログ・画像を docs/artifacts/remote/<mac|win>/ に回収 (_remote/ の in/・rustup/・cargo/・tmp/ は除く)
scripts/remote.sh [--dry-run] <mac|win> put <ファイル...>   # ローカルのファイルを作業ディレクトリの _remote/in/ へ送る
```

- ホスト側 (`~/.ssh/config` の別名と鍵があるところ) で実行する。コンテナ内からではない。bash で書かれ、`set -euo pipefail` で動く。
- 接続先と作業ディレクトリは `scripts/env.sh` を通して `.env` の `CIRKA_REMOTE_*` から読む。すでに環境にある値が優先される。
  テスト用に `CIRKA_ENV_FILE=<ファイル>` で `.env` の代わりに読むファイルを指せる (`.env.sample` に書いてある)。
  指したファイルが無ければエラーにする。
- 選んだ側の `HOST` か `WORKDIR` が空なら、`skip: CIRKA_REMOTE_MAC_HOST is empty` のように 1 行だけ出して終了コード 0 で終わる (何も呼ばない)。
- エラーの文言に変数の値は出さない (側の名前と変数名だけ)。`--dry-run` は ssh・rsync・scp の各コマンドを実行せずに表示する
  (端末への表示なので値が出る。CI のテストは偽の値を使う)。
- 終了コードは、成功・スキップが 0、スクリプト自身の検査 (ガード・一覧・引数) の失敗が 1、使い方の誤りが 2。
  それ以外は ssh・rsync・scp の終了コード (接続できないときの 255 など) か、`run`・`build` で実行した遠隔のコマンドのものがそのまま出る。
- `ssh` と `scp` は `-o BatchMode=yes -o ConnectTimeout=15 -o ServerAliveInterval=30` で呼ぶ (パスフレーズの入力で止まらない。鍵は ssh-agent か鍵なしで使えること。長い待ちで接続が切れにくい)。

#### 作業ディレクトリ (`WORKDIR`) の規則

- 形は `~/<dir>[/<dir>...]` (または先頭の `~/` なしの相対パス)。**遠隔のホームからの相対パス**で、ssh・scp はホームで始まるので、`~/` を外してそのまま使う。
  `~` はこちらで展開しない。
- 次は拒否する (終了コード 1、何も呼ばない): 空 (これはスキップ)・`/`・`~`・`~/`、絶対パス (ホームの外)、`~user/`、
  `.` と `..` の要素、空の要素 (`//`)、`-` で始まる要素、ホーム直下の隠しディレクトリ (`~/.ssh` など)、
  英数字・`.`・`_`・`-`・`/` 以外の文字 (空白・改行・引用符・`$`・バッククォート・`;`・`&`・`|`・`*`・`\`・ドライブ文字の `:` など)。
- 遠隔のパスは `WORKDIR` + 固定の相対名 (`_remote/`、`cirka-sync.tar`、`cirka-fetch.tar`) と、同期した追跡ファイルの相対パスだけで作る。macOS の遠隔のコマンドの引数は `'...'` で囲む。
  Windows の引数は、英数字と `. _ / : = , + @ \ -` だけを、引用符を付けずにそのまま渡し、空の引数と、それ以外の文字を含む引数 (空白・タブ・引用符・`$`・バッククォート・`% ! ^ & | < > ( ) ;`・非 ASCII など) は拒否する (終了コード 1、何も送らない)。
  Windows の行は `cmd /d /v:off /c "<行>"` で、sshd の既定のシェルが **cmd.exe でも PowerShell でも同じ意味になる**ように作る (ADR-240)。
  `/d` はレジストリの AutoRun のコマンドを実行させず、`/v:off` はレジストリが遅延展開を有効にしていても無効にする (ADR-272)。PowerShell は外側の `"..."` の中で `$名前` と `$(...)` を展開し、
  バッククォートをエスケープに使い、中の `"` で文字列を閉じ、Unicode の引用符 (U+2018〜U+201E) も引用符として扱う。外側の cmd.exe は `"` のたびに引用の状態が反転するので、引用した引数の中の `& | < > ( )` が外側で効く。
  だから行には外側の対のほかに `"` を置かず、`$`・バッククォート・非 ASCII を入れない。空白を含む引数が要るときは、コマンドを `.cmd` ファイルにしてリポジトリに置き、それを `run` する。
- 削除は、作業ディレクトリの中の固定の名前 (Windows の `cirka-sync.tar`・`cirka-fetch.tar`、`_remote/` の中のこのスクリプトが書いたファイル) と、`sync` が前の同期の一覧から求めた古いファイル (下の「同期」。検査したパスの **ファイルだけ**) に限る。
  ディレクトリは消さず、`rm -rf` も `rmdir` もしない。
  ホスト名 (`HOST`) も、`-` で始まるものや英数字・`.`・`_`・`@`・`-` 以外を含むものは拒否する。

#### 同期 (`sync`)

- 送るのは `git ls-files -z` の一覧だけ。`.env`・`target/`・`_build/`・`docs/artifacts/`・`_remote/` は送らない (この 4 つは大文字小文字を区別せずに比べる。大文字小文字を区別しないホストでは `Target/x` も `target/x` で、`_REMOTE/synced.lst` は同期の状態だから)。一覧に `.env` (`.env.*` のうち `.env.sample` 以外) があれば、拒否して何も呼ばない。
  作業ツリーで消してあってまだコミットしていないファイルは送らない。内容は作業ツリーの現在のもの (未コミットの変更を含む)。
- macOS: 先に ssh で作業ディレクトリを作り (`mkdir -p`)、`rsync -a --files-from=- --from0 ./ <host>:<WORKDIR>/` で送る。
- Windows: 一覧から tar をこちらで作り (`tar --null --no-recursion -T - -cf`)、`scp` で作業ディレクトリへ送り、遠隔で `tar -xf` で展開して tar を `del` する。
- **前の同期がコピーして今回は送らないファイルを消す** (ADR-272、BUG-0178。ADR-240 の「追加と上書きだけ」を変えた)。`rsync --delete` は `--files-from` と組み合わせると余分なファイルを消さず、tar の展開も上書きだけなので、自分で一覧を持つ。
  以前は古いファイルを消さなかったので、`sys/mod.rs` に移る前の `crates/cirka-runtime/src/sys.rs` が macOS に残り、ランタイムのビルドが E0761 で失敗した (2026-12-25)。
  - 毎回の `sync` は、送ったパスの一覧 (1 行 1 パス) を遠隔の `_remote/synced.lst` に残す。改行を含むパスが追跡されていれば `sync` を拒否する。
  - 次の `sync` は、作業ディレクトリを作るのと同じ遠隔のコマンドで古い一覧を出力させ (`cirka-synced-list: present|none` の行の後ろ。前にシェルの起動ファイルの出力があってもよい。CR は捨てる)、
    こちらで「古い一覧にあって今回は送らないパス」を求める。送るパスと大文字小文字だけが違うパスは消さない (macOS と Windows のファイルシステムは既定で大文字小文字を区別しないので、消すと送ったばかりのファイルが消える)。
  - 次の古いパスは **消さずに残し**、`sync: kept ... Remove it in the work directory by hand if it is stale` と出す (ADR-272): 下の検査に外れるもの全部と、ASCII 以外のバイトを含むもの (上の大文字小文字の比較は ASCII だけで、ホストは別の Unicode の正規形で持つことがあるので、送ったばかりのファイルの別名かもしれない) と、
    `~` と数字を含むもの (Windows の 8.3 形式の短い名前 `PROGRA~1` などは、別のファイルの別名かもしれない)。
    残したパスは `_remote/synced.lst` に残り、毎回の `sync` が報告する。手で消した後は、その行も `_remote/synced.lst` から消す (スクリプトは遠隔のファイルがまだあるかを確かめない)。
  - 消すパスは、すべてこちらで検査する: 相対パス、空・`.`・`..` の要素がない、`-` で始まらない、バックスラッシュと制御文字がない、`_remote/`・`target/`・`_build/`・`.git/` の下でない (大文字小文字を区別せずに比べる)、
    `docs/artifacts/` の下でない (こちらのエージェントの成果物で送らないもの。これも大文字小文字を区別せずに比べる。大文字小文字を区別しないホストでは、追跡された `Docs/Artifacts/x` は生成された `docs/artifacts/x` と同じファイルだから)、
    要素に Windows のデバイス名 (`CON`・`PRN`・`AUX`・`NUL`・`COM1`〜`COM9`・`LPT1`〜`LPT9`、大文字小文字を問わず、拡張子つきも) がない (両方の側)。
    Windows はさらに `: * ? " < > |` (`del` はワイルドカードとして読む) と `! % ^` (cmd.exe が展開しうる) がなく、要素が `.` か空白で終わらない。`&` と括弧は許す (バッチファイルは FOR 変数で読み、FOR 変数は行の解析のあとで展開されるので、ただの文字になる)。
    検査に外れた古いパスは、`kept` と理由を出して消す一覧から外し、新しい一覧には残す (次の `sync` がもう一度報告する)。`sync` は止まらずに続ける。
    前は 1 つでも外れると何もコピーせずに終了コード 1 で止まった。`aux.rs` (Windows のデバイス名)・`a!b`・`p%q` のように、Mac 側では普通の名前が、一覧を手で直すまで以後のすべての `sync` を止めるので変えた (ラウンド 3)。
    新しく送るパス (コピーするもの) の検査は変わらない。
  - 一覧がない (初回) ときは何も消さず、`sync: the first sync of this work directory ...: nothing is removed` と出す。
    だから、この修正の前に同期したホストには、それまでに残った古いファイルがそのまま残る。見つけるには、遠隔の作業ディレクトリの `find . -type f` (Windows は `dir /s /b /a-d`) から `_remote/`・`target/` などの生成物を除いたものと、こちらの `git ls-files` を比べ、
    追跡されていないものを作業ディレクトリの中で手で消す (`scripts/remote.sh mac|win run ...` で、1 つずつ相対パスで)。macOS の `crates/cirka-runtime/src/sys.rs` は、主セッションが 2026-12-25 に手で消した。
  - 消すのはコピーのあと。ファイル (とシンボリックリンク自体) だけを消し、ディレクトリになったパス (ディレクトリへのリンクやジャンクションを含む) は残す。消したあとに空になったディレクトリは残る。
    親 (祖先) のディレクトリがリンクなら、作業ディレクトリの外を指しうるので消さない。macOS はそのパスだけを残す。Windows はそのとき何も消さない (下)。
  - 消せなかったファイルがあれば、古い一覧を残し (次の `sync` がもう一度試す)、終了コード 1 で終わる。コピー (rsync・scp) が失敗したときも、消す段に進まず、古い一覧は残る。
  - macOS は、新しい一覧を `rsync -t` で `_remote/synced.new` に送り (ヒアドキュメントにすると遠隔のシェルの一時ファイルになる)、消すパス (`'...'` で囲む) を 1 つの `ssh <host> sh -s` のスクリプトで送り、最後に `_remote/synced.new` を `_remote/synced.lst` に移す。
    スクリプトは `set -e` で、`rm` が失敗すればそこで止まる。
  - Windows は、消すパス (`_remote/sync-remove.lst`、`\` 区切り・CR LF)・その親のディレクトリ (`_remote/sync-parents.lst`。こちらで求めて検査し、重複を除いて短い順)・新しい一覧 (`_remote/synced.new`)・
    2 つのバッチファイル (`_remote/cirka-sync.cmd`・`_remote/cirka-toolchain.cmd`、CR LF) を同期の tar に足し (`tar -rf`)、
    展開のコマンド (`cd /d <WORKDIR> && tar -xf cirka-sync.tar && del cirka-sync.tar && call _remote\cirka-sync.cmd`) の最後で消す。バッチファイルの中は cmd.exe だけが読むので引用符を使える
    (`for /f "usebackq eol=| delims=" %%p in (...)`。FOR 変数は行の解析のあとで展開されるので、名前の `& ( )` は解釈されない)。
    どちらのバッチファイルも `setlocal EnableExtensions DisableDelayedExpansion` で始める。レジストリが遅延展開を有効にしていると、一覧の `!USERPROFILE!\notes.txt` が作業ディレクトリの外のパスに展開されるから (ADR-272)。
    `cirka-sync.cmd` は、まず親のディレクトリの属性 (`for %%A in ("%%d")` の `%%~aA`) に再解析ポイントの `l` があるかを `findstr` で調べ、1 つでもあれば (リンクかジャンクション) その名前を出し、何も消さず、古い一覧を残して終了コード 1。
    `del` は失敗しても 0 で終わることが多いので、消したあとにファイルが残っていれば失敗とする。遅延展開なしではループの中の変数を後で読めないので、失敗は `_remote\tmp` の印のファイルに書く。
  - `--dry-run` は古い一覧を読まないので、消すファイルは分からないと出す。

#### 実行・ビルド・回収

- 遠隔のコマンドは、macOS では `ssh <host> sh -s` の標準入力へ送る短いスクリプトで、Windows では `ssh <host> cmd /d /v:off /c "..."` の 1 行で実行する。
  macOS の `/bin/sh` は bash 3.2 で、ヒアドキュメントを必ず `$TMPDIR` (無ければ `/tmp`) の一時ファイルに書く。そこで、作業ディレクトリに入るスクリプトはすべて、`cd` の直後に `_remote/tmp` を作って `TMPDIR` をそこに向け、それより前にヒアドキュメントを置かない。
  `check` (ホームで動き、何も作らない) にはヒアドキュメントを置かない (BUG-0177、ADR-272。`tests/remote_script.rs` がすべての macOS のスクリプトを調べる)。
  Windows の OpenSSH の既定のシェルは cmd.exe のことも PowerShell のこともある (実機は PowerShell 7。2026-12-24 に確かめた)。`check` はレジストリの `DefaultShell` を表示する (空なら cmd.exe)。
  行はどちらのシェルでも同じ意味になるように作る (上の引数の規則。`tests/remote_script.rs` が、すべての Windows のコマンドの行に、外側以外の `"`・`$`・バッククォート・非 ASCII がないことを検査する)。
  cmd.exe 自身のメッセージは、ホストのコードページ (日本語の Windows では CP932) で返る。ssh 越しにはコンソールがなく `chcp` は効かないので、スクリプトと `fetch` はバイト列をそのまま通す。
  `build`・`run`・`check` は、`PATH` から `.cargo/bin` で終わる項目 (利用者の rustup とプロキシ。利用者のシェルの起動ファイルや Windows の利用者の `PATH` が入れる) を除く (BUG-0176)。
  macOS はスクリプトで除き、Homebrew の `bin` (`/opt/homebrew/bin`・`/usr/local/bin`) をシステムの項目の後ろに足す。Homebrew にしかない道具 (macOS の移植の実行テストで使う LLVM の clang、Vulkan SDK の道具) のためで、Rust の道具は下の非公開の場所が先に来る。
  Windows は引用符も `!` も使えないので、cmd.exe の 1 回の展開 `%PATH:\.cargo\bin=\.cargo\bin\cirka-remote-unused%` で、`\.cargo\bin` を含む項目を存在しないディレクトリに向ける (大文字小文字を区別しない)。
- `build` と `run` は、出力を作業ディレクトリの `_remote/<build|run>-<時刻>.log` に残しながら端末にも出す。終了コードは実行したコマンドのものになる
  (Windows では成功か失敗かだけ)。Windows の `build`・`run` は、コマンドが終わってからログを端末に出す (途中は何も出ない)。`run` は引数をそのまま単語として渡す (シェルの構文は使えない。必要なら `sh -c '...'` を引数にする)。
- `fetch` は `_remote/` の中身を `docs/artifacts/remote/<mac|win>/` にコピーする。`_remote/` の直下の `in/` (`put` の入力)・`rustup/`・`cargo/` (下の Rust の状態。数百 MB) は戻さない。
  `tmp/` (下の一時ファイル) も戻さない。macOS は `rsync -rt --exclude=/in/ --exclude=/rustup/ --exclude=/cargo/ --exclude=/tmp/` で、遠隔のシンボリックリンクは持ち込まない。
  Windows は作業ディレクトリの直下 (`_remote/` の中ではない。中に作ると tar が自分自身を含む) に `cirka-fetch.tar` を `tar -cf cirka-fetch.tar -C _remote --exclude=./in --exclude=./rustup --exclude=./cargo --exclude=./tmp .` で作り、`scp` で受け、遠隔の tar を消す (消せなければ標準エラーに警告)。
  メンバーは `./<名前>` なので `--exclude=./in` は先頭から照合される (bsdtar は、パターンをメンバー名の先頭から、`/` の境まで照合する。`./in/...` は除かれ、`./input` や `./a/in` は残る)。
  こちらでは展開の前に `tar -tvf` で調べ、通常のファイルとディレクトリだけで、相対パスで `..` を含まないときに限り展開して `cp -R` する (それ以外は終了コード 1)。
  遠隔の書き込みは `<WORKDIR>` の直下の tar と `_remote` の中だけ、こちらの書き込みは `docs/artifacts/remote/<mac|win>/` の中だけ。失敗は終了コード 1 (`fetch` は ssh・scp の状態を通さない)。遠隔のホストは利用者自身のものだが、tar の中身は検査してから使う。
- **ホストで起きることはすべて作業ディレクトリの中に収める。ツールチェーン・cargo のキャッシュ・一時ファイルも含む** (ADR-240、ADR-272)。
  `rust-toolchain.toml` が版を固定していると、rustup のプロキシ (`cargo` など) は、その版がなければ最初の使用で自動的にインストールする
  (ホストの既定が `stable` で同じ版でも、名前が違えば別に入れる)。環境変数なしだと、これが利用者の rustup のホームに入る。2026-12-24 の実機で `win run cargo --version` がこれを起こし、主セッションが消して確かめた (作業ディレクトリの外を変えてはならない規則への違反)。
  そこで `build` と `run` は、最初に `RUSTUP_HOME=<WORKDIR>/_remote/rustup` と `CARGO_HOME=<WORKDIR>/_remote/cargo` を設定する (macOS はスクリプトの中で `export`、Windows は `set NAME=値&&`。Windows の値はホーム (`%USERPROFILE%`) と検査済みの WORKDIR だけから作る)。
  環境変数を変えると、利用者の rustup とプロキシは `error: rustup is not installed at '<WORKDIR>\_remote\cargo'` で動かなくなる (2026-12-24 の実機)。2026-12-25 の実機では、利用者の rustup がそう言って止まる前に、利用者の `~/.cargo/bin` のディレクトリの時刻を変えた (BUG-0176)。
  そこで **利用者の rustup とプロキシは、どのコマンドの行でも名前を出さず、`PATH` からも解決されないようにする** (上の `.cargo/bin` の除去)。`PATH` の先頭は、ツールチェーン自身の `bin` (`<WORKDIR>/_remote/rustup/toolchains/<channel>-<ホストの triple>/bin`) と、非公開の rustup の `<WORKDIR>/_remote/cargo/bin`。
  `<channel>` はこちらの `rust-toolchain.toml` の `channel = "..."` から読み、`[0-9A-Za-z._-]+` (先頭は `-` と `.` 以外) だけを受け付ける (それ以外は終了コード 1、何も送らない)。
  triple は、macOS が遠隔の `uname -m` (`arm64` は aarch64-apple-darwin、`x86_64` は x86_64-apple-darwin)、Windows は x86_64-pc-windows-msvc 固定 (ARM64 の Windows は未対応)。
  `build` と、Rust のツール (`cargo`・`rustc`・`rustdoc`・`rustfmt`・`rustup`・`cargo-*`) を実行する `run` は、そのツールチェーンの `cargo` が無いときだけ、利用者のコマンドの前に **非公開の rustup** でインストールする (BUG-0176):
  1. `<WORKDIR>/_remote/cargo/bin/rustup` (`rustup.exe`) が無ければ、ホストの triple の `rustup-init` (Windows は `rustup-init.exe`) を `https://static.rust-lang.org/rustup/dist/<triple>/` から `_remote/tmp/` に取り (`fetch` は `tmp/` を戻さないので、途中で失敗した取得が回収されない)、公開された `<ファイル>.sha256` の先頭の語と比べる。
     macOS は `curl -q --proto =https --tlsv1.2` と `shasum -a 256`、Windows は `curl.exe -q --ssl-no-revoke` (Windows 10 以降に同梱) と `certutil -hashfile <ファイル> SHA256`。
     `--ssl-no-revoke` は、`curl.exe` が使う Schannel が失効の確認のときにユーザーのプロファイル (`AppData\LocalLow\Microsoft\CryptnetUrlCache`) にキャッシュを書くのを避ける。
     同じ理由で Windows の `build`・`run` は `CARGO_HTTP_CHECK_REVOKE=false` を設定する (cargo の crates.io からのダウンロード)。**得失**: 証明書の失効は確認しなくなるが、完全性は `rustup-init` の公開された SHA-256 の照合と、`Cargo.lock` の crate のチェックサムで守る (どちらも失効の確認に依らない)。
     rustup 自身のダウンロード (`rustup toolchain install`) は、失効の確認を止める設定がなく、どこに書くかは実機で確かめる (未確認)。
     PowerShell の `Get-FileHash` は使わない (PowerShell は起動のたびに `%LOCALAPPDATA%` にキャッシュを書く)。certutil の出力は 1 行目が言語に依存するので、ファイルに書いて 2 行目を取り、空白 (古い Windows はバイトの間に入れる) を除いて大文字小文字を区別せずに比べる
     (`for /f` でコマンドを読むと、AutoRun を実行する cmd.exe が起動するので、ファイルを読む)。違えば実行せずに消して終了コード 1。
  2. 合えば、`rustup-init` を `_remote/cargo/bin/rustup` (`rustup.exe`) に移す。**インストーラは実行しない**。Windows の rustup-init のインストーラは、`--no-modify-path` でもレジストリ (`HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Rustup`) にアンインストールの項目を書き、利用者自身の rustup の項目を上書きするから (作業ディレクトリの外)。
     rustup は実行ファイルの名前で動作を決める (名前が `rustup` なら rustup の CLI) ので、移すだけで使える。macOS も同じ手順にする。
  3. その rustup を絶対パスで、`rustup set auto-self-update disable` (検証した版を自己更新で置き換えない。設定は `_remote/rustup` の中)・`rustup set profile minimal` (同じく `_remote/rustup` の設定。`rust-toolchain.toml` の `components` は加えて入る) と、引数なしの `rustup toolchain install` (固定された版を入れる) を実行し、そのツールチェーンの `cargo` ができたかを確かめる (無ければ終了コード 1)。
  すでに `_remote/rustup` にそのツールチェーンの `cargo` があれば、`_remote/cargo/bin/rustup` が無くても (以前に利用者の rustup で入れたもの) そのまま使い、何も取りに行かない。
  Windows の手順は引用符が要るので、`sync` が `_remote\cirka-toolchain.cmd` に書き、`build`・`run` の行はそれを `call` する (無ければ "run sync first" で終了コード 1)。
  初回は `toolchain: downloading rustup-init into _remote/tmp (first time only)` などを出す (macOS ではログにも入る)。**初回のビルドは rustup-init と固定された版を `_remote/` にダウンロードする (数百 MB)**。2 回目からはネットワークに触れない。それ以外の `run` (`uname` や `ver` など) は何も入れない。
  `build` と `run` は `RUSTUP_AUTO_INSTALL=0` も設定し、迷い込んだプロキシが何かをインストールしないようにする。利用者の `~/.rustup` と `~/.cargo` には触らない。
  `build` と `run` は、一時ファイル (cargo・rustc・リンカ・clang・xcrun が書く) の場所も `<WORKDIR>/_remote/tmp` にする (macOS は `TMPDIR`、Windows は `TEMP` と `TMP`。無ければ作る。BUG-0177)。
  **ただし、`run` で起動したプログラム自身は、今もホストが許す場所ならどこにでも書ける** (`TMPDIR` を見ずに `/tmp` に書くものなど)。`/tmp` など作業ディレクトリの外に書く実行テストは、ホストで実行しない。
  `check` はホームで動き、ツールチェーンのファイルが効かないので、`RUSTUP_AUTO_INSTALL=0` を設定し、rustup もプロキシも実行しない。`cargo`・`rustc` の版は、`_remote` のツールチェーンがあればその `bin` から直接出し、なければ "no toolchain under _remote yet" と出す (`RUSTUP_HOME` は設定しない)。
  clang と git の版は、macOS では `xcode-select -p` (リンクを読むだけ) で開発者ディレクトリを求め、その `usr/bin/<道具>` (Command Line Tools) か `Toolchains/XcodeDefault.xctoolchain/usr/bin/clang` (Xcode) の実体を、パスで直接実行して出す。
  `/usr/bin/clang`・`/usr/bin/git` は xcrun のシム (`xcrun_db` を `getconf DARWIN_USER_CACHE_DIR` などに書きうる。`$TMPDIR` ではない) なので、`check` では呼ばない。どちらも無ければそう出し、シムには落とさない (BUG-0177)。
  Windows は `PATH` の `clang.exe` と `git.exe` をそのまま呼ぶ (実体で、シムではない)。
  実機で確かめるには、利用者の `~/.rustup`・`~/.cargo`・`~/.cargo/bin` とその中身の時刻 (作成・更新・変更) を、強制した初回のインストールの前後で比べる (Windows は `dir /a /t:w` と `/t:c`)。
- `check` の Windows の空きは、cmd.exe だけで `dir /-c /a:d` を実行し、出力をそのまま出す (空きのバイト数は最後の行。言語に依存する文なので解析しない)。作業ディレクトリのあるドライブ (まだ無ければホームのドライブ)。
  PowerShell は起動のときに `%LOCALAPPDATA%` (`Microsoft\Windows\PowerShell\ModuleAnalysisCache` など) にキャッシュを書きうるので、Windows の行はどれも `powershell` と `pwsh` を起動しない (`tests/remote_script.rs` がすべての行とバッチファイルを調べる)。
  `for /f ... in ('dir')` もコマンドを読むために `/d` なしの cmd.exe を起動するので使わない。
  cmd.exe の `if ... else (...) & ...` は `else` の後ろがすべて else の枝に入るので、`if` 全体を `(...)` で囲み、後続の `echo` と `dir` が必ず動くようにする。
- **スクリプトでは防げない副作用** (作業ディレクトリの外への書き込みで、`remote.sh` の行の外で起きるもの。実機の前後の一覧の比較で確かめる):
  - ログインシェル自身の起動。Windows の既定のシェルが PowerShell 7 なら、sshd がそのシェルを起動するときにプロファイルとキャッシュが動く。既定のシェルが cmd.exe なら、`cmd /d` の前の外側の cmd.exe にレジストリの AutoRun が効く (`check` が表示する `DefaultShell` の値で分かる)。実機の PowerShell 7 は、接続のたびに `%LOCALAPPDATA%\Microsoft\PowerShell\StartupProfileData-NonInteractive` を更新する。macOS の `sh -s` も、`ssh` が使うユーザーのログインシェルの起動ファイルの後に動く。
  - Apple の trustd・OCSP のキャッシュ (macOS で `curl` や `rsync` の TLS の確認が書く。`/var/db/` や `~/Library/Caches/` の下で、作業ディレクトリの外)。
  - ウイルス対策ソフトのスキャン (Windows Defender などがファイルを読み、履歴やキャッシュを書く)。
  - xcrun のキャッシュ (macOS の `build`・`run` が `clang` などの `/usr/bin` のシムを呼ぶと `xcrun_db` が `getconf DARWIN_USER_CACHE_DIR`・`getconf DARWIN_USER_TEMP_DIR` に書きうる。`check` はシムを呼ばない。2026-12-25 の実機 (arm64) では、`build` のリンク (`cc` のシム) の後も、この 2 つに `xcrun_db` は書かれなかった)。
  - Windows の初回のツールチェーンの導入。rustup の取得の TLS と、新しい実行ファイルの署名の確認で、OS が証明書の失効の情報を `%USERPROFILE%\AppData\LocalLow\Microsoft\CryptnetUrlCache` に書く。`curl.exe` は `--ssl-no-revoke`、`cargo` は `CARGO_HTTP_CHECK_REVOKE=false` で避けるが、rustup の失効の確認は止められない。導入は作業ディレクトリごとに 1 回だけで、実機でも初回の導入のときだけ `MetaData` が更新され、後の `check`・`run` では変わらなかった。
  スクリプトにはこれらを止められない。確かめるには、`build` の前後で次を取って比べる: macOS は `stat` の時刻 (`stat -f '%N %Sm %Sc' -t %FT%T <ディレクトリ>`) を `~/.cargo`・`~/.cargo/bin`・`~/.rustup`・`$TMPDIR` (`getconf DARWIN_USER_TEMP_DIR`)・`getconf DARWIN_USER_CACHE_DIR` について、
  Windows は `dir /a /t:w` と `dir /a /t:c` を `%USERPROFILE%\.cargo`・`%USERPROFILE%\.cargo\bin`・`%USERPROFILE%\.rustup`・`%LOCALAPPDATA%\Microsoft\Windows\PowerShell`・`%LOCALAPPDATA%\Microsoft\PowerShell` (PowerShell 7)・`%USERPROFILE%\AppData\LocalLow\Microsoft\CryptnetUrlCache` について取る。
  `dir` の時刻は分までなので、秒まで要るときは `forfiles /P <ディレクトリ> /M <名前> /C "cmd /d /c echo @fdate @ftime"` を使う。
- **実機での確認** (2026-12-25、BUG-0176〜0178): macOS (arm64、Darwin 24.5) と Windows (10.0.26300、既定のシェルは PowerShell 7) で、`check`・名前を変えたファイルを挟んだ 3 回の `sync`・強制した初回のツールチェーンの導入・macOS の `build` (リンクを含む)・Windows の `cargo --version` の前後を、上の方法で比べた。
  - 利用者の `~/.cargo`・`~/.cargo/bin`・`~/.rustup` (Windows は `%USERPROFILE%` の下) の中身は、両方で変わらなかった。名前を変えた 2 つのファイルは、それぞれ次の `sync` で消えた。
  - macOS の利用者の一時・キャッシュのディレクトリの変化は OS の常駐プロセスのもの (何も動かしていない間にも変わる) で、`remote.sh` の段ごとに取り直した測定では一度も起きなかった。
  - Windows で変わったのは、上の PowerShell 7 の起動データと、初回の導入のときの `CryptnetUrlCache` だけだった。利用者の `%USERPROFILE%\.cargo\.global-cache` の更新も見えたが、`remote.sh` が何も動かしていない時刻にも起き、その後の 20 分の `check`・`run cargo --version`・`put`・`sync` と秒まで取った確認では一度も変わらなかったので、ホストのほかのプロセスのものと判断した。
- `put <ファイル...>`: ローカルの通常のファイル (シンボリックリンクと `.env`・`.env.*` は不可) を、基本名だけで `_remote/in/` へ送る (無ければ作る)。
  基本名は英数字・`.`・`_`・`-` だけで、`-` で始まらず、`.` で終わらず、重複しない。Windows のデバイス名 (`CON`・`PRN`・`AUX`・`NUL`・`COM1`〜`COM9`・`LPT1`〜`LPT9`、大文字小文字を問わず、拡張子つきも) は、どちらの側にも送れるように拒否する。ほかの場所には書かない。追跡されないクロスビルドのバイナリ (`docs/artifacts/cross/<os>/`) を送るために使う。
  macOS は `rsync -tp` (実行権限を保つ)、Windows は `scp`。相対パスは `./` を付けて渡す (`host:path` と読まれない)。

#### Windows でテストのバイナリを動かす (ADR-284)

§3.2.4 の `tests-win/` を送り、`scripts/win-run-tests.ps1` (PowerShell 7) で動かして、結果を回収する。接続先は `.env` の
`CIRKA_REMOTE_WIN_HOST`・`CIRKA_REMOTE_WIN_WORKDIR` だけで決まる。

```sh
tar -cf docs/artifacts/cross/windows/tests-win.tar -C docs/artifacts/cross/windows tests-win   # または CI の cross-windows-tests
scripts/remote.sh win sync                                   # scripts/win-run-tests.ps1 を含む追跡されたファイル
scripts/remote.sh win put docs/artifacts/cross/windows/tests-win.tar   # _remote/in/ へ
scripts/remote.sh win run tar -xf _remote/in/tests-win.tar -C _remote
scripts/remote.sh win run pwsh -NoProfile -NonInteractive -File scripts/win-run-tests.ps1 -Dir _remote/tests-win
scripts/remote.sh win fetch                                  # docs/artifacts/remote/win/tests-win/results/
```

- `put` はファイルしか送らないので、ディレクトリは tar にまとめる。展開先は `_remote/` の直下 (`fetch` は `_remote/in/` を戻さない)。
- ランナーは `manifest.tsv` の行ごとに、`<dir>/runs/<name>` の新しい作業ディレクトリで、`TEMP`・`TMP`・`TMPDIR` を `<dir>/tmp/<name>` にし、
  run のハーネスと同じく `CIRKA_LEAK_CHECK=1`・`CIRKA_STATS=1` で動かす。標準入力はファイルから (なければ空のファイル)、
  標準出力と標準エラーはプロセスのファイルへのリダイレクト (`Start-Process -Redirect…`) でバイトのまま取る。PowerShell のパイプラインは
  コンソールのコードページ (ホストは CP932) で文字に直すので使わない。時間の上限は 60 秒 (`-TimeoutSec`)、単体テストは 600 秒 (`-UnitTimeoutSec`)。
- 結果: `<dir>/results/<name>.stdout`・`.stderr`・`.exit` と `summary.tsv` (名前・終了コード・pass/fail/skip・理由)。標準出力は期待する
  ファイルとバイトごとに比べる。ランタイムの「… is not supported on Windows yet」(終了コード 2、FEAT-1043) で終わったものは skip。
  単体テストは終了コード 0 で pass で、`test result:` の行を理由に書く。最後に合計を出し、失敗があれば終了コード 1。
- ランナーは与えられたディレクトリの外を読み書きせず、何も入れない。`pwsh` の起動は、ログインシェルの起動と同じ副作用
  (`%LOCALAPPDATA%` の PowerShell のキャッシュ) を持つ (上の「スクリプトでは防げない副作用」)。`-NoProfile` でプロファイルは読まない。
  プログラム自身が作業ディレクトリの外 (`/tmp` など) に書くものはリストから外してある。

#### テスト

`tests/remote_script.rs` (`misc` の区画)。本物の `.env` は読まず、どこにも接続しない。一時的な git リポジトリ (追跡されるファイル・無視される `.env` と `target/`) に、
偽の `ssh`・`rsync`・`scp` (引数と標準入力を記録する) を `PATH` の先頭に置き、偽の環境ファイル (`CIRKA_ENV_FILE`) で `remote.sh` を実行する (ADR-241)。
ガードは `remote.sh` を `source` して関数を直接呼び、1 つずつ検査する。
偽の `ssh` は、`sync` が古い一覧を読むコマンドに、偽の `synced.lst` を (前にシェルの起動ファイルの出力の行を置き、Windows では CR LF で) 返す。Windows の同期の tar に足したファイル (消すパス・親のディレクトリ・新しい一覧・2 つのバッチファイル) は、tar から取り出して検査する。
2 つのバッチファイルは CR LF の文字列としてバイトごとに比べる。macOS の `rr_rm` は、ディレクトリ・ディレクトリへのリンク・親がリンクのパス・`a/-x` の一時的な木で、Linux の `sh` で実際に動かす。
偽の `rsync` と `scp` は失敗させられ (`FAKE_RSYNC_FAIL`・`FAKE_SCP_FAIL`)、そのとき消す段に進まないことを検査する。
すべての Windows の行とバッチファイルが `powershell`・`pwsh` を含まず、`for /f` がコマンドを読まないこと、macOS の `check` が `/usr/bin` のシム (`clang`・`git`・`cc`・`xcrun` を名前で) を呼ばないことも検査する。cmd.exe はないので、certutil の出力の読み方は同じ手順を Rust で再現して、空白のある出力とない出力で検査する。

### 3.4 GUI の検証方法

| 方法 | 内容 | 注意 |
|------|------|------|
| オフスクリーン描画 | 画像に描画して回収し、参照画像と比較 | ssh 経由でも確実。表示装置がなくても検証できる |
| ウィンドウの起動確認 | ウィンドウを開いて N フレーム描画して終了し、検証レイヤーのログを確認 | macOS: ログイン中のユーザーのセッションが必要。画面収録の権限がないとスクリーンショットは取れない。Windows: ssh から起動したプロセスは対話セッションに表示されないため、タスクスケジューラ (`schtasks` の対話実行) などで対話セッションに起動する |

結果 (ログ・画像) は `docs/artifacts/remote/` に置き (git 管理外)、結論だけをチケットに記録する。

## 4. チケット

| チケット | 内容 |
|----------|------|
| FEAT-0251 | Vulkan compute サンプル (Docker / lavapipe) — v0.0.6 の必須範囲 |
| FEAT-0052 | 遠隔検証スクリプト (`scripts/remote.sh`) |
| FEAT-0053 / FEAT-0054 | macOS / Windows ターゲットへの移植 |
| FEAT-0290 | 遠隔環境での GUI サンプル (ウィンドウ + 三角形描画) |
