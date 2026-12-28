# 22. 2D のゲーム (Phase 5A、`lib/cirkalang/game/`)

FEAT-0337 の設計。Phase 5A で、2D の GUI ゲーム 7 種を作り、macOS で動かし、Windows ではビルドと論理までを確かめる。
土台は Phase 4 の GUI・入力・音声の層 ([21-gui-input-audio.md](21-gui-input-audio.md)) と、オフスクリーンの描画 ([15-gpu-and-remote.md](15-gpu-and-remote.md) §2.6)。規則と状態のコアは Phase 3 のもの ([18-apps.md](18-apps.md) §1) を変えずに使う。
決めたこと: ADR-390 (層の分けと置き場)、ADR-391 (素材)、ADR-392 (`Game.Step`)、ADR-393 (試験と Windows の完了の条件)、ADR-394 (引数の数と整数の副画素)、ADR-395 (単位の分け方と BUG-0334 の測り方)、ADR-396 (U1a の第 1 部の API)、ADR-397 (絵・字形・統計の規則)、ADR-398 (試験の道具・CPU の参照・画素の比較の許し)、ADR-399 (ソリティアの GUI の 3 つのプロジェクト・`Game.Shaders`・apps のハーネスの GUI のケース)、ADR-410 (チェスの GUI と、フレームに分けた探索)。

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
| `apps/games-core/<game>/gui/headless/`・`gui/sdl/` | GUI 版の 2 つの app (ADR-399)。`gui/` は後端に依存しない部分 (状態・`update`・`view`・配置・絵・場面の単体の試験) を持つライブラリのパッケージ (`src/Main.cirka` なし) で、`headless/` は `Gui.Headless` の `main` (台本を標準入力から読む。apps のハーネスのケースを持つ)、`sdl/` は `Gui.Sdl` の `main` (Linux では SDL3 がないので、ハーネスはリンクせずにコンパイルだけする) |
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
| `Game.Script` (FEAT-0339) | 画面なしの `main` の台本の共通の命令 (`press`・`click`・`drag`・`wait`・`repeat`・`close` など) を、`Gui.Headless` の台本 (`Cue`) にする。ゲームの設定の行はゲームが読む (§4.6) | 純粋 |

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

U1a の第 1 部で作った `Game.Scene`・`Game.Input`・`Game.Def`・`Game.Run` と、第 2 部 (a) で作った `Game.Art`・`Game.Font`・`Game.Stats`・`Game.Test` の型と関数を、1 行に 1 つずつ書く (ADR-396〜398)。型の `[implicit …]` は省く。`Rgba`・`Picture` は `Vulkan.Image`、`Sprite`・`Shader`・`Options` は `Vulkan`、`Event`・`Backend`・`WindowOptions`・`GuiError` は `Gui` のもの。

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
  - C の補助を持てないプログラム (apps の app。`cirka.toml` に C の補助の鍵がない) は、`Game.Shaders` の `spriteVertex`・`spriteFragment` を渡す (下)。
- `withMaxSprites : Int -> Setup -> Setup`: 上限 (1 以上)。超える場面は実行の誤り (`Vk (Invalid …)`、`Vulkan.setSprites` から)。
- `withFrameLimit : Int -> Setup -> Setup`: `n` フレーム (1 以上) を描いたら、ループが窓を閉じる。数えるのは描いた (見せた) フレームだけで、フレームのない回 (最小化) と起動は数えない。窓を閉じる要求はそれより先にループを終える (その回のフレームは描く)。
- `withLastFrame : String -> Setup -> Setup`: 最後のフレームの後、窓を閉じる前に、飛行中のフレームを待ち、最後のフレームの描画の的を読み戻して PNG で書く (`tests/cirkalang/gui/gui_triangle.cirka` と同じ手順: `Vulkan.readPixels`・`Vulkan.attempt`・`Vulkan.Image.png`)。書けなければ (フレームを 1 つも描かなかった場合を含む) 実行の誤り `Vk (Invalid "cannot write the last frame to …")` で、プログラムは終了コード 1 で終える。
- `setupFrameLimit`・`setupLastFrame`: その 2 つの設定 (`Maybe`)。どちらも付けない `Setup` の挙動は、これまでと同じ。
- `withEnvironment : Cap Environment -> Setup -> IO (Result String Setup)`: 環境変数で上の 2 つを付ける。7 本のゲームが同じ関数を使う (ゲームごとに書かない)。`CIRKA_GAME_FRAMES` があれば `withFrameLimit`、`CIRKA_GAME_PNG` があれば `withLastFrame`。ない変数と、長さ 0 の空の値は何も変えない (空白だけの値は空ではない: `CIRKA_GAME_FRAMES` なら誤り、`CIRKA_GAME_PNG` なら書き先の名前)。`CIRKA_GAME_FRAMES` が空でなく 1 以上 999999999 以下の整数でなければ `Err` (`CIRKA_GAME_FRAMES must be a whole number from 1 to 999999999, not '…'`) で、`main` は印字して終了コード 2 で終える。`applyEnvironment : Maybe String -> Maybe String -> Setup -> Result String Setup` は同じ規則の純粋な部分 (試験用。`Just ""` は `Nothing` と同じ)。
- `run : Setup -> Atlas -> Def st -> Int -> IO (Result GuiError st)`: シードから、窓を閉じる要求 (`CloseRequested`) か `withFrameLimit` の数まで回し、最後の状態を返す。
- `runWith : Setup -> Atlas -> Def st -> Int -> r -> (r -> Round st -> r) -> IO (Result GuiError (st, r))`: 各回を観測者で畳み込む (試験と統計)。
- `errorText : GuiError -> String`: 実行の誤りを 1 行の文字にする (構築子の名前と、持っているもの)。ゲームの `main` が印字に使う (ソリティアの 2 つの `main` が同じものを持っていたので、ここに移した。std の `Gui` には足さない: 足すと `Gui` を取り込む既存のプログラムの IR が変わる)。

`Game.Run` の 1 回は次のとおり。

- `Frame` がない回: ゲームの関数を何も呼ばず、その回の事象を持ち越す (§4.4)。
- `Frame` がある回: フレームの大きさから `Viewport` を作り、持ち越した事象とその回の事象で `frame` を計算する。`sprites` をそのフレームの束に `setSprites` し、フレームの的を黒で消して `drawSprites` するパスを 1 つ返す。`Gui.loop` がそれを `present` する。
- スプライトの束は 2 つで、見せたフレームの数 (0 から) の偶奇で交互に使う。2 フレームが同時に進み (`Vulkan.beginFrame` が待つのは 2 つ前のフレームだけ)、前のフレームがまだ束を読んでいることがある。1 つの束に毎フレーム `setSprites` すると、使用中の束への書き込みとして誤りになる。
- その回の事象に `CloseRequested` があれば、その回で終える。

**第 2 部 (a) で `Game.Scene`・`Game.Run` に足したもの** (どちらもモジュールの末尾に足した)

- `viewWindow : Viewport -> (Int, Int)`: 窓の幅と高さ (画素)。
- `viewResolution : Viewport -> Resolution`: 論理の解像度。
- `data Painter s` (非公開): `run` と同じ作り方の、フレームを描く道具 (スプライトのパイプライン・絵の集まりのテクスチャ・最近傍のサンプラ・スプライトの束 2 つ) と絵の集まり。
- `painter : Setup -> Atlas -> Gpu s -> VkIO s (Painter s)`: `run` の中と同じ関数 (`kit`) で作る。
- `paint : Gpu s -> Painter s -> Viewport -> Scene -> RenderTarget s -> VkIO s (Step s)`: `run` のフレームと同じく、場面の `sprites` を 1 つ目の束に `setSprites` し、的を黒で消して `drawSprites` を 1 つ持つパスを返す。次の `paint` の前に `execute` する (束を使い回すため)。

**`Game.Shaders`** (純粋、第 2 部 (b) で足した、ADR-399)

- ライブラリの `lib/cirkalang/vulkan/shaders/sprite.vert`・`sprite.frag` を glslc にかけた SPIR-V の語を、`-- BEGIN SPIR-V lib/cirkalang/vulkan/shaders/<file>` と `-- END SPIR-V …` の印の間に `fn spriteVertWords() -> List (List Int)`・`fn spriteFragWords() -> List (List Int)` (1 行に 6 語) で持つ。関数の名前には数字を入れない (試験は印の間の数字を読む)。
- `spriteVertex : Shader`・`spriteFragment : Shader`: `Vulkan.spirvWords (map MkCUInt (concat …))`。
- 語の列は `tests/cirkalang.rs` の `gui_sdl_sample_shaders_match_glslc` が確かめる。ライブラリの元のシェーダ (写しではない) を glslc にかけ、違えば失敗する (`CIRKA_BLESS=1` で書く)。glslc がなければ、そう言うだけで比べない (SDL の見本と同じ)。glslc は CI の像の中にしかないので、最初の語は CI の bless で入れる。

**`Game.Art`** (純粋、ADR-397)

- `data Palette` (非公開)・`palette : List (Char, Rgba) -> Palette`: 文字と色。同じ文字が 2 度あれば、最初の色を使う。
- `art : Palette -> List String -> Result String Picture`: 行 `y` の `x` 番目の文字 (コードポイント、`Data.String.chars`) が画素 `(x, y)`。パレットにない文字は透明 (`rgba 0 0 0 0`)。誤り: 行がない、最初の行が空、最初の行と長さの違う行がある (その最初の行の番号を書く)。
- `packAtlas : Int -> List Picture -> Result String Atlas`: 幅 `w` の 1 枚に、列の順に棚の詰め方で詰め、`Game.Scene.atlas` で絵の集まりにする。絵 `n` は列の `n` 番目。
  - 最初の棚は (0, 0) から始まる。絵は、前の絵の右に 1 画素あけて置く (次の位置は `x + 幅 + 1`)。
  - 棚の最初の絵でなく、`x + 幅 > w` なら、新しい棚を始める: `x = 0`、`y` = 前の棚の `y` + 前の棚で一番高い絵の高さ + 1。`x + 幅 = w` はちょうど収まる。
  - 縁には余白を置かない。絵の集まりの高さは、一番下の絵の下端。絵の間と、棚の中で低い絵の下は透明。
  - 誤り: `w < 1`、絵がない、幅が `w` を超える絵 (その最初の番号を書く)。

**`Game.Font`** (純粋、ADR-397)

- `glyphs : List Picture`: 自作の 95 字 (ASCII の 32〜126 の順)、どれも 8×8。`Game.Art` の文字の行 (`#` が白のインク、`.` が透明) で書き、色は `Draw` の色で付ける。字形の配置は §7.2。
- `text : Int -> Int -> Int -> String -> List Draw`: 最初の字形 (空白) の絵の番号 `first`・`x`・`y` と文字列から、`i` 番目の字 (コードポイント、`Data.String.chars`) を、絵 `first + c − 32` として `(x + 8i, y)` に置く。32〜126 の外の字は `?` (63)。

**`Game.Stats`** (純粋、ADR-397)

- `data Stats` (非公開): 固定の大きさの輪。`Data.Array` の配列と、次に書く場所・記録した数を持つ。
- `stats : Int -> Stats`: 記録できるフレームの数 (1 未満は 1)。
- `addFrame : Int -> Stats -> Stats`: 1 フレームの時間 (マイクロ秒。時刻は外から受け取る)。満ちていれば一番古いものに上書きする。
- `frames : Stats -> List Int`: 記録している時間、古い順 (試験用に足した)。
- `data Summary { MkSummary Int Int Int Int Int Int; }`: 中央値・p99・最大・予算を超えた数・捨てた刻みの数・切った時間の合計。
- `summary : Int -> Stats -> Summary` (予算、マイクロ秒)。
  - 百分位は、並べた時間の最近順位 (nearest rank): `n` 個の `p` 百分位は、小さい順で `ceil(p·n / 100)` 番目 (1 から。1 未満は 1)。中央値は `p = 50` (偶数個なら下の真ん中)、p99 は `p = 99`、最大は `p = 100`。
  - 予算を超えた数は、予算より大きい時間の数。
  - 捨てた刻みと切った時間は、`Game.Step` (U3) ができるまで 0。記録の形が U3 で変わらないよう、欄は残す。
  - 記録がなければ、すべて 0。

**`Game.Test`** (`gpuRender` のほかは純粋、ADR-398)

- `runFrames : Def st -> Viewport -> List (List Event) -> st -> List (Framed st)`: 台本の項目ごとに 1 フレーム。前のフレームの状態と `Devices` から `Game.Run.frame` を続ける (最初は `x` と `Game.Input.devices`)。
- `sceneLines : Scene -> List String`: `ordered` の順に 1 つ 1 行。形は `picture 3 at (4, -2), FlipX, tint 255 255 255 255, layer 0`。
- `hashText : String -> Int`: UTF-8 のバイトの 32 ビットの FNV-1a。`h = 2166136261` から、バイト `b` ごとに `h = ((h xor b) × 16777619) mod 2^32`。`h < 2^32` なので積は `2^56` 未満で、`Int` (64 ビット。演算はラップする) はあふれない。apps の再生と std には使えるハッシュがなかったので、これに決めた。
- `hashPicture : Picture -> Int`: 同じハッシュを、画素を左上から行ごとに、各画素の赤・緑・青・アルファの 4 バイトにかける。
- `render : Atlas -> Viewport -> Scene -> Result String Picture`: CPU の参照の描画。大きさは窓の大きさ。`spriteOf` と `sprites` を使わない (それらの切り方の誤りが両方の絵に入り、比較で見えなくなるため)。
  - 窓の画素 `(px, py)` が絵の上 (`left ≤ px < left + w·k`、`top ≤ py < top + h·k`) なら、論理の画素 `((px − left) div k, (py − top) div k)` を見る。
  - `ordered` の順の描くものごとに、その論理の画素が描くものの矩形 (絵の集まりの矩形の大きさ) の中なら、絵の集まりのテクセル (反転で向こうの端から数える) を取り、`blend` で重ねる。始めは不透明の黒。
  - 絵の外の画素 (帯) は、すべて不透明の黒 `(0, 0, 0, 255)`。
- `blend : Rgba -> Rgba -> Rgba -> Rgba`: 色 `t`・テクセル `x`・下の色 `d` から。`sprite.frag` (色 × テクスチャ) と `AlphaBlend` (色は `src·a + dst·(1 − a)`、アルファは `src_a + dst_a·(1 − src_a)`) を整数で丸めたもの。
  - 元の色 `s = round(t·x / 255)` (各チャネル)、元のアルファ `sa = round(t_a·x_a / 255)`。
  - 色は `round((s·sa + d·(255 − sa)) / 255)`、アルファは `round((255·sa + d_a·(255 − sa)) / 255)`。
  - `round(n / 255) = (n + 127) div 255` (`n ≥ 0`)。255 は奇数なので、`n / 255` がちょうど半分になることはない。
- `data Agreement { MkAgreement Int Diff Diff; }`: 混ぜた画素の数、全体を許し 1 で比べた結果、混ぜた画素の外を許し 0 で比べた結果。
- `agreement : Atlas -> Viewport -> Scene -> Picture -> Result String Agreement`: GPU の絵と `render` を比べる (§8 の 4)。混ぜた画素の集合は場面から決める: 窓の画素の上に、テクセルのアルファ × 描くものの色のアルファが 0 でも 255·255 でもない描くものがある画素。許し 0 の比較は、混ぜた画素だけを GPU の値にした参照と比べる。
- `bars : Viewport -> Picture -> (Int, Int)`: 窓の絵の帯の画素 (`Viewport` の左上・倍率・解像度から決める。スプライトからは決めない) のうち不透明の黒でないものの数と、帯の画素の数。
- `gpuRender : Gpu s -> Painter s -> Viewport -> Scene -> VkIO s Picture`: 窓の大きさのオフスクリーンの的に、`Game.Run.paint` で `run` のフレームと同じく描き、`execute` して `readPixels` で読み戻す。

**`Game.Script`** (純粋、FEAT-0339、U2-0): 画面なしの `main` の台本の共通の命令。`readScript`・`readCommands`・`scriptCues`・`closeFrame`・`numbers`。型・規則・試験は §4.6。

§9.1 との関係: 描くもの 1 つごとに呼ぶ関数は `spriteOf` (引数 3 個) と、その中の `placed` (4 個)・`span` (4 個)・`texel` (5 個) だけである。`frameInput` は 3 個、`frame` は 5 個。`render` と `agreement` の画素ごと・描くものごとの関数は、`rowWords` (3 個)・`pixelAt` (4 個)・`painted` (5 個)・`texelOf` (4 個)・`along` (4 個)・`blend` (3 個)・`blendedAt` (4 個)・`partialAt` (4 個) で、窓の中の位置と倍率は記録 (`Canvas`) で渡す。

### 4.6 `Game.Script`: 画面なしの台本の共通の命令 (FEAT-0339)

ソリティアの画面なしの `main` (§12.1.1) が持っていた台本の命令は、ゲームによらないので `lib/cirkalang/game/Game/Script.cirka` に移した。チェス・麻雀など後のゲームの `main` も同じ命令を使う。ゲームが持つのは設定の行だけである。`Game.Script` は `Gui.Headless` の `Cue` を作るので、`Gui.Headless` を取り込む (`lib/cirkalang` の中で `Gui.Headless` を取り込むのはこのモジュールだけ)。

**API** (純粋。規則はモジュールの先頭の注釈にも書く)

- `data Script { MkScript (List Cue) Int; }`: 読んだ台本。`scriptCues : Script -> List Cue` (`Gui.Headless.backend` に渡す列、フレーム順)・`closeFrame : Script -> Int` (`close` のフレーム。台本のものか、足したもの)。
- `readScript : List String -> (String -> List String -> st -> Result String st) -> st -> List String -> Result String (st, Script)`: 設定の最初の語の一覧 `words`・設定の 1 行を読む関数 `setup w args s` (語 `w`・その後の語 `args`・それまでの設定 `s` から、新しい設定か誤りの文)・最初の設定・標準入力の行。最初の誤りは `script line N: <文>` (`N` は 1 から数え、空の行と `#` の行も数える)。ゲームは、返った設定 (配りや局面の元) と `Script` から自分の台本の型を作る。
- `readCommands : List String -> Result String Script`: 設定の行のないゲーム用。
- `numbers : List String -> Maybe (List Int)`: 語がすべて 10 進の整数なら、その数 (ゲームの設定の行が使う)。

**規則**

- 1 行は、空・注釈 (最初の語が `#` で始まる)・設定の行・命令のどれか。空と注釈は読み飛ばし、語は空白で分ける。
- 設定の行はゲームが `words` に挙げた語で始まる行で、最初の命令より前だけ。命令の後なら `<語> must come before the first command`。`close` の後は、設定の行も含め何も書けない (`nothing may follow close`。空と注釈は除く)。設定の語が命令の名前と重なれば設定が先になる。
- 命令はフレーム 1 から順にフレームを使う (フレーム 0 は事象なしで始まりを見せる):

| 命令 | フレーム | 事象 |
|---|---|---|
| `press x y` | 1 | 左ボタンの `MouseDown` (x, y) |
| `release x y` | 1 | 左ボタンの `MouseUp` (x, y) |
| `move x y` | 1 | `MouseMove x y 0 0` |
| `click x y` | 2 | `press x y`、`release x y` |
| `drag x1 y1 x2 y2` | 3 | `press x1 y1`、`move x2 y2`、`release x2 y2` |
| `wait n` | n | なし |
| `repeat n c1; c2; …` | n × (c1、c2、… のフレーム) | 命令の並びを n 回。行は先に `;` で分けるので、中に書いた `repeat` が繰り返すのは、その区切りの 1 つの命令だけ (`repeat 2 a; repeat 3 b; c` は a、b、b、b、c を 2 回) |
| `close` | 1 | `CloseRequested`。台本の終わり (後に命令を書けない)。書かなければ最後の命令の次のフレームに足す |

- 各命令は、明示したフレームの番号の `Gui.Headless.At n` になる。数は 10 進の整数 (`wait`・`repeat` の数は 0 以上。`x`・`y` は負でもよく、窓の外の位置になる)。`repeat` の命令は `;` で分け、`close` と設定の語は入れられない (`repeat: <語> cannot be repeated`)。
- どの命令も 1 フレームに事象を 1 つしか入れない (`click` と `drag` は事象ごとに別のフレーム)。1 フレームに複数の事象を入れる命令はない。
- 位置は窓の画素で渡す。窓が論理の絵を倍率 1・左上 (0, 0) に置くなら、台本の画素が論理の画素になる。
- 誤りの文: 引数の数が違う `usage: press X Y` (`release`・`move`・`click` も同じ形)・`usage: drag X1 Y1 X2 Y2`・`usage: wait N (N >= 0)`・`usage: repeat N COMMAND; COMMAND ...`・`usage: close`、数でない引数 `<命令>: the arguments are numbers`、`unknown command <語>`、`repeat: an empty command`。

**試験**: `Game.Script` の `tests { }` (`cirka test` が、このモジュールを取り込む app の試験とともに動かす。ソリティアの `solitaire-headless` が取り込む) と、`tests/cirkalang/run/v010/game_script.cirka` (すべての命令・`repeat` の規則・足した `close`・設定の行・すべての誤りを、窓なしで `Cue` の列として印字し、期待は規則から手で書く)。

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
- 作ったもの (`Game.Font`、ADR-397): 字形はこのライブラリのために、文字の行で 1 字ずつ描いた。
  - インクは列 1〜5 に置き、列 0・6・7 は空ける (並べた字の間は 3 画素)。
  - 大文字・数字・記号の多くは行 0〜6、小文字は行 2〜6 (上に伸びる部分は行 0 から)。
  - 行 7 は、`g j p q y` の下に伸びる部分と、`,`・`_` だけが使う。次の行の字との間が 1 行あく。
  - `0` は斜めの線で `O` と、`1`・`l`・`I` は形で分ける。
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
- 作ったもの (ADR-397): 記録は固定の大きさの輪 (`Data.Array`)。百分位は並べた時間の最近順位 (`ceil(p·n / 100)` 番目)。捨てた刻みと切った時間は U3 まで 0 (§4.5)。時刻を測るのは `Game.Run` を使う側で、`Game.Stats` は値を受け取るだけ。

## 8. 試験 (ADR-393)

1. **論理の単体**: コアと共通の層の純粋な関数を `test` のブロックで試す。新しいコアは、台本の入力からの状態の列、当たりの判定の境目 (触れる・触れない・すり抜けない)、弾の模様 (時刻 t の位置)、面の端と落下、点数を試す。`Game.Step` の性質 (§5.4)。
2. **場面の単体 (どのゲームも必須)**: 代表の場面について、`view` が作る描くものの列 (各描くものの位置・絵の番号・描く順) を、ゲームの規則から手で書いた期待と比べる。
   - 画素の比較 (3) は、CPU の参照と GPU が同じ `Scene` を使うので、場面が間違っていても (札が違う場所にある、重なりの順が違う) 見つけられない。これを補うための試験である。
   - 例: ソリティアの配り直しの直後の場に、場札の列ごとの x と y、重なりの順、伏せた札の絵が、規則から計算した値どおりに並ぶこと。
3. **再生の app (新しい 3 本)**: 台本の入力を読み、n 刻み動かして、状態の要約とハッシュを出す。Vulkan を使わないふつうの app のケースなので、memcheck の対象になり、Windows でも動かせる (§10)。
4. **画面なしの画素の比較** (`requires: vulkan`、CI は lavapipe): `Game.Test` の CPU の参照の描画 (最近傍、アルファの合成) と、GPU で描いて読み戻した絵を `comparePictures` で比べる。期待の出力は文字 (参照の絵のハッシュ、代表の画素、比較の結果) で、PNG は git に入れない。同じ参照の描画を Mac の実機でも使う。
   - **差の許し (ADR-398)**: 混ぜた画素 (テクセルのアルファ × 描くものの色のアルファが 0 でも 255·255 でもない描くものがある画素。場面から決め、結果からは決めない) だけ 1、ほかは 0。`Game.Test.agreement` が、全体を許し 1 で、混ぜた画素の外を許し 0 で比べる (`vulkan_sprites` と同じ 2 つの比較)。
   - 理由: GPU は、色 × テクスチャとアルファの合成を浮動小数で計算し、最後に 1 回だけ整数に丸める。CPU の参照は `s` と `sa` を先に丸めるので、半透明の描くものが 1 枚だけ重なる画素では、差は 1 以下である (`s` と `sa` の丸めの誤差を合わせて 1 以下)。不透明な画素 (`sa = 255`) と透明な画素 (`sa = 0`) は、GPU でも `s` と下の色がそのまま残り、`t·x / 255` は半分にならない (255 は奇数) ので、最も近い値への丸め (Vulkan の浮動小数から UNORM への変換) で同じになる。許しを全体で 1 にすると、不透明な部分の 1 画素のずれ (切り方やテクスチャ座標の誤り) が見えなくなる。
   - **半透明が重なる画素**: 半透明の描くものが 2 枚以上重なると、下の色に残った差の上に次の丸めの誤差が足されるので、差が 2 になりうる。U1a の画素の比較は、半透明の描くものを重ねない場面だけを使う (`game_pixels` は、どの画素も半透明は 1 枚まで)。弾幕やエフェクトでは重なるので、U5 (FEAT-0342) の前に、CPU の参照を `s` と `sa` を先に丸めず最後に 1 回だけ丸める式に変えるか、重なりの枚数に応じて許しを広げるかを決める。
   - 確かめること (`game_pixels`): (i) 比較の結果。(ii) GPU の絵の帯の画素 (`Viewport` から決める) がすべて `(0, 0, 0, 255)` であること。黒でない画素の数 (0 のはず) と帯の画素の数を出す。(iii) 切れた描くものの、絵の縁の内側の画素が、手で決めた値であること。(iv) 参照の絵のハッシュ。ハッシュは、この文書の規則から書いた Python のモデル (git の外) で計算し、実行の結果から写さない。
   - 場面: 描く順の一番上の描くものが、左・右・上・下の 4 つの縁から帯にはみ出す (14×10 の枠を (−1, −1) に置く)、反転 (FlipX・FlipY・FlipXY)、倍率 2 と 3、全部が帯の上の描くもの、半透明の描くもの。
5. **リーク 0**: すべてのケースで有効 (既定)。長い回し (例: 画面なしで 10000 刻み) のケースで、フレームごとのリークを見つける。チェスの探索はスレッドを使わず、フレームに分けて `update` の中で進める (§12.1.2、ADR-410)。スレッドを使うものを足すときは、終わる前に合流させる (apps のハーネスは「leak check skipped: N threads」を失敗にする)。
6. **フレームの時間**: `Game.Stats` の値を報告する。CI の画面なしの値は目安で、門にはしない (lavapipe は CPU で描く)。
7. **IR の門**: `lib/cirkalang/game/` が新しいので、5A の単位ごとの IR の比較で、これを使わない既存のプログラムの IR が変わらないことを確かめる。
8. **apps のハーネス**: 画面なしの GUI のケース (`Gui.Headless` の台本で動かす) を書けるように、U1a でハーネスを広げる (`tests/apps.rs`、18 §1.2)。
9. **スプライトの数のベンチ** (U1b): 画面なしで 2000 個と 5000 個のスプライトを、フレームごとの `setSprites` で描き、1 フレームあたりの CPU の時間を測る。弾幕 (FEAT-0342) の危険を先に測るためのもの。
   - **置き場: `bench/sprites/main.cirka`、`ci-bench` で測る。** apps のケースにしない理由: apps のハーネスは標準出力と標準エラーの両方を期待のファイルと比べ (`.stderr` がなければ空であること)、通ったケースの出力は CI のログに出ない。時間の行を出す場所がなく、期待の出力に時間を入れることもできない。さらに apps の実行は debug のランタイムのリーク検査と valgrind の下で動くので、時間に意味がない。`ci-bench` は `-O2` とリリースのランタイムで作り、標準出力が決まっていれば時間を標準エラーに出せる。
   - **何を測るか**: 窓 (320×240、倍率 1) の 1 つの `Gui.loop` を、`Gui.Headless` の空の台本 (入力の合図なし。台本の事象の扱いを測りに入れない。BUG-0335 で直すまでは、後端が残りの合図の列を毎フレーム走査していた) で回す。プログラム自身が 120 フレームで終わらせる。前半 120 フレームは 2000 個、後半 120 フレームは 5000 個。個数ごとに、毎フレーム: 場面 (`i` 番目の描くものは絵 `i mod 4`・層 `i mod 3`・位置が `n` で動く) → `Game.Scene.sprites` → `Vulkan.setSprites`。描くものは毎フレーム全部動くので、使い回せるものがない。描画の段 (`drawSprites`) は返さない (描く段階と待ちを測りに入れない)。ただし `setSprites` は、ステージングのバッファへの書き込みと、その複写の提出と待ちを中に持つので、これは測りに入る。
   - **測り方**: 単調な時計 (`Std.Time.monotonic`、`Cap Clock`) で、場面からスプライトまで・`setSprites`・その合計の 3 つをフレームごとに計り (マイクロ秒)、個数ごとの `Game.Stats` (大きさ 120 の環) に入れる。標準エラーに `bench: sprites <個数>, <何> (us): median …, p99 …, max …, frames over 16667: <数>` の行を 3 × 2 本出す。`scripts/bench-compare.sh` が `bench: ` で始まる行を、木ごとにログに書く。時間は標準出力に出さない。
   - **標準出力 (期待)**: 個数ごとの最後のフレームのスプライト (`Game.Scene.sprites` の列) の 32 ビットの FNV-1a の値の 2 行。`bench/sprites/expect` に、この文書の規則 (§6 の `spriteOf`、`ordered` の安定な整列、位置は `(7i + 5n) mod 300`・`(13i + 3n) mod 220`) から書いた Python のモデルで求めた値を書く。実行から写していない。`bench-compare.sh` は、`expect` のある題材の出力がそれと違えば失敗にする。
   - **ci-bench の使い方**: 基準のコミットにこの題材がなければ「no-base」になり時間が出ない。基準にはこの題材を含むコミットを選ぶ (同じ木との比で、絶対値を読む)。callgrind は走らせない (`bench/sprites/ir.skip`。GPU を開く題材の命令数はドライバの起動で決まる)。ハードウェアの GPU がない lavapipe (CPU で描く) の値であり、描画の費用は含まない。
   - **測る区間の確かめ**: `let sp = Sc.sprites …` は純粋な式なので、最適化が時計の 2 回目の読みの後へ動かすと、場面からスプライトまでの時間が 0 に近くなり、その分が `setSprites` に入る。`bench/sprites/llvm.keep` で `ci-bench` の成果物の `ir/` に LLVM の IR (最適化の前と後) が残るので、スプライトを作る計算が 1 回目と 2 回目の読みの間にあることを、時間の値ではなくこの IR で確かめてから値を写す。
   - **値** (ci-bench 52268170302。値は head の側で、基準も同じ木。CI の機械の lavapipe の値で、実機の GPU ではない): 1 フレームあたりのマイクロ秒で、中央値・p99・最大の順。場面を作る費用 (`sceneAt`・整列・`spriteOf`) を含み、描画は含まない。
     - 2000 個: 場面からスプライトまで 535・629・642、`setSprites` 662・776・1129、合計 1196・1352・1758。
     - 5000 個: 場面からスプライトまで 1639・1758・2042、`setSprites` 1993・2147・3044、合計 3634・3904・5087。
     - 16667 マイクロ秒を超えたフレームは、どちらの個数でも 0。
     - 基準も同じ木なので、中央値の違い (5000 個の場面からスプライトまでで 1639 と 1675、約 2 %) が揺れの目安になる。
     - 5000 個の合計は、中央値 3.6 ミリ秒・最大 5.1 ミリ秒で、1 フレーム (16.7 ミリ秒) の約 22 % と 31 %。弾幕 (FEAT-0342、U5) では、この上に更新と描画が加わる。
     - IR: 計る関数は `_C18main$lam110$lam111` に展開されている。場面からスプライトまでの呼び出しは、最適化の前 (`.ll`) と後 (`.opt.ll`) のどちらでも、時計の 1 回目と 2 回目の読みの間にある。

## 9. 規則 (ADR-394)

### 9.1 引数は 8 個以下

- スプライト 1 個ごと、描くもの 1 個ごとに呼ぶ関数は、引数を 8 個以下にし、多いものは記録で渡す。
- macOS arm64 では、9 個目からの引数が `@cirka.xargs` (スレッドの領域) を通る (ADR-389)。その費用は BUG-0334 で測った (揺れを超える遅れは見つからなかった。この節の最後の項目と 16-performance.md §4.3)。規則は、測る前に決めたとおり残す。
- 既存の `Vulkan.Sprite` の構成子 `MkSprite` は、欄が 9 つある (`Float` が 8 つと `Rgba`)。場面からスプライトへの変換でこれを作る部分が、arm64 で `@cirka.xargs` を通っていないかを、U1b の逆アセンブルで見る。
  構成子を作ること自体は確保で、呼び出しではないので、領域を通らない。通りうるのは、変換の関数 (`spriteOf`・`placed`) のワーカーが、記録の欄をほどいて 9 個以上の引数を取る場合である。`tests/targets.rs` の `scene_sprites_and_the_overflow_area_on_aarch64` が、`tests/cirkalang/run/v010/game_scene.cirka` を aarch64-apple-darwin 向けに -O2 で作り、変換の MIR の関数の引数の数と、最適化の後の IR で `@cirka.xargs` を使う関数を `[tailcc-xargs]` の行に出す (結果の記録で、規則の検査ではない)。
- 8 個の規則は、ソースの関数の引数の数で見る。特殊化は捕まえた値を引数に足すので、規則を守った関数でも arm64 で溢れることがある。U1b の `game_scene` では、`Prelude.map` を特殊化した `map$f6$w$w` と `map$f8$w$w` が、それぞれ `@cirka.xargs` に 2 回書いて 2 回読む (`[tailcc-xargs]` の行)。
- その費用の基準: BUG-0334 の 1 回あたりの差 (A と B の大きいほう) に 5000 を掛け、1 フレーム (16667 µs) の 1 % (167 µs) を超えるか (1 回あたり約 33 ns が境)。超えたら、何を捕まえたかを MIR で調べる単位を起票し、U5 の前に直す。結果 (2026-12-28): 1 回目の A の 0.526 ns で 2.6 µs、合わせた値の 95 % の範囲の上の端の約 0.9 ns で約 4.6 µs。どちらも 167 µs よりずっと小さいので、単位は作らない。

### 9.2 アクションの位置と速さは整数の副画素

- シューティング 2 本とアクションは、位置と速さを整数の副画素 (例: 1/256 画素) で持つ。x86-64 と arm64 で結果がビットまで同じになり、再生の結果を OS の間で比べられる。
- `Float` は、描画の直前の変換だけで使う。

### 9.3 窓の app と画面なしの app の共通の規則 (U1b)

7 本のゲームの app (チェスの GUI と後のゲームを含む) は、次の 3 つに従う。

1. **`gui/sdl` の app は検証の層を要求しない。** `Vulkan.options` ではなく `Vulkan.MkOptions "<名前>" False` で設定を作る。`Vulkan.options` は検証の層を要求し、層がなければ `Invalid "the validation layer VK_LAYER_KHRONOS_validation is not installed"` で起動に失敗する。MoltenVK に層はなく、利用者の機械にも普通はない。検証は `gui/headless` の app (CI の lavapipe。`Vulkan.options`) と画面なしの試験が受け持つ。`tests/cross_build.rs` の `the_windowed_game_apps_never_ask_for_the_validation_layer` が、`apps/**/gui/sdl/src/Main.cirka` のどれも (注釈を除いて) `Vk.options` を持たず、`MkOptions … False` で作ることを静的に確かめる。
2. **`gui/sdl` と `gui/headless` の台本の実行は、`Game.Run.withEnvironment` を通す。** `CIRKA_GAME_FRAMES` (そのフレーム数で窓を閉じる) と `CIRKA_GAME_PNG` (最後のフレームの PNG の書き先) で、人のいない確認ができる (§10)。変数は `.env.sample` に空の値で書いてある (空は設定しないのと同じ。他の変数の「`VAR=` は使わない」と同じ規則で、compose が `.env` をコンテナに渡しても、ゲームは変わらない)。引数 (シードなど) は変えない。
3. **`gui/headless` の app は、論理の大きさの CPU の参照の絵を PNG に書く方法を持つ** (ソリティアは §12.1.1 の `reference`)。GPU を使わず、窓の app の既定のシードと引く枚数で同じ配りの絵が得られる。

## 10. 対象の OS と Windows の完了の条件 (ADR-393 の一部)

- 開発と CI は Linux の画面なし。macOS は、実機 (遠隔、`scripts/mac-gui-smoke.sh` の仲間) で窓・入力・音を確かめる。
- Windows は、今の遠隔の規則では窓を確かめられない (15 §3.4、21 §8.3、FEAT-0290: ssh から起動したプログラムは利用者の画面に出ず、出すには作業ディレクトリの外に書く登録が要る)。
- **5A の Windows の完了の条件は、次の 3 つだけ**とする。
  1. 規則と状態 (コアと再生の app) が、Windows でも Linux と同じ出力を出す。Windows 向けの試験の実行ファイルに入れ、`scripts/win-run-tests.ps1` で動かす。アクションの 3 本は整数の副画素なので、ハッシュまで同じになる。
     - 一覧への足し方 (U1b-4): `ci-cross: windows-tests` の `scripts/build-win-tests.sh` が、`apps/games-core/*/cui` のプロジェクトを (名前を書かずに探して) 2 回作る (今はソリティア・チェス・ローグライク・麻雀): `bin/<ゲーム>_cui.exe` を release のランタイムで、`bin/<ゲーム>_cui-debug.exe` を debug のランタイムで (煙の試験の `-debug` と同じ)。各 app の `tests/cases/` の 1 ケース (`<ケース>.args` の 1 つ) が、`scripts/win-cui-manifest.sh` によって、実行ファイルごとにマニフェストの 1 行 `<ゲーム>_cui-<ケース>` と `<ゲーム>_cui-debug-<ケース>` になる。
       - **各ケースを 2 つのランタイムで動かす理由**: 漏れの報告 (`objects leaked`) は debug のランタイムだけが出し (`cfg!(feature = "debug-rt")`)、apps のハーネスも debug のビルドでケースを動かす (`builds.debug()`)。release の行は、最適化したコードの出力を確かめる。2 つの名前は重ならない (`debug-` で始まるケースの名前は拒む)。
       - 期待の出力は `.stdout` の写し。`.stdout` のないケースは空のファイル (apps のハーネスは、無い `.stdout` を「出力は空」と読む。今は、引数の誤りで終了コード 2 のケースが 12 本ある)。終了コードは `.exitcode` (無ければ 0)、標準入力は `.stdin` (無ければなし)、引数は `.args` の行を空白でつないだもの。
       - 引数が空・空白・引用符を含む、または `-` だけのケースは、マニフェストに書けないのでビルドを失敗させる (今は 0 本)。
       - **Windows が比べるのは、標準出力と終了コードだけ**。`.stderr` のあるケースも、標準エラーは比べない (実行は `results/` に残し、親が `.stderr` と比べる)。ただし、標準エラーに `objects leaked` または `leak check skipped` の行があれば、`win-run-tests.ps1` は `_cui-` のケースを失敗にする (apps のハーネスの規則と同じ。`runtime-*` と煙の試験の結果は変えない)。漏れの報告を出すのは debug のランタイムだけなので、規則が働くのは `<ゲーム>_cui-debug-<ケース>` の行だけである (規則の文字列は両方の名前に同じ `_cui-`)。
       - Windows と同じには動かせないケースは、マニフェストに入れず、コメントの行 `# skipped <名前>: <理由>` とビルドのログに残す: `.environ` (ランタイムは 1 ケースごとの環境変数を渡さない)・`.setup/`・`.files/` (作業のディレクトリは空で始まり、ファイルは調べない)・`.opts` の `requires:` と `signal: ok`・引数か期待の出力に `${...}` の置き換えがあるもの。今は 0 本。マニフェストの行と `# skipped` の行の和が、`tests/cases/` のケースの数 (ファイルから数える) と等しいことを、実行ファイルごとに `win-cui-manifest.sh` が、ゲームごとに (release の名前 + debug の名前 + `# skipped` の行 = ケースの数の 2 倍、名前は完全に一致させる。接頭辞 `<ゲーム>_cui-` だけでは debug の名前にも合う) `build-win-tests.sh` が確かめ、合わなければ失敗する。
       - `dungeon/starve` の `.opts` (`timeout: 120`) は、Linux の valgrind の余裕のための値。実測 (CI の全体の実行 52280359725 の apps のログの `[apps-time]` の行): `dungeon/starve` は debug の実行が 0.0 秒、valgrind の実行が 1.9 秒。CUI のどのケースも debug の実行は 0.0〜0.1 秒で、valgrind の実行で最も長いのは 4.4 秒。Windows の上限 60 秒に十分収まるので、ケースは残し、マニフェストの時間の列は足さない。
       - `check-cross-artifacts.py --tests` は `bin/<ゲーム>_cui.exe` と `bin/<ゲーム>_cui-debug.exe` (`CUI_GAMES` の各ゲーム) を必須にし、他の `bin/*.exe` と同じく、コンソールの PE で C ランタイムの DLL を取り込まないことを確かめる。
  2. GUI の実行ファイルが Windows 向けに作れ、取り込む DLL (`SDL3.dll`・`vulkan-1.dll`) と記号が想定どおりである。CI で PE の取り込みの表を静的に確かめる (実行はしない)。
     - 一覧への足し方 (U1b): `ci-cross: windows-tests` の `scripts/build-win-tests.sh` が、`apps/games-core/solitaire/gui/sdl` を `tests-win/gui/solitaire_sdl.exe` に、見本と同じ `SDL3.lib`・`vulkan.lib` でリンクする。`scripts/check-cross-artifacts.py --tests` は、この実行ファイルを必須にし (`GUI_GAMES`)、`SDL3.dll` と `vulkan-1.dll` を取り込むこと、C ランタイムの DLL を取り込まないこと、`vulkan-1.dll` から取り込む関数がローダの輸出するものだけ (核の関数と `VK_KHR_surface`・`VK_KHR_swapchain` の 10 個) であること、`SDL3.dll` が隣にあることを確かめる。後の単位のゲームは、この一覧 (`GUI_GAMES` とスクリプトの 1 ブロック) に足す。
     - macOS: CI のクロスのジョブは、プログラムをリンクしない (Mac で `cirka` がビルドする)。`scripts/mac-gui-smoke.sh` が `solitaire_sdl` の名前で、同じ引数 (`-L` と rpath) で作り、名前を指したときだけ動かす。CI は動かさない。動かし方は下の「Mac の無人の確認」。
     - Windows の窓は確かめない (取り込みの表だけ)。
  3. 同じ GUI のコードが、Linux の画面なし (lavapipe) と Mac の実機 (MoltenVK) で動く。窓・入力・音の OS の差は SDL3 が吸収するが、Windows で同じように動くことの証明にはならない。
- 5A の最終の報告には、**「Windows の窓は未確認」** と書く。窓・入力・実機のドライバでの描画・音・フレームの時間は、確かめていないこととして報告する。残る危険は、DLL の置き場所、SDL3 の Windows の層と実機のドライバの組み合わせ、時計の精度。
- 所有者に手動で確かめてもらう手順の表 (7 本、各 10 分ほど: 起動・操作・音・終了) は U8 で用意するが、**任意** であり、完了の条件ではない (人が遊んで確かめるのは、この任意の表と `solitaire_play` だけ)。タスクスケジューラを使う確認は、遠隔の規則を変えるので 5A に入れない。

### Mac の無人の確認 (U1b、U8 の 7 本も同じ形)

Mac の前に人はいない。窓を閉じるのを待つ形 (終了コード 0 は人が閉じたとき) では合格しないので、窓の app が自分で閉じ、自分の絵を残す (§9.3)。

- `sh scripts/mac-gui-smoke.sh WORK ARTIFACT solitaire_sdl`:
  - `solitaire_sdl` (窓の app) を `CIRKA_GAME_FRAMES=180` と `CIRKA_GAME_PNG=<実行のディレクトリ>/solitaire_sdl.png` で動かす。時間の上限は 120 秒。終了コード 0 と PNG があることで合格。PNG は `results/` に写す。検証の層は要求しない (§9.3)。
  - 続けて `solitaire_reference` (画面なしの app の `reference`、§12.1.1) を、同じシードと引く枚数 (どちらも既定) で動かし、CPU の参照の PNG を `results/` に写す。**2 つの絵の比較はスクリプトではしない** (違っても失敗にしない)。比べるのは、回収した後で Mac の外でする。窓の絵は的の画素の大きさ (窓の倍率と HiDPI の分だけ参照より大きいことがある) で、参照は倍率 1 の論理の大きさ (320 × 272)。
  - 人が遊ぶ実行は `solitaire_play` に残した (名前を指したときだけ。窓を閉じると終了コード 0。上限 300 秒)。
- **確かめること**: ソリティアが本物の Mac で作れ、窓を開き、180 フレームを描き、読み戻した絵が正しい (参照と比べる)。
- **確かめないこと**:
  - 窓が本当に画面に見えていたか (絵は描画の的から読む。画面からではない)。
  - マウスで遊べるか。
- 人が遊んで確かめるのは任意のまま (上) で、完了の条件ではない。U8 の 7 本も同じ形で (`CIRKA_GAME_FRAMES`・`CIRKA_GAME_PNG`、各ゲームの参照の絵)、同じ「確かめること・確かめないこと」を書く。

## 11. 単位と順番 (ADR-395)

実装の担当は既定で 1 体。U0 と U1 の消費を測ってから、2 体にするかを決め直す。1 つの単位の CI は、絞り込んだ実行を 2〜3 回と、最後の全体の実行を 1 回にする。

| 単位 | 中身 | チケット |
|---|---|---|
| U0 | 文書: 11-roadmap.md の Phase 5 の節、この設計書、ADR、チケット | FEAT-0337 |
| U1a | 共通の層の最小 (`Game.Def`・`Input` のマウス・`Scene`・`Art`・`Font`・`Run` (`PerFrame` だけ)・`Test`・`Stats`)、ソリティアの GUI、画面なしの試験、apps のハーネスの画面なしの GUI のケース | FEAT-0338 |
| U1b | スプライトの数のベンチ (画面なし、2000 と 5000 個、1 フレームの CPU の時間)、クロスビルドの一覧への追加と Windows の取り込みの表の静的な確認、最初の Mac の確認 (ソリティアを本物の窓で。無人: 180 フレームを描いて最後の絵を PNG に書き、画面なしの参照と比べる。§10)、BUG-0334 | FEAT-0338 |
| U2 | チェスの GUI。駒の自作の絵、マウスでの指し手、成り。探索がフレームを止めないこと | FEAT-0339 |
| U3 | 固定画面のシューティング (新しいコアと再生の app と GUI)。`Game.Step`・`Game.Synth`・`Game.Random`・キーとパッドの割り当てを足す | FEAT-0340 |
| U4 | ローグライクの GUI。タイルの地図、視界、ログの文字 | FEAT-0341 |
| U5 | 弾幕シューティング。弾の模様を時刻の純粋な関数にする。多数のスプライトと当たりの判定の速さ | FEAT-0342 |
| U6 | 横スクロールのアクション。タイルとの当たり、重力と跳躍、画面の追いかけ、自作の面のデータ | FEAT-0343 |
| U7 | 麻雀の GUI。牌 34 種と裏の自作の絵、手牌・河・鳴き・リーチ・点数の表示 | FEAT-0344 |
| U8 | 5A の統合・最終の検証・報告。Mac で 7 本の実機の確認 (U1b と同じ無人の形、§10)。Windows の完了の条件 (§10)。報告書 | FEAT-0345 |

- 順番の考え方: 既存のコアの GUI と新しいコアを交互にし、共通の層の部品は、初めて要る単位で足す。麻雀は UI の量が一番多いので、共通の層が固まってから行い、必要なら 2 つの単位に割る。
- 最初のゲームをソリティアにする理由: コアがあり (974 行)、7 本の中で一番小さい。入力はマウスだけで、時間の刻みも音も要らない。それでも、素材 → 絵の集まり → 場面 → 描画 → 読み戻しの比較 → Mac の実機 → Windows のビルドの流れを端から端まで通せる。弾幕の数の危険は、U1b のベンチで先に測る。
- U1 を U1a と U1b に分ける理由: 共通の層とソリティアは、画面なしの試験だけで閉じられる。ベンチ・クロスビルド・Mac の実機・BUG-0334 は、遠隔と CI の待ちが多く、別の区切りにしたほうが、U1a を早く統合できる。FEAT-0338 の作業内容は、2 つのチェックボックスの群に分ける。
- Mac の確認は U1b・U4 の後・U8 の 3 回にまとめる。どれも人のいない形 (§10 の「Mac の無人の確認」)。Windows で動かすのは U1b の後と U8 の 2 回。

### 11.1 BUG-0334 の測り方 (U1b)

[BUG-0334](../tasks/bugs/BUG-0334-arm64-tailcc-overflow-area-cost-unmeasured.md) の測るプログラムは `bench/tailcc-xargs/` に置く。

| プログラム | 中身 | 溢れる引数 |
|---|---|---|
| A | 10 個の `Int` (回数と値 9 個) を取る 2 つの関数が、値を回しながら互いを末尾で呼び、合わせて 2 億歩進む (1 歩に値を混ぜる計算 2 回)。1 歩ごとに `@cirka.xargs` への書き込みと読み込みがある | 2 |
| B | 10 個の `Int` (深さと値 9 個) を取る木の形の再帰 (fib の形)。呼び出しと戻りの両方を含む | 2 |
| C | 基準。A と同じ形を 8 個の `Int` (回数と値 7 個) でする | 0 |
| D (任意) | A を回数と 10 個の `Float` でする (`%` は `fmod` の呼び出しになるので使わず、重みの和が 1 の平均) | 2 |

- A を互いに呼ぶ 2 つの関数にしたのは、自己の末尾呼び出しが、LLVM より前にコード生成でループになる (FEAT-0066) からである (U1b で分かった。初めの案は自分を呼ぶ 1 つの関数だった)。1 つの関数では、呼び出しも `@cirka.xargs` も残らず、費用がないという誤った結果になる。2 つの関数は、Core のインライン化 (ラッパーだけが呼ぶワーカーを、写しの数 n と大きさ size が `(n − 1) × size ≤ 500` のあいだ呼び出し元に写す) で 1 つにならないように、`main` から 3 回ずつ呼ばれ (n = 4)、1 歩に計算を 2 回して大きくした (CI の 1 回目で、A と C が 1 つになってループになった。BUG-0334 のメモ)。`tests/targets.rs` の `tailcc_xargs_programs_use_the_overflow_area_on_aarch64` (CI の misc の組) が、今のコンパイラで aarch64-apple-darwin 向けに -O2 で作り、LLVM の最適化の後の IR で、A・B・D の熱い関数が `@cirka.xargs` に書き込んで読み込むこと、C が使わないこと、A・C・D の 2 つの関数がどちらも残り互いを `musttail` で呼びループ (ブロックの閉路) がないこと、B が自分をちょうど 2 回呼ぶこと、熱い関数が相手のほかに何も呼ばないこと、浮動小数点の演算に `contract`・`fast` の印も積和の融合もないことを確かめる。clang の出すアセンブリでも、TLV の読み (`@TLVPPAGE`) と相手への分岐 (`b`) を確かめる。オブジェクトの逆アセンブルでの読み書きの確認は、Mac (`otool -tV`) に残す。短い実行の検査値は `tests/bench.rs` の `tailcc_xargs_programs` が Linux x86-64 で確かめる。
- 初めの案の注意: A を自己の末尾呼び出しにすると、LLVM が単なる繰り返しに変える (末尾再帰の除去) 可能性もある。そうなると溢れる引数が `@cirka.xargs` を通らなくなり、費用がないという誤った結果になる。そのため、時間を測る前に、修正の後のコンパイラの IR と arm64 の逆アセンブルで、熱い部分が `@cirka.xargs` を書き読みしていることを確かめる (A・B・D)。していなければ、本物の呼び出しが残る形に変える。例: 互いに末尾で呼ぶ 2 つの関数で、どちらも大きすぎてインライン化されないもの (`tests/cirkalang/run/v010/stack_args_c_tail_call.cirka` の `stamp` と同じ)。B は、インライン化で再帰の形が変わっていないことを確かめる。C は、両方のコンパイラの IR と逆アセンブルが同じでなければならない。
- 比べる相手: f6a8ba19 (修正) とその親 6ee8e541。CI の `ci-cross: macos-runtime` と `ci-shards: none` で 2 回作る (成果物 `cross-macos`)。
- 測り方は BUG-0334 のとおり (Mac の実機で `scripts/remote.sh`、作業ディレクトリの中だけ、前後を交互に 11 回ずつ、中央値の比)。時間の前に、両方の版の `otool -tV` で形が同じこと (インライン化もループもないこと) を確かめる。片方だけが違えば測らない。比のほかに 1 回あたりの差 `(後 − 前) / 回数` (ns) も記録する (回数は A・C・D が歩の数、B が呼び出しの数 `2 F(d + 1) − 1`)。比は本体の重さで薄まるので、ゲームの中の費用の見積もりには差を使う。
- 判断: A か B の遅れが 3 % と C の揺れの大きいほうを超えたら、直す案を別のチケットにする。超えなければ BUG-0334 を閉じ、16-performance.md に値を書く。§9.1 により、5A の進み方は結果に左右されない。

## 12. 7 つのゲーム

### 12.1 既存のコアの GUI 版 (ソリティア・チェス・ローグライク・麻雀)

- コアは変えず、`Text`・`View` など CUI のモジュールは使わない。`<game>/gui/` が、コアの状態と規則の関数を呼び、`view` で場面を作り、マウスやキーを規則の入力に変える。
- 規則は伝統的なもので、権利はない。絵・名前・見た目は自作する (18 §1.1)。
- ソリティア (FEAT-0338): 入力はマウスだけ。札の自作の絵、場と山と捨て札の配置、ドラッグか 2 回の押下による移動、勝ちの表示。
  - 作り (FEAT-0338 の第 2 部 (b)、ADR-399) は §12.1.1。
- チェス (FEAT-0339): マウスでの指し手、成りの選択、駒の自作の絵。エンジンの探索がフレームを止めないこと: スレッドを使わず、根の手を 1 フレームに 1 つずつ探す (ADR-410)。
  - 作りは §12.1.2。
- ローグライク (FEAT-0341): タイルの地図、視界、ログの文字、キーの割り当て (U3 の割り当てを使う)。
- 麻雀 (FEAT-0344): 牌 34 種と裏の絵、手牌・河・鳴き・リーチ・点数の表示。UI の量が最大。

#### 12.1.1 ソリティアの GUI (FEAT-0338、ADR-399)

**プロジェクト** (`apps/games-core/solitaire/gui/`)

| パス | パッケージ | 中身 |
|---|---|---|
| `gui/` | ライブラリ `solitaire-gui` (`solitaire = { path = ".." }`) | 名前空間は `SolitaireGui` (`crates/cirka/src/package.rs` の `namespace_of`: パッケージ名の PascalCase。依存のモジュールはその名前空間の中になければならない)。`SolitaireGui.Layout` (配置と当たりの規則)・`SolitaireGui.Art` (絵と絵の集まり)・`SolitaireGui.Table` (状態・`update`・`view`・`Game.Def`・場面の単体の試験)・`SolitaireGui.Args` (2 つの app が共有する引数 `[SEED [DRAW]]` の読み: 既定のシード 1・引く枚数 1) |
| `gui/headless/` | app `solitaire-headless` (`solitaire`・`solitaire-gui` に依存) | `Gui.Headless` の `main`。台本を標準入力から読む (`Headless.Script`、下)。引数 `pixels` で画素の比較 (`Headless.Pixels`、下)、引数 `reference` で CPU の参照の絵の PNG (`Headless.Reference`、下)。台本の実行は `CIRKA_GAME_FRAMES`・`CIRKA_GAME_PNG` を受ける (`Game.Run.withEnvironment`、§9.3)。検証の層は要求する (`Vulkan.options`) |
| `gui/sdl/` | app `solitaire-sdl` (`solitaire-gui` に依存) | `Gui.Sdl` の `main`。引数はシード (既定 1) と引く枚数 (1 か 3、既定 1)。**検証の層は要求しない** (`Vulkan.MkOptions "solitaire" False`、§9.3)。`CIRKA_GAME_FRAMES`・`CIRKA_GAME_PNG` を受け (`Game.Run.withEnvironment`)、`CIRKA_GAME_FRAMES` が誤りなら終了コード 2、最後の絵が書けなければ 1。Linux ではリンクしない (`tests/build.opts` の `link: no`、18 §1.2)。Windows 向けは `build-win-tests.sh` が `solitaire_sdl.exe` にリンクし、取り込みの表を静的に確かめる (§10) |

- `main` は小さく、後端・窓・シェーダ (`Game.Shaders`)・`Game.Run` の呼び出しだけを持つ。
- コア (`solitaire` の `src/` と `cui/`) は変えない。手はすべてコアの `Session` の `play` (中は `applyMove`) にかけ、GUI は規則を書き直さない。コアが断った理由 (`Blocked`) をそのまま状態の行に出す。
- `update` は時刻にも刻みの数にも依らない (`PerFrame`、§4.4)。音の合図は出さない。

**配置** (論理の画素。原点は左上)

- 論理の解像度は **320 × 272**。
- 札は **32 × 44**。列 `c` (0〜6) の左は `x_c = 12 + 44 c` (12・56・100・144・188・232・276。札の間は 12、左右の余白は 12)。
- 上の段は `y = 8`:
  - 山札: 列 0 の `(12, 8)`。札があれば裏、なければ空の枠。
  - 捨て札: 列 1 の `(56, 8)` から。見せる枚数 `shown` は、引く枚数 (コアの `drawOf`) が 1 なら 1 枚、3 なら `min(3, 捨て札の数)`。見せる札は下のものから `(56 + 12 k, 8)` (`k = 0 … shown − 1`) に置き、一番上の札は `(56 + 12 (shown − 1), 8)`。捨て札がなければ何も描かない。
  - 組札: スート `s` (0 クラブ・1 ダイヤ・2 ハート・3 スペード、コアの番号) を列 `3 + s` の `(144 + 44 s, 8)` に置く。札があれば一番上の札、なければ空の枠とそのスートの大きな印 (枠の色)。
- 場札: 列 `c` の山 `c` は `y = 60` から。伏せた札の数を `d` として、下から `j` 番目 (0 から) の札の上端は `60 + 4 j` (`j < d`、伏せた札) と `60 + 4 d + 10 (j − d)` (表の札)。札のない山は `(x_c, 60)` に空の枠。
  - 一番長い山 (伏せた 6 枚と K から A までの表の 13 枚) の最後の札の上端は `60 + 24 + 120 = 204`、下端は 248 で、状態の行 (256) の上に収まる。縮める規則は要らない。
- 状態の行: `(4, 256)` に `Game.Font` の文字。コアか GUI が手を断ったときはその理由 (黄色)、ほかは `Moves: N` (白、`N` は `movesMade`)。理由は次に押すまで残る。一番長い理由 `That card does not fit on a foundation.` は 39 字 (312 画素) で、`x = 4` から 316 までに収まる。
- 勝ちの表示 (`won` のとき): 200 × 24 の帯の絵を `(60, 124)` に、`You won in N moves!` (`N` は `movesMade`) を白で `(160 − 4 · 字数, 132)` に (中央 160 に揃える)。
- 札 1 枚の描くもの (この順):
  - 表: 札の表 `(x, y)`、位の文字 `(x + 1, y + 2)` (`A 2 … 9 10 J Q K`、`10` は 2 字)、小さな印 (7 × 7) `(x + 24, y + 2)`、大きな印 (13 × 13) `(x + 9, y + 20)`。文字と印は白いインクの絵で、赤 (ダイヤとハート) は色 `(200, 32, 32, 255)`、黒 (クラブとスペード) は `(24, 24, 24, 255)`。
  - 裏: 札の裏 `(x, y)` だけ。表の札の重なりから見える 10 画素の帯に、位と小さな印 (行 2〜8) が入る。
- 描く順 (どれも層 0、列の順): 台の絵 `(0, 0)` → 山札 → 捨て札 → 組札 (0〜3) → 場札 (山 0〜6、各山は下から) → 状態の行 → 勝ちの表示 → ドラッグ中の札 (一番上)。ドラッグ中の札は、元の場所には描かない (その下の札か空の枠が見える)。
- 絵の集まりの絵の番号: 字形 0〜94 (`Game.Font`、空白が 0)、札の表 95、裏 96、空の枠 97、小さな印 98〜101 (スートの順)、大きな印 102〜105、勝ちの帯 106、台 107 (320 × 272)。`packAtlas 320` でこの順に詰める。
- 絵はすべて不透明か完全に透明の画素だけで、色はどれもアルファ 255。混ぜる画素がないので、画素の比較は全体を許し 0 で比べられる (混ぜた画素の数は 0、§8 の 4)。

**当たりの規則** (論理の画素 `(x, y)`。矩形は左上 `(l, t)`・幅 `w`・高さ `h` で `l ≤ x < l + w`・`t ≤ y < t + h`)

- 押す (`Press`) と、まず前の理由を消し、次の順に場所を探す。
  1. 山札の矩形 `(12, 8, 32, 44)`: コアの `DrawStock` (山札がなければ捨て札を返す。どちらもなければコアが断る)。
  2. 捨て札があり、一番上の札の矩形の中: その 1 枚のドラッグを始める。
  3. 組札 `s` の矩形 `(144 + 44 s, 8, 32, 44)` の中で、その組札に札がある: 一番上の 1 枚のドラッグ。
  4. 場札の列 `c` で、`x_c ≤ x < x_c + 32`: その山の札のうち、矩形 (32 × 44) が点を含む一番上の札 (下から数えて一番後のもの)。表の札なら、その札から山の上までのドラッグを始める。伏せた札なら何もしない。
  5. ほかの場所 (絵の外も) は何もしない。
- ドラッグは、元の場所・枚数・押した点と拾った札の左上の差 (`dx`, `dy`)・ポインタを持つ。押している間、拾った札の左上を `ポインタ − (dx, dy)` に、その上の札を 10 画素ずつ下に描く。
- 離す (`Release`) と、離した点の落とし先を次の矩形で決める: 山札 `(12, 8, 32, 44)`、捨て札 `(56, 8, 56, 44)`、組札 `s` の矩形、場札の列 `c` の `(x_c, 60, 32, 196)` (`y` は 60 から 255)。
  - 落とし先が元の場所なら、黙って戻す。
  - 落とし先がない (絵の外も) か、手のない組み合わせ (山札・捨て札への落とし、組札から組札へ): `Cards cannot go there.`
  - 場札から 2 枚以上を組札へ: `Only one card goes there.`
  - ほかはコアの手: 捨て札 → 場札 `WasteToTableau c`・組札 `WasteToFoundation`、場札 `a` (n 枚) → 場札 `b` `TableauToTableau a b n`・組札 `TableauToFoundation a`、組札 `s` → 場札 `c` `FoundationToTableau s c`。組札の矩形はどれでも「組札へ」で、どの組札に載るかはコアがスートで決める。コアが断れば、その理由。
  - どの場合も、ドラッグは終わり、手が通らなければ札は元の場所に描かれる。
- 取り消し (`Cancel`、焦点を失った) はドラッグを黙って終える。
- 2 回の押下 (選んでから落とす) は作らない。

**画面なしの `main` の台本** (標準入力、1 行に 1 つ。窓は 320 × 272 で倍率 1・左上 (0, 0) なので、台本の画素は論理の画素)

- 命令・フレームの数え方・`repeat` の規則・`close`・`script line N: …` の誤りは、ゲームによらない共通のもので、`Game.Script` が読む (§4.6。`Headless.Script` はこれを使う)。
- 設定の行 (最初の命令より前だけ。`Headless.Script` が読む): `deck <52 枚>` (CUI と同じ書き方、`AC 2C … KS`)、`seed <n>` (既定 1、`deck` があれば使わない)、`draw <1|3>` (既定 1)。配りはコアの `dealDeck` か `dealSeed`。設定の誤り (命令の後の設定、52 枚でない `deck`、`seed`・`draw` の引数) も `script line N: …` で、終了コード 2 で終える (窓を開かない)。
- 出力: 各フレームの `update` が記録したことを、起きた順に 1 行ずつ。
  - コアの手: `move N: <手>` (`N` は 1 から数えた手の番号。手は CUI の書き方で、山の番号は 1 から: `draw`・`wf`・`wt N`・`tf N`・`tt A B K`・`ft S N`)。
  - 断り: `refused: <理由>` (コアの理由か、上の GUI の 2 つ)。
  - 最後に `summary: won yes|no, moves N, banner yes|no, frames F` (`moves` はコアの `movesMade`、`banner` は最後のフレームの場面に勝ちの帯 (絵 106) があるか、`F` は描いたフレームの数)。
- 期待の出力は台本とコアの規則から書き、実行の結果から写さない。

**画素の比較** (`main` の引数 `pixels`): ライブラリの札の描き方 (`laidDraws`・`faceDraws`) と絵の集まりで作った小さな場面 3 つを、`Game.Test.gpuRender` で描き、`Game.Test.agreement`・`bars`・手で選んだ画素・参照の絵のハッシュを出す。どれも倍率 1 で上下左右に帯がある。

| 場面 | 論理 / 窓 | 中身 | 画素 × 描く数 |
|---|---|---|---|
| 重なった山 | 40 × 70 / 44 × 74 | 裏 2 枚 (4 画素ずつ)、ハートの 9 とスペードの 8 (10 画素) | 約 3.3 万 |
| ドラッグ | 48 × 80 / 50 × 82 | クラブの K の上にハートの Q とスペードの J | 約 4.9 万 |
| 勝ち | 120 × 32 / 124 × 36 | 帯を `(−40, 4)`、`You won in 76 moves!` を `(−20, 12)` (左右にはみ出す) | 約 9.4 万 |

- 混ぜる画素はないので、比較は全体で許し 0 になる (`0 blended`)。手で選んだ画素と理由は `Headless/Pixels.cirka` の注釈に書く。ハッシュは、§8 の規則の Python のモデル (`game_pixels` のハッシュを再現するもの) で求め、実行から写していない。
- 卓全体は画素ではなく場面の単体の試験 (`SolitaireGui.Table`) で確かめる。

**参照の絵** (`main` の引数 `reference PATH [SEED [DRAW]]`、`Headless.Reference`): 配りの直後の場面 (`seededGame DRAW` の `defInit` のシードの状態の `defView`) を、`Game.Test.render` (CPU) で倍率 1・窓が論理の大きさ (320 × 272、帯なし) として描き、`PATH` に PNG で書く。GPU は使わない。`SEED` と `DRAW` の既定と検査は窓の app と同じ (`SolitaireGui.Args`: 既定は 1 と 1、`DRAW` は 1 か 3)。

- 出力 (標準出力): `wrote PATH: 320 x 272, seed S, draw D`。
- 終了コード: 0 は書けた。1 は絵が作れない (絵の集まりの誤り) か、`PATH` に書けない (`cannot write PATH: cannot open PATH`)。2 は使い方の誤り (`usage: solitaire-headless reference PATH [SEED [DRAW]] (DRAW is 1 or 3)`、`PATH` がない・数でない・`DRAW` が 1 か 3 でない・引数が多い)。どの誤りも標準出力に 1 行出す (この app の他の誤りと同じ)。
- 使い道は §10 の Mac の無人の確認: 窓の app が `CIRKA_GAME_PNG` に書いた最後のフレームの絵と比べる。

**ケース** (`gui/headless/tests/cases/`。`requires: vulkan` なのは `won`・`refusals`・`longdrag`・`longdrag-short`・`pixels`・`framelimit`、18 §1.2)

| ケース | 中身 | 見積もり (debug / valgrind) |
|---|---|---|
| `won` | CUI の `won.stdin` の配りと 76 手を、ドラッグとクリックにしたもの (206 フレーム) | 6 秒 / 100 秒 |
| `refusals` | シード 1 の配りで、コアの断り 4 種・GUI の断り 2 種・黙って戻す場合・伏せた札・絵の外 (41 フレーム) | 4 秒 / 50 秒 |
| `longdrag` | 札を持ったまま 9998 フレーム動かして落とす (10002 フレーム、§8 の 5)。`memcheck: skip` (valgrind では 25 分ほど) | 30 秒 / — |
| `longdrag-short` | 同じ入力を 100 回の移動で。valgrind でも動かす | 4 秒 / 60 秒 |
| `badscript` | 台本の誤り: `script line 3: unknown command bogus`、終了コード 2 | 窓を開かない |
| `pixels` | 上の画素の比較 | 5 秒 / 90 秒 |
| `reference` | `reference /dev/null`: `wrote /dev/null: 320 x 272, seed 1, draw 1`。GPU を使わない | 数秒 / — |
| `reference-unwritable` | 作れない場所 (`/nonexistent-solitaire-reference/x.png`): 終了コード 1 と上の 1 行 | 数秒 / — |
| `reference-usage`・`reference-baddraw` | 引数なし、`DRAW` が 2: 使い方の 1 行と終了コード 2 | 窓を開かない |
| `framelimit` | 環境 `CIRKA_GAME_FRAMES=5` で `wait 20` の台本: `summary: … frames 5` (数は期待どおり 5。環境の読みと上限の経路を通す) | 数秒 / 40 秒 |
| `badframes` | 環境 `CIRKA_GAME_FRAMES=0`: `CIRKA_GAME_FRAMES must be a whole number from 1 to 999999999, not '0'` と終了コード 2 | 窓を開かない |

- valgrind の時間の大半は、窓と GPU の起動 (35 秒ほど、BUG-0333) である。
- `Game.Run` の枠の試験は `tests/cirkalang/run/v010/game_run_limit.cirka` (`requires: vulkan`): 上限が描いたフレームだけを数えること (最小化の回を挟んでちょうど 5 フレーム)、窓を閉じる要求が上限より先なら 3 フレームで終わること、最後のフレームの PNG の大きさと、CPU の参照の PNG とのバイトの一致、書けない場所の誤り、環境の値の読み (純粋な部分。空の値は未設定と同じ、空白だけの `CIRKA_GAME_FRAMES` は誤り)。どの設定も付けない挙動は、これまでの `game_run` がそのまま確かめる。期待の出力は規則から手で書いた。

#### 12.1.2 チェスの GUI (FEAT-0339、ADR-410)

§12.1.1 と同じ形で作る。ここに書いていない点は §12.1.1 に従う。

**プロジェクト** (`apps/games-core/chess/gui/`)

| パス | パッケージ | 中身 |
|---|---|---|
| `gui/` | ライブラリ `chess-gui` (`chess = { path = ".." }`) | 名前空間は `ChessGui`。`ChessGui.Layout` (配置・升と画素の変換・当たり)・`ChessGui.Art` (絵と絵の集まり)・`ChessGui.Think` (フレームに分けた探索)・`ChessGui.Play` (状態・`update`・`view`・`Game.Def`・場面の単体の試験) |
| `gui/headless/` | app `chess-headless` (`chess`・`chess-gui` に依存) | `Gui.Headless` の `main`。台本を標準入力から読む (`Headless.Script`。設定の行はこのモジュール、命令は `Game.Script`、下)。引数 `pixels` で画素の比較 (`Headless.Pixels`) |
| `gui/sdl/` | app `chess-sdl` (`chess-gui` に依存) | `Gui.Sdl` の `main`。引数は持つ側 (`white`・`black`・`both`、既定 `white`) と深さ (1〜4、既定は下の既定の深さ)。ほかの引数は `usage: chess-sdl [white\|black\|both] [depth 1-4]` を出して終了コード 2。Linux ではリンクしない (`tests/build.opts` の `link: no`) |

- コア (`chess` の `src/` と `cui/`) は変えない。GUI は `Chess.Game` を使わず (取り消しの履歴は要らない)、局面 `Position` を持って、`Chess.Board` と `Chess.Rules` の公開の関数 (`legalMoves`・`makeMove`・`gameStatus`・`inCheck`・`sideOf`・`boardOf`・`pieceColor`・`pieceType`・`makePiece`・`findPiece`・`mkMove`・`moveFrom`・`moveTo`・`movePromo`・`moveString`・`parseFen`・`toFen`・`startPosition`) と `Chess.Search` の公開の関数 (`orderMoves`・`negamax`・`infinity`・`bestMove` は試験だけ) を呼ぶ。手の合法かどうかは `legalMoves` だけで決め、規則を書き直さない。これらの関数はどれも `private` でない (`private` なのは `Chess.Rules.applyUnchecked` と `Chess.Text` の一部だけで、GUI は使わない)。
- 持つ側 `data Side { PlayWhite; PlayBlack; PlayBoth; }`: 利用者が指す色。`PlayBoth` は両方の色を利用者が指し、計算機は指さない (試験で特殊な手を計算機の答えなしに並べるためと、1 台で 2 人が指すため)。
- 始めの設定 `data Start { MkStart Position Side Int; }`: 局面・持つ側・深さ。
- `update` は時刻にも刻みの数にも依らない (`PerFrame`、§4.4)。計算機の探索も、フレームの数で進む (下)。音の合図は出さない。

**配置** (論理の画素。原点は左上)

- 論理の解像度は **320 × 240**。
- 升は **24 × 24**、盤は 192 × 192 で、左上は **(64, 8)** (`x` は 64〜255、`y` は 8〜199)。盤は左右の中央 (`(320 − 192) / 2 = 64`) に置く。
- **下にする色** (`data Facing { WhiteBelow; BlackBelow; }`): `PlayWhite` と `PlayBoth` は白、`PlayBlack` は黒。升 `sq` (`f = sq mod 8`・`r = sq div 8`、コアの番号) の左上は、白が下なら `(64 + 24 f, 8 + 24 (7 − r))`、黒が下なら `(64 + 24 (7 − f), 8 + 24 r)`。逆に、盤の中の点 `(x, y)` の列 `c = (x − 64) div 24`・行 `w = (y − 8) div 24` は、白が下なら `f = c`・`r = 7 − w`、黒が下なら `f = 7 − c`・`r = w`。盤の外 (窓の外の `Nothing` も) は升なし。
  - 例 (白が下): 升の中央は `(76 + 24 f, 188 − 24 r)`。e2 は (172, 164)、e4 は (172, 116)、g1 は (220, 188)、a8 は (76, 20)。
- 升の色: `f + r` が奇数なら明るい升、偶数なら暗い升 (a1 は暗い)。
- 駒は 20 × 20 で、升の左上 + (2, 2) に置く。
- 筋と段の文字 (`Game.Font`、色 `(200, 200, 184, 255)`):
  - 段の数字: 画面の行 `w` (0 が上) の段の数字 (白が下なら `8 − w`、黒が下なら `w + 1`) を `(52, 16 + 24 w)` に置く。字のインクは列 1〜5 なので 53〜57 で、盤 (64) との間は 6 画素。縦は升の中央 (`8 + 24 w + (24 − 8) / 2 = 16 + 24 w`)。
  - 筋の文字: 画面の列 `c` の筋の文字 (白が下なら `a` + `c`、黒が下なら `h` − `c`) を `(72 + 24 c, 204)` に置く (`64 + 24 c + 8`)。盤の下端 (200) との間は 4 画素で、インクは行 0〜6 なので 204〜210。
- **新しい対局のボタン**: 48 × 16 の絵を `(264, 8)` に (盤の右 256 との間は 8 画素、右の余白は 320 − 312 = 8)。文字 `New` (3 字、24 画素) を白で `(264 + (48 − 24) / 2, 8 + 4) = (276, 12)` に。
- **状態の行**: `(4, 224)` に `Game.Font` の文字 (筋の文字のインクの下端 210 との間に 13 行、下の余白は 240 − 232 = 8)。中身は次の順に決める (前のものが優先):
  1. 断りの理由 (黄色 `(255, 224, 96, 255)`)。次の押下か、計算機の手か、新しい対局で消える。
  2. 終わっていれば終わりの文 (白): `Checkmate. White wins.`・`Checkmate. Black wins.`・`Stalemate. The game is drawn.`・`Draw by the fifty-move rule.` (`gameStatus` の 1・2・3。CUI と同じ文)。
  3. 成りを選んでいる間は `Choose a piece.` (白)。
  4. 計算機が考えている間は `White is thinking: D of N.` か `Black is thinking: D of N.` (白。`D` は探し終えた根の手の数、`N` は根の手の数)。
  5. ほかは `White to move.`・`Black to move.` (白)。手番の側が王手を受けていれば前に `Check. ` を付ける。
  - 一番長い文は、根の手の数の上限 218 のときの `Black is thinking: 218 of 218.` で 30 字 (240 画素)。`x = 4` から 243 までで、320 に収まる。2 番目は `Stalemate. The game is drawn.` の 29 字 (232 画素)。断りの理由はどれも 25 字以下 (下)。
- **終わりの表示** (終わったとき): 240 × 24 の帯の絵を `(40, 92)` に (盤の中央 `(160, 104)` に中央を合わせる: `160 − 120 = 40`・`104 − 12 = 92`)。終わりの文を白で `(160 − 4 · 字数, 100)` に。一番長い `Stalemate. The game is drawn.` (232 画素) は `x = 44` から 275 までで、帯 (40〜279) の内側に左右 4 画素ずつ残る。帯は段の数字 (52〜59) にかかるが、上に描くので構わない。
- **成りの選び** (下の入力の規則): 成る升 `t` の画面の列 `c` に、4 つの区画 (各 24 × 24) を縦に並べた 24 × 96 の枠の絵を置く。
  - `t` が上の端 (画面の行 0) なら、枠は `(64 + 24 c, 8)` で、区画は行 0・1・2・3 に女王・飛車 (ルーク)・僧正 (ビショップ)・騎士 (ナイト)。
  - `t` が下の端 (行 7。黒が下で白が成るときと、`PlayBoth` で黒が成るとき) なら、枠は `(64 + 24 c, 104)` (`8 + 24 · 4`) で、区画は行 7・6・5・4 に女王・ルーク・ビショップ・ナイト (成る升に女王、盤の内側に向かって順に)。
  - 上の端の枠は `y` が 8〜103、下の端の枠は 104〜199 で、どちらも盤 (8〜199) の中に収まる。横は升の列と同じで盤の中。
  - 各区画の駒は、成る側の色の駒の絵を区画の左上 + (2, 2) に。成りの種類はコアの番号で女王 5・ルーク 4・ビショップ 3・ナイト 2。

**絵の集まりの絵の番号** (`packAtlas 320` でこの順に詰める)

| 番号 | 絵 | 大きさ |
|---|---|---|
| 0〜94 | 字形 (`Game.Font`、空白が 0) | 8 × 8 |
| 95 | 明るい升 `(220, 212, 188)` | 24 × 24 |
| 96 | 暗い升 `(124, 148, 116)` | 24 × 24 |
| 97 | 選んだ升 `(240, 216, 96)` | 24 × 24 |
| 98 | 最後の手の升 (動いた元と先) `(184, 200, 120)` | 24 × 24 |
| 99 | 王手を受けた王の升 `(216, 72, 64)` | 24 × 24 |
| 100 | 行ける升の点 (空いた升。色 `(48, 64, 56)`) | 6 × 6 |
| 101 | 行ける升の四隅 (駒のある升。四隅に長さ 6・太さ 2 の鉤、ほかは透明、色は 100 と同じ) | 24 × 24 |
| 102〜107 | 白の歩・ナイト・ビショップ・ルーク・女王・王 | 20 × 20 |
| 108〜113 | 黒の歩・ナイト・ビショップ・ルーク・女王・王 | 20 × 20 |
| 114 | 成りの選びの枠 (縁 2 画素 `(32, 28, 24)`、中 `(236, 232, 220)`、区画の境に 1 画素の線 `(32, 28, 24)` を行 y = 24・48・72 に) | 24 × 96 |
| 115 | 終わりの帯 (縁 2 画素 `(255, 208, 64)`、中 `(24, 32, 80)`) | 240 × 24 |
| 116 | ボタン (縁 1 画素 `(200, 200, 184)`、中 `(60, 70, 90)`) | 48 × 16 |
| 117 | 台 `(40, 44, 52)` | 320 × 240 |

- 駒の絵の番号は、コアの駒の番号 `p` (1〜12) から `101 + p` (白 1〜6 が 102〜107、黒 7〜12 が 108〜113)。
- 駒の絵は自作の点の絵で、各種類の文字の行を 1 つ書き、白と黒はパレットだけを替える (`#` が縁、`o` が中、`.` が透明。白は縁 `(32, 28, 24)`・中 `(248, 244, 232)`、黒は縁 `(200, 196, 188)`・中 `(40, 36, 44)`)。インクは行 1〜18・列 2〜17 に置き、どの駒も行 16〜18 に幅 14 の台を持つ。形は種類が見分けられることだけを決める: 歩は丸い頭と細い首、ナイトは左を向いた馬の頭、ビショップは切れ目のある尖った帽子、ルークは上に 3 つの凸、女王は 5 つの先の冠、王は上に十字。既存の作品の駒の絵をまねない。
- 絵はすべて不透明か完全に透明の画素だけで、色はどれもアルファ 255。混ぜる画素はなく、画素の比較は全体を許し 0 になる (`0 blended`、§8 の 4)。
- 計算: 字形は 1 棚に `floor((320 + 1) / 9) = 35` 字で、3 段目の 25 字の後 (`x = 225`) に升の絵が続く。§4.5 の `packAtlas` の規則で詰めると、絵の集まりは 320 × 422 になる (Python で詰め方を写して確かめた。台が最後の棚の (0, 182) から)。

**描く順** (どれも層 0、列の順)

1. 台 (117) を `(0, 0)`。
2. 升 64 個を、画面の行 0〜7 (上から)、各行は列 0〜7 (左から) の順に。升ごとに絵は 1 つで、優先は 選んだ升 (97、持っている駒の元の升も) > 王手の王 (99) > 最後の手の元と先 (98) > 升の色 (95・96)。成りを選んでいる間は 97 を描かない (`Choosing` には選んだ升がない)。
3. 駒を升と同じ順に (持っている駒は元の升に描かない。成りを選んでいる間、歩は元の升に描く)。
4. 行ける升の印 (駒を選んでいるか持っている間。成りを選んでいる間は描かない): 選んだ駒の合法手の行き先 (成りの 4 つの手は 1 つの升) を升の順 (2 と同じ画面の順) に、空いた升は点 (100) を升の左上 + (9, 9)、駒のある升は四隅 (101) を升の左上に。アンパッサンの行き先は空いた升なので点。
5. 段の数字 (上から)、筋の文字 (左から)。
6. 状態の行。
7. ボタン (116) と `New`。
8. 成りの選び (枠 114、区画の上から順に 4 つの駒)。
9. 終わりの表示 (帯 115 と文)。
10. 持っている駒 (一番上)。左上は `ポインタ − (dx, dy)` で、`(dx, dy)` は押した点と駒の左上 (升の左上 + (2, 2)) の差。盤や絵の外にはみ出しても、§6 の規則で切る。

- 1 フレームの描くものは多くて 1 + 64 + 32 + 27 (1 つの駒の行き先の上限: 女王の 27) + 16 + 30 + 4 + 5 + 30 + 1 = 210 で、`setup` の上限 4096 より十分少ない。

**入力の規則** (論理の画素。押す・離すは `Game.Input` の `edges` を届いた順に読み、その後にポインタを読む)

- 状態の段階: `Starting` (始め)・`Waiting` (利用者の手番)・`Thinking` (計算機の手番、探索の途中)・`Over` (終わった)。選びの状態: `Idle`・`Selected sq`・`Held sq wasSelected dx dy` (駒を持っている。ポインタは別に持つ)・`Choosing from to` (成りを選んでいる)。
- 押すと、まず前の断りの理由を消す。ボタンの矩形 `(264, 8, 48, 16)` の押下は、どの段階でも **新しい対局** (下) にする。ほかは段階で決める。
- `Waiting` での押下 (`q` は押した升):
  1. `Choosing s t`: 枠の区画 `i` の中なら、`mkMove s t kind_i` を指す (この手は `legalMoves` にある)。ほかの場所 (盤の外・窓の外も) は、成りを取りやめる: 手を指さず、選びを消し、文は出さない。
  2. 盤の外 (窓の外の `Nothing` も): 選びを消す。文は出さない。
  3. 選んだ升 `s` があり、`q` が `s` の駒の合法手の行き先: その手を指す (2 回の押下で指す)。成りなら `Choosing s q` にする。続く離す事象は読み飛ばす。
  4. `q` に手番の側の駒がある: その駒に合法手があれば持つ (`Held q (s == q) dx dy`)。なければ断り `That piece cannot move.` で、選びを消す。
  5. 選んだ升があり、ほかの場合 (空いた升か相手の駒で、行き先でない): 断り `That move is not legal.` で、選びを消す。
  6. 選んだ升がなく、`q` が空いた升: 何もしない。
  7. 選んだ升がなく、`q` に相手の駒がある: 断り `It is White's turn.` か `It is Black's turn.` (手番の側)。
- `Held q wasSel dx dy` で離す (`Release`) と:
  - 盤の升 `t` で、`t = q`: `wasSel` なら選びを消す (選んだ駒をもう一度押して離すと選びをやめる)、でなければ `Selected q` (押して離すと選ぶ)。
  - `t` が `q` の駒の合法手の行き先: その手を指す (ドラッグで指す)。成りなら `Choosing q t`。
  - ほかの盤の升: 断り `That move is not legal.` で、選びを消す。
  - 盤の外 (窓の外も): 駒を元に戻し、`Selected q` のままにする。文は出さない。
  - 持っていないときの離す事象は読み飛ばす。
- 取り消し (`Cancel`、焦点を失った): `Held` なら `Idle` にする。`Selected` と `Choosing` は変えない。文は出さない。
- `Thinking` での押下は、ボタンのほかすべて断り `The computer is thinking.`。離す・取り消しは何もしない。
- `Over` での押下は、ボタンのほかすべて断り `The game is over.`。
- 断りの文は `That piece cannot move.`・`That move is not legal.` (どちらも 23 字)・`It is White's turn.`・`It is Black's turn.` (19 字)・`The computer is thinking.` (25 字、200 画素)・`The game is over.` (17 字) の 6 つで、どれも状態の行に収まる。
- **手を指す** (利用者): 局面を `makeMove` で進め、最後の手を (元, 先) にし、代 (generation、下) に 1 を足し、`Played m` を記録する。選びは消す。次に、`gameStatus` が 0 でなければ `Over` にして `Ended 文` を記録する。0 で、手番が計算機の色 (`PlayWhite` の黒、`PlayBlack` の白) なら `Thinking` にして探索を始める (このフレームでは刻まない、下)。ほかは `Waiting`。
- **新しい対局**: 始めの設定の局面に戻し、選び・最後の手・理由・指した数を消し、代に 1 を足し、`Restarted` を記録して `Starting` を解く (下)。途中の探索は捨てる。
- `Starting` は最初のフレーム (フレーム 0) の `update` が解く: 始めの局面の `gameStatus` が 0 でなければ `Over` にして `Ended 文`、手番が計算機の色なら `Thinking` (このフレームから刻む)、ほかは `Waiting`。新しい対局のボタンで `Starting` に戻したときは、その押下の `update` の中で同じように解く (探索はこのフレームでは刻まない)。

**計算機の手番: フレームに分けた探索** (スレッドを使わない、ADR-410)

- `Chess.Search.bestMove` は、根の手を順に `rootSearch` で畳む。その 1 回分 (根の手 1 つ: `0 − negamax (makeMove pos m) (depth − 1) (0 − infinity) (0 − alpha) 1` と、点が `chosenScore` より大きければ `alpha`・`chosen`・`chosenScore` を替える) を **刻み** にし、1 フレームの `update` で決まった数の刻みを進める。同じ順・同じ `alpha` の更新なので、選ぶ手は `bestMove pos depth` と同じになる。
- スレッドを使わないので、FEAT-0339 のスレッドの項目 (終わる前の合流、「leak check skipped: N threads」にならないこと) は該当しない。探索の途中で窓を閉じても待つスレッドがなく、画面なしの試験はスレッドの進み方に依らない。フレームが止まらないことは、探索の間の押下が毎フレーム読まれること (`thinking` のケース) と、状態の行の進み (場面の単体の試験) で確かめる。
- `ChessGui.Think`:
  - `data Search { MkSearch Position (List Int) Int Int Int Int Int Int; }`: 探している局面・残りの根の手・深さ (1 以上)・`alpha`・選んだ手 (なければ −1)・その点・根の手の数・探し終えた数。
  - `startSearch : Position -> Int -> Search`: 根の手は `orderMoves pos (legalMoves pos)`、深さは `max 1 depth`、`alpha` と点は `0 − infinity`、選んだ手は −1 (`bestMove` の初めと同じ)。
  - `stepSearch : Int -> Search -> Search`: 根の手を `k` 個 (1 未満は 1) まで進める。残りがなければ何もしない。
  - `searchDone : Search -> Bool`・`searchMove : Search -> Int`・`searchProgress : Search -> (Int, Int)` (探し終えた数, 根の手の数)・`searchPosition : Search -> Position`
  - `rootsPerFrame : Int` は **1**。
  - 使うコアの関数 (どれも公開): `legalMoves`・`orderMoves`・`makeMove`・`negamax`・`infinity`。`rootSearch` は使わない (刻みに分けられないので、同じ本体を `stepSearch` に書く。コアの関数を写すのはこの 1 つの式だけで、下の試験が `bestMove` との一致を確かめる)。
- `ChessGui.Play` の `Thinking` は、探索を始めたときの代と `Search` を持つ。
  - 1 フレームの `update` は、押下などを読んだ後に、`Thinking` なら `stepSearch rootsPerFrame` を 1 回する。ただし、そのフレームの `update` の中で始めた探索は刻まない (利用者の手を、そのフレームの絵ですぐ見せるため)。`Starting` から始めた探索だけは、フレーム 0 から刻む。
  - 探し終えたら、探索の代が今の代と同じで、かつ `searchPosition` が今の局面と同じ (`toFen` で比べる) ときだけ、`searchMove` を指す。そうでなければ結果を捨て、今の局面から段階を決め直す (`Starting` を解くのと同じ)。代を変えるのは、手を指したときと新しい対局だけなので、入力からは起きないが、`ChessGui.Play` の試験が、古い代の探索を持たせた状態で結果を捨てることを確かめる。
  - 指したら `Answered m n` を記録する (`n` は探索に使ったフレームの数 = 刻んだ `update` の数)。後は利用者の手と同じく `Over` か `Waiting`。
  - 窓を閉じると `Game.Run` が終わり、途中の探索は指されずに状態ごと捨てられる。画面なしの `main` はそれを `thinking yes` として出す (下)。
- **刻みの費用**: 刻み 1 つは、根の手 1 つの部分木 `negamax child (d − 1)` である。`negamax` は葉 (深さ 0) でも先に `legalMoves` を作る。刈り込みがないとして、分岐の数を `B` (チェスの局面の合法手の上限は 218) とすると、
  `T_step ≤ k × Σ_{i=0}^{d−1} B^i × (c_gen + P × (c_make + c_check) + c_eval)`
  (`P` はその節の擬似合法手の数、`c_gen` は擬似合法手を作る費用、`c_make` は `makeMove`、`c_check` は `kingInCheck`、`c_eval` は `evaluate`)。`d = 2` なら 1 つの根の手で約 `1 + B` 節、`d = 3` なら約 `1 + B + B²` 節。これは上限で、実際の値は測る (下)。最初の根の手は窓が全部開いている (`alpha = −infinity`) ので、刈り込みが一番効かず、ふつうは一番重い刻みになる。
- **1 フレームの根の手の数** (60 フレーム毎秒での待ち):

| 1 フレームの根の手 | 20 手 | 35 手 | 48 手 | 218 手 | 1 フレームの費用 |
|---|---|---|---|---|---|
| **1 (選んだ)** | 20 フレーム (0.33 秒) | 35 (0.58 秒) | 48 (0.80 秒) | 218 (3.63 秒) | 根の手 1 つの部分木 |
| 2 | 10 (0.17 秒) | 18 (0.30 秒) | 24 (0.40 秒) | 109 (1.82 秒) | 2 つ |
| 4 | 5 (0.08 秒) | 9 (0.15 秒) | 12 (0.20 秒) | 55 (0.92 秒) | 4 つ |

  - フレームの数は `ceil(N / k)`。1 にするのは、1 フレームの費用が最小で (フレームの予算を守りやすい)、ふつうの局面 (48 手まで) の待ちが 1 秒を下回り、探索のフレームの数が根の手の数そのものになって、期待の出力を手で書けるからである。218 手の局面は作った局面で、対局にはまず出ない。
  - 1 フレームの根の手の数を実時間で変えない (例えば「8 ミリ秒まで進める」)。そうすると、選ぶ手は同じでも、探索のフレームの数と出力が機械に依り、画面なしの試験が時間に依る。
- **既定の深さ**: `ChessGui.Play.defaultDepth` は **2** (CUI と同じ)。下のベンチの CI の実行の後、最悪の刻みが CI の機械で 4 ミリ秒未満の、一番深い深さ (2 か 3) にする。値を変えるのは 1 つの定数だけで、期待の出力は変わらない (ケースはどれも深さを明示し、既定を使う 1 つは深さ 2 と 3 で同じ出力、下)。測った値と決めた深さは FEAT-0339 のメモに書く。
  - 4 ミリ秒の規則が覆うのは既定の深さだけである。`chess-sdl` と台本は深さ 1〜4 を受け付けるが、既定より深い探索では刻み 1 つ (根の手 1 つの部分木) が 1 フレームより長くなりえ、絵がつかえる (止まりはせず、手は `bestMove` と同じ)。FEAT-0339 の「探索がフレームを止めない」は、既定の深さまでの約束とする。
- **ベンチ `bench/chess-step/`** (`ci-bench` で動かす。`bench/sprites` と同じく `expect` と `bench:` の行):
  - プロジェクトにする (`cirka.toml` で `chess-gui = { path = "../../apps/games-core/chess/gui" }` に依存し、`ChessGui.Think` の `stepSearch` そのものを測る)。今の `scripts/bench-compare.sh` は `bench/<name>/main.cirka` の 1 つのファイルを作るので、`bench/<name>/cirka.toml` があればそのディレクトリを `cirka build -O2` するように U2a が広げる (GPU を開かないので `ir.skip` は要らない)。広げるときは、ほかのベンチ (`main.cirka` の 1 つのファイルのもの) が前と同じく作られ報告されることを示す試験を付ける。
  - 局面: 始めの局面 (20 手)、コアの perft の試験の 48 手の中盤 (`r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1`、取る手 8)、同じく 46 手の中盤 (`r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10`)、取る手の多い局面 (`rnbqkbnr/8/8/pppppppp/PPPPPPPP/8/8/RNBQKBNR w KQkq - 0 1`: 41 手のうち歩の取る手 14。手の数は scratchpad の Python の手の生成のモデルで数えた。14 は向かい合った歩 8 組の斜めで `2 × 6 + 2 × 1` と手でも数えられる)、コアの perft の試験の 14 手の終盤 (`8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1`)。手の数は 20・48・46・14 がコアの `perft 1` の試験の値。
  - 深さ 2 と 3 で、各局面を 5 回探す。刻みごとの時間 (`Std.Time.monotonic`) の 5 回の中央値を取り、その最大を最悪の刻みとする。**これは測った最大で、上限ではない** (選んだ局面の中の最大であり、ほかの局面ではもっと重くなりうる)。4 ミリ秒は CI の機械での値で、Mac の実機などの値ではない。
  - 標準出力 (`expect`、手で書く): 深さと局面ごとに `depth D, <名前>: roots N, agrees yes` (`N` は根の手の数、`agrees` はフレームに分けた手と `bestMove` が同じか)。手そのものは出さない (手で書けないので)。
  - 標準エラー: `bench: depth D <名前>: worst step U us at root I of N, search T us`、深さごとに `bench: depth D: worst step U us` (全局面の最大)。

**画面なしの `main`** (`chess-headless`。窓は 320 × 240 で倍率 1・左上 (0, 0) なので、台本の画素は論理の画素)

- 台本: 設定の行 (`Headless.Script`) の後に、命令 (`Game.Script`、U2-0 でソリティアの命令を共通にしたもの。§12.1.1 の表の `press`・`release`・`move`・`click`・`drag`・`wait`・`repeat`・`close`、フレーム 1 から、`close` がなければ最後の命令の次のフレームに足す、誤りは `script line N: …` で終了コード 2)。空の行と `#` の行は読み飛ばす。
  - チェスが `Game.Script` に求めること: (i) ゲームが先頭から自分の設定の行を読み、残りの行を、その行の番号から渡せる。(ii) 命令の後に設定の語 (`fen`・`depth`・`side`) が来たら `<語> must come before the first command` (ソリティアと同じ文) になる。(iii) 誤りの行の番号は、台本の初めから数えた番号。関数の名前と型は U2-0 が決め、U2a はそれに合わせる。
- 設定の行 (最初の命令より前だけ。同じ語が 2 度あれば後のもの):
  - `fen <FEN>`: 語の後の残りを空白 1 つでつないで `parseFen` にかける。既定は `startPosition`。読めなければ `fen: not a FEN of a legal position`。
  - `depth <n>`: 1〜4。既定は `defaultDepth`。ほかは `usage: depth N (1 to 4)`。
  - `side white|black|both`: 既定 `white`。ほかは `usage: side white|black|both`。
- 出力: 各フレームの `update` が記録したことを、起きた順に 1 行ずつ。行の頭はフレームの番号 (描いたフレームを 0 から数えたもの。台本のフレームの番号と同じ)。
  - `frame F: you <手>` (`Played`。手は `moveString`: `e2e4`・`e7e8q`)。
  - `frame F: computer <手> after N frames` (`Answered`)。
  - `frame F: refused: <理由>` (`Said`)。
  - `frame F: end: <終わりの文>` (`Ended`)。
  - `frame F: new game` (`Restarted`)。
  - 最後に `fen: <最後の局面の toFen>` と `summary: moves N, thinking yes|no, banner yes|no, frames F` (`moves` はいまの対局で指した手の数 (両方の側)、`thinking` は最後のフレームで探索の途中か、`banner` は最後のフレームの場面に帯 (115) があるか、`F` は描いたフレームの数)。
- 誤り: 台本の誤りは窓を開かずに `script line N: …` と終了コード 2。絵の集まりが作れなければその文と終了コード 1。`GuiError` はソリティアと同じ文で終了コード 1。
- 期待の出力は台本とコアの規則から書き、実行の結果から写さない。計算機の手は、同じ局面・同じ深さの CUI のケースの期待の出力 (`game`・`undo`・`goundo`) か、コアの `Chess.Search` の試験の値から取る。探索のフレームの数は根の手の数 (`rootsPerFrame = 1`) で、手で数える (下の値は scratchpad の Python の手の生成のモデルでも確かめた)。

**画素の比較** (引数 `pixels`): ライブラリの描き方と絵の集まりで作った小さな場面 3 つを `Game.Test.gpuRender` で描き、`agreement`・`bars`・手で選んだ画素・参照の絵のハッシュを出す。どれも倍率 1 で、上下左右に 2 画素の帯がある。

| 場面 | 論理 / 窓 | 中身 | 画素 × 描く数 |
|---|---|---|---|
| 升と駒 | 48 × 48 / 52 × 52 | 明るい升 (0, 0)、暗い升 (24, 0)、選んだ升 (0, 24)、王手の升 (24, 24)、黒の女王 (2, 2) とその上の四隅 (0, 0)、点 (33, 9)、白のナイト (2, 26)、白の王 (26, 26) | 2704 × 9 = 約 2.4 万 |
| 下の端の成り | 24 × 96 / 28 × 100 | 枠 (0, 0) と黒のナイト・ビショップ・ルーク・女王を (2, 2)・(2, 26)・(2, 50)・(2, 74) | 2800 × 5 = 1.4 万 |
| 終わり | 120 × 32 / 124 × 36 | 帯を `(−60, 4)`、`Stalemate. The game is drawn.` を `(−56, 12)` (左右にはみ出す) | 4464 × 30 = 約 13.4 万 |

- 混ぜる画素はないので、比較は全体で許し 0 (`0 blended`)。手で選んだ画素 (駒の縁と中、四隅の鉤、点、帯の縁と中、字のインク、帯の画素) とその理由は `Headless/Pixels.cirka` の注釈に書く。
- ハッシュは、§8 の規則の Python のモデル (U1a の第 2 部 (b) の `pixels.py` と同じもの。絵の行は `ChessGui.Art` のソースから読む) で求め、実行から写さない。盤全体は、画素ではなく場面の単体の試験で確かめる。

**ケース** (`gui/headless/tests/cases/`。`badscript`・`badfen` のほかは `requires: vulkan`)

どの台本も `depth` を書く。書かないのは `computer-mate` だけで、その出力は深さ 2 でも 3 でも同じ (コアの試験 `the player finds a mate in one` が両方で `a1a8`、根の手の数は深さに依らない) なので、既定の深さを 3 に変えても期待の出力は変わらない。見積もりは §12.1.1 の値から推したもので、測っていない: 画面なしのフレームは debug で約 3 ミリ秒、valgrind で約 0.15〜0.3 秒、起動は valgrind で約 35 秒 (BUG-0333)。深さ 2 の刻みは debug で 10 ミリ秒以下、valgrind で 0.5 秒以下と見込む (U2a の最初の CI の実行で直す)。

| ケース | 中身 | 見積もり (debug / valgrind) |
|---|---|---|
| `thinking` | `depth 2`・`side white`。e2e4 をドラッグ (フレーム 1〜3、`frame 3: you e2e4`)。探索はフレーム 4〜23 (黒の根の手 20)。その間のクリック (フレーム 6) が `frame 6: refused: The computer is thinking.`、`frame 23: computer b8c6 after 20 frames` (押下はその回の刻みより先に読むので、フレーム 23 の押下はまだ断られる。次の命令は 24 から)。g1f3 を 2 回の押下で (24〜27、`frame 26: you g1f3`)、探索 27〜48 (22 手) で `frame 48: computer g8f6 after 22 frames`。d2d4 をドラッグ (49〜51)、探索 52〜75 (24 手) で `frame 75: computer f6e4 after 24 frames`。`close` は 76。`fen: r1bqkb1r/pppppppp/2n5/8/3Pn3/5N2/PPP2PPP/RNBQKB1R w KQkq - 0 4`、`summary: moves 6, thinking no, banner no, frames 77`。手は CUI の `game` のケース (深さ 2) と同じ。状態の行の `Black is thinking: D of N.` が進むことは場面の単体の試験で確かめる | 4 秒 / 90 秒 |
| `newgame` | `depth 2`・`side white`。e2e4 をドラッグ (フレーム 1〜3、`frame 3: you e2e4`)、古い探索はフレーム 4 から刻む。`wait 6` (4〜9、6 手まで) の後、ボタン (288, 16) をクリック (10・11): `frame 10: new game`。もう一度 e2e4 をドラッグ (12〜14、`frame 14: you e2e4`)、新しい探索は 15〜34 で `frame 34: computer b8c6 after 20 frames` (`wait 20` が 15〜34)。g1f3 をドラッグ (35〜37、`frame 37: you g1f3`)、その探索 (黒の根の手 22) はフレーム 38 から 59 までかかるが、`wait 5` (38〜42) の後の `close` (43) で途中で終わる。`fen: r1bqkbnr/pppppppp/2n5/8/4P3/5N2/PPPP1PPP/RNBQKB1R b KQkq - 2 2` (コアの `toFen`: Nf3 は歩の 2 歩でないので e.p. の升は `-`、半手は e4 で 0・Nc6 で 1・Nf3 で 2、手数は黒の Nc6 の後の 2。scratchpad の Python のモデルでも確かめた)、`summary: moves 3, thinking yes, banner no, frames 44`。**このケースが確かめるのは代の比べ**: 2 つの探索はどちらも e2e4 の後の同じ局面から始まるので、`toFen` の比べでは区別できない。古い探索を捨て忘れると、それがフレーム 23 (4 + 20 − 1) に b8c6 を出すか、フレームの数が変わる。`.stdin` の注釈にそう書く | 4 秒 / 70 秒 |
| `computer-mate` | 既定の深さ・`side black`・`fen 6k1/5ppp/8/8/8/8/5PPP/R5K1 w - - 0 1` (黒が下)。探索はフレーム 0〜19 (白の根の手 20)。フレーム 1 のクリックは `refused: The computer is thinking.`、`frame 19: computer a1a8 after 20 frames`・`frame 19: end: Checkmate. White wins.`、その後のクリック (フレーム 23) は `refused: The game is over.`。`close` は 25。`fen: R5k1/5ppp/8/8/8/8/5PPP/6K1 b - - 1 1`、`summary: moves 1, thinking no, banner yes, frames 26` | 3 秒 / 50 秒 |
| `mate` | `depth 2`・`side both`。短い対局の詰み: f2f3 (ドラッグ)・e7e5 (2 回の押下)・g2g4・d8h4 で `end: Checkmate. Black wins.`。その後の押下は `refused: The game is over.`。`fen: rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3` (コアの試験の詰みの局面)、`moves 4`、`banner yes` | 3 秒 / 50 秒 |
| `castling` | `depth 2`・`side both`・`fen r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1`。e1 から e3 へのドラッグは `refused: That move is not legal.`。e1g1 をドラッグ、e8c8 を 2 回の押下で。`fen: 2kr3r/8/8/8/8/8/8/R4RK1 w - - 2 2` | 3 秒 / 45 秒 |
| `enpassant` | `depth 2`・`side both`・`fen 4k3/3p4/8/4P3/8/8/8/4K3 b - - 0 1`。d7d5、e5d6 (アンパッサン。行き先 d6 は点)。`fen: 4k3/8/3P4/8/8/8/8/4K3 b - - 0 2` | 3 秒 / 45 秒 |
| `promotion` | `depth 2`・`side both`・`fen 8/P1P5/4k3/8/3K4/8/5p1p/8 w - - 0 1`。a7a8 で枠を開き、枠の外を押して取りやめる (行なし、歩は a7 のまま)。もう一度 a7a8 で女王 (上の端)、f2f1 でルーク (下の端の枠: 区画は f1 が女王、f2 がルーク)、c7c8 でナイト、h2h1 でビショップ。4 種を 1 回ずつ。`fen: Q1N5/8/4k3/8/3K4/8/8/5r1b w - - 0 3` | 3 秒 / 50 秒 |
| `refusals` | `depth 2`・`side white`・始めの局面。黒の駒 (e7) の押下 `It is White's turn.`、空いた升 (d4) の押下は行なし、e1 の押下 `That piece cannot move.`、e2 を選んで e5 `That move is not legal.`、e2 を選んで黒の駒 d7 `That move is not legal.`、e2 を選んで d2 を押すと選び直し (行なし)、盤の外の押下で選びを消す (行なし)、e2 を窓の外へドラッグ (戻って選んだまま、行なし)、e2 をもう一度押して離す (選びをやめる、行なし)、e2 を選んで e4 を押す (`you e2e4`)、探索の間の押下 `The computer is thinking.`、`computer b8c6 after 20 frames` | 4 秒 / 60 秒 |
| `longrun` | `depth 2`・`side white`。e2 の歩を持ったまま 9998 フレーム動かし (`repeat 4999 move 200 60; move 172 164`)、e4 で離す (フレーム 10000、`you e2e4`)、探索 10001〜10020 で `frame 10020: computer b8c6 after 20 frames`、`wait 20` の後の `close` は 10021 (フレーム 10022)。初めは `memcheck: skip` | 30 秒 / — |
| `longrun-short` | 同じ入力を 100 回の移動で (離すのはフレーム 102、計算機の手はフレーム 122、`close` は 123、フレーム 124)。valgrind でも動かす | 4 秒 / 75 秒 |
| `badscript` | `depth 2`、`click 76 20`、`side black` の順: `script line 4: side must come before the first command`、終了コード 2 (1 行目は注釈) | 窓を開かない |
| `badfen` | `fen 8/8/8/8/8/8/8/8 w - - 0 1` (王がない): `script line 2: fen: not a FEN of a legal position`、終了コード 2 | 窓を開かない |
| `pixels` | 上の画素の比較 | 5 秒 / 80 秒 |

- 計算機の手と探索のフレームの数: 始めの局面から e2e4 の後の黒の合法手は 20 (`b8c6`)、1. e4 Nc6 2. Nf3 の後は 22 (歩 7 本 × 2、c6 のナイト 5、g8 のナイト 2、a8 のルーク 1。`g8f6`)、3. d4 の後は 24 (歩 6 本 × 2、c6 のナイト 5、f6 のナイト 5、a8 と h8 のルーク 1 ずつ。`f6e4`)、詰みの局面の白は 20 (a1 のルーク 12、王 2、歩 6。`a1a8`)。手は CUI の `game` と `goundo` のケースの値。
- 台本の画素は、白が下の升の中央 `(76 + 24 f, 188 − 24 r)` (黒が下は `(244 − 24 f, 20 + 24 r)`)。各ケースのフレームの番号は `Game.Script` の命令の表から数え、`.stdin` の注釈に書く。
- 各ケースの `.opts` には、§12.1.1 と同じく見積もりと `timeout` を書く (`thinking` は 120、`longrun` は 180)。
- `longrun` の `memcheck: skip` は、ソリティアの `longdrag` と同じ規則で決める: debug の時間の 50 倍が 5 分以下なら skip を外し、余裕のある `timeout` を付ける。前の「valgrind で 25 分ほど」は、BUG-0335 の修正 (`Gui.Headless` が毎フレーム残りの台本をすべて読んでいた) の前の見積もりである。修正の入った木で debug の時間を測ってから決める。

**場面の単体の試験** (`ChessGui.Play` の `tests`。描くものの位置・絵の番号・順を、上の規則から手で書く)

1. 始めの局面・白が下・何も選んでいない: 描くものは 131 (台 1・升 64・駒 32・段 8・筋 8・状態 14 (`White to move.`)・ボタン 1・`New` 3)。升は (64, 8) の a8 が明るい升 (95)、(88, 8) の b8 が暗い升 (96)。駒の最初は (66, 10) の黒のルーク (111)、最後は (234, 178) の白のルーク (105)。段の数字は `8` を (52, 16) から `1` を (52, 184) まで、筋は `a` を (72, 204) から `h` を (240, 204) まで。
2. e2 を押して離した後: e2 の升 (160, 152) が選んだ升 (97)、点が (169, 113) (e4) と (169, 137) (e3) の 2 つ (この順)、四隅はなし。
3. e2 を (172, 164) で押し、(180, 100) へ動かした後: e2 の升は選んだ升で、そこに歩を描かない。最後の描くものは白の歩 (102) を (170, 90) (`(dx, dy) = (10, 10)`)。
4. 黒が下・始めの局面: a1 の升は (232, 8)、h8 の升は (64, 176)。段は上から `1`〜`8`、筋は左から `h`〜`a`。
   - 黒が下で利用者が指す (`ChessGui.Play` の試験、`Game.Test.runFrames`、窓は 320 × 240 で倍率 1): `side black`・深さ 1・局面 `rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1`。黒が下の升の中央は `(244 − 24 f, 20 + 24 r)`。フレーム 0 は事象なし (`Starting` を解いて `Waiting`)。フレーム 1 は白の歩 d2 (172, 44) の押下と離す: 記録は `Said "It is Black's turn."` (e2e4 の後なので e2 は空いた升で、押しても何も記録されない。d2 の中央を白が下として読むと e7 (黒の歩) になり、そこでは断りが出ないので、向きの取り違えが記録に表れる)。フレーム 2 は e7 (148, 164) の押下、フレーム 3 は e5 (148, 116) で離す: 記録は `Played e7e5` (`moveString` が `e7e5`)、局面の `toFen` は `rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq e6 0 2` (Python のモデルでも確かめた)、段階は `Thinking` で探し終えた数は 0 (このフレームでは刻まない)、場面では e7 の升 (136, 152) と e5 の升 (136, 104) が最後の手の升 (98)。
5. 成りの選び: `promotion` の局面で a7a8 の後、枠 (114) を (64, 8)、女王 (106)・ルーク (105)・ビショップ (104)・ナイト (103) を (66, 10)・(66, 34)・(66, 58)・(66, 82)、状態は `Choose a piece.`。黒の f2f1 の後は、枠を (184, 104)、ナイト (109)・ビショップ (110)・ルーク (111)・女王 (112) を (186, 106)・(186, 130)・(186, 154)・(186, 178)。
6. 詰みの後 (`mate` の最後の局面): d8 (136, 8) と h4 (232, 104) が最後の手の升 (98)、e1 (160, 176) が王手の升 (99)、帯 (115) を (40, 92)、`Checkmate. Black wins.` (22 字) を (72, 100)、状態の行も同じ文。
7. 探索の途中: `thinking` の e2e4 の後、3 フレームの後の状態の行は `Black is thinking: 3 of 20.`。
8. 結果を捨てる: 古い代の探索を持つ `Thinking` の状態で探索を終えると、手を指さず、記録もなく、`Waiting` に戻る。新しい対局のボタンの後は、前の探索の手が指されない。

**`ChessGui.Layout` の試験** (画素と升の変換)

- 両方の `Facing` で、64 升のどれも: 升 → 左上 `(l, t)` → その升の中央 `(l + 12, t + 12)` と四隅の画素 `(l, t)`・`(l + 23, t)`・`(l, t + 23)`・`(l + 23, t + 23)` → 升が、元の升に戻る。
- 盤のすぐ外は升なし (`Nothing`): 各行の `y` (8〜199) で `x = 63` と `x = 256`、各列の `x` (64〜255) で `y = 7` と `y = 200`。

**`ChessGui.Think` の試験** (フレームに分けた手 = `bestMove`)

- 1 フレームの根の手の数 `k` を 1・2・1000 (根の手の数より多い) にして、`startSearch pos d` から `searchDone` まで `stepSearch k` を続けた `searchMove` が `bestMove pos d` と同じ。
- 局面: 始めの局面、e2e4 の後、コアの `Chess.Search` の試験の局面 (1 手詰め、守られていない駒の 2 つ、ステイルメイト、詰み、50 手の局面)、コアの perft の試験の 48 手・14 手・6 手 (王手の中) の局面。深さは 0・1・2 (0 は 1 として扱う: `bestMove` の `max 1 depth`)。深さ 3 は始めの局面と 1 手詰めの局面だけ (debug の時間のため)。
- 手のない局面 (ステイルメイトと詰み): `startSearch` がすでに `searchDone` で、`searchMove` は −1。
- 同点: 始めの局面の深さ 1 で、b1c3 と g1f3 はどちらも 15 点 (ナイトの中央の点 `5 × 4 − 5 × 1`。歩の 2 歩は 8 点、a3・h3 へのナイトは 5 点) で、選ぶのは先に来る b1c3。試験は 2 つの手の点が同じことも `negamax` で確かめる。50 手の局面は、どの手の後も黒に合法手があり (1 手で詰みもステイルメイトもない)、子の局面はどれも `halfOf ≥ 100` で 0 点なので、最初の手を選ぶ。
- 探索のフレームの数: `ceil(N / k)` 回の `stepSearch` で終わる (`k = 1` なら根の手の数)。

**Windows (§10 の 1〜3)**

1. 規則と状態: チェスは既存のコアで、再生の app を持たない (§2)。1 の対象はコアの出力で、この単位で足すものはない。フレームに分けた探索は純粋な関数で、`bestMove` と同じ手になることを Linux の試験が確かめる。
2. `chess-sdl` を Windows 向けに作り、取り込む DLL (`SDL3.dll`・`vulkan-1.dll`) と記号を CI で静的に確かめる (U2b、ソリティアの U1b-1 と同じく `scripts/build-win-tests.sh`・`scripts/check-cross-artifacts.py`・`tests/cross_build.rs`)。
3. 同じ `chess-gui` のコードを、Linux の画面なしのケースと Mac の実機 (`scripts/mac-gui-smoke.sh`、名指ししたときだけ) で動かす。Windows の窓は未確認と報告する。

**引数は 8 個以下 (§9.1)**: 描くもの 1 つごとに呼ぶ関数は、升の左上 (`Facing` と升、2 個)、升の絵 (局面の見え方の記録と升、2 個)、駒の描くもの (記録・升、2 個)、行き先の印 (記録・升、2 個) と `Game.Font.text` (4 個) で、どれも 4 個以下にする。見え方 (下にする色・選び・最後の手・王手の升・行き先の一覧) は記録 `Look` にまとめて渡す。根の手 1 つごとに呼ぶ `stepSearch` の中の関数は、`Search` の記録と `k` (2 個) を取る。コアの `negamax` (5 個)・`searchMoves` (7 個) はコアのもので、変えない。

### 12.2 新しいコア (シューティング 2 本とアクション)

どれも、`apps/games-core/<genre>/` に純粋なコアを置く。中身: 状態、1 刻みの更新、当たりの判定、敵と弾の動き、面のデータ、コアの `test` のブロック。再生の app は `<genre>/replay/`、GUI は `<genre>/gui/`。位置と速さは整数の副画素 (§9.2)。

- **固定画面のシューティング** (`shooter`、FEAT-0340): 固定の画面で、自機・敵の隊列・弾・点数。`Game.Step`・`Game.Synth`・`Game.Random`・キーとパッドの割り当てを、この単位で共通の層に足す。
- **弾幕シューティング** (`bullet-hell`、FEAT-0342): 縦の画面。弾の模様を時刻の純粋な関数にし、多数のスプライト (U1b のベンチの値を目安にする) と当たりの判定の速さを扱う。
- **横スクロールのアクション** (`platformer`、FEAT-0343): タイルとの当たり、重力と跳躍、画面の追いかけ、自作の面のデータ。

## 13. 未決のこと

- 弾幕の目標の値: 目安は、Mac の実機で、一番重い場面 (弾の数の上限) の CPU の時間の p99 が 8 ミリ秒以下。最終の値は U5 で決める。
- 麻雀を 2 つの単位に割るか (U7 の前に決める)。
- 並列の数 (U0 と U1 の消費を測ってから決める)。
- 外の素材を使うか (使う場合は §7.1 の条件で、そのときのレビューで決める)。
- 5B 以降の分け方 ([11-roadmap.md](11-roadmap.md) §5.1)。
