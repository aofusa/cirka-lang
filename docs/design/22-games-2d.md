# 22. 2D のゲーム (Phase 5A、`lib/cirkalang/game/`)

FEAT-0337 の設計。Phase 5A で、2D の GUI ゲーム 7 種を作り、macOS で動かし、Windows ではビルドと論理までを確かめる。
土台は Phase 4 の GUI・入力・音声の層 ([21-gui-input-audio.md](21-gui-input-audio.md)) と、オフスクリーンの描画 ([15-gpu-and-remote.md](15-gpu-and-remote.md) §2.6)。規則と状態のコアは Phase 3 のもの ([18-apps.md](18-apps.md) §1) を変えずに使う。
決めたこと: ADR-390 (層の分けと置き場)、ADR-391 (素材)、ADR-392 (`Game.Step`)、ADR-393 (試験と Windows の完了の条件)、ADR-394 (引数の数と整数の副画素)、ADR-395 (単位の分け方と BUG-0334 の測り方)。

## 1. 目的と範囲

- 作るもの: 共通の層 `Game.*` (新しいライブラリ `lib/cirkalang/game/`) と、7 つのゲームの GUI 版。
- ゲームの名前は、この文書もコードも素材もコミットの文も、ジャンルの言葉だけで呼ぶ (18-apps.md §1.1)。既存の作品の題名・登場するもの・絵・曲・面の構成・見た目を使わない。題名は各チケットで独自に決め、重ならないことをそのとき確かめる。
- 5A の外 (後の Phase に回す):
  - 日本語の文字 (ライセンスを確かめたフォントが要る)。
  - 画像ファイルの復号 (PNG など)。
  - 外の素材 (§7.1 の条件を満たす場合を除く)。
  - ネットワーク対戦、IME とクリップボード。
  - Windows の窓の確認 (§10)。
  - 3D。

| # | ゲーム | 規則と状態のコア | チケット |
|---|---|---|---|
| 1 | ソリティア (クロンダイク) | あり: `apps/games-core/solitaire` (FEAT-0324) | FEAT-0338 |
| 2 | チェス | あり: `apps/games-core/chess` (FEAT-0322) | FEAT-0339 |
| 3 | 固定画面のシューティング | 新規: `apps/games-core/shooter` | FEAT-0340 |
| 4 | ローグライク | あり: `apps/games-core/dungeon` (FEAT-0325) | FEAT-0341 |
| 5 | 弾幕シューティング (縦の画面) | 新規: `apps/games-core/bullet-hell` | FEAT-0342 |
| 6 | 横スクロールのアクション (足場を跳ぶもの) | 新規: `apps/games-core/platformer` | FEAT-0343 |
| 7 | 麻雀 | あり: `apps/games-core/mahjong` (FEAT-0323) | FEAT-0344 |

順番は上の表のとおりで、最初のゲームはソリティアにする (§11)。

## 2. 置き場

| パス | 内容 |
|---|---|
| `lib/cirkalang/game/` | 共通の層。名前空間は `Game.*`。`lib/cirkalang/gui/` と同じ並び。標準ライブラリの根に足す (`crates/cirka/src/lib.rs` の `lib_roots`、21 §1 と同じ) |
| `apps/games-core/<game>/gui/` | 既存のコア 4 本の GUI 版 (`cirka.toml` と `src/`)。`cui/` と同じく `{ path = ".." }` でコアに依存し、コアは変えない |
| `apps/games-core/<genre>/` | 新しいコア 3 本 (`shooter`・`bullet-hell`・`platformer`)。純粋なコア |
| `apps/games-core/<genre>/gui/` | 新しいコアの GUI 版 |
| `apps/games-core/<genre>/replay/` | 新しいコアの再生の app。画面なし・Vulkan なし (§8.2) |

- ディレクトリの名前もジャンルの言葉にする。
- `lib/cirkalang/game/` は新しいので、5A の単位が IR の比較の門を通すときは、これを使わない既存のプログラムの IR が変わらないことを必ず確かめる (§8.7)。

## 3. 層の分け (ADR-390)

```
ゲームの論理   init / update / view             純粋 (Game.Def に束ねる。音の合図は update が返す)
共通の部品     Game.Input Step Scene Art Font Synth Random Stats Test   純粋
殻             Game.Run                          入出力 (Gui.loop の上)
main           ゲームごと・後端ごと               入出力 (小さい)
```

- ゲームの論理は `update` と `view` に閉じ込める。入出力を持つのは `Game.Run` と、各ゲームの後端ごとの小さな `main` だけにする。論理の試験はすべて画面なしで書ける。
- Linux の CI の Ubuntu 24.04 には SDL3 がない (21 §2.2)。そのためゲームは、後端に依存しない部分 (定義・見え方・素材) と、後端ごとの `main` に分ける。
  - `Gui.Headless` の `main` (試験用。台本の入力・仮想の時計・音の `Sink`・表示した絵の読み戻し、21 §3)。
  - `Gui.Sdl` の `main` (macOS と Windows の実機)。
- 後端は `Game.Run` に引数で渡す (`Gui.Backend`)。ゲームのコードは後端の名前を知らない。

## 4. `Game.*` の部品

関数は短い型で示す。**新規**は、5A で作る名前で、いまのリポジトリにない。名前と型の細部は U1a で決め、ここは構成と責任を決める。既存のものは `lib/cirkalang/gui/Gui.cirka` と `lib/cirkalang/vulkan/Vulkan.cirka` にあるものだけを使う。

### 4.1 使う既存の API

| 目的 | 既存の API |
|---|---|
| 窓 | `Gui.withWindow`・`Gui.windowOptions title w h` (大きさを変えられるか・全画面・`PresentMode` の設定を持つ) |
| 回す | `Gui.loop w x step`。`step : Tick s -> t -> VkIO s (t, List (Step s), Control)`。`Tick` は事象 (`tickEvents`)・`Maybe Frame` (`tickFrame`)・回数・マイクロ秒の時刻を持つ |
| 事象とキー | `Gui.Event`、`keyLeft`・`keySpace` などのキー番号、`buttonLeft`、`padSouth` などのパッドのボタン、`axisLeftX` などの軸 |
| 音 | `openAudio`・`pushAudio`・`queuedAudio`・`audioStats`・`withWindowAudio` (f32 を交互に並べた押し込み) |
| 絵と描画 | `Vulkan.texture`・`spriteUV`・`spriteBatch`・`setSprites`・`drawSprites`・`Blend = AlphaBlend`・`readPixels`・`Vulkan.Image.comparePictures a b tol`・`Picture` |
| 試験の後端 | `Gui.Headless` (台本 `Cue`、`backend`・`sinkBackend`・`newSink`・`sinkSamples`) |

### 4.2 部品の表

| モジュール | 中身 | 純粋か |
|---|---|---|
| `Game.Def` (新規) | ゲームの定義の記録: `init : シード -> 状態`、`update : 入力 -> 状態 -> (状態, 合図の列)` (1 刻み。その刻みで鳴らす音の合図も返す、§4.3)、`view : 状態 -> Scene`、刻みの決め方 `pacing` (`PerFrame` か `Fixed 設定`、§4.4) | 純粋 |
| `Game.Input` (新規) | 割り当て (動作 → キー・パッドのボタン・軸) と、事象の列から 1 刻みの入力の記録を作る関数。押した瞬間・押している間・離した瞬間を持つ。マウスの位置は論理の解像度に直したものを持つ | 純粋 |
| `Game.Step` (新規) | 固定の刻みの計算 (§5) | 純粋 |
| `Game.Scene` (新規) | 場面と、拡大・中央寄せ・場面からスプライトの列への変換 (§6) | 純粋 |
| `Game.Art` (新規) | パレットと文字の行から `Picture` を作る。棚の詰め方で 1 枚の絵の集まり (アトラス) に詰める (1 画素の余白) | 純粋 |
| `Game.Font` (新規) | 自作の 8×8 の ASCII の字形 (§7.2)。文字列から描くものの列を作る | 純粋 |
| `Game.Synth` (新規) | 波・包絡線・声・混ぜ合わせ・曲の並び。標本の列を作るところまで | 純粋 |
| `Game.Random` (新規) | シードのある小さな生成器。`Int` のあふれの規則に合わせ、あふれない形にする | 純粋 |
| `Game.Stats` (新規) | フレームの時間を固定の大きさの配列に記録し、中央値・p99・最大・予算を超えた数・捨てた刻みの数・切った時間の合計を出す。時刻は外から受け取る | 純粋 |
| `Game.Run` (新規) | 殻。`Gui.loop` の上で、入力 → 刻みの数 (§4.4) → その回数の `update` → `view` → スプライト → `setSprites`・`drawSprites`、合図 → 音 → `pushAudio`、統計 | 入出力 |
| `Game.Test` (新規) | 試験の道具: 台本の入力で n 刻み動かす。状態と場面の要約 (ハッシュ)。CPU の参照の描画 (場面 + 絵の集まり → `Picture`)。場面の描くものの並びを取り出す関数 | 純粋 |

- `Game.Run` は音を `Gui.pushAudio` の押し込みに渡す。1 フレームに作る標本の数は、`Gui.queuedAudio` が返す待ち行列の量から決める (足りなければ足す、多ければ作らない)。
- `Game.Def` の `update` の引数と結果は小さな記録にし、§9.1 の 8 個以下の規則を守る。

### 4.3 音の合図の決まり (`Game.Run`)

- 合図は `update` が刻みごとに返す。状態から合図を作る関数は持たない。状態だけでは、どの刻みで何が起きたかが分からず、1 フレームに刻みが複数進むと、最後の状態の合図しか鳴らないからである。
- `Game.Run` は、1 フレームに実行した刻みの合図を刻みの順に集め、そのフレームで 1 回だけ音の層 (`Game.Synth`) に渡す。各合図は、フレームの中の何番目の刻みかを持つ。
- 刻みを 1 つも実行しないフレームは、合図を渡さない。前のフレームの合図を二度鳴らすことはない。捨てた刻み (§5) は実行しないので、その合図もない。
- 試験 (FEAT-0340): 1 フレームに 3 刻み進み、2 番目と 3 番目がそれぞれ合図を出すと、2 つとも順に 1 回ずつ渡る。合図の後の、刻みのないフレームでは何も渡らない。§5.4 の 3 通りの動かし方で、合図の列 (刻みの通し番号つき) が同じになる。

### 4.4 刻みの決め方 (`pacing`)

- `PerFrame`: `Game.Run` は、フレームが出るたびに (`Tick` に `Frame` があるとき。最小化の間は出ない) `update` をちょうど 1 回呼び、そのフレームの事象から作った入力を渡す。時間には依らない。
  - U1a の `Game.Run` は `PerFrame` だけを持ち、ソリティアはこれを使う (チェス・ローグライク・麻雀も同じ)。
  - これらのゲームの `update` は、時刻にも刻みの数にも依らない。U1a のソリティアは、時間で動く表示 (札が滑る動きなど) を持たない。
- `Fixed 設定`: §5 の `Game.Step` で、フレームごとの刻みの数を決める。U3 (FEAT-0340) で足す。
- U3 で `Fixed` を足しても、`PerFrame` の経路は変えない。ソリティアの画面なしのケースの期待の出力 (場面の要約・画素の比較の結果) が U3 の前後で同じであることを、FEAT-0340 の受け入れ条件にする。
- **フレームのない回の事象は捨てない** (ADR-396)。`Tick` に `Frame` がない回 (最小化の間や、スワップチェーンを作り直している間) の事象は、届いた順に、次に `Frame` のある回まで持ち越す。その回の入力は、持ち越した事象の後にその回の事象を続けた列から作る。持ち越さないと、フレームのない回に届いた離す事象が失われ、ドラッグが終わらない。
  - フレームのない回は、`update` も `view` も呼ばない。
  - 持ち越した事象の位置は、それを読むフレームの拡大と帯 (§6) で論理の座標に直す。
  - 持ち越しの列では、続いた `MouseMove` を 1 つ (後の位置、動きの和) にまとめる (`Game.Input.carry`)。入力が読むのはポインタの最後の位置だけなので、フレームの入力は変わらない。ほかの事象 (ボタン・焦点・窓の事象) はそのまま残す。これらは利用者の操作 1 回に 1 つで、最小化の間にはほとんど来ないので、列は長くならない。

### 4.5 U1a の API (ADR-396)

U1a の第 1 部で作る `Game.Scene`・`Game.Input`・`Game.Def`・`Game.Run` の型と関数を、1 行に 1 つずつ書く。`Game.Art`・`Game.Font`・`Game.Stats`・`Game.Test` は型だけを決め、第 2 部で作る。型の `[implicit …]` は省く。`Rgba`・`Picture` は `Vulkan.Image`、`Sprite`・`Shader`・`Options` は `Vulkan`、`Event`・`Backend`・`WindowOptions`・`GuiError` は `Gui` のもの。

**`Game.Scene`** (純粋)

- `data Resolution` (構築子は非公開): 論理の解像度。
- `resolution : Int -> Int -> Resolution`: 幅と高さ。1 未満は 1 にする。
- `resolutionWidth : Resolution -> Int`・`resolutionHeight : Resolution -> Int`
- `data Viewport` (非公開): 窓の中の絵の置き場。倍率・左上の窓の画素・解像度・窓の大きさを持つ。
- `viewport : Resolution -> Int -> Int -> Viewport`: 窓 `ww × wh` で `w·k ≤ ww` かつ `h·k ≤ wh` となる最大の整数 `k` (1 以上)。左上は `(floor((ww − w·k) / 2), floor((wh − h·k) / 2))` で、余る奇数の 1 画素は右か下の帯に入る。窓が解像度より小さいときは `k = 1` で中央に置き、はみ出た分は切れる (左上が負になる)。
- `viewScale : Viewport -> Int`・`viewLeft : Viewport -> Int`・`viewTop : Viewport -> Int`
- `toLogical : Viewport -> Float -> Float -> Maybe (Int, Int)`: 窓の画素の位置 (`Gui` の事象の位置) を論理の画素にする。位置を切り捨てて整数にし、左上を引き、`k` で割る (切り捨て)。窓の外 (0 未満か、幅・高さ以上。NaN も) と帯の上は `Nothing`。
- `data Flip { NoFlip; FlipX; FlipY; FlipXY; }`: 反転なし・左右・上下・両方。
- `data Draw { MkDraw Int Int Int Flip Rgba Int; }`: 絵の番号・x・y (左上の論理の画素)・反転・色 (絵の色に掛ける。白は変えない)・層。
- `draw : Int -> Int -> Int -> Draw`: 番号と位置。反転なし・白・層 0。
- `flipped : Flip -> Draw -> Draw`・`tinted : Rgba -> Draw -> Draw`・`onLayer : Int -> Draw -> Draw`・`drawLayer : Draw -> Int`
- `data Scene { MkScene (List Draw); }`: 1 フレームに描くもの。フレームは黒で消し (帯も黒)、背景はほかと同じ描くもので描く。
- `sceneDraws : Scene -> List Draw`
- `ordered : Scene -> List Draw`: 層の小さい順の安定な整列。同じ層は列の順で、後のものが上になる。
- `data Rect { MkRect Int Int Int Int; }`: 絵の集まりの絵の中の矩形 (左・上・幅・高さ、画素)。
- `data Atlas` (非公開): 1 枚の絵と、絵の番号 (0 から) ごとの矩形。
- `atlas : Picture -> List Rect -> Result String Atlas`: 矩形はどれも 1×1 以上で、絵の中にあること。そうでない最初の矩形の番号を誤りの文に書く。
- `atlasPicture : Atlas -> Picture`・`atlasRect : Atlas -> Int -> Maybe Rect`・`atlasSize : Atlas -> Int`
- `spriteOf : Atlas -> Viewport -> Draw -> Maybe Sprite`: 描くものの矩形を窓の画素で `(left + x·k, top + y·k)` から `(幅·k, 高さ·k)` に置き、**絵の範囲で切る** (帯の上には描かない。§6)。テクスチャ座標は、残った部分の矩形の角を絵の大きさで割った値 (反転で入れ替える)、色は `Draw` の色。番号の絵がないときと、絵の中に残る部分がないときは `Nothing`。切るのは窓の画素の単位で、テクスチャ座標は「テクセルの位置 × `k`」を「絵の大きさ × `k`」で割るので、切られない描くものは矩形の角そのものになる。`Float` になるのはここだけ (§9.2)。`Vulkan.MkSprite` を直接作る (`spriteUV` は引数が 9 個、§9.1)。
- `sprites : Atlas -> Viewport -> Scene -> List Sprite`: `ordered` の順に `spriteOf` を並べる。絵のない番号の描くものと、絵の外に全部はみ出した描くものは除く。

**`Game.Input`** (純粋)

- `data Edge { Press (Maybe (Int, Int)); Release (Maybe (Int, Int)); Cancel; }`: 左ボタンの変化。位置は論理の画素で、絵の外は `Nothing`。`Cancel` は焦点を失って離したもの (§7.3)。
- `data Input` (非公開。U3 でキーとパッドを足す): 1 フレームの入力。変化の列 (届いた順)・終わりに押しているか・終わりのポインタの論理の画素。
- `noInput : Input`: 変化なし・押していない・ポインタなし。
- `edges : Input -> List Edge`・`held : Input -> Bool`・`pointer : Input -> Maybe (Int, Int)`
- `pressed : Input -> Bool`・`released : Input -> Bool`・`cancelled : Input -> Bool`: `Press` があるか・`Release` か `Cancel` があるか・`Cancel` があるか。
- `pressedAt : Input -> Maybe (Int, Int)`: 最初の `Press` の位置。
- `releasedAt : Input -> Maybe (Int, Int)`: 最後の `Release` の位置。その後に `Cancel` があれば `Nothing`。
- `data Devices` (非公開): フレームの間に持つもの。左ボタンを押しているかと、ポインタの最後の位置 (窓の画素)。
- `devices : Devices`: 押していない・ポインタは不明。
- `frameInput : Viewport -> Devices -> List Event -> (Input, Devices)`: 事象を順に読む。マウスの事象 (`MouseMove` と、どのボタンの `MouseDown`・`MouseUp` も) はポインタを動かす。左ボタンの `MouseDown` は押していないときだけ `Press`、`MouseUp` は押しているときだけ `Release`、`FocusLost` は押しているときだけ `Cancel` になる (§7.3)。ほかの事象は読み飛ばす。位置はそのフレームの `Viewport` で直す。
- `carry : List Event -> List Event -> List Event`: フレームのない回の事象を、それまでに持ち越した事象の後に足す。続いた `MouseMove` は 1 つ (後の位置、動きの和) にする (§4.4)。`Game.Run` が使う。

**`Game.Def`** (純粋)

- `data Cue { PlaySound Int; }`: 音の合図 (番号)。U1a の `Game.Run` は集めるだけで鳴らさない。U3 の `Game.Synth` が音を付ける。
- `data Pacing { PerFrame; }`: U3 が `Fixed` を足す (§5)。
- `data Def st` (非公開): 解像度・`init`・`update`・`view`・`pacing`。
- `game : Resolution -> (Int -> st) -> (Input -> st -> (st, List Cue)) -> (st -> Scene) -> Def st`: `pacing` は `PerFrame`。
- `defResolution : Def st -> Resolution`・`defInit : Def st -> Int -> st`・`defUpdate : Def st -> Input -> st -> (st, List Cue)`・`defView : Def st -> st -> Scene`・`defPacing : Def st -> Pacing`

**`Game.Run`** (`frame` は純粋、`run`・`runWith` は入出力)

- `data Framed st { MkFramed Input st Scene (List (Int, Cue)); }`: 1 フレームが計算したもの。入力・次の状態・その状態の場面・合図 (フレームの中の刻みの番号つき。`PerFrame` は 0 だけ、§4.3)。
- `framedInput`・`framedState`・`framedScene`・`framedCues`: その欄。
- `frame : Def st -> Viewport -> Devices -> List Event -> st -> (Framed st, Devices)`: GPU なしの 1 フレーム。入力を作り、`update` を 1 回、新しい状態の `view` を 1 回呼ぶ。
- `data Round st { MkRound Int (Maybe (Framed st)); }`: 観測者が見る 1 回。回の番号 (`Gui.tickNumber`) と、フレームがあればその計算。`Nothing` は、ゲームの関数を何も呼ばなかった回。
- `data Setup` (非公開): 後端・窓の設定・Vulkan の設定・スプライトのシェーダ 2 つ (ライブラリの `sprite.vert`・`sprite.frag` を、プログラムが SPIR-V にして持つ)・1 フレームのスプライトの上限。
- `setup : Backend -> WindowOptions -> Options -> Shader -> Shader -> Setup`: 上限は 4096。
- `withMaxSprites : Int -> Setup -> Setup`: 上限 (1 以上)。超える場面は実行の誤り (`Vk (Invalid …)`、`Vulkan.setSprites` から)。
- `run : Setup -> Atlas -> Def st -> Int -> IO (Result GuiError st)`: シードから、窓を閉じる要求 (`CloseRequested`) まで回し、最後の状態を返す。
- `runWith : Setup -> Atlas -> Def st -> Int -> r -> (r -> Round st -> r) -> IO (Result GuiError (st, r))`: 各回を観測者で畳み込む (試験と統計)。

`Game.Run` の 1 回は次のとおり。

- `Frame` がない回: ゲームの関数を何も呼ばず、その回の事象を持ち越す (§4.4)。
- `Frame` がある回: フレームの大きさから `Viewport` を作り、持ち越した事象とその回の事象で `frame` を計算する。`sprites` をそのフレームの束に `setSprites` し、フレームの的を黒で消して `drawSprites` するパスを 1 つ返す。`Gui.loop` がそれを `present` する。
- スプライトの束は 2 つで、見せたフレームの数 (0 から) の偶奇で交互に使う。2 フレームが同時に進み (`Vulkan.beginFrame` が待つのは 2 つ前のフレームだけ)、前のフレームがまだ束を読んでいることがある。1 つの束に毎フレーム `setSprites` すると、使用中の束への書き込みとして誤りになる。
- その回の事象に `CloseRequested` があれば、その回で終える。

**第 2 部で作るもの** (型だけ)

- `Game.Art`: `data Palette` (非公開)・`palette : List (Char, Rgba) -> Palette` (列にない文字は透明)・`art : Palette -> List String -> Result String Picture` (文字の行から絵。行の長さがそろわなければ誤り)・`packAtlas : Int -> List Picture -> Result String Atlas` (幅 `w` の 1 枚に、与えた順に棚の詰め方で、1 画素の余白をあけて詰める。絵の番号は列の順)。
- `Game.Font`: `glyphs : List Picture` (自作の 8×8 の ASCII の 95 字、32 から 126 の順)・`text : Int -> Int -> Int -> String -> List Draw` (最初の字形の絵の番号・位置 x・y と文字列から、1 字ごとに 8 画素右へ並べた描くもの。ASCII の外の字は `?`)。
- `Game.Stats`: `data Stats` (非公開。固定の大きさ)・`stats : Int -> Stats` (記録できるフレームの数)・`addFrame : Int -> Stats -> Stats` (1 フレームの時間、マイクロ秒。時刻は外から受け取る)・`data Summary { MkSummary Int Int Int Int Int Int; }` (中央値・p99・最大・予算を超えた数・捨てた刻みの数・切った時間の合計)・`summary : Int -> Stats -> Summary` (予算、マイクロ秒)。
- `Game.Test`: `runFrames : Def st -> Viewport -> List (List Event) -> st -> List (Framed st)` (台本の入力で、フレームごとに `frame` を続ける)・`hashText : String -> Int` (状態や場面の要約)・`sceneLines : Scene -> List String` (`ordered` の順の描くものを 1 つ 1 行にする。期待の出力用)・`render : Atlas -> Viewport -> Scene -> Result String Picture` (`sprites` と同じく絵の範囲で切り、帯は黒のまま) (CPU の参照の描画。黒で消し、最近傍でアルファを合成する)。

§9.1 との関係: 描くもの 1 つごとに呼ぶ関数は `spriteOf` (引数 3 個) と、その中の `placed` (4 個)・`span` (4 個)・`texel` (5 個) だけである。`frameInput` は 3 個、`frame` は 5 個。

## 5. `Game.Step`: 固定の刻み (ADR-392)

### 5.1 計算

- 設定: `rate` (1 秒あたりの刻み、既定 60)、`maxSteps` (1 フレームあたりの刻みの上限、例えば 5)、`maxElapsedUs` (1 回の経過の上限、既定 10 秒)。設定を作るとき、`maxElapsedUs × rate + 1 000 000` が `Int` に収まることを確かめ、収まらない設定は誤りにする (掛け算のあふれを防ぐ)。
- 状態: `carry`。単位は マイクロ秒 × `rate` で、`0 ≤ carry < 1 000 000`。整数だけで計算するので、60 Hz が正確になる (16667 マイクロ秒に丸めない)。
- `advance cfg carry elapsedUs` は次のとおり。
  1. `e = max(0, elapsedUs)`。`clipped = max(0, e − maxElapsedUs)`、`e' = e − clipped`。最小化から戻った直後の大きな値は、ここで切られる。
  2. `total = carry + e' × rate`、`n = total div 1 000 000`、`c = total mod 1 000 000`。
  3. 結果は (刻み `min(n, maxSteps)`、持ち越し c、捨てた刻み `n − min(n, maxSteps)`、切った時間 `clipped`)。
  4. 端数の位相 c は保ち、捨てるのは整数の刻みだけである。

### 5.2 性質

- **性質 1 (分割しても同じ)**: 任意の `carry0` と、合計 `E` の非負の部分 `e1 … ek` への分割について、どの部分も `maxElapsedUs` 以下で (切られない)、どの呼び出しも `n ≤ maxSteps` なら (捨てない)、刻みの合計は `(carry0 + E × rate) div 1 000 000`、最後の持ち越しは `(carry0 + E × rate) mod 1 000 000` で、`E` を 1 回で渡したときと同じになる。`div` と `mod` と持ち越した余りから従う。
  したがって、経過の時間を何フレームに分けても、まとめて渡しても、刻みの数と持ち越しが同じで、ゲームの状態も同じになる (この条件のとき)。
- **性質 2 (刻みの上限)**: `maxSteps` を超えた刻みは捨てる。後のフレームに持ち越さない (ゲームは追いつかずに遅くなる)。捨てた刻みの数は `Game.Stats` に数え、`carry` には入れない。
- **性質 3 (経過の上限)**: 経過が `maxElapsedUs` を超えたときの結果は、経過を `maxElapsedUs` にしたときと同じで、ほかに超えた分 (切った時間、マイクロ秒) を返す。切った時間は刻みにしないので、捨てた刻みにも入らない。`Game.Stats` は、捨てた刻みの数とは別に、切った時間の合計を数える。

### 5.3 入力の端

- 押した・離したの印は、次に実行される刻みに 1 回だけ渡す。刻みが 1 つも実行されないフレームは、その印を次のフレームに持ち越す。押し続けているキーは、すべての刻みに効く。`PerFrame` (§4.4) では、そのフレームの印をそのフレームの `update` に渡す。
- 持ち越した印は、届いた順を保つ。`PerFrame` では、フレームのない回から持ち越した事象の印が先に、そのフレームの事象の印が後に、届いた順に並ぶ (`Game.Input` の `edges`、§4.5)。`Fixed` でも、持ち越した印は順を保ったまま、次に実行される刻みに渡す。

### 5.4 試験

- 性質 1・2・3 を、多数の分割 (決まったシード) で試す単体の試験。
- `elapsed` が 0 以下の場合と、巨大な `elapsed` (最小化した窓の後。性質 3) の場合。
- アクションの 3 本は、それぞれ次の試験を持つ: 同じ刻みごとの入力の台本を、(a) 1 フレーム 1 刻み、(b) ランダムな分割、(c) まとめて、の 3 通りで動かし、最後の状態のハッシュと音の合図の列 (§4.3) が同じになる。
  - 3 通りとも、性質 1 の条件の中で比べる。(a)・(b) は、どのフレームの経過も `maxElapsedUs` 以下で、刻みも `maxSteps` 以下になる分割を選ぶ。(c) は、試験の設定で `maxSteps` を台本の刻みの数に、`maxElapsedUs` を台本の全体の時間にして、両方の上限を外す。

## 6. 場面・拡大・描画 (ADR-393 の一部)

- **場面 `Scene`**: 描くものの列。1 つの描くもの (`Draw`) は記録 `{ 絵の番号, x, y, 反転, 色, 層 }`。文字は `Game.Font` が描くものの列にする。論理の解像度 (ゲームごとに決める。例: 320×240) で書く。
- **描く順**: 層の安定整列。同じ層の中では列の順 (後のものが上)。
- **拡大**: 窓の大きさに収まる最大の整数倍で拡大し、黒い帯で中央に置く。マウスの位置は逆に写して論理の座標にする。整数倍なので、絵は最近傍で拡大してもにじまない。
- **帯には描かない**: 絵の外にはみ出した描くものは、絵の縁で切る。描く順の一番上の描くものでも、帯は黒のままである。切るのは `Game.Scene.spriteOf` で、矩形とテクスチャ座標を窓の画素の単位で切る (GPU の切り抜きの矩形は使わず、`Vulkan` の層は変えない)。CPU の参照の描画 (`Game.Test.render`) も同じ規則で描き、画素の比較 (FEAT-0338) は、一番上の描くものが帯にはみ出す場面で帯が黒いことを確かめる。窓が論理の解像度より小さいとき (拡大 1 で切れる) は、絵の範囲が窓より大きく、窓の縁で切れる。
- **スプライトへの変換**: 場面の描くものを `Vulkan.Sprite` (`Vulkan.MkSprite` のテクスチャ座標で絵の集まりの中の矩形を指す。`spriteUV` は引数が 9 個なので使わない、§9.1) の列にし、フレームごとに `setSprites` する。
  - ゲームごとに絵の集まりは 1 枚で、フォントも同じ絵の集まりに入れる。テクスチャを使う描画の同時の上限は 64 で (FEAT-0332)、資源は `withGpu` が終わるまで 1 つずつ解放できないので、起動のときに全部を作って使い回す。
  - 描画はフレームあたり 1〜2 回で足りる。
- Vulkan の `Float` は描画の直前の変換だけで使う (§9.2)。

## 7. 素材・文字・音・入力・乱数・統計 (ADR-391)

### 7.1 素材の方針

- **絵**: すべて自作し、ソースの中に「パレット + 文字の行」で書く。差分で見られ、作った経緯が残り、復号が要らない。git にバイナリの素材を入れない。駒・牌・札・敵・自機・背景のどれも自作で、既存の作品の姿・配色・画面の並びをまねない。起動のときに `Game.Art` が `Picture` にし、アトラスに詰める。
- **文字**: §7.2。
- **音**: 実行のときに `Game.Synth` で合成する。曲はこのために作った短い並びにし、既存の曲の旋律やそれに似せたものを使わない。曲を入れる単位のレビューで、聞き覚えのある旋律でないことを確かめる。
- **外の素材**: 既定では使わない。使う場合は CC0・OFL・MIT のどれかに限り、ライセンスの文と出どころを素材の横とチケットに記録し、レビューで決める。
- 名前・登場するもの・面の構成・見た目は独自のものにする。

### 7.2 文字

- 自作の 8×8 の ASCII の字形 (95 字) を、ソースの中のデータとして持つ。既存のビットマップのフォントを写さない。日本語の文字は 5A の外。
- 画面に出す文はすべて ASCII (英語か記号) にする。

### 7.3 入力の割り当て

- `Game.Input` が、動作 (左・右・決定・取り消し・発射など) をキー・パッドのボタン・軸・マウスのボタンに割り当てる。ゲームごとに既定の割り当てを持つ。
- 軸は不感帯と閾値を持ち、押している・離したに変える。
- **焦点を失ったとき** (`FocusLost`、ADR-396): 押している間のボタンは、すべて離したことにする。その離した印は 1 回だけ渡し、取り消しの印 (`Cancel`) にする。ゲームはそれを見て、ドラッグなどを最後のポインタの位置で終えずに取り消せる (ソリティアは札を元の場所に戻す)。
  - その後に届く、そのボタンの離す事象は変化にしない (押していないので)。焦点が戻っても押している状態には戻さず、次の押す事象から数える。
  - U1a はマウスの左ボタンだけを持つ。U3 で足すキーとパッドのボタンも、同じ規則に従う。

### 7.4 乱数

- いまの `Std.Random` は OS の乱数で、シードを与えられない。`Game.Random` はシードのある小さな生成器で、再生を決定的にする。既存のコアは自分の線形合同法を持っているので、それは変えない。

### 7.5 統計

- `Game.Stats` が、フレームの初めから `present` の直前までの CPU の時間を `Std.Time.monotonic` で測った値の中央値・p99・最大と、予算 (16.7 ミリ秒の 1.5 倍) を超えたフレームの数、`Game.Step` が捨てた刻みの数と、切った時間の合計を出す。

## 8. 試験 (ADR-393)

1. **論理の単体**: コアと共通の層の純粋な関数を `test` のブロックで試す。新しいコアは、台本の入力からの状態の列、当たりの判定の境目 (触れる・触れない・すり抜けない)、弾の模様 (時刻 t の位置)、面の端と落下、点数を試す。`Game.Step` の性質 (§5.4)。
2. **場面の単体 (どのゲームも必須)**: 代表の場面について、`view` が作る描くものの列 (各描くものの位置・絵の番号・描く順) を、ゲームの規則から手で書いた期待と比べる。
   - 画素の比較 (3) は、CPU の参照と GPU が同じ `Scene` を使うので、場面が間違っていても (札が違う場所にある、重なりの順が違う) 見つけられない。これを補うための試験である。
   - 例: ソリティアの配り直しの直後の場に、場札の列ごとの x と y、重なりの順、伏せた札の絵が、規則から計算した値どおりに並ぶこと。
3. **再生の app (新しい 3 本)**: 台本の入力を読み、n 刻み動かして、状態の要約とハッシュを出す。Vulkan を使わないふつうの app のケースなので、memcheck の対象になり、Windows でも動かせる (§10)。
4. **画面なしの画素の比較** (`requires: vulkan`、CI は lavapipe): `Game.Test` の CPU の参照の描画 (最近傍、アルファの合成) と、GPU で描いて読み戻した絵を `comparePictures` で比べる。差の許しは U1a で決める。期待の出力は文字 (参照の絵のハッシュ、代表の画素、比較の結果) で、PNG は git に入れない。同じ参照の描画を Mac の実機でも使う。
5. **リーク 0**: すべてのケースで有効 (既定)。長い回し (例: 画面なしで 10000 刻み) のケースで、フレームごとのリークを見つける。スレッドを使うもの (チェスの探索) は終わる前に合流させる (apps のハーネスは「leak check skipped: N threads」を失敗にする)。
6. **フレームの時間**: `Game.Stats` の値を報告する。CI の画面なしの値は目安で、門にはしない (lavapipe は CPU で描く)。
7. **IR の門**: `lib/cirkalang/game/` が新しいので、5A の単位ごとの IR の比較で、これを使わない既存のプログラムの IR が変わらないことを確かめる。
8. **apps のハーネス**: 画面なしの GUI のケース (`Gui.Headless` の台本で動かす) を書けるように、U1a でハーネスを広げる (`tests/apps.rs`、18 §1.2)。
9. **スプライトの数のベンチ** (U1b): 画面なしで 2000 個と 5000 個のスプライトを、フレームごとの `setSprites` で描き、1 フレームあたりの CPU の時間を測る。弾幕 (FEAT-0342) の危険を先に測るためのもの。

## 9. 規則 (ADR-394)

### 9.1 引数は 8 個以下

- スプライト 1 個ごと、描くもの 1 個ごとに呼ぶ関数は、引数を 8 個以下にし、多いものは記録で渡す。
- macOS arm64 では、9 個目からの引数が `@cirka.xargs` (スレッドの領域) を通る (ADR-389)。その費用は BUG-0334 で測るが、結果を待たずに避けておく。
- 既存の `Vulkan.Sprite` の構成子 `MkSprite` は、欄が 9 つある (`Float` が 8 つと `Rgba`)。場面からスプライトへの変換でこれを作る部分が、arm64 で `@cirka.xargs` を通っていないかを、U1b の逆アセンブルで見る。

### 9.2 アクションの位置と速さは整数の副画素

- シューティング 2 本とアクションは、位置と速さを整数の副画素 (例: 1/256 画素) で持つ。x86-64 と arm64 で結果がビットまで同じになり、再生の結果を OS の間で比べられる。
- `Float` は、描画の直前の変換だけで使う。

## 10. 対象の OS と Windows の完了の条件 (ADR-393 の一部)

- 開発と CI は Linux の画面なし。macOS は、実機 (遠隔、`scripts/mac-gui-smoke.sh` の仲間) で窓・入力・音を確かめる。
- Windows は、今の遠隔の規則では窓を確かめられない (15 §3.4、21 §8.3、FEAT-0290: ssh から起動したプログラムは利用者の画面に出ず、出すには作業ディレクトリの外に書く登録が要る)。
- **5A の Windows の完了の条件は、次の 3 つだけ**とする。
  1. 規則と状態 (コアと再生の app) が、Windows でも Linux と同じ出力を出す。Windows 向けの試験の実行ファイルに入れ、`scripts/win-run-tests.ps1` で動かす。アクションの 3 本は整数の副画素なので、ハッシュまで同じになる。
  2. GUI の実行ファイルが Windows 向けに作れ、取り込む DLL (`SDL3.dll`・`vulkan-1.dll`) と記号が想定どおりである。CI で PE の取り込みの表を静的に確かめる (実行はしない)。
  3. 同じ GUI のコードが、Linux の画面なし (lavapipe) と Mac の実機 (MoltenVK) で動く。窓・入力・音の OS の差は SDL3 が吸収するが、Windows で同じように動くことの証明にはならない。
- 5A の最終の報告には、**「Windows の窓は未確認」** と書く。窓・入力・実機のドライバでの描画・音・フレームの時間は、確かめていないこととして報告する。残る危険は、DLL の置き場所、SDL3 の Windows の層と実機のドライバの組み合わせ、時計の精度。
- 所有者に手動で確かめてもらう手順の表 (7 本、各 10 分ほど: 起動・操作・音・終了) は U8 で用意するが、**任意** であり、完了の条件ではない。タスクスケジューラを使う確認は、遠隔の規則を変えるので 5A に入れない。

## 11. 単位と順番 (ADR-395)

実装の担当は既定で 1 体。U0 と U1 の消費を測ってから、2 体にするかを決め直す。1 つの単位の CI は、絞り込んだ実行を 2〜3 回と、最後の全体の実行を 1 回にする。

| 単位 | 中身 | チケット |
|---|---|---|
| U0 | 文書: 11-roadmap.md の Phase 5 の節、この設計書、ADR、チケット | FEAT-0337 |
| U1a | 共通の層の最小 (`Game.Def`・`Input` のマウス・`Scene`・`Art`・`Font`・`Run` (`PerFrame` だけ)・`Test`・`Stats`)、ソリティアの GUI、画面なしの試験、apps のハーネスの画面なしの GUI のケース | FEAT-0338 |
| U1b | スプライトの数のベンチ (画面なし、2000 と 5000 個、1 フレームの CPU の時間)、クロスビルドの一覧への追加と Windows の取り込みの表の静的な確認、最初の Mac の確認 (ソリティアを本物の窓で)、BUG-0334 | FEAT-0338 |
| U2 | チェスの GUI。駒の自作の絵、マウスでの指し手、成り。探索がフレームを止めないこと | FEAT-0339 |
| U3 | 固定画面のシューティング (新しいコアと再生の app と GUI)。`Game.Step`・`Game.Synth`・`Game.Random`・キーとパッドの割り当てを足す | FEAT-0340 |
| U4 | ローグライクの GUI。タイルの地図、視界、ログの文字 | FEAT-0341 |
| U5 | 弾幕シューティング。弾の模様を時刻の純粋な関数にする。多数のスプライトと当たりの判定の速さ | FEAT-0342 |
| U6 | 横スクロールのアクション。タイルとの当たり、重力と跳躍、画面の追いかけ、自作の面のデータ | FEAT-0343 |
| U7 | 麻雀の GUI。牌 34 種と裏の自作の絵、手牌・河・鳴き・リーチ・点数の表示 | FEAT-0344 |
| U8 | 5A の統合・最終の検証・報告。Mac で 7 本の実機の確認。Windows の完了の条件 (§10)。報告書 | FEAT-0345 |

- 順番の考え方: 既存のコアの GUI と新しいコアを交互にし、共通の層の部品は、初めて要る単位で足す。麻雀は UI の量が一番多いので、共通の層が固まってから行い、必要なら 2 つの単位に割る。
- 最初のゲームをソリティアにする理由: コアがあり (974 行)、7 本の中で一番小さい。入力はマウスだけで、時間の刻みも音も要らない。それでも、素材 → 絵の集まり → 場面 → 描画 → 読み戻しの比較 → Mac の実機 → Windows のビルドの流れを端から端まで通せる。弾幕の数の危険は、U1b のベンチで先に測る。
- U1 を U1a と U1b に分ける理由: 共通の層とソリティアは、画面なしの試験だけで閉じられる。ベンチ・クロスビルド・Mac の実機・BUG-0334 は、遠隔と CI の待ちが多く、別の区切りにしたほうが、U1a を早く統合できる。FEAT-0338 の作業内容は、2 つのチェックボックスの群に分ける。
- Mac の確認は U1b・U4 の後・U8 の 3 回にまとめる。Windows で動かすのは U1b の後と U8 の 2 回。

### 11.1 BUG-0334 の測り方 (U1b)

[BUG-0334](../tasks/bugs/BUG-0334-arm64-tailcc-overflow-area-cost-unmeasured.md) の測るプログラムは `bench/tailcc-xargs/` に置く。

| プログラム | 中身 | 溢れる引数 |
|---|---|---|
| A | 10 個の `Int` を取る関数が、値を回しながら自分を末尾で 2 億回呼ぶ。1 周ごとに `@cirka.xargs` への書き込みと読み込みが 2 つずつある、はずである (測る前に確かめる。下) | 2 |
| B | 10 個の `Int` を取る木の形の再帰 (fib の形)。呼び出しと戻りの両方を含む | 2 |
| C | 基準。A と同じ計算を 8 個の `Int` でする | 0 |
| D (任意) | A を 10 個の `Float` でする | 2 |

- A は自己の末尾呼び出しなので、LLVM が単なる繰り返しに変える (末尾再帰の除去) 可能性がある。そうなると溢れる引数が `@cirka.xargs` を通らなくなり、費用がないという誤った結果になる。そのため、時間を測る前に、修正の後のコンパイラの IR と arm64 の逆アセンブルで、熱い部分が `@cirka.xargs` を書き読みしていることを確かめる (A・B・D)。していなければ、本物の呼び出しが残る形に変える。例: 互いに末尾で呼ぶ 2 つの関数で、どちらも大きすぎてインライン化されないもの (`tests/cirkalang/run/v010/stack_args_c_tail_call.cirka` の `stamp` と同じ)。B は、インライン化で再帰の形が変わっていないことを確かめる。C は、両方のコンパイラの IR と逆アセンブルが同じでなければならない。
- 比べる相手: f6a8ba19 (修正) とその親 6ee8e541。CI の `ci-cross: macos-runtime` と `ci-shards: none` で 2 回作る (成果物 `cross-macos`)。
- 測り方は BUG-0334 のとおり (Mac の実機で `scripts/remote.sh`、作業ディレクトリの中だけ、前後を交互に 11 回ずつ、中央値の比)。
- 判断: A か B の遅れが 3 % と C の揺れの大きいほうを超えたら、直す案を別のチケットにする。超えなければ BUG-0334 を閉じ、16-performance.md に値を書く。§9.1 により、5A の進み方は結果に左右されない。

## 12. 7 つのゲーム

### 12.1 既存のコアの GUI 版 (ソリティア・チェス・ローグライク・麻雀)

- コアは変えず、`Text`・`View` など CUI のモジュールは使わない。`<game>/gui/` が、コアの状態と規則の関数を呼び、`view` で場面を作り、マウスやキーを規則の入力に変える。
- 規則は伝統的なもので、権利はない。絵・名前・見た目は自作する (18 §1.1)。
- ソリティア (FEAT-0338): 入力はマウスだけ。札の自作の絵、場と山と捨て札の配置、ドラッグか 2 回の押下による移動、勝ちの表示。
- チェス (FEAT-0339): マウスでの指し手、成りの選択、駒の自作の絵。エンジンの探索がフレームを止めないこと (別のスレッド、または探索の量の上限。スレッドは終わる前に合流させる)。
- ローグライク (FEAT-0341): タイルの地図、視界、ログの文字、キーの割り当て (U3 の割り当てを使う)。
- 麻雀 (FEAT-0344): 牌 34 種と裏の絵、手牌・河・鳴き・リーチ・点数の表示。UI の量が最大。

### 12.2 新しいコア (シューティング 2 本とアクション)

どれも、`apps/games-core/<genre>/` に純粋なコアを置く。中身: 状態、1 刻みの更新、当たりの判定、敵と弾の動き、面のデータ、コアの `test` のブロック。再生の app は `<genre>/replay/`、GUI は `<genre>/gui/`。位置と速さは整数の副画素 (§9.2)。

- **固定画面のシューティング** (`shooter`、FEAT-0340): 固定の画面で、自機・敵の隊列・弾・点数。`Game.Step`・`Game.Synth`・`Game.Random`・キーとパッドの割り当てを、この単位で共通の層に足す。
- **弾幕シューティング** (`bullet-hell`、FEAT-0342): 縦の画面。弾の模様を時刻の純粋な関数にし、多数のスプライト (U1b のベンチの値を目安にする) と当たりの判定の速さを扱う。
- **横スクロールのアクション** (`platformer`、FEAT-0343): タイルとの当たり、重力と跳躍、画面の追いかけ、自作の面のデータ。

## 13. 未決のこと

- 画素の比較の差の許し (U1a)。
- 弾幕の目標の値: 目安は、Mac の実機で、一番重い場面 (弾の数の上限) の CPU の時間の p99 が 8 ミリ秒以下。最終の値は U5 で決める。
- 麻雀を 2 つの単位に割るか (U7 の前に決める)。
- 並列の数 (U0 と U1 の消費を測ってから決める)。
- 外の素材を使うか (使う場合は §7.1 の条件で、そのときのレビューで決める)。
- 5B 以降の分け方 ([11-roadmap.md](11-roadmap.md) §5.1)。
