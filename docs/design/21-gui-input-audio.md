# 21. GUI・入力・音声の共通層 (`lib/cirkalang/gui/`、Phase 4 P4-4)

FEAT-0335 の設計。ウィンドウ・入力 (キーボード・マウス・ゲームパッド)・ウィンドウへの 2D と 3D の描画・音声 (PCM の出力) の、OS をまたぐ最小の層を CirkaLang の v2 で書く。
Phase 5 のゲームとブラウザが使う土台である。描画は P4-2b (FEAT-0332) のオフスクリーンの描画 ([15-gpu-and-remote.md](15-gpu-and-remote.md) §2.6) をそのまま使い、ウィンドウにはその画像を写して出す。
決めたこと: ADR-384 (裏方と OS)、ADR-385 (ヘッドレスの CI)、ADR-386 (API と所有)、ADR-387 (スレッドと誤り)。

## 1. 構成と前提

| モジュール | ファイル | 内容 |
|---|---|---|
| `Vulkan` (広げる) | `lib/cirkalang/vulkan/Vulkan.cirka` | WSI: 面 (surface) の源・スワップチェーン・フレームの枠・提示 (§4)。`Gpu`・`Step`・`Pending`・`RenderTarget` の非公開の構成子を使うので、2.6.1 と同じ理由で同じモジュールに置く |
| `Gui` | `lib/cirkalang/gui/Gui.cirka` | 裏方に依らない型と関数: `Event`・キーとボタンの番号・`GuiError`・`Backend`・`withWindow`・フレームの繰り返し・`Audio` (§5) |
| `Gui.Headless` | `lib/cirkalang/gui/Gui/Headless.cirka` | ヘッドレスの裏方。`VK_EXT_headless_surface` の面・台本の入力・仮想の時計・音声の受け皿・故障の注入 (§3) |
| `Gui.Sdl` | `lib/cirkalang/gui/Gui/Sdl.cirka` | SDL3 の裏方 (§2)。Windows・macOS・SDL3 のある Linux で動く |
| `Gui.Sdl.Sys` | `lib/cirkalang/gui/Gui/Sdl/Sys.cirka` | SDL3 の関数の手書きの extern 宣言 (`extern "C" link "SDL3"`、使う 50 個ほど) |
| `Gui.Sdl.Decode` | `lib/cirkalang/gui/Gui/Sdl/Decode.cirka` | `SDL_Event` の 128 バイトを `Event` にする純粋な関数。SDL3 をリンクしないので Linux の CI で試せる |
| 配置の検査 | `lib/cirkalang/gui/sdl/layout_check.c` | `Gui.Sdl.Decode` が使うバイトの位置を、本物の SDL3 のヘッダで `_Static_assert(offsetof(...))` する C のファイル。クロスビルドでコンパイルする (§8.2) |

- 標準ライブラリの根に `lib/cirkalang/gui` を足す (`crates/cirka/src/lib.rs` の `lib_roots` の 1 行。P4-4b で行う。`fmt`・`lint`・LSP も同じ一覧を使う)。
- `Gui.Headless` と `Gui` は SDL3 をリンクしない。SDL3 の `link` は `Gui.Sdl.Sys` だけに書く (20-net-http.md §9.2 の 4 と同じ考え)。ヘッドレスだけを使うプログラムは SDL3 に依存しない。
- **C のシムは作らない。** ドライバはライブラリに同居する C のファイルをコンパイルしない (C の補助はテストの仕組みにだけある、08-ffi.md §7.3)。Mac のテストのランナーも C の補助を断る (15-gpu-and-remote.md §3.2.5)。SDL3 の API は値渡しの構造体もコールバックも要らない形で使える (§2.3) ので、`extern "C"` の宣言だけで足りる。
- 失敗はすべて値 (`Result`) で返す。利用者の誤りで `panic` しない。

## 2. 裏方 (ADR-384)

### 2.1 比べたもの

| | SDL3 | GLFW | OS ごとの薄い C シム |
|---|---|---|---|
| ライセンス | zlib | zlib | 自作 (MIT / Apache-2.0) |
| ウィンドウ・高 DPI・全画面 | ある | ある | 自分で書く (Win32・Cocoa・X11/Wayland) |
| ゲームパッド | ある (対応表つき、ホットプラグ) | 対応表つきの状態の問い合わせだけ (事象なし) | 自分で書く (XInput・GameController・evdev) |
| 文字の入力・IME | ある (Phase 5) | 文字の事象だけ | 自分で書く |
| 音声 | ある (押し込みの流れ `SDL_AudioStream`) | ない (別のライブラリが要る) | 自分で書く (WASAPI・CoreAudio) |
| Vulkan の面 | `SDL_Vulkan_CreateSurface` | `glfwCreateWindowSurface` | OS ごとの拡張 (Win32・Metal は `vulkan_core.h` にない) |
| Ubuntu 24.04 | パッケージなし (25.04 から) | 3.3.10 | — |
| Windows のクロスビルド | 公式の MSVC 用の開発パッケージ (`SDL3.lib`・`SDL3.dll`) | 公式の配布あり | xwin の SDK で足りる |
| macOS | 公式の配布 (dmg の xcframework) | 公式の配布 | Objective-C を Apple の SDK でコンパイル |

### 2.2 決めたこと: SDL3、動的リンク

- **SDL3 を使う。** ゲームパッド・高 DPI・全画面・音声・Vulkan の面を 1 つの zlib のライブラリで覆える。Phase 5 の文字の入力と IME も同じライブラリにある。
  GLFW は音声とゲームパッドの事象がなく、別のライブラリをもう 1 つ足すことになる。OS ごとのシムは OS ごとの細部 (DPI・IME・ゲームパッドの対応表) を自分で持つことになり、量が大きく、CI で試せない部分が増える。
- **動的にリンクする** (Windows は `SDL3.dll` を実行ファイルの隣に置く、macOS は `SDL3.framework` を作業ディレクトリの `sdl3/` に置き、`libSDL3.dylib` のリンクを足す。§8.2)。SDL3 の推奨の形で、静的にするには SDL3 を Docker の中でソースからビルドする必要がある。zlib のライセンスはどちらでも条件が同じ (表示の義務がない)。
- 版は 3.2 系の 1 つに固定し、取得するファイルを SHA-256 で確かめる (§8.2)。
- **Linux の CI のイメージ (`Dockerfile`) は変えない。** Ubuntu 24.04 に SDL3 のパッケージはなく、CI はヘッドレスの裏方で試す (§3)。SDL3 のある Linux の机上では `Gui.Sdl` がそのまま動く (確かめるのは Phase 5)。
- FEAT-0290 の「GLFW のバインディング」は SDL3 に置き換える。15-gpu-and-remote.md §3.2 の「遠隔ホストに要るもの: GLFW」も SDL3 になる (遠隔ホストには何も入れず、作業ディレクトリに置く。§8.3)。§3.2 の書き換えは P4-4f で行う。

### 2.3 SDL3 の使い方

- 宣言は手書きにする (`Gui.Sdl.Sys`)。bindgen は SDL3 のヘッダを CI で読めず (イメージにない)、要るのは一部である。
  宣言する型は不透明なポインタ (`Ptr ()`) と整数と `CFloat` だけで、構造体は `SDL_AudioSpec` (3 つの整数) をポインタで渡すだけにする。値渡しの構造体はない (System V 以外の値渡しはコード生成が断る、15-gpu-and-remote.md §3.2)。コールバックも使わない (AArch64 のコールバックはコード生成が断る)。
- 事象は `SDL_PollEvent` で 128 バイトの領域 (`mallocBytes`) に受け、`Gui.Sdl.Decode` が型 (語 0) で分けて、決まった位置を `peekInt32`・`peekByte`・`CFloat` の `peekField` で読む。位置は §8.2 の `layout_check.c` が本物のヘッダで確かめる。
  - `SDL_PollEvent` はどの OS でも `cirka_main_thread_call` で呼ぶ (§6.1。Linux と Windows ではその場で呼ぶだけなので費用がない)。`SDL_PeepEvents` を別のスレッドで呼ぶ形は採らない: 引数が 1 つで済み、`SDL_EVENT_TEXT_INPUT` の文字列 (SDL の一時的なメモリ) の寿命が「次の `SDL_PollEvent` まで」の 1 つの規則になる。代わりに macOS では事象ごとに 1 往復かかるが、1 フレームの事象は多くない。
  - 文字の入力の事象の文字列は構造体の中のポインタ (`const char*`) で、事象を取り出したスレッドの一時領域を指す。裏方はそのポインタを自分ではたどらない。事象を取り出す同じ頼みの中で、ランタイムが最初のスレッドの上でウィンドウの文の領域へ写す (§6.1、BUG-0322)。裏方はその領域から `String` を読み、`Gui.Sdl.Decode` に渡す。`Decode` は 128 バイトと写した文字列だけを受け取る純粋な関数のままにする (レビューの要求 5)。
  - 浮動小数を返す主スレッドだけの関数は `cirka_main_thread_call` で呼べない (結果は整数、§6.1)。そのため画素の倍率は `SDL_GetWindowPixelDensity` を使わず、`SDL_GetWindowSizeInPixels` と `SDL_GetWindowSize` (どちらも整数の出力引数) の比で求める (レビューの要求 4)。
- Vulkan の面は `SDL_Vulkan_GetInstanceExtensions` の名前を `Vulkan` のインスタンスに足し、`SDL_Vulkan_CreateSurface` で作る。
- 音声は `SDL_OpenAudioDeviceStream(既定の出力, &spec, NULL, NULL)` の押し込みの流れ。コールバックを渡さないので、SDL の音声のスレッドは CirkaLang に入らない (§6.3)。
- macOS の主スレッドの制約は §6.1。
- 実装 (P4-4e1) で決めた細部:
  - `Gui.Sdl.Sys`: SDL3 の関数を C の名前ではなく小文字で始まる名前 (`sdlInit`・`createWindow`・`pollEvent` …、`= "SDL_…"`) で宣言する。主スレッドの関数のアドレスは `…Address` (`sdlInitAddress` など、`= "&SDL_…"`) で、型は呼び出しと同じ C のシグネチャの `FunPtr` (1 つの記号の LLVM の宣言は 1 つなので、呼び出しとアドレスのシグネチャを一致させる)。`FunPtr` の型はブロックの中の別名 (`FlagsBoolFn`・`SizeFn` など) にする。
  - ランタイムの `cirka_main_thread_call` も `Gui.Sdl.Sys` に `mainThreadCall : Ptr () -> CULLong -> CULLong -> CULLong -> CULLong -> IO CULLong` として宣言する (`link` のない `extern "C"`)。関数は `castFunPtrToPtr` で渡す。
  - `SDL_OpenAudioDeviceStream` のコールバックの引数は `Ptr ()` (null を渡すだけ。関数ポインタと同じ ABI)。`VkInstance` は `Ptr ()`、`VkSurfaceKHR` の出力は `Ptr CULLong` にし、`Gui.Sdl.Sys` は `Vulkan` を取り込まない。
  - 定数は `fn name() -> Int { n }` (初期化の印 `initVideo` など、ウィンドウの印 `windowVulkan` など、`audioF32`・`audioDeviceDefaultPlayback`、`SDL_AudioSpec` の位置 `audioSpec…Offset`・`audioSpecSize`)。
  - `Gui.Sdl.Decode`: `decodeEvent : Float -> List Int -> String -> Maybe Event` (画素の倍率・128 バイト・写した文字列)。128 バイトより短い並びと知らない種類は `Nothing`。各バイトは 256 の剰余で 0..255 に収めて読むので、どんな入力でも止まらない。
    裏方のために `eventType`・`eventTextInput`・`textTextOffset`・`textTextSize`・`eventSize` を公開する。`eventType` が `eventTextInput` のとき、`textTextOffset` のポインタの文字列を、事象を取り出す同じ頼みの中で写す (§6.1)。
    位置・大きさ・種類の番号はすべて名前の付いた定数 (`keyScancodeOffset`・`keyModSize`・`eventKeyDown` など) で、`layout_check.c` がそれぞれを確かめる。整数の欄は `unsignedAt`・`signedAt` (1・2・4・8 バイト、リトルエンディアン。8 バイトの符号なしは `Int` に入らないので符号付きの値になる)、`float` の欄は `f32FromBits` (整数の計算で binary32 を正確に作る。NaN・無限大・−0.0 は 0.0) で読む。
  - 実装 (P4-4e2) で決めた細部 (`Gui.Sdl`):
    - 公開するのは `backend : Backend` (ウィンドウと音声) と `delay : Int -> IO ()` (`SDL_Delay`、ミリ秒。ウィンドウのない音声の見本が待つため) だけ。`Gui.Sdl.Sys` に `SDL_SetHint` と `SDL_Delay` を足した (どちらも定数を持たないので `layout_check.c` は変わらない)。
    - ウィンドウを開く順: 領域 (65680 バイト: 事象の 128、大きさの `int` 2 つ、面か拡張の数の出力 8、文の領域 65536) → ヒント → `SDL_Init(VIDEO | GAMEPAD)` → `SDL_CreateWindow` → `SDL_Vulkan_GetInstanceExtensions` (名前は SDL の静的な定数なので、往復の後に読む。§6.1)。途中の失敗は、作った物だけを逆の順に戻し、`SDL_GetError` の文言を失敗の直後の頼みで写す (§6.1)。ウィンドウや拡張の失敗も `NoWindowSystem (MkIOError 19)` にする。領域が取れないときは `Invalid`。
    - 閉じる順: ゲームパッド → ウィンドウ → 領域 → `SDL_QuitSubSystem(VIDEO | GAMEPAD)` (`SDL_Quit` は呼ばない。音声の寿命は独立)。印を見て 1 回だけ。
    - 最小化は事象で追わず、そのときの状態を読む: 大きさ (`drawSize`) を求めるたびに `SDL_GetWindowFlags` (主スレッドの関数。結果は `Uint64`) を読み、`SDL_WINDOW_MINIMIZED` (0x40 = 64) の印が立っていれば 0 × 0 を返す。64 ビットの値のまま印を調べ、32 ビットに切らない。
      事象で追うと、最大化されていたウィンドウの復帰が `Restored` でなく `SDL_EVENT_WINDOW_MAXIMIZED` になる場合や、事象の取りこぼし・順序の入れ替わりで、最小化と信じたままになりうる。SDL 自身の印なら、そのずれは起きない。`Gui` は `events` が `Minimized` を返すとき、今までどおりスワップチェーンに古い印を付ける (§5.2)。
    - 1 回の `events` が取る事象は 1024 個まで (残りは次の回)。`wait` が受けた事象は、128 バイトと写した文字列のまま次の `events` の先頭に渡す。事象があれば `wait` は待たない。
    - 画素の倍率は `events` の始めに 1 回求め、その回の事象すべてに使う。
    - 音声の流れの関数は呼んだスレッドで直接呼ぶので、その誤りの文言も `mainThreadCall` を通さずに同じスレッドの `SDL_GetError` で読む。
    - 面の `currentExtent` が決まっている面 (X11・macOS の MoltenVK など) でも、WSI は面の源の大きさが 0 以下なら最小化として扱う (BUG-0318、修正済み。§4.3)。

### 2.4 FEAT-1043・FEAT-1044 は先に片付けない

- **FEAT-1043 (Windows の I/O 層)**: ウィンドウのフレームの繰り返しはイベントループを使わない同期の繰り返し (§5.3) なので、Windows のウィンドウ・入力・描画・音声には要らない。
  ウィンドウとネットワークを一緒に使うプログラム (§6.4) は Windows ではソケットとイベントループが要るので、FEAT-1043 を待つ。Phase 5 のブラウザの前提として §10 に残す。
- **FEAT-1044 (割り当て器の領域)**: 性能だけの問題で、Windows のシステムの割り当て器でも正しく動く。GUI は必要としない。

## 3. Linux の CI: ヘッドレス (ADR-385)

### 3.1 決めたこと: `VK_EXT_headless_surface` のスワップチェーン + 描画先の写し

選択肢は 2 つだった。

- (a) P4-2b の `RenderTarget` へのオフスクリーンの描画だけで試す。
- (b) `VK_EXT_headless_surface` (Mesa の lavapipe が持つ。`vkCreateHeadlessSurfaceEXT`) の面でスワップチェーンを作り、取得・提示・作り直しの経路を CI で動かす。

**(b) を採り、(a) の描画先を使う。** ウィンドウの画像は P4-2b の `RenderTarget` (`R8G8B8A8_UNORM` + 深度) で、利用者はそこへ今までどおり描く。提示のときにライブラリがその画像をスワップチェーンの画像へ `vkCmdBlitImage` で写す (§4.4)。理由:

- 実機と同じ取得 (`vkAcquireNextImageKHR`)・提示 (`vkQueuePresentKHR`)・作り直し (`OUT_OF_DATE`・`SUBOPTIMAL`・大きさの変化・最小化) の経路を、ヘッドレスの CI で毎回動かせる。(a) では、これらの経路が遠隔ホストの任意の確認でしか動かない。
- 描画は P4-2b のレンダーパス (形式が決まっている) とパイプラインをそのまま使える。スワップチェーンの形式 (`B8G8R8A8` が多い) に合わせたレンダーパスやパイプラインを別に持たなくてよい。
- 画素の検査は P4-2b の `readPixels` と §2.6.10 の規則がそのまま使える。
- 写しの費用は 1 フレームに 1 回の同じ大きさの写しで、描画に比べて小さい。スワップチェーンへ直接描く形は Phase 5 の性能の項目にする (§10)。

lavapipe がこの拡張を持たない場合、CI は飛ばしにせず失敗にする (2.4.8 と同じ。イメージは固定されている)。P4-4a の最初の試験 (`vulkan_headless_probe`: 拡張の列挙と面の作成) で拡張の有無を確かめる。
レビューは、イメージと同じ Ubuntu 24.04 の `mesa-vulkan-drivers` 25.2.8 の `libvulkan_lvp.so` に `VK_EXT_headless_surface` と `vkCreateHeadlessSurfaceEXT` があることを見つけた (実行はしていない)。なければ (a) に切り替える。

- `vkCreateHeadlessSurfaceEXT` はローダが公開しない拡張の関数なので、`vkGetInstanceProcAddr` で得たアドレスを `"dynamic"` の宣言で呼ぶ (`Vulkan.Sys` の宣言を直接呼ぶとリンクできない)。
- ヘッドレスの面の `currentExtent` は「決まっていない」(`0xFFFFFFFF`) なので、大きさは裏方が持つ大きさ (台本で変わる) を使う (§4.2 の面の源の 3 つ目)。

### 3.2 決定的なフレーム

- `Gui.Headless` の時計は仮想である。フレーム `n` の時刻は `n * 1000000 / fps` マイクロ秒 (整数、既定の `fps` は 60)。実時間を読まない。
  時計は `events` を呼ぶたびに 1 フレーム進む (最初の `events` がフレーム 0。最小化の回りも 1 フレーム)。`loop` の 1 回りがちょうど 1 フレームになり、`loop` を使わずに `events`・`beginFrame`・`present` を呼ぶ試験でも同じ数え方になる (P4-4b)。
- ヘッドレスの提示は待たない (FIFO の待ちがない) ので、フレームは試験の繰り返しの速さで進み、出力は実行ごとに同じになる。
- 試験はフレームの数を決めて回し (`loop` の `Quit` か、台本の `CloseRequested`)、印字する値は時計・フレームの番号・画素・音声の値だけにする。

### 3.3 入力の注入

- **注入は `Gui.Headless` だけの公開の API にする。** 実機の裏方には注入がない (OS の事象を偽る必要がない)。`Gui` の型 (`Event`) は共通なので、注入した事象は実機と同じ経路で利用者に届く。
- 台本は純粋な値: `data Cue { At Int (List Event); FaultAt Int Fault; }`、`data Fault { LoseDevice; LoseSurface; }`。`At n es` はフレーム `n` の `events` に `es` を順に渡す。同じフレームの `At` は台本の順に渡し、0 より前のフレームの `At` はフレーム 0 が渡す。フレームは `events` ごとに 1 つずつ進む (§3.2) ので、`events` を呼ばずに過ぎるフレームはない。
  実装 (BUG-0335): 窓を作るときに、`At` を鍵 max(n, 0) で安定に並べ (マージソート)、`FaultAt` は台本の順のまま別の列にする。`events` は並べた列の頭から期限の来た分だけを取り、故障の注入は故障の列だけを見る。1 フレームの費用は、そのフレームに届く事象の数と故障の数に比例する (台本の残りの全体をたどらない)。フレームの番号を変えるのは `events` の `n + 1` だけ (`advanceAudio` は音の装置だけを進める) なので、各フレームに届くのは鍵がそのフレームの番号に等しい `At` で、安定に並べた順は台本の順と同じになる。
  構成子は `Fault` ではなく `FaultAt` にする: 型と構成子の名前は同じ名前空間にあり、`Fault Int Fault` は E1103 になる (P4-4b)。
- 裏方は `backend : List Cue -> Settings -> Backend` で作る。`settings` が既定 (`fps` 60・表示あり)、`withFps n` が `fps` を変え (1 未満は 1)、`noDisplay` が表示のない設定にする。ヘッドレスの画素の倍率は 1 で、題と全画面の設定は何もしない。
  大きさの変化 (`Resized w h`)・最小化 (`Minimized`、大きさ 0 × 0)・復帰 (`Restored`)・閉じる要求 (`CloseRequested`) も台本で起こせ、裏方の大きさを変えるので、スワップチェーンの作り直しと最小化の経路が CI で動く。
- `FaultAt n f` はフレーム `n` (以後) の次の取得か提示を、Vulkan が `VK_ERROR_DEVICE_LOST` か `VK_ERROR_SURFACE_LOST_KHR` を返したものとして扱う (lavapipe はデバイスを失えない)。誤りの経路 (§7) を試すためのもので、Vulkan の状態は壊さない。
  実装 (P4-4b): 裏方の表の「注入する結果」の関数が、時が来た `FaultAt` を 1 つ取り出してその `VkResult` (−4・−1000000000) を返し、`Gui` の `beginFrame` と `present` が Vulkan を呼ぶ前にそれを `Failed "vkAcquireNextImageKHR" code` として扱う (実機の裏方はいつも 0)。
- `noDisplay` の設定で `withWindow` が `NoWindowSystem` を返す (§7)。

### 3.4 音声の受け皿

- ヘッドレスの音声の装置は仮想で、フレームが 1 つ進むごとに `rate / fps` 個のフレーム (端数は `floor(n·rate/fps) − floor((n−1)·rate/fps)` で配る) を待ち行列から取り出し、受け皿に溜める。
  待ち行列が足りなければ足りない分を 0 (無音) で埋め、その数を不足 (underrun) に数える。
- ウィンドウなしで音声だけを試すときは `advanceAudio` で装置を進める。
- 受け皿は `f32` の値で持ち (押し込んだ `Float` を `f32` に丸めた値)、`sinkSamples` で `List Float` として読む。試験は 2 進で正確に表せる値 (0.5・−0.25 など) を押し込み、そのまま一致を求める。受け皿の大きさの上限を設定で決め、超えた分は数だけを数える (試験のメモリを抑える)。
- 実装 (P4-4c): 装置と受け皿は `Sink` という値にまとめる。`backend` は純粋な値なので、ウィンドウと音声が共有する状態 (`MVar`) を作れないからである。
  - `newSink : Settings -> IO Sink` が装置を作り、`sinkBackend : List Cue -> Sink -> Backend` がその装置で音声を開く裏方を作る (`fps` と表示の有無は `Sink` の設定)。`backend` の裏方の `openAudio` は `AudioFailed` (装置がない)。
  - `sinkBackend` のウィンドウは、`events` が 2 つ目以後のフレームを始めるたびに装置を 1 フレーム進める (フレーム 0 からフレーム 1 までの時間で 1 フレーム分を出す)。`advanceAudio : Sink -> Int -> IO ()` は指定のフレームの数だけ進める。
  - 端数の配り方の `n` は、流れを開いてから進めたフレームの数 (1 から)。開いていない間は何も出さない。
  - `withSinkLimit n` が受け皿の上限 (標本の数、既定 262144)、`sinkDropped` が上限で捨てた標本の数。1 つの `Sink` で同時に開ける流れは 1 つで、2 つ目は `AudioFailed`。閉じれば開き直せる (受け皿の中身は残る)。

## 4. Vulkan の WSI (ADR-386)

### 4.1 インスタンスとデバイスの拡張

- `open` (2.6.2) に、拡張の名前の一覧を足す。インスタンスは面の源の拡張 (`VK_KHR_surface` と OS か headless のもの) を、デバイスは `VK_KHR_swapchain` を有効にする。
- **移植性 (MoltenVK)**: インスタンスの拡張の一覧に `VK_KHR_portability_enumeration` があれば有効にし、`VK_INSTANCE_CREATE_ENUMERATE_PORTABILITY_BIT_KHR` を付ける (ローダはこの拡張をどの OS でも見せるので、Linux の CI でも通る経路である)。
  面の源がこの拡張を挙げても必須にはせず、有効にするのは 1 回だけにする。macOS の SDL3 は `SDL_Vulkan_GetInstanceExtensions` でこれを返すが、ローダなしで直接リンクした MoltenVK (§8.2) はこれを列挙せず、拡張もフラグも要らない (P4-4g の Mac の最初の走りは、ここで `Invalid` になって止まった)。
  デバイスの拡張に `VK_KHR_portability_subset` があれば有効にする (MoltenVK だけ。仕様の要求)。これがないと macOS の MoltenVK ではデバイスが列挙されない。今の `withGpu` も同じ規則にする (計算だけの利用者にも効く。Linux で描画や計算の結果は変わらない)。
  `VK_KHR_portability_subset` は `VK_KHR_get_physical_device_properties2` (インスタンスの拡張) か Vulkan 1.1 を要る。アプリは 1.0 なので、インスタンスが `VK_KHR_get_physical_device_properties2` を列挙すれば、いつも有効にする (ないと MoltenVK の `vkCreateDevice` で検証レイヤーの誤りになる。ローダなしの MoltenVK のデバイスも `VK_KHR_portability_subset` を見せるので、`VK_KHR_portability_enumeration` の有無によらない)。
  インスタンスの拡張の選び方は純粋な関数 `instanceExtensionsFor` (試験のために公開) にあり、`tests/cirkalang/run/v010/vulkan_instance_extensions.cirka` が、macOS のローダのあり・なし、計算だけ、面の拡張の欠けの場合を確かめる。
  この依存はリポジトリの中の登録の文書では確かめられなかった: `Vulkan/Sys.cirka` は `vulkan_core.h` から作られ、`VK_KHR_portability_subset` (`vulkan_beta.h`) を持たない。`VK_KHR_get_physical_device_properties2` の名前の定数 (`VK_KHR_GET_PHYSICAL_DEVICE_PROPERTIES_2_EXTENSION_NAME`) だけがある。依存は Khronos の登録 (`vk.xml`) の記述による。
- キューの族は、2.6.2 の規則 (`GRAPHICS | COMPUTE`) に加えて、面へ提示できる (`vkGetPhysicalDeviceSurfaceSupportKHR`) 族を選ぶ。提示できる族がなければ `Invalid "the device cannot present to the surface"`。提示と描画は同じキューで行う (別のキューの所有の移しは作らない。lavapipe・MoltenVK・普通の GPU は族 0 が両方できる)。

### 4.2 型と関数

```
data SurfaceSource { MkSurfaceSource (List String) (C.VkInstance -> IO (Result String C.VkSurfaceKHR)) (IO (Int, Int)); }
                     -- インスタンスの拡張・面を作る・今の描画の大きさ (画素。最小化なら 0 0)
headlessSurface : IO (Int, Int) -> SurfaceSource
data PresentMode { Vsync; LowLatency; }          -- FIFO / MAILBOX (なければ FIFO)
withSurface : Options -> SurfaceSource -> PresentMode -> Bool
           -> ((erased s : Region) -> Gpu s -> Swapchain s -> VkIO s a) -> IO (Result VkError a)
                     -- Bool: 提示した画像を読み戻せるようにする (試験用、§4.5)
data Swapchain(s : Region) { private … }
data Frame(s : Region) { private … }
beginFrame  : Swapchain s -> VkIO s (Maybe (Frame s))      -- 枠のフェンスを待つ。大きさが 0 なら Nothing
frameTarget : Frame s -> RenderTarget s                     -- このフレームのウィンドウの画像
frameSize   : Frame s -> (Int, Int)
present     : Swapchain s -> Frame s -> List (Step s) -> VkIO s Bool   -- 提示できたら True
markStale   : Swapchain s -> VkIO s ()                       -- 大きさが変わった (次の present の前に作り直す)
presentedPicture : Swapchain s -> VkIO s (Maybe Picture)     -- 最後に提示した画像 (読み戻しを有効にしたときだけ)
swapchainStats   : Swapchain s -> VkIO s (Int, Int)          -- 作り直しの回数・生きている描画先の数 (試験用)
presentModeName  : Swapchain s -> VkIO s String              -- 今の提示の方式 ("FIFO"・"MAILBOX"、最小化中は "none"。試験用)
```

- どれも 2.4・2.6 と同じく、リージョン `s` の型で `withSurface` の外へ出せず (E1200)、構成子は非公開。`withGpu` は `withSurface` を使わずに今までどおり動く (計算・オフスクリーンの利用者は変わらない)。

### 4.3 スワップチェーン

- 形式: 面の形式の一覧から `B8G8R8A8_UNORM`、`R8G8B8A8_UNORM` の順に選ぶ (色空間 `SRGB_NONLINEAR`)。sRGB の形式は選ばない (P4-2b の描画先が `UNORM` で、値をそのまま写すため。sRGB は Phase 5)。どちらもなければ `Invalid`。
- 画像の数: `minImageCount + 1` (`maxImageCount` が 0 でなければそれ以下)。用途は `TRANSFER_DST` (面が持たなければ `Invalid`) と、読み戻しを有効にしたときだけ `TRANSFER_SRC`。
- 大きさ (`sideOf`・`chainSize`、BUG-0318): 面の源の大きさ (`SurfaceSource` の 3 つ目) の**幅か高さのどちらかが 0 以下なら、`currentExtent` によらず**、面全体を最小化として扱い、スワップチェーンを作らずに「最小化」の状態 (0 × 0) にする。X11 と MoltenVK は最小化でも `currentExtent` を変えないので、源の大きさを先に見る。片方の辺だけが 0 でも最小化である (幅 0・高さ 600 は、高さ 600 のスワップチェーンにならない)。
  最小化でなければ、各辺は `currentExtent` が決まっていればそれ、決まっていなければ (0xFFFFFFFF) 源の大きさを `minImageExtent`..`maxImageExtent` に収めたもの。`currentExtent` の辺が 0 なら (Windows の最小化・復帰の途中) その辺も 0 で、これも最小化である。
  最小化から戻るかは、`beginFrame` が源の大きさだけで決める (両方の辺が正なら作り直しを試みる)。
- **作り直しの回数** (`swapchainStats`・`Gui.windowStats` の 1 つ目): `recreate` が終わった回数で、最小化への作り直し (スワップチェーンを作らないもの) も数える。したがって、源の大きさが正なのに `currentExtent` が 0 × 0 の間 (Windows の復帰の途中など) は、`beginFrame` が毎回作り直しを試み、スワップチェーンができないまま回数が増える。短い間のことで、描画への影響は両方の枠を待つ `vkQueueWaitIdle` だけ。回数は診断用で、「スワップチェーンを作った回数」ではない。
- 提示の方式: `Vsync` は FIFO (どこでも使える)。`LowLatency` は MAILBOX があればそれ、なければ FIFO。
- **作り直し (レビューの要求 1)**: `markStale` か、取得・提示が `OUT_OF_DATE` を返したか、取得の後の記録・投入が失敗したとき (要求 2) に古い印を付け、**次の `beginFrame` の始め** に作り直す。
  作り直す前に両方の枠のフェンスを待つ (`vkQueueWaitIdle`)。作り直しはまれで、待つ費用は問題にならない。
  新しいスワップチェーンは古いものを `oldSwapchain` に渡して作り、作れたら古いものを壊す。
  作り直しが途中で失敗したとき: `oldSwapchain` に渡した古いものは作成が失敗しても退役するので、古い組を壊し、スワップチェーンのない (最小化と同じ) 状態にして、古い印を残したまま誤りを返す。次の `beginFrame` は古いものなしで作る。読み戻しの記憶域は `createChain` の前に確保するので、確保の失敗で新しい組が残ることはない。大きさが変わったときはウィンドウの描画先 (§4.4) も作り直し、古い描画先を退役させてから (§4.6)、**新しい描画先を `Frame` で渡す**。
  したがって、利用者が `beginFrame` の後に作る `Step` の描画先は、その `present` の間に退役しない (`present` は描画先に触れない)。
  `present` の始めに作り直す形は採らない: `Resized` の後のフレームで、`beginFrame` が渡した古い描画先を `present` が退役させ、そのフレームの `Step` がすべて `Invalid` になる。
  取得の後に失敗したときは、枠の取得のセマフォ (合図されたまま待たれていないかもしれない) にも作り直しの印を付け、次の `beginFrame` が待った後に作り直す。

### 4.4 フレームの枠と提示

- **枠は 2 つ** (同時に実行中のフレーム 2 つ)。枠ごとに、取得のセマフォ・フェンス・ウィンドウの描画先 (`RenderTarget s`、ウィンドウの大きさ) を持つ。提示のセマフォはスワップチェーンの画像ごとに持つ (提示が終わる前に同じセマフォを使い直すと検証レイヤーの誤りになるため)。
- `beginFrame` は、古い印があれば両方の枠を待って作り直し (§4.3)、次の枠のフェンスを待ち、その枠の描画先を `Frame` で返す。大きさが 0 なら作り直さずに `Nothing`。描画先は前の前のフレームの内容を持つので、**フレームの始めの内容は決まっていないものとし、`ClearTo` で消してから描く** (前のフレームに重ねて描く `Keep` は、同じフレームの中のパスどうしにだけ使う)。
- `present w f steps` の順序:
  1. `f` が今の枠のフレームでなければ (古いフレーム、別のウィンドウ) `Invalid "the frame is not the current frame of this swapchain"`。
  2. **取得の前に** (レビューの要求 2)、`steps` を 2.4.2 の `submit` と同じく解決し (退役の検査を含む、§4.6)、範囲と使用中を検査し、使用中の印を確保し、1 つ目のコマンドバッファに記録する。ここで誤りなら、何も取得せずに `Invalid` で返る (確保は巻き戻す)。
     取得の後に `steps` が `Invalid` になると、取得した画像が提示されず、合図された取得のセマフォを次のフレームで使い直すことになり、検証レイヤーの誤りになるためである。
  3. `vkAcquireNextImageKHR` (時間切れなし、枠の取得のセマフォ) で画像を得る。古い印がある・大きさが 0・`OUT_OF_DATE` なら、**描画先にも作り直しにも触れず**、1 つ目のコマンドバッファだけをセマフォなしで投入し、古い印を付けて `False` を返す (利用者の計算は行う。作り直しは次の `beginFrame`)。`SUBOPTIMAL` はそのまま使い、提示の後で古い印を付ける。
  4. 画像の番号が要る写し (描画先からスワップチェーンの画像へ、読み戻しを有効にしたときはさらにステージングへ) を **2 つ目のコマンドバッファ** に記録し、2 つのコマンドバッファを 1 回の投入 (1 つの `VkSubmitInfo`) に並べる。待つセマフォは取得のセマフォ (段は `TRANSFER`)、合図するのは画像の提示のセマフォ、フェンスは枠のもの。
     ここ (取得の後) の記録や投入が失敗したら、スワップチェーンと枠のセマフォに作り直しの印を付けて誤りを返す (§4.3)。
  5. `vkQueuePresentKHR`。`SUBOPTIMAL` は古い印を付けて `True`。`OUT_OF_DATE` は古い印を付けて `False` (提示されなかったが、提示のセマフォの待ちは仕様どおり行われる)。
- **写し**: 描画先は休む配置 `TRANSFER_SRC_OPTIMAL` (2.6.4) のまま元にする。スワップチェーンの画像は `UNDEFINED → TRANSFER_DST_OPTIMAL`、`vkCmdBlitImage` (同じ大きさ、`NEAREST`)、`TRANSFER_DST_OPTIMAL → PRESENT_SRC_KHR`。
  `vkCmdBlitImage` は形式を変換するので、`B8G8R8A8` の画像にも色の順が正しく入る。描画先の形式が `BLIT_SRC`、スワップチェーンの形式が `BLIT_DST` を `optimalTilingFeatures` に持たず、形式が同じなら `vkCmdCopyImage`、違えば `Invalid` (作るときに検査する)。
- 同期: 描画先への書き込み (パス) → 写しの読み取りは、2.6.4 の `Step` の後の全体の障壁 (`COLOR_ATTACHMENT_WRITE → TRANSFER_READ`) で順が付く。写しと配置の移行は画像の障壁で書く。
- **実行中の保護** (2.6.5): 描画先は `steps` のパスで書き手、写しで読み手になる。`present` は枠のフレームの描画先だけを使い、枠のフェンスを待つまで次にその描画先を渡さないので、2 つのフレームが同じ描画先を同時に使うことはない。利用者がほかの投入で描画先を使えば、2.6.5 の確保の規則で `Invalid`。

### 4.5 提示した画像の読み戻し (試験用)

- `withSurface` の 4 つ目の引数が `True` のとき、スワップチェーンの画像に `TRANSFER_SRC` を付け、§4.4 の 4 で写した画像を作業用のステージング (2.6.3) へ写す。`presentedPicture` はフェンスを待ってそれを読み、形式に合わせて色の順を直して `Picture` にする。
- これで「描画先 → スワップチェーンの画像」の写し (色の順の入れ替えを含む) を画素で確かめられる。面が `TRANSFER_SRC` を持たなければ `Invalid` (Mesa の WSI は持つ)。実機の裏方では使わない。

### 4.6 退役と破棄の順序

- 破棄は 2.4.4 の一覧の規則に従う。積む順は、インスタンス → 面 → デバイス → (コマンドプールなど) → スワップチェーン → 枠の物 → 描画先。一覧は後ろから実行されるので、壊す順は **描画先 → スワップチェーン → デバイス → 面 → インスタンス** になり、Vulkan の規則 (スワップチェーンはデバイスより先、面はインスタンスより先かつスワップチェーンより後) を満たす。どの経路 (正常・`throw`・誤り) でも、`settle` が `vkDeviceWaitIdle` の後に一覧を実行する。
- 作り直しで要らなくなった物 (古いスワップチェーン、古い大きさの描画先) は、待った後にすぐ壊す。一覧の中のその物の処理は、物ごとの「生きている」印を見て、壊し済みなら何もしない。一覧から取り除かないので、壊すのは 1 回だけで、残ることもない。
  実装 (P4-4a): 一緒に壊す物 (スワップチェーンとそのセマフォ、2 つの枠の描画先) を「組」にし、組ごとに専用の一覧と印を持つ。一覧の処理は `IO` なので `RefIn` を読めない。そのため印は C のメモリの 1 バイトにする (`mallocBytes`・`peekByte`・`pokeByte`)。印のメモリは `withSurface` の終わりに解放する。描画先の「生きている」印 (`resolveStep` が読む) は `RefIn s Bool` のままである。
- 退役した描画先を利用者がまだ持っていて使うと `Invalid "the render target was retired (the window was resized)"` にする。そのため `RenderTarget` の非公開の表現に印を足す (ふつうの描画先はいつも生きている)。
  **印は投入のときに見る** (レビューの要求 3): `pass`・`copyFromTarget` は純粋で `Step` を返すだけなので、そこでは読めない。`submit` (と `present`) が `Step` を解決する `resolveStep` で、使う描画先ごとに 1 回読む。`readPixels` は中で `execute` するので同じ検査を通る。
- 個別の破棄の一般の形 (2.6.11) は作らない。ここで壊すのはライブラリが作ったウィンドウの物だけである。
- OS のウィンドウ (SDL のウィンドウ) は `withSurface` の外で作り、`withSurface` が返った後に閉じる (§5.2)。したがって面はウィンドウより先に壊れる。

## 5. `Gui` の API (ADR-386)

### 5.1 事象

```
data Event {
  KeyDown Int Int Int Bool;        -- キーの記号・物理のキー (scancode)・修飾キー・繰り返し
  KeyUp Int Int Int;
  TextInput String;                -- 入力された文字 (UTF-8)。IME の変換中の表示は Phase 5
  MouseDown Int Float Float;       -- ボタン (1 左・2 中・3 右・4・5)・x・y
  MouseUp Int Float Float;
  MouseMove Float Float Float Float;  -- x・y・dx・dy
  MouseWheel Float Float;          -- 横・縦 (上と右が正)
  PadAdded Int; PadRemoved Int;    -- ゲームパッドの番号
  PadDown Int Int; PadUp Int Int;  -- 番号・ボタン
  PadAxis Int Int Float;           -- 番号・軸・値 (スティックは −1..1、トリガーは 0..1)
  Resized Int Int;                 -- 新しい描画の大きさ (画素)
  Minimized; Restored; FocusGained; FocusLost;
  CloseRequested;
}
```

- **1 つの型にする。** キー・マウス・ゲームパッド・ウィンドウの事象を 1 つの並びで、起きた順に受け取れる。
- 番号は SDL3 と同じにする: 記号は SDL の keycode (印字できるキーは Unicode の符号位置、ほかは `0x40000000 | scancode`)、物理のキーは USB HID の使用番号 (SDL の scancode)、修飾キーは SDL の `SDL_Keymod` のビット、ゲームパッドのボタンと軸は `SDL_GamepadButton`・`SDL_GamepadAxis` の番号。`Gui` が名前の付いた定数 (`keyEscape`・`keyA`・`padSouth`・`axisLeftX` など) を公開する。
  SDL の裏方は番号を写さずに渡せ、ヘッドレスの台本も同じ定数で書ける。ゲームは物理のキー (配列に依らない) を、文字の入力は `TextInput` を使う。
- 座標は **ウィンドウの画像の画素** (左上が 0, 0)。高 DPI では SDL の座標 (点) に画素の倍率 (`SDL_GetWindowSizeInPixels` の幅 / `SDL_GetWindowSize` の幅、§2.3) を掛ける。スプライトの座標 (2.6.7) と同じ単位なので、マウスの位置にそのまま描ける。
- ゲームパッドの軸の値は SDL の `Sint16` を 32767 で割り、−1..1 に収める。ゲームパッドは `PadAdded` のときに裏方が開き (`SDL_OpenGamepad`)、`PadRemoved` で閉じる。
- **`SDL_EVENT_QUIT` も `CloseRequested` にする** (P4-4e1)。Ctrl-C (SIGINT)・macOS の Cmd-Q・ログアウトは `SDL_EVENT_QUIT` だけを送るので、写さないと繰り返しが終わらない。最後のウィンドウを閉じると SDL3 は既定で `SDL_EVENT_WINDOW_CLOSE_REQUESTED` と `SDL_EVENT_QUIT` の両方を送るので、そのままでは `CloseRequested` が 2 つ続き、「保存しますか」と聞いて続けるプログラムが、断った直後に 2 つ目を受ける。
  そこで `Gui.Sdl` は `SDL_Init` の前にヒント `SDL_QUIT_ON_LAST_WINDOW_CLOSE` を `"0"` にする (`SDL_SetHint`、P4-4e2)。1 回の閉じる操作は 1 つの `CloseRequested` になる。Ctrl-C・Cmd-Q の `SDL_EVENT_QUIT` は今までどおり届き、`CloseRequested` になる。
- 大きさの変化は `SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED` (画素) だけを `Resized` にし、`SDL_EVENT_WINDOW_RESIZED` (点) は飛ばす (1 つの変化に 1 つの `Resized`)。ホイールは倍率を掛けない。向きが反転 (`SDL_MOUSEWHEEL_FLIPPED`) なら `0.0 - x` で符号を変える (0 は −0 にしない)。

### 5.2 ウィンドウ

```
data WindowOptions { MkWindowOptions String Int Int Bool Bool PresentMode; }  -- 題・幅・高さ (点)・大きさを変えられる・全画面・提示の方式
windowOptions : String -> Int -> Int -> WindowOptions
data Window(s : Region) { private … }
withWindow : Backend -> WindowOptions -> Options
          -> ((erased s : Region) -> Window s -> Gpu s -> VkIO s a) -> IO (Result GuiError a)
events     : Window s -> VkIO s (List Event)          -- 今たまっている事象をすべて (待たない)
beginFrame : Window s -> VkIO s (Maybe (Frame s))
present    : Window s -> Frame s -> List (Step s) -> VkIO s Bool
setTitle   : Window s -> String -> VkIO s ()
setFullscreen : Window s -> Bool -> VkIO s ()        -- 枠のない全画面 (画面の解像度を変えない)
drawSize   : Window s -> VkIO s (Int, Int)           -- 画素
pixelScale : Window s -> VkIO s Float                -- 画素 / 点
setTextInput : Window s -> Bool -> VkIO s ()         -- 文字の入力の事象 (TextInput) を受けるか。既定は受けない
windowStats  : Window s -> VkIO s (Int, Int)         -- 作り直しの回数・生きている描画先の数 (`Vulkan.swapchainStats`。試験と見本用)
windowPresentName : Window s -> VkIO s String        -- 今の提示の方式の名前 (`Vulkan.presentModeName`: "FIFO"・"MAILBOX"、最小化中は "none")
```

`WindowOptions` の提示の方式を返す `windowPresentMode` が既にあるので、今の方式の名前を返す関数は `windowPresentName` とした (BUG-0319)。どちらも `Window s` を使う他の関数と同じ型 `VkIO s` で、作ったスレッドの検査を受ける。回数の数え方は §4.3。

- **`setTextInput`** (レビューの要求 5): SDL3 は `SDL_StartTextInput` を呼ぶまで `SDL_EVENT_TEXT_INPUT` を送らない。`setTextInput w True` は `SDL_StartTextInput`、`False` は `SDL_StopTextInput` を主スレッドで呼ぶ (§6.1)。既定は受けない (ゲームの操作でキーが文字になり、IME が開くのを避ける)。
  ヘッドレスは印を覚えるだけで、印が立っていないときの台本の `TextInput` を届けない (実機と同じ振る舞いを試すため)。IME の変換中の表示と候補の位置は Phase 5 (§10)。

- `withWindow` の流れ: 裏方が OS のウィンドウを開く (`NativeWindow`) → その面の源で `withSurface` → 利用者の計算 → (リージョンの終わりに Vulkan の物がすべて壊れる) → OS のウィンドウを閉じる → 誤りを `GuiError` にして返す。
  OS のウィンドウは `withWindow` の中だけにあり、終わりに必ず 1 回だけ閉じる。利用者には渡さない。
  `NativeWindow` は線形な値にせず、裏方が作る関数の表 (面の源・事象・大きさ・倍率・題・全画面・文字の入力・待つ・時刻・注入する結果・閉じる) にする (P4-4b)。事象や大きさの関数は `Window s` から何度も呼ぶので、表を線形な値に入れると `Window s` (線形でない) に持たせられない。閉じるのは `withWindow` の 1 か所だけで、`withSurface` は誤りも `Result` で返すので、どの経路でも閉じる。
  利用者の手にある `Window s` は `Gpu s` と同じリージョンの値で、`withWindow` の外へ出せない (E1200)。
  利用者に線形な値を持たせない理由は 2.4.4 (ADR-372) と同じ: `VkIO` は線形でないモナドで、`throw` や失敗の経路が線形な値を消費できない。リージョンなら、どの経路でも 1 か所 (`withWindow` の終わり) で必ず閉じる。
- 大きさの変化 (`Resized`) と最小化 (`Minimized`) を `events` が返すとき、`Gui` はスワップチェーンに古い印を付ける (`markStale`)。利用者は何もしなくてよい。最小化も印を付けるのは、WSI が大きさを作り直しのときにだけ読むからである (印がないと、次の `beginFrame` が古い大きさのフレームを返す)。復帰は WSI が自分で気づく (§4.3)。
- `Window s` は作ったスレッドを覚え、ほかのスレッドから使うと `Invalid "the window belongs to another thread"` にする (§6.1)。
  今の CirkaLang では、この検査に利用者の計算は届かない: `Window s` を使う関数は `VkIO s` で、`VkIO s` を `IO` にする公開の関数がない (`spawn` は `IO` だけを受け取る) ので、ほかのスレッドで `Window s` を使う計算を書けない。検査は守りとして残し、試験は書かない (P4-4b。§8.1)。
  後の単位が `VkIO` から `IO` への公開の道を足すときは、同じ単位でほかのスレッドから使う試験 (ネイティブだけ、`skip-backend: interp`) も足す。

### 5.3 フレームの繰り返し

```
data Control { Continue; Quit; }
data Tick(s : Region) { MkTick (List Event) (Maybe (Frame s)) Int Int; }   -- 事象・フレーム (最小化なら Nothing)・番号・時刻 (µs)
loop : Window s -> st -> (Tick s -> st -> VkIO s (st, List (Step s), Control)) -> VkIO s st
```

- 1 回りは `events` → `beginFrame` → 利用者の関数 → `present`。`Quit` が返るまで回る。
- 最小化 (`Nothing`) のとき、`Tick` にフレームがないので、利用者はそのフレームの描画先を得られない。利用者が返す `steps` は提示なしの投入 (`execute`。空なら何もしない) として実行する (P4-4b)。前のフレームから持っている描画先は P4-4a のとおり最小化の間も生きていて使える (`vulkan_wsi_errors`)。大きさが変わって退役していれば `Invalid`。裏方は 1 フレームの時間まで事象を待ち (`SDL_WaitEventTimeout`)、空回りしない。ヘッドレスは仮想の時計を 1 フレーム進める。
- 時刻: SDL は `SDL_GetTicksNS`、ヘッドレスは §3.2 の仮想の時計。ゲームの更新は固定の刻みで行うことを推める (Phase 5)。
- 1 回りから次の回りへは末尾呼び出しで進む (`VkIO` の `>>=` を通る)。何時間も回るアプリの繰り返しでスタックが伸びないことを `gui_headless_long_loop` (1 MiB ではなく 4 MiB のスタックで 400000 回り、ネイティブだけ。x86-64 で末尾呼び出しでない呼び出しの枠は最小 16 バイトなので、1 回りに 1 つでも枠が残れば 6.4 MB になってあふれる) で確かめる (P4-4b)。
- 速さの調整は提示の方式で行う (`Vsync` は FIFO で表示に合わせて待つ)。それ以上の調整 (上限の fps) は Phase 5。

### 5.4 描画

- `frameTarget f` は P4-2b の `RenderTarget s` なので、2D (`spriteBatch`・`drawSprites`) も 3D (`meshPipeline`・`drawIndexed`) もそのまま描ける。描画は `pass (frameTarget f) (ClearTo c) [...]` を `present` の `steps` に入れる。
- 新しい描画の API は作らない。

### 5.5 音声

```
data AudioSpec { MkAudioSpec Int Int Int; }        -- 標本化の周波数・チャネル数・待ち行列の容量 (フレーム)
audioSpec : Int -> Int -> AudioSpec                 -- 容量は 100 ms 分
data AudioStats { MkAudioStats Int Int; }           -- 再生したフレーム・不足したフレーム
data Audio -> LType { private MkAudio : (many ops : AudioOps) -> Ptr () -> Audio; }
openAudio  : Backend -> AudioSpec -> IO1 (Result GuiError Audio)
pushAudio  : (lin a : Audio) -> List Float -> IO1 (Audio, Result GuiError Int)   -- 受け取ったフレームの数 (待たない)
queuedAudio: (lin a : Audio) -> IO1 (Audio, Int)
audioStats : (lin a : Audio) -> IO1 (Audio, AudioStats)
closeAudio : (lin a : Audio) -> IO ()
```

- **形式は `f32` のインタリーブ** (ステレオなら L R L R …)。周波数は 8000..192000、チャネルは 1 か 2。それ以外は `Invalid`。標本の値は −1..1 に切り詰め、NaN は 0 にする。
- **押し込みの待ち行列にする** (コールバックにしない、§6.3)。`pushAudio` は容量まで受け取り、受け取ったフレームの数を返す (残りは捨てずに利用者が次に押し込む)。待たない。長さがチャネル数の倍数でなければ `Invalid`。
  利用者は毎フレーム `queuedAudio` を見て、目標の遅れ (2〜3 フレーム分) まで足す。
- **不足 (underrun)**: 待ち行列が空になると、装置は無音を出し続ける。止まらず、誤りにもならない。`audioStats` の不足の数に数える (ヘッドレスは正確。SDL は不足を数えないので、下の規則で導く近似である)。
- **SDL の統計の規則** (P4-4e2): 再生したフレーム = 押し込んだフレーム − 待ち行列のフレーム (`SDL_GetAudioStreamQueued` のバイト ÷ (4 × チャネル))。経過のフレーム = 流れを開いてからの時間 (`SDL_GetTicksNS`) × 周波数。不足 = (経過 − 再生) のこれまでの最大 (`audioStats` を呼んだときに更新する。減らない)。
  **不足が 0 になることは期待しない**: 開いてから最初の押し込みまでの無音と、待ち行列が空になった後の最後の 1 回の待ちが不足に数えられるので、切れ目なく鳴った音でも不足は 0 にならない (`gui_audio_tone` はそうなる)。P4-4g の遠隔の確認で「不足 0」を合格の条件にしない。見るのは、不足が音の長さに比べて小さいことと、再生したフレームが押し込んだ数に達することである。
  **時計のずれ**: 経過は OS の時計 (`SDL_GetTicksNS`)、再生は装置の時計に従う。装置が遅い (たとえば 50 ppm) と、長く再生するほど、起きていない不足が積もる (50 ppm で 1 時間に約 0.18 秒)。不足は最大値で減らないので、長い再生の不足は上限の見積りとして読む。
  正確ではない: 装置は待ち行列から自分の領域 (1 回分の大きさ) へ先に取るので、再生したフレームは実際に鳴ったものより最大でその 1 回分多く、不足はその分少なく出る。開いてから最初の押し込みまでの無音も不足に数える (ヘッドレスと同じ)。
- `Audio` は線形な値で、`impl Release` で閉じる (捨てても漏れない。`Std.Net` のソケットと同じ)。欄の `AudioOps` は関数の表なので `many` にする (20-net-http.md §9.1 の `Conn` と同じ書き方)。
  SDL の裏方は `SDL_InitSubSystem(SDL_INIT_AUDIO)` を開くたびに、`SDL_QuitSubSystem` を閉じるたびに呼ぶ (SDL は数を数える)。ウィンドウと音声の寿命は独立である。
- `Std.Dense` の `F32` の配列 (19-dense-simd.md) が入ったら、それを押し込む関数を足す (Phase 5)。今は `List Float` を裏方が `f32` の領域 (`mallocBytes`、作るときに容量分を 1 つ) に書いてから渡す。
- 実装 (P4-4c) で決めた細部:
  - 構成子は `MkAudio : (many ops : AudioOps) -> (many buf : Ptr ()) -> (many spec : AudioSpec) -> Audio`。押し込みの検査にチャネル数と容量が要るので `AudioSpec` も持ち、組み直すために 3 つとも `many` にする。
  - 容量は 1 フレームから 10 秒分 (`rate * 10`) まで。それ以外は `Invalid` (領域の大きさを抑える)。`audioSpec` の容量は `rate / 10`。
  - `Gui` が切り詰めた標本を `f32` で領域に書き、裏方は領域とフレームの数を受け取って入るだけ取り、取った数を返す。1 回の押し込みは容量までで、残りは利用者が次に押し込む。
  - `AudioStats` の 2 つの数は、待ち行列から再生したフレームと、無音で埋めたフレーム (不足)。和が装置の進んだフレームの数になる。
  - **ウィンドウの中の音声**: `withWindow` の計算は `VkIO` で、`VkIO` は線形な値を運べない (§5.2 と同じ理由) ので、線形な `Audio` を `loop` の状態に置けない。
    そこで `withWindowAudio : Backend -> WindowOptions -> Options -> (lin a : Audio) -> ((erased s : Region) -> Window s -> Gpu s -> Sound s -> VkIO s r) -> IO1 (Audio, Result GuiError r)` が `Audio` をウィンドウのリージョンに `Sound s` として貸し、終わりに返す。
    `pushSound`・`queuedSound`・`soundStats` が `VkIO s` で `pushAudio`・`queuedAudio`・`audioStats` と同じことをする。`Sound s` は `Window s` と同じくリージョンの外へ出せない (E1200) ので、閉じた後の領域に書くことはない。

### 5.6 裏方の表

```
data Backend { MkBackend BackendOps; }    -- 関数の表 (非線形)。Gui.Headless.backend script / Gui.Sdl.backend
```

- 実装 (P4-4b): `BackendOps` の構成子は非公開で、今はウィンドウを開く関数 (`WindowOptions -> IO (Result GuiError NativeWindow)`) だけを持つ。裏方は `windowBackend` で作る。P4-4c が音声の関数を足すとき、利用者のコードは変わらない。
- 実装 (P4-4c): `BackendOps` に音声の流れを開く関数 (`AudioSpec -> IO (Result GuiError AudioOps)`) を足した。押し込む・数える (待ち行列のフレームと統計)・閉じるは、開いた流れの関数の表 `data AudioOps { MkAudioOps (Ptr () -> Int -> IO Int) (IO Int) (IO AudioStats) (IO ()); }` (構成子は公開) に置く。`NativeWindow` と同じ形である。
  `backendWith open openSound` がウィンドウと音声の両方を持つ裏方を作る。`windowBackend` は音声を持たない裏方 (`openAudio` が `AudioFailed`) のまま残す。仕様の検査 (周波数・チャネル・容量) は `Gui` の `openAudio` が裏方を呼ぶ前に行う。

- 表の関数: ウィンドウを開く (面の源を返す)・事象を集める・大きさ・題・全画面・事象を待つ・時刻・閉じる、音声を開く・押し込む・数える・閉じる。
- 利用者は裏方を値で選ぶ。描画とゲームの処理を `Backend` を受け取る関数に書けば、同じコードを試験 (ヘッドレス) と実機 (SDL) で動かせる。P4-4e の見本はそう書く。

## 6. スレッドと実行時 (ADR-387)

### 6.1 ウィンドウを持つスレッド

- ウィンドウは `withWindow` を呼んだスレッドのもので、そのスレッドだけが使う (§5.2 の検査)。ふつうは `main` のスレッドである。
- **macOS**: Cocoa はウィンドウと事象の処理をプロセスの最初のスレッドに限る。ところがランタイムは `main` を、大きなスタックのために作ったスレッドで動かし、最初のスレッドはそれを待つだけである (05-runtime.md §7)。
  そこで、ランタイムに **`cirka_main_thread_call(f, a0, a1, a2, a3) -> u64`** を足す (P4-4d、`crates/cirka-runtime`)。C の関数 `f` を 4 つの整数・ポインタの引数で、プロセスの最初のスレッドで呼び、終わるまで待って結果を返す。
  - macOS では、最初のスレッドは `main` のスレッドを `join` する代わりに、頼みの待ち行列 (mutex と条件変数) を待つ繰り返しになる。最初のスレッドはプロセスが終わるまで受け持ち、繰り返しから戻らない。終了は今までどおり `main` のスレッドの終了の処理 (`_exit`) で、その間の呼び出しも最初のスレッドで動く。
  - Linux と Windows では、呼んだスレッドでそのまま呼ぶ (ウィンドウに主スレッドの制約がない)。Linux の起動と生成コードは変わらない (IR のゲートで確かめる)。
  - 名前は何をするかで付け、フロントエンドを知らない (原則 6)。`f` は整数・ポインタの引数だけを取る C の関数に限る (浮動小数の引数と構造体は渡せない)。結果の上位のビットは決まっていないので、呼ぶ側が C の型の幅に切る (`bool` は下位 8 ビット)。`unsafe` はランタイムの中の 1 か所で、`// SAFETY:` に条件を書く。
  - **決して止まらない** (レビューの要求 6): 次の 2 つの場合は頼みを積まずに、呼んだスレッドでその場で呼ぶ。積むと永久に待つからである。
    - 最初のスレッドが頼みの繰り返しに入っていない: ランタイムがプログラムを起動していない (ライブラリの出力で `main` が利用者のもの、05-runtime.md §7.1)、単体テストのハーネス、まだ繰り返しに入る前 (最初のスレッドは `main` のスレッドを作る前に受け持ちを始めるので、`main` からの呼び出しにはない)、単体テストが繰り返しを止めた後 (実行時の最初のスレッドは止めない)。
    - 呼んだのが最初のスレッド自身 (`main` がそこで動く場合、繰り返しの中から呼ばれた場合)。
    繰り返しに入っているかは、最初のスレッドが繰り返しの前後で立てて落とす原子的な印で決め、印を見て積むまでを頼みの錠の中で行う (落とす側も同じ錠を取る)。
  - **頼みは混ざらない**: 頼みは呼んだスレッドのスタックの上の枠 (関数・引数・結果・終わりの印) へのポインタで積み、最初のスレッドは 1 つずつ実行して、その枠に結果と終わりの印を書き、条件変数で全員を起こす。各スレッドは自分の枠の印だけを見て待つので、複数のスレッドが同時に呼んでも頼みと結果が入れ替わらない。
  - `Gui.Sdl` は、主スレッドでなければならない SDL の呼び出しを、`"&SDL_…"` のアドレスとこの関数で呼ぶ (レビューの要求 4 で足したものを含む):
    `SDL_Init`・`SDL_Quit`・`SDL_InitSubSystem`・`SDL_QuitSubSystem` (ビデオも音声も)・ウィンドウの作成と破棄と設定 (題・全画面)・`SDL_GetWindowSize`・`SDL_GetWindowSizeInPixels`・`SDL_GetWindowFlags` (最小化の印。結果は `Uint64` で、64 ビットのまま使う)・`SDL_PollEvent`・`SDL_WaitEventTimeout`・`SDL_StartTextInput`・`SDL_StopTextInput`・`SDL_OpenGamepad`・`SDL_CloseGamepad`・`SDL_Vulkan_GetInstanceExtensions`・`SDL_Vulkan_CreateSurface`・`SDL_GetError`。
    どれも引数が 4 つ以下の整数・ポインタで、結果は整数・ポインタ・`bool` である。浮動小数の結果の関数は呼ばない (§2.3)。
  - **最初のスレッドが持つ文字列は、同じ頼みの中で写す** (BUG-0322)。誤りの文言 (`SDL_GetError`) と、文字入力の事象の文 (`SDL_TextInputEvent.text`) は、最初のスレッドの領域にある。最初のスレッドはほかのスレッドの頼みも実行するので、往復の後に呼んだスレッドで読むと、間に入った頼みが領域を解放していて、解放済みの場所を読みうる (不変の原則 3 に反する)。SDL 3.2.30 のソースで確かめた事実:
    - 誤りの文はスレッドごとの領域 (`SDL_GetErrBuf`) にあり、`SDL_GetError` はそれを指す。`SDL_SetErrorV` は文が領域より長いと領域を取り直す (`src/SDL_error.c`)。
    - 事象の文は、`SDL_PollEvent` が取り出したスレッドの一時領域へ移る。その一時領域は、そのスレッドで次に事象を汲み上げる呼び出し (`SDL_PumpEvents`、`SDL_PollEvent`・`SDL_WaitEvent*` の一巡の始め、`SDL_FlushEvents`、macOS の `Cocoa_SyncWindow` など) が解放する (`src/events/SDL_events.c`)。公開の API に一時領域を引き取る関数はない。
    - `SDL_Vulkan_GetInstanceExtensions` は、どの裏方 (Cocoa・X11・Win32・Wayland) でも関数の中の静的な配列と文字列の定数を返し、プログラムの終わりまで解放しない。**拡張の名前は往復の後に読んでよい**。

    そこでランタイムに、`cirka_main_thread_call` と同じ規則 (受け持っていれば最初のスレッド、そうでなければその場。決して止まらない。頼みは混ざらない。null の `f` はプログラムを終える) で呼び、同じ頼みの中で同じスレッドの上で文字列を呼び手の領域へ写す 2 つの関数を足す。名前は何をするかで付け、SDL の名前を入れない (原則 6)。
    - `cirka_main_thread_call_cstr(f, dst, cap) -> u64`: 引数のない `f` を呼び、返った文字列を `dst` へ写す。書いたバイト数 (NUL を除く) を返す。
    - `cirka_main_thread_call_copy(f, a0, a1, a2, a3, tag, want, slot, dst, cap) -> u64`: `f(a0, a1, a2, a3)` を呼んだあと、`*tag == want` なら `*slot` の文字列を `dst` へ写し、そうでなければ空の文字列を書く。`f` の結果を返す (上位のビットは決まっていない)。種類によって文字列の欄が有効な記録 (事象) のためのもので、呼ぶ側は呼ぶ前に `*tag` を `want` と違う値にしておく (何も書かない呼び出しで何も写さないため)。`tag` は 4 バイトで 4 に、`slot` は 8 バイトで 8 にそろえ、`dst` は `f` が書く記録・`*tag`・`*slot` と重ならない。
    - 写し方 (両方): `dst` は必ず NUL で終える。null の文字列は空にする。`cap - 1` バイトより長い文字列は `cap - 1` で切り、整った UTF-8 の文字の途中にかかるときは、その文字の始めまで戻す (そこが UTF-8 として正しくなければ、そのまま `cap - 1` で切る)。読むのは文字列の先頭の最大 `cap` バイトだけで、全体の長さは数えない。`cap == 0` か null の `dst` なら何も書かずに 0 を返す。
    - `Gui.Sdl` の使い方: `mainError` は `cirka_main_thread_call_cstr` で 1024 バイトの緩衝域へ写し、呼んだスレッドで写しを読む (長い文言は 1023 バイトで、文字の境目で切る)。`SDL_PollEvent` と `SDL_WaitEventTimeout` は `cirka_main_thread_call_copy` で呼ぶ。呼ぶ前に事象の種類の語を 0 にし、`tag` は事象の領域、`want` は `SDL_EVENT_TEXT_INPUT`、`slot` は事象の中の文のポインタの場所、`dst` はウィンドウの領域の後ろの文の領域 (65536 バイト) である。文は利用者の入力なので、黙って切らないように大きく取る (ウィンドウに 1 つで、読むのは文の長さだけ)。65535 バイトより長い文は、そこで文字の境目で切る。`readEvent` は文をこの領域から読み、事象の中のポインタはたどらない。呼んだスレッドで直接呼ぶ `threadError` (音声の流れ) は変わらない。
    - 残る限界: 失敗した呼び出しと文言の取り出しは別の頼みなので、間に最初のスレッドでほかの失敗が入ると、ほかの失敗の文言になりうる (誤りの値そのものは失敗した呼び出しの結果で決まり、変わらない)。写すのは取り出した時点の文言なので、メモリ安全の問題ではない。`Gui` の SDL の呼び出しはウィンドウのスレッドと音声の利用者に限られ、文言は診断のためだけに使う。
    - 試験: ランタイムの単体テスト (debug・release) で、受け持つスレッドの上で文字列を返す関数と、それを解放して別の長さの文を取り直す関数を、2 つのスレッドから交互に頼み、写した文がいつも 2 つの文のどちらかに完全に一致することを確かめる (`cirka_main_thread_call_copy` の形も)。文字列はシステムの割り当て (`malloc`・`free`) で取るので、往復の後に読む古い形なら ThreadSanitizer が報告する。写し方の規則 (null・空・上限ちょうど・切る場合・2 バイトと 4 バイトの文字・正しくない UTF-8・`cap == 0`・合わない種類) と、受け持つスレッドがないときのその場の実行も試す。
    - 待ち行列と写す 2 つの関数の単体テスト (`main_thread::`) は、`runtime` のジョブで ThreadSanitizer でも動かす (`scripts/ci.sh runtime-tsan`、10-testing.md)。Linux の試験のスレッドが最初のスレッドを演じる。
  - 音声の流れの関数 (`SDL_OpenAudioDeviceStream`・`SDL_PutAudioStreamData`・`SDL_GetAudioStreamQueued`・`SDL_ResumeAudioStreamDevice`・`SDL_DestroyAudioStream`) はスレッド安全なので往復しない。Vulkan の取得と提示も MoltenVK でどのスレッドからでもよいので、往復しない。
  - **実装** (P4-4d): `crates/cirka-runtime/src/main_thread.rs`。待ち行列 `Queue` (錠は `sync::Mutex`、条件変数は頼みが積まれたとき用と終わったとき用の 2 つ) と、すべての OS でこれを通す `cirka_main_thread_call` を置く。どの OS でもコンパイルし、単体テストは Linux で試験用のスレッドを最初のスレッドに見立てて試す。`cfg(target_os = "macos")` は `start.rs` の 3 行だけ: 最初のスレッドは `main` のスレッドを作る前に `FIRST.begin()` で受け持ちを始め (`main` の最初の呼び出しがその場で走らないように)、作った後に `FIRST.serve()` で繰り返しに入り、プロセスが終わるまで戻らない。`main` のスレッドは今までどおり `exit_sequence` の `_exit` でプロセスを終える。`Queue::stop` は単体テストだけが使う (止めると、終了の処理の間の呼び出しが最初でないスレッドでその場で走ってしまうため、実行時には使わない)。
    - 「呼んだのが最初のスレッド自身」は、ランタイムのスレッドの区画 (TLS) のアドレスで見分ける。
    - 印を立てて落とすのは受け持つスレッドで、錠の中。印が落ちているのを錠の外で見たときは、錠を取らずにその場で呼ぶ (始まる前と同じ扱い)。立っているのを見たときは、錠の中で見直してから積む。
    - 繰り返しは頼みを 1 つ取り出し、錠を外して実行し (頼みの関数がまた `cirka_main_thread_call` を呼んでもその場で走る)、錠を取り直して結果と終わりの印を書く。止める頼み (単体テストだけ) の後も、行列が空になるまで実行してから印を落とす。
    - `f` は C から null も渡りうるので `Option` で受け、null はプログラムを終える (`io::fatal`)。
  - レビューの条件: Linux の IR のゲートが通ること。macOS で、既存のプログラムの終了コードと、最初のスレッドがすべてのシグナルを塞いだまま待つ扱い (05-runtime.md §11.3) が変わらないこと (頼みの繰り返しはシグナルを塞いだまま条件変数で待つ)。
- 却下した案: macOS で `main` を最初のスレッドで動かす (すべての macOS のプログラムのスタックの大きさがリンク時の固定になり (RLIMIT_STACK のハードの上限 64 MiB 弱)、シグナルのマスクの設計 (05-runtime.md §11.3) も変わる)。C のシムで主スレッドへ渡す (ライブラリの C をコンパイルする仕組みがドライバにない)。

### 6.2 事象が CirkaLang に届く道

- **引く形 (pull) だけにする。** `events` がフレームごとに裏方の事象をすべて取り出して `List Event` にする。OS や SDL から CirkaLang を呼ぶコールバック (`SDL_AddEventWatch` など) は使わない。
  コールバックは別のスレッドから実行時に入りうる (Windows のウィンドウの大きさを変える間の入れ子の呼び出し) うえ、インタプリタと AArch64 のコード生成が扱えない。
- 大きさを変える操作の間 (Windows はドラッグの間、事象の取り出しが戻らない) は描画が止まる。SDL3 の既定のまま受け入れ、Phase 5 で必要なら考える。

### 6.3 音声のスレッド

- SDL の音声のスレッドは、SDL の `SDL_AudioStream` の中の待ち行列からだけ読む。押し込み (`SDL_PutAudioStreamData`) は `main` のスレッドで SDL の錠の中で写す。
  したがって **音声のスレッドは CirkaLang の実行時に入らず、割り当ても参照数の操作もしない**。実時間のスレッドで割り当てや錠の長い待ちを避けるのは SDL の責任になり、SDL はそのように作られている。
- コールバックの形 (`SDL_AudioStreamCallback` で CirkaLang の関数を呼ぶ) は採らない: 実時間のスレッドが実行時に入り (共有マークのない値・割り当て)、AArch64 とインタプリタでは使えない。
- ヘッドレスはスレッドを持たない (§3.4 の仮想の装置)。

### 6.4 フレームの繰り返しと `Std.Net` の待ち

- `Std.Net` の待ちはスレッドごとのイベントループ (`runLoop`) の上の継続である (20-net-http.md §1)。`withWindow` の計算は同期の `VkIO` なので、イベントループのターンの間に挟めない。
- **ネットワークは別のスレッドのイベントループで動かし、ウィンドウのスレッドとは `Std.Thread` の `Chan` でやりとりする。** ウィンドウのスレッドはフレームごとに `tryRecv` で受け (待たない)、送るときは `send` (待たない) で渡す。ネットワークの側はイベントループのコールバックの中で `Chan` を見る (`after` の短い間隔で `tryRecv`、またはネットワークの側への送りは `Remote` の `post`)。
  ゲームでよく使う形で、今のランタイムのまま Linux と macOS で動く。Windows は FEAT-1043 の後。
- 却下した案: 1 つのスレッドでイベントループのターンをフレームの間に回す (ランタイムに「待たずに 1 ターンだけ回す」入口が要り、同じループの入れ子の `run` の禁止とも合わない。Phase 5 で要るなら §10)。

## 7. 誤り (ADR-387)

```
data GuiError { NoWindowSystem IOError String; DeviceLost String; SurfaceLost String; Vk VkError; AudioFailed String; Invalid String; }
```

- 音声の誤りの構成子は `Audio` ではなく `AudioFailed` にする: 型と構成子の名前は同じ名前空間にあり、P4-4c の型 `Audio` と重なる (E1103。P4-4b)。

| 場面 | 結果 |
|---|---|
| ウィンドウの仕組みがない (表示がない・SDL のビデオが初期化できない・ヘッドレスの `noDisplay`) | `withWindow` が `Err (NoWindowSystem (MkIOError 19) msg)` (`ENODEV`、msg は `SDL_GetError`)。何も作らずに返る |
| 音声の装置がない | `openAudio` が `Err (AudioFailed msg)` |
| デバイスを失った (`VK_ERROR_DEVICE_LOST`: 取得・投入・提示・待ち) | `Err (DeviceLost 関数の名前)`。ウィンドウは失った状態になり、以後の `beginFrame`・`present` は Vulkan を呼ばずに同じ誤り。`withWindow` の終わりの破棄は行う (`vkDeviceWaitIdle` の結果は見ない。失った後の破棄は Vulkan の規則で有効) |
| 面を失った (`VK_ERROR_SURFACE_LOST_KHR`) | `Err (SurfaceLost …)`。同じく以後は誤り。直すには `withWindow` をやり直す |
| 最小化 (大きさ 0 のスワップチェーン) | 誤りではない。`beginFrame` が `Nothing`、`present` は描画先を写さずに `False`。大きさが戻ると作り直す |
| フレームの実行中の大きさの変化 | 誤りではない。古い印を付けるだけで、作り直しは次の `beginFrame` の始めに両方の枠を待ってから行い、新しい描画先を渡す (§4.3)。実行中の画像と描画先、渡し済みの描画先は壊さない。`present` が途中で `OUT_OF_DATE` を受けたら、`steps` だけを投入して `False` |
| 古いフレームの `present`・退役した描画先・別のスレッド | `Invalid …` (最小化中は `Tick` にフレームがなく、描画先を渡さない。§5.3) |
| 利用者の `Step` の誤り | 2.4・2.6 のとおり `Vk (Invalid …)` / `Vk (Failed …)` |

- `VkError` は変えない (構成子を足さない)。`Gui` が `Failed _ (-4)` を `DeviceLost`、`Failed _ (-1000000000)` を `SurfaceLost` に写す。
- 実装 (P4-4b): `Window s` の関数は `VkIO s` なので、途中の誤りは `VkError` で流れ、`withWindow` の終わりに `fromVkError` (公開) が `GuiError` に写す。喪失は `Failed 関数の名前 code` のまま流れて `DeviceLost`・`SurfaceLost` になり、ウィンドウの関数が出す `Invalid` (別のスレッド・古いフレーム・退役した描画先の文言) は `Invalid` に、ほかの `VkError` は `Vk` になる。
- どの誤りの経路でも、作った物はすべて壊れる (§4.6 の一覧と、`withWindow` の OS のウィンドウの消費)。`CIRKA_LEAK_CHECK=1` で漏れ 0。言語の例外 (`panic`・`exit`) はプロセスを終えるので後始末は走らない (2.4.4 と同じ)。

## 8. 試験

### 8.1 Linux の CI (`tests/cirkalang/run/v010/`、リークの検査あり)

どれも `-- requires: vulkan` (音声だけのものを除く)。描画の試験はインタプリタとネイティブの両方の段階で期待出力と比べ、検証レイヤーの誤り 0 をネイティブの段階で確かめる (2.6.10)。合否は画素の検査で決める (§2.6.10 の規則。縁から離れた画素、スプライトは画像全体を差 0)。

| 試験 | 単位 | 内容 |
|---|---|---|
| `vulkan_wsi_headless` | P4-4a | `withSurface` + `headlessSurface`。64×48 でスプライトを描いて提示し、`presentedPicture` が描画先の `readPixels` と一致する (`comparePictures` の差 0、違う画素 0。`B8G8R8A8` の色の順)。大きさを 37×23・1×1 に変えて作り直す、0×0 で `Nothing` が続き復帰する、100 フレームで作り直しの回数と生きている描画先の数が増えない、2 つのフレームを待たずに続けて出す |
| `vulkan_headless_probe` | P4-4a | 最初の試験。インスタンスの拡張に `VK_EXT_headless_surface` があることと、`vkCreateHeadlessSurfaceEXT` で面を作れることを印字する |
| `vulkan_wsi_resize` | P4-4a | レビューの要求 1・2: `markStale` (大きさの変化) の後のフレームでふつうに描き、`present` が `True` で画素が一致する。`Invalid` な `Step` の `present` (取得しない) の後で、正しい `present` が通り、検証レイヤーの誤りが 0 のまま |
| `vulkan_wsi_errors` | P4-4a | 古いフレームの `present`、退役した描画先への `pass`、最小化中に描画先を使う、提示の方式の代わり (`LowLatency` → FIFO)。最後に正しい提示が今までどおり動く |
| `gui_headless_frames` | P4-4b | `Gui.loop` で 2D (スプライト) と 3D (メッシュ) をウィンドウに描き、フレームの番号と仮想の時刻、代表の画素を印字 |
| `gui_headless_input` | P4-4b | 台本のキー (記号・物理・修飾・繰り返し)・文字・マウス (ボタン・移動・ホイール)・ゲームパッド (追加・ボタン・軸・取り外し)・大きさの変化・最小化と復帰・閉じる要求を、届いた順に印字。マウスの位置にスプライトを描き、その画素を確かめる |
| `gui_headless_errors` | P4-4b | `noDisplay` の `NoWindowSystem`、`FaultAt` によるデバイスと面の喪失 (以後も誤り、漏れ 0)、実行中の大きさの変化。別のスレッドから使う試験は書けない (§5.2) |
| `gui_headless_order` | BUG-0335 | 台本の順がフレームの順と違う台本: 後のフレームの事象が先に書かれ、フレーム 0 以下の事象が離れて 4 つあり、期限の来ない故障が間にある。`TextInput` のあるフレームの間で `setTextInput` を切り替える。フレームごとに届いた事象を印字する (各フレームで台本の順、0 以下はフレーム 0)。期待出力は手書き |
| `gui_headless_stats` | P4-4e3 | `windowStats`・`windowPresentName`: 最初のフレーム (作り直し 0・描画先 2・FIFO)、大きさの変化 (1)、最小化 (2、フレームなし・方式は `none`)、最小化のまま (2)、復帰 (3、描画先は 2 のまま)。期待出力は手書き |
| `vulkan_side_of` | P4-4e3 | `sideOf`・`chainSize` (BUG-0318): `currentExtent` が決まった面でも、源の幅か高さが 0 以下なら 0 × 0 (片方だけが 0 でも)。決まっていない面は源の大きさを限界に収める。`currentExtent` が 0 × 0 の面は 0 × 0。ヘッドレスの面は `currentExtent` を決めないので、判断だけを試す |
| `gui_headless_long_loop` | P4-4b | `skip-backend: interp`、`CIRKA_STACK_SIZE=4M`。最小化のまま `loop` を 400000 回り回し、回りの数・フレームの数 (0)・最後の時刻を印字する (スタックが回りごとに伸びない) |
| `gui_headless_audio` | P4-4c | Vulkan なし。正確な値の矩形波を押し込み、フレームごとの取り出し・受け皿の値・不足の数・容量での受け取りの数・切り詰め (2.0 → 1.0、NaN → 0)・長さの誤り。`Audio` を捨てても漏れない |
| `gui_window_audio` | P4-4c | ウィンドウの繰り返しと音声を一緒に。フレームごとに目標まで押し込み、仮想の装置の消費とフレームの数が合う |
| `gui_net_together` | P4-4c | `skip-backend: interp`。ウィンドウの繰り返し (`main` のスレッド) と、別のスレッドのイベントループのループバックの TCP の往復を `Chan` でつなぐ。決まったフレームで送り、応答の内容と、送ったフレーム以後に届いたことを印字する (届くフレームはスレッドの進み方で変わるので番号は印字しない)。応答を待つ間はフレームごとに `yield` し、30 秒で諦めて `no reply within the limit` と印字する |
| `gui_sdl_decode` | P4-4e | `Gui.Sdl.Decode` に SDL3 の配置どおりに作った 128 バイトを与え、各事象の種類が `Event` になる (高 DPI の倍率、軸の正規化、知らない種類は飛ばす) |

- **SDL3 のプログラムのコンパイル** (P4-4e): `tests/cirkalang.rs` に `gui_sdl_programs_compile` を足す。見本のプログラム (§8.2) を Core・MIR・LLVM IR (-O0 と -O2) まで作り、`opt -passes=verify` を通す。リンクしない (CI に SDL3 はない)。これで `Gui.Sdl` と見本の型と FFI の宣言が CI で毎回確かめられる。
- 番号の定数 (`Gui` のキー・ボタン・軸) の表は、§8.2 の `layout_check.c` が SDL3 のヘッダの列挙の値と `_Static_assert` で比べる。
  `layout_check.c` の確かめはすべて `CHECK(<C の式>, <10 進の数>, "<モジュール>.<名前>");` の 1 行の形で書く (`CHECK` は `_Static_assert` のマクロ)。
  `tests/cirkalang.rs` の `gui_sdl_layout_check_matches_the_library` (SDL3 も C のコンパイラも要らない) が、各 `CHECK` の数がそのモジュールの `fn <名前>() -> Int { <数> }` と等しいこと、
  `Gui.Sdl.Decode` と `Gui.Sdl.Sys` のすべての定数と `Gui` のキー・物理のキー・修飾キー・マウスのボタン・ゲームパッドのボタンと軸の定数に `CHECK` があることを確かめる。片側にしかない名前はどちらの向きでも失敗にする (P4-4e1)。

### 8.2 Windows と macOS のクロスビルド (`ci-cross`)

見本のプログラム (`tests/cirkalang/gui/`。`run` の外に置き、Linux では実行しない):

| プログラム | 内容 |
|---|---|
| `gui_triangle` | ウィンドウを開き、三角形 (P4-2b の `meshPipeline`) を N フレーム (引数、既定 120) 描いて閉じる。フレームの数・スワップチェーンの作り直しの回数 (`windowStats`。BUG-0319)・検証レイヤーの有無を印字し、最後のフレームの描画先を `gui_triangle.png` に書く (書けなければ終了コード 1)。2 つ目の引数 `--no-validation` で検証レイヤーを切る (入っていないホストのため) |
| `gui_input_echo` | 届いた事象を 1 行ずつ印字する (キー・マウス・ゲームパッドの手の確認) |
| `gui_audio_tone` | 440 Hz の正弦波を 1 秒押し込み、`audioStats` を印字する。待ちは最大 5 秒 (装置が進まなければ「諦めた」と印字して終わる)。装置が開かない・諦めた・押し込みが失敗したときは終了コード 1。不足は 0 にならない (§5.5)。「不足 0」を合格の条件にしない |

- シェーダは GLSL から `glslc` で作った SPIR-V を `spirvWords` の語の並びとして CirkaLang のモジュールに置き、Linux の CI の試験で `glslc` の出力と一致することを確かめる (`vulkan_shader_copies_match_the_library` と同じ形)。クロスの側に C の補助も `glslc` も要らない。
  実装 (P4-4e2): シェーダはライブラリの `mesh.vert`・`mesh.frag` の写し (`tests/cirkalang/gui/shaders/`)。語は見本の中の `-- BEGIN SPIR-V shaders/<file>` と `-- END SPIR-V shaders/<file>` の間に `fn <名前>() -> List (List Int)` (1 行に 6 語) で置く。試験 `gui_sdl_sample_shaders_match_glslc` が写しとライブラリの一致と、語と `glslc --target-env=vulkan1.0 -O` の出力の一致を確かめ、`CIRKA_BLESS=1` なら違う並びを書く。`glslc` が動かなければ語は確かめない。
  見本はどれも `Backend` を受け取る関数に書き、`main` が `Gui.Sdl.backend` を渡す (`gui_audio_tone` は待ち方も受け取る。ヘッドレスなら `advanceAudio`)。
- **Windows** (`ci-cross: windows-tests` の既存の流れを広げる。`.github/workflows/ci.yml` は変えない): `docker/Dockerfile.windows` の `tests` のステージが、
  - SDL3 の MSVC 用の開発パッケージ (`SDL3-devel-<版>-VC.zip`) を取得して SHA-256 を確かめ、
  - Vulkan のローダの取り込みライブラリ `vulkan.lib` (`vulkan-1.dll` を名指す) を、`Vulkan.Sys` の関数の一覧から作った `.def` で `llvm-dlltool` により作り (xwin の SDK に Vulkan はない。`link "vulkan"` の名前のまま使える)、
  - 3 つの見本を `tests-win/gui/<name>.exe` にリンクし、`SDL3.dll` を隣に置き、
  - `layout_check.c` を `clang --target=x86_64-pc-windows-msvc` で SDL3 のヘッダに対してコンパイルする (`_Static_assert` が配置と番号を確かめる)。
  `scripts/check-cross-artifacts.py --tests` が、各 `.exe` が `SDL3.dll` を import し (`gui_triangle`・`gui_input_echo` は `vulkan-1.dll` も)、`VCRUNTIME140.dll` を import しないことを確かめる。
  実装 (P4-4f) で決めた細部:
  - **版と SHA-256**: SDL3 3.2.30 (`https://github.com/libsdl-org/SDL/releases/download/release-3.2.30/`)。VC のパッケージは 15,471,684 バイト、SHA-256 `3a93c2182ddaf64692a8907928e6a54467f0f7c1caddf3019cfa69fbf1dfe3f2`。
    値は主のセッションが 2026-12-27 に最初にダウンロードしたもので、別の経路では確かめていない (`docker/Dockerfile.windows` の `ARG` に、そう書いて固定する)。大きさと SHA-256 は取得の直後に比べ、合わなければビルドが止まる。
  - **`.def` の作り方**: `scripts/gen-vulkan-def.sh` が `lib/cirkalang/vulkan/Vulkan/Sys.cirka` の `extern "C" link "vulkan"` のブロックの各 `fn` の記号 (名前、または `= "記号"`) を並べる。
    コールバックの補助 (`= "dynamic"`・`= "wrapper"`) は含めない。並びは整列して重複を除き、ブロックも関数もなければ失敗する。`tests/cross_build.rs` が偽のソースと本物のソースで確かめる。
    `.def` はローダが輸出しない拡張の関数の名前も含む (取り込みライブラリは名前を並べるだけで、プログラムが呼ぶ関数だけが取り込まれる。ただし、輸出されない関数を呼ぶ呼び出しが 1 つでもあると、Windows ではそのプログラムが起動しない: PE の import は読み込み時に結ばれる)。
  - **リンク**: `cirka build --target=x86_64-pc-windows-msvc` に `-L<SDL3 の lib/x64>` と `-L<vulkan.lib のディレクトリ>` を渡す (`link "SDL3"`・`link "vulkan"` が `SDL3.lib`・`vulkan.lib` になる)。
    見本は `manifest.tsv` に載せない (ウィンドウを開くため、`win-run-tests.ps1` は動かさない)。
  - **`layout_check.c`**: `-fsyntax-only` で、xwin の `crt/include` と `sdk/include/{ucrt,um,shared}` を `-isystem` に渡す。外れればビルドが失敗する。
  - **検査**: 3 つの見本がそろい、どれも `SDL3.dll` を import し (`gui_triangle`・`gui_input_echo` は `vulkan-1.dll` も。`gui_audio_tone` は音声を開くだけで Vulkan の関数を呼ばず、`/opt:ref` が使わない import を落とすので要らない。import するかは検査の行に出すだけで、条件にしない)、C ランタイムの DLL を import しないこと、隣の `SDL3.dll` が x86-64 の PE であること。
  - **`vulkan-1.dll` の import の規則** (`--tests` が各見本の import の名前を PE の import の検索表 (descriptor の `OriginalFirstThunk`。0 なら `FirstThunk`) から読む): 名前は次のどれかでなければならない。
    拡張の接尾辞のない本体の関数 (名前が小文字か数字で終わる)、または `VK_KHR_surface` の 5 つ (`vkDestroySurfaceKHR`・`vkGetPhysicalDeviceSurfaceSupportKHR`・`vkGetPhysicalDeviceSurfaceCapabilitiesKHR`・`vkGetPhysicalDeviceSurfaceFormatsKHR`・`vkGetPhysicalDeviceSurfacePresentModesKHR`) と
    `VK_KHR_swapchain` の 5 つ (`vkCreateSwapchainKHR`・`vkDestroySwapchainKHR`・`vkGetSwapchainImagesKHR`・`vkAcquireNextImageKHR`・`vkQueuePresentKHR`)。
    それ以外の名前と、序数での import は、見本と名前を書いて失敗にする (Windows のローダは輸出しないので、そのプログラムは起動しない)。見本ごとの行に `vulkan-1.dll` から import した関数の数を出す。
    今 `Vulkan.cirka` が直接呼ぶ関数は 94 (Vulkan 1.0 の 84 と、上の 2 つの拡張の 10)。`vkCreateHeadlessSurfaceEXT` は `vkGetInstanceProcAddr` を通す。
    1.1 以降の本体の関数を直接呼ぶときは、必要なローダーの版が上がる (`vkGetPhysicalDeviceProperties2`・`vkWaitSemaphores` など。古いローダーは輸出しない)。今の本体の呼び出し 84 はどれも Vulkan 1.0 である。
- **macOS** (`ci-cross: macos-runtime` の既存の流れを広げる): `docker/Dockerfile.macos` が
  - ランタイム (P4-4d の `cirka_main_thread_call` を含む) を今までどおり 2 つのターゲットで作り、
  - SDL3 の公式の dmg (`SDL3-3.2.30.dmg`。37,513,597 バイト、SHA-256 `ec6441cf284a917f7034484e2d41230aae9299f5303cfb3a3affaa83b5fe2fcc`。レビューの値で、主のセッションのダウンロードも一致した) を取得して確かめ、Ubuntu 24.04 の `7zip` (23.01 以上。p7zip ではない) で展開する。
    ベースのイメージ (Debian) には 7zip 23 以上がないので、展開だけを Ubuntu 24.04 の段 (`sdl3`) で行う。ソースからのビルドはしない (Docker の macOS の段は zig だけで、Cocoa のヘッダを持たない)。
  - **成果物の形** (レビューの要求 7): dmg の中は `SDL3.xcframework` の `macos-arm64_x86_64/SDL3.framework` (x86_64 と arm64 の両方を持つ) で、`libSDL3.dylib` ではない。フレームワークを `sdl3/SDL3.framework` に置き、`link "SDL3"` (`-lSDL3`) が見つけられるように `sdl3/libSDL3.dylib` を足す。
    ビルドは `sdl3/` を `-L` と rpath (`-Wl,-rpath,<sdl3 の絶対パス>`) に渡す。
    - **install name** (`LC_ID_DYLIB`。x86_64 と arm64 の両方) は `@rpath/SDL3.framework/Versions/A/SDL3` (P4-4f で確かめた)。フレームワーク自身の `LC_RPATH` は `@executable_path/../Frameworks` と `@loader_path/Frameworks`、arm64 のスライスは macOS 11.0 以上を要る。
      rpath に `sdl3/` を入れたプログラムは、実行時に `sdl3/SDL3.framework/Versions/A/SDL3` を読む。`libSDL3.dylib` はリンクのためだけにある (記録される名前はいつも上の install name)。
    - **配置は実ファイルだけ** (シンボリックリンクを 1 つも持たない): `sdl3/SDL3.framework/Versions/A/{SDL3,Headers/,Resources/}` と、`SDL3` の複製の `sdl3/libSDL3.dylib`。
      GitHub の成果物はシンボリックリンクを残さない (複製になるか消える) ので、リンクで作ると「`libSDL3.dylib` がない」「`Versions/Current` がない」成果物になる。tar に包む案は取らなかった (展開の 1 手が増え、検査も面倒になる)。
      フレームワークの `SDL3`・`Headers`・`Resources`・`Versions/Current` のリンクは複製しない (dyld は install name のパスを読むだけで、リンクを要らない)。
    - 検査 (`check-cross-artifacts.py sdl3 DIR`。Docker のビルドが展開の直後に、`macos --runtime` が成果物に動かす): `SDL3` が x86_64 と arm64 (署名あり) の Mach-O の動的ライブラリで、両方の install name が上のとおりであること、
      `libSDL3.dylib` が `SDL3` と 1 バイトも違わないこと、`Headers/SDL.h` があること、リンクがないこと。違う SDL3 に変えるとビルドが失敗する。
  - **MoltenVK** (P4-4f2): Vulkan SDK のない Mac (`VULKAN_SDK` も `libvulkan` も `libMoltenVK` もなく、Mac には何も入れない) でも見本が動くよう、MoltenVK も SDL3 と同じに成果物へ入れる。
    - **取得と固定**: MoltenVK の公式のリリースの tar `MoltenVK-macos.tar` (v1.4.2、`https://github.com/KhronosGroup/MoltenVK/releases/download/v1.4.2/`。59,563,008 バイト、SHA-256 `f95765a6229cb7b915990a2890ce12ebe36a730b021545d3d52ae69ce4c4024e`) を取得して確かめる。
      この値は 2 つの経路 (主のセッションのダウンロードと、GitHub の API がリリースの資産に付ける `digest`) で一致した。`ARG MOLTENVK_VERSION`・`MOLTENVK_TAR_BYTES`・`MOLTENVK_TAR_SHA256` に固定し、合わなければビルドを止める (SDL3 と同じ)。
      取得は `BUILD_RUNTIME=1` のときだけ、Ubuntu 24.04 の段 `moltenvk` (`sdl3` の隣) で行う。ソースからのビルドはしない。
    - **取り出すもの**: tar の中の実パス `MoltenVK/MoltenVK/dynamic/dylib/macOS/libMoltenVK.dylib` (10,925,552 バイト。x86_64 と arm64 のスライスを持つ fat の動的ライブラリ、install name `@rpath/libMoltenVK.dylib`、macOS 12.0 以上) と `MoltenVK/LICENSE` (Apache-2.0) だけ。
      **Vulkan を使う (MoltenVK を読み込む) プログラムの下限は macOS 12.0** で、GPU を使わないプログラムの下限 11.0 より高い (23 §5.4、BUG-0350)。`check-cross-artifacts.py` が MoltenVK の `minos` を 12.0 と、SDL3 のを 11.0 と比べる。
      tar にはリンク `MoltenVK/MoltenVK/dylib -> dynamic/dylib` もあるが、たどらない。`MoltenVK_icd.json` は要らない (ローダがないので読む者がいない)。
    - **成果物の形**: `moltenvk/libMoltenVK.dylib` と `moltenvk/LICENSE` の実ファイルだけ (リンクも他のファイルもない)。
      検査 (`check-cross-artifacts.py moltenvk DIR`。Docker のビルドが取り出した直後に、`macos --runtime` が成果物に動かす): 両方のスライスが動的ライブラリで install name が上のとおりであること、`LICENSE` が `Apache License` を含むこと、リンクと他のファイルがないこと。違うライブラリに変えるとビルドが失敗する。
      両方のスライスが、`Vulkan.cirka` の呼ぶ Vulkan の関数 (`Vulkan/Sys.cirka` の `link "vulkan"` のブロックのうち使われる 94 個) を輸出しているかをシンボル表から確かめる案は、成果物の検査が `lib/` を読むことになるので入れなかった (レビューが一度手で数え、すべて輸出されていた)。
    - **ローダなしの直接リンク**: MoltenVK は Vulkan の API を自分で輸出するので、見本は `-lvulkan` で直接リンクできる。`Vulkan.cirka` は `VK_KHR_portability_enumeration` を、インスタンスが列挙したときだけ有効にし、SDL3 が面の拡張としてこれを返しても必須にしない (§4.1) ので、ローダがなくてもよい。
    - **ライセンス**: 第三者のバイナリは成果物の中だけにあり、リポジトリには置かない。SDL3 は zlib、MoltenVK は Apache-2.0。
  - `layout_check.c` を 2 つのターゲットでコンパイルする (フレームワークの `Headers/`。`-fsyntax-only`。ベースのイメージの macOS SDK を `-isysroot` に、`Headers/` を `SDL3` の名前で見せたディレクトリを `-I` に渡し、clang はイメージのもの (なければ apt))。
  見本のプログラムは、Mac の上で Apple の clang でビルドする (§3.2.5 と同じ方針)。そのための `scripts/mac-gui-smoke.sh` を足した (作業ディレクトリの中だけ、`sdl3/` と Vulkan のライブラリを `-L` と rpath で渡す。ネットワークを使わない)。
    使い方: `sh scripts/mac-gui-smoke.sh WORK ARTIFACT [NAME…]`。3 つとも作り、`gui_triangle` (120 フレーム。`CIRKA_GUI_FRAMES` で変える。SDK に検証レイヤーがなければ `--no-validation`) と `gui_audio_tone` を時間の上限の下で動かす。`gui_input_echo` は名前を渡したときだけ動かす。
    合格は終了コード (と `gui_triangle.png`) だけで、「不足 0」は条件にしない (§5.5)。Vulkan は 2 通りで、**`VULKAN_SDK` があれば今までどおり** (SDK のローダと MoltenVK を使う。Vulkan SDK のある Mac は今も使える)。
    **`VULKAN_SDK` が空で `ARTIFACT/moltenvk/libMoltenVK.dylib` があれば**、次の手順で MoltenVK を直接リンクする:
    1. `WORK/vulkan/lib/` を作る (`WORK/vulkan` は毎回作り直す。`results/`・`runs/`・`bin/` と同じで、古いライブラリを残さない)。
    2. そこへライブラリを 2 つ、実ファイルの複製として置く。`libMoltenVK.dylib` (dyld が install name `@rpath/libMoltenVK.dylib` を rpath から探す名前) と `libvulkan.dylib` (`-lvulkan` がリンクできるように)。
    3. `VULKAN_SDK` を `WORK/vulkan` にする (見本は `-L` と rpath にその `lib/` を受ける)。
    4. `SDL_VULKAN_LIBRARY` を `WORK/vulkan/lib/libMoltenVK.dylib` の絶対パスにする。SDL がプログラムのリンクしたのと同じファイルを開くので、インスタンスと面が 1 つの像から来る。
    5. 検証レイヤーがないので `--no-validation` を使う。
    結果が Mac の環境に左右されないよう、引き継いだ `VK_ICD_FILENAMES`・`VK_DRIVER_FILES`・`VK_LAYER_PATH` と、名前が `VK_` か `MVK_` で始まるほかの変数をすべて外し、外した名前 (値は出さない) を表示する。
    どちらもなければ、2 通りの方法を挙げたメッセージを出して止まる。使った方法は `mac-gui-smoke: Vulkan: …` の行と `WORK/results/vulkan.txt` に書く (SDK なら `the SDK at $VULKAN_SDK`、成果物なら `MoltenVK 1.4.2 from the artifact`)。結果は `WORK/results/` に書き、最後の 1 行は `mac-gui-smoke: built B of 3; N run: P passed, F failed`。
- `scripts/build-cross.sh` は既存の `--tests`・`--runtime` に含めて作る (新しいフラグは作らない)。
- **C の `long` (FEAT-1049、ADR-388)**: 最初の Windows のクロスビルド (P4-4f) は、コンパイラの拒否 (BUG-0200、08-ffi.md §7.5) で止まった。
  Vulkan の束縛が `uint64_t`・`int64_t` (`VkDeviceSize`・ハンドル・待ち時間) を、`Gui.Sdl.Sys` が SDL の `Uint64` とランタイムの
  `uint64_t` の入口 (`cirka_main_thread_call`・`_cstr`・`_copy`) を `CULong`・`CLong` で書き、`Vulkan` と `Vulkan.Image` がファイルを
  本物の C の `long` を使う `fseek`・`ftell` で測っていたためである。64 ビットの型 `CLLong`・`CULLong` を足して束縛をそれで書き直し、
  ファイルは `fread` で終わりまで読むようにした。見本が使うライブラリには、Windows で拒まれる宣言は残っていない。
- 15-gpu-and-remote.md §3.2 の「遠隔ホストに要るもの」を書き換える (GLFW → SDL3、遠隔ホストには入れず作業ディレクトリに置く)。

### 8.3 遠隔の任意の確認 (主のセッションが行う)

- `.env` の `CIRKA_REMOTE_WIN_HOST`・`CIRKA_REMOTE_WIN_WORKDIR`・`CIRKA_REMOTE_MAC_HOST`・`CIRKA_REMOTE_MAC_WORKDIR` があるときだけ、主のセッションが `scripts/remote.sh` で行う。この単位のエージェントは遠隔のホストに触れず、`.env` を読まない。
- Windows: `tests-win/` を送り、`gui_triangle.exe` を対話のセッションで起動する (15-gpu-and-remote.md §3.4 の `schtasks`)。ログ (フレームの数・検証レイヤーの出力) と PNG を `_remote/` に書き、`fetch` で `docs/artifacts/remote/win/` に回収する。
- macOS: ログイン中のセッションで `scripts/mac-gui-smoke.sh` (ビルドと実行)。Mac の空きは小さいので、送るのは `sdl3/`・`moltenvk/`・ランタイム (`rt/<triple>/`)・`cirka` だけにし、通ったら作ったものを消す。Mac に Vulkan SDK は要らない (`moltenvk/` を使う)。
- 結論 (ウィンドウが開いた・三角形・N フレーム・検証レイヤーの誤り 0) を FEAT-0290 に記録する。CI・リリースの条件には含めない。

## 9. 作業の分け方

どの単位も 100 ターン程度に収め、CI で試せるものにする。ビルドを伴う単位は 1 本ずつ進める。

| 単位 | 内容 | 変えるもの | 試験 | 依存 |
|---|---|---|---|---|
| P4-4a | Vulkan の WSI (§4): 拡張と移植性、`withSurface`・`headlessSurface`、スワップチェーンと作り直し、2 つの枠と提示 (写し)、退役の印、提示した画像の読み戻し | `lib/cirkalang/vulkan/Vulkan.cirka` (この単位が名指しで変える)、試験 | `vulkan_headless_probe` (最初のコミット)・`vulkan_wsi_headless`・`vulkan_wsi_resize`・`vulkan_wsi_errors`、既存の vulkan の試験 (P4-2a・P4-2b の期待出力) が変わらない | P4-2b |
| P4-4b | `Gui` の核 (事象・定数・`GuiError`・`Backend`・`withWindow`・`loop`)、`Gui.Headless` のウィンドウ・台本・仮想の時計・故障の注入。ライブラリの根 | `lib/cirkalang/gui/`、`crates/cirka/src/lib.rs` の `lib_roots` の 1 行 (名指し) | `gui_headless_frames`・`gui_headless_input`・`gui_headless_errors` | P4-4a |
| P4-4c | 音声 (`Audio`・`AudioSpec`・押し込み・統計)、ヘッドレスの受け皿、ウィンドウと音声、ウィンドウとネットワーク | `lib/cirkalang/gui/` | `gui_headless_audio`・`gui_window_audio`・`gui_net_together` | P4-4b |
| P4-4d | ランタイムの `cirka_main_thread_call` (macOS は最初のスレッドの頼みの繰り返し、Linux と Windows はそのまま呼ぶ) **[macOS だけの部分は CI ではクロスビルドだけ]** | `crates/cirka-runtime` (名指し) | ランタイムの単体テスト (Linux: 呼んだスレッドで呼ぶ・結果の幅)、macOS のランタイムのクロスビルド、IR のゲート (Linux の起動が変わらない) | なし (P4-4e の前) |
| P4-4e | SDL3 の裏方 (`Gui.Sdl`・`Gui.Sdl.Sys`・`Gui.Sdl.Decode`)、`layout_check.c`、見本の 3 つのプログラムと SPIR-V の語の並び | `lib/cirkalang/gui/`、`tests/cirkalang/gui/`、`tests/cirkalang.rs` | `gui_sdl_decode`、`gui_sdl_programs_compile`、シェーダの一致 | P4-4c・P4-4d |
| P4-4f | クロスビルド: Windows (SDL3 の取得・`vulkan.lib`・見本のリンク・配置の検査) **[Windows だけ]**、macOS (`sdl3/`・配置の検査・`mac-gui-smoke.sh`) **[macOS だけ]**、成果物の検査、15-gpu-and-remote.md §3.2 の書き換え | `docker/Dockerfile.{windows,macos}`、`scripts/build-cross.sh`、`scripts/check-cross-artifacts.py`、`scripts/mac-gui-smoke.sh` | `ci-cross: windows-tests,macos-runtime` が通り、成果物の検査が通る | P4-4e |
| P4-4g | 遠隔の任意の確認 (§8.3)。主のセッションが行い、結論を FEAT-0290 に書く **[Windows・macOS の実機]** | なし (記録だけ) | — | P4-4f |

- P4-4d は P4-4a〜c と別のファイルなので、ビルドの列が空いていれば先に進めてよい。
- P4-4 は FEAT-0290 の項目のうち「GLFW のバインディング」(SDL3 にする)・「スワップチェーンと描画パイプライン」・「オフスクリーン描画と参照画像の比較」を引き取る。「ウィンドウ起動確認」と「結果の回収」は FEAT-0290 に残し、P4-4g で主のセッションが P4-4 の見本で行う。

## 10. Phase 5 に残すこと

- 文字の入力の細部: IME の変換中の文字列と候補の位置 (`SDL_SetTextInputArea`、変換中の事象)、クリップボード、カーソルの形。文字の入力そのものの開始と停止は P4-4 の `setTextInput` (§5.2)。
- 複数のウィンドウ、ウィンドウの位置、画面の一覧と表示のモードの変更 (今は枠のない全画面だけ)。
- スワップチェーンへ直接描く経路 (写しを省く。形式ごとのレンダーパスが要る)、sRGB と HDR の形式、上限の fps と遅れの調整。
- 資源の個別の解放の一般の形 (2.6.11)。今はウィンドウの物だけを退役させる。
- 音声: `Std.Dense` の `F32` の押し込み、混合 (ミキサー)・周波数の変換・入力 (録音)。
- ゲームパッドの振動・センサー・タッチ、対応表の更新。
- Windows でウィンドウとネットワークを一緒に使う (FEAT-1043)。割り当て器の領域 (FEAT-1044) は性能の項目。
- 1 つのスレッドでイベントループのターンとフレームを回す入口 (`Std.Async` の「待たずに 1 ターン」)。
- Linux の机上の SDL3 の確認 (Ubuntu 24.04 にパッケージがない)。ウィンドウと音声の能力 (`Cap`) を要るようにするか。
