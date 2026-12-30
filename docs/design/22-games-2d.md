# 22. 2D のゲーム (Phase 5A、`lib/cirkalang/game/`)

FEAT-0337 の設計。Phase 5A で、2D の GUI ゲーム 7 種を作り、macOS で動かし、Windows ではビルドと論理までを確かめる。
土台は Phase 4 の GUI・入力・音声の層 ([21-gui-input-audio.md](21-gui-input-audio.md)) と、オフスクリーンの描画 ([15-gpu-and-remote.md](15-gpu-and-remote.md) §2.6)。規則と状態のコアは Phase 3 のもの ([18-apps.md](18-apps.md) §1) を変えずに使う。
決めたこと: ADR-390 (層の分けと置き場)、ADR-391 (素材)、ADR-392 (`Game.Step`)、ADR-393 (試験と Windows の完了の条件)、ADR-394 (引数の数と整数の副画素)、ADR-395 (単位の分け方と BUG-0334 の測り方)、ADR-396 (U1a の第 1 部の API)、ADR-397 (絵・字形・統計の規則)、ADR-398 (試験の道具・CPU の参照・画素の比較の許し)、ADR-399 (ソリティアの GUI の 3 つのプロジェクト・`Game.Shaders`・apps のハーネスの GUI のケース)、ADR-410 (チェスの GUI と、フレームに分けた探索)、ADR-411 (固定画面のシューティング)、ADR-412 (ローグライクの GUI)、ADR-413 (弾幕シューティングと、半透明が重なる画素の許し)。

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
| `apps/games-core/<game>/gui/` | 既存のコア 4 本の GUI 版 (`cirka.toml` と `src/`)。`cui/` と同じく `{ path = ".." }` でコアに依存し、コアは変えない (麻雀 (FEAT-0344) だけは例外で、結果を変えずに、`settle` の前で止まる関数を公開する。§12.1.4) |
| `apps/games-core/<game>/gui/headless/`・`gui/sdl/` | GUI 版の 2 つの app (ADR-399)。`gui/` は後端に依存しない部分 (状態・`update`・`view`・配置・絵・場面の単体の試験) を持つライブラリのパッケージ (`src/Main.cirka` なし) で、`headless/` は `Gui.Headless` の `main` (台本を標準入力から読む。apps のハーネスのケースを持つ)、`sdl/` は `Gui.Sdl` の `main` (Linux では SDL3 がないので、ハーネスはリンクせずにコンパイルだけする) |
| `apps/games-core/<genre>/` | 新しいコア 3 本 (`shooter`・`bullet-hell`・`platformer`)。純粋なコア |
| `apps/games-core/<genre>/gui/` | 新しいコアの GUI 版 |
| `apps/games-core/<genre>/cui/` | 新しいコアの再生の app。画面なし・Vulkan なし (§8.3)。既存のコアの CUI の app と同じ置き場なので、`scripts/build-win-tests.sh` が `apps/games-core/*/cui` として探して Windows の試験の一覧に入れる (§10 の 1、U1b-4) |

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
| `Game.Def` (新規) | ゲームの定義の記録: `init : シード -> 状態`、`update : 入力 -> 状態 -> (状態, 合図の列)` (1 刻み。その刻みで鳴らす音の合図も返す、§4.3)、`view : 状態 -> Scene`。刻みの決め方 (§4.4) は `Def` に持たせず、`Game.Run` の入口の関数で選ぶ: `run`・`runWith` は `PerFrame`、`runFixed`・`runFixedWith` は `Fixed` (設定は `Game.Step.Config`、§12.2.1) | 純粋 |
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
- `data Pacing { PerFrame; }`: `PerFrame` だけで、U3 も変えない。`Fixed` は `Def` の欄ではなく、`Game.Run` の入口の関数 `runFixed`・`runFixedWith`・`fixedFrame` を呼んで選ぶ (§12.2.1)。これらは `defPacing` を見ない。`Pacing` に `Fixed` を足すと `Def` の表現と `game` が変わり、`Game.Def` を取り込むすべてのプログラムの IR が変わるからである。
- `data Def st` (非公開): 解像度・`init`・`update`・`view`・`pacing` (いつも `PerFrame`)。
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
- `hashText : String -> Int`: UTF-8 のバイトの 32 ビットの FNV-1a。`h = 2166136261` から、バイト `b` ごとに `h = ((h xor b) × 16777619) mod 2^32`。`h < 2^32` なので積は `2^57` 未満 (`(2^32 − 1) × 16777619` は `2^56` を少し超える) で、`Int` (64 ビット。演算はラップする) はあふれない。apps の再生と std には使えるハッシュがなかったので、これに決めた。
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
- `data Layered { MkLayered Int Int Int Int; }` (U5-0、§12.2.2): 深さ 1 以上の画素の数、一番深い `k`、許しを超えた画素の数、差の最大 (チャネルの差の最大)。
- `layered : Atlas -> Viewport -> Scene -> Picture -> Result String Layered` (U5-0、§12.2.2): GPU の絵と `render` を、画素ごとの深さ `k` を許しにして比べる。`k` は、`ordered` の順で、その画素の一番上の不透明な描くもの (テクセルのアルファ × 色のアルファが 255·255) より上の半透明の描くもの (0 でも 255·255 でもない) の数。完全に透明な描くもの (0) は数えない。場面から決め、帯の画素は 0。大きさが違えば `the pictures differ in size`。合格は許しを超えた画素の数が 0。

**`Game.Script`** (純粋、FEAT-0339、U2-0): 画面なしの `main` の台本の共通の命令。`readScript`・`readCommands`・`scriptCues`・`closeFrame`・`numbers`。型・規則・試験は §4.6。

§9.1 との関係: 描くもの 1 つごとに呼ぶ関数は `spriteOf` (引数 3 個) と、その中の `placed` (4 個)・`span` (4 個)・`texel` (5 個) だけである。`frameInput` は 3 個、`frame` は 5 個。`render` と `agreement` の画素ごと・描くものごとの関数は、`rowWords` (3 個)・`pixelAt` (4 個)・`painted` (5 個)・`texelOf` (4 個)・`along` (4 個)・`blend` (3 個)・`blendedAt` (4 個)・`partialAt` (4 個) で、`layered` のものは `layeredStep` (4 個)・`depthAt` (4 個)・`deeper` (5 個)。窓の中の位置と倍率は記録 (`Canvas`) で渡す。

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
   - **半透明が重なる画素**: 半透明の描くものが 2 枚以上重なると、下の色に残った差の上に次の丸めの誤差が足されるので、差が 2 になりうる。U1a の画素の比較は、半透明の描くものを重ねない場面だけを使う (`game_pixels` は、どの画素も半透明は 1 枚まで)。重なる場面の決まりは §12.2.2 の初めで決めた (ADR-413): CPU の参照の式は変えず、画素ごとの許しを、一番上の不透明な描くものより上の半透明の描くものの数 `k` にする (`Game.Test.layered`)。`game_layers` (U5-0) が、半透明が 2 枚重なる画素 (深さ 2)・不透明の上に半透明が 1 枚の画素 (深さ 1)・半透明の上に不透明の画素 (深さ 0) を含む場面で確かめる。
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

1. **`gui/sdl` の app は検証の層を要求しない。** `Vulkan.options` ではなく `Vulkan.MkOptions "<名前>" False` で設定を作る。`Vulkan.options` は検証の層を要求し、層がなければ `Invalid "the validation layer VK_LAYER_KHRONOS_validation is not installed"` で起動に失敗する。MoltenVK に層はなく、利用者の機械にも普通はない。検証は `gui/headless` の app (CI の lavapipe。`Vulkan.options`) と画面なしの試験が受け持つ。`tests/cross_build.rs` の `the_windowed_game_apps_never_ask_for_the_validation_layer` が、`apps/**/gui/sdl/src/Main.cirka` のどれも (注釈を除いて) `Vk.options` を持たず、`MkOptions … False` で作ることを静的に確かめる (ソリティア・チェス・シューティングの app が見つかることも確かめる)。
2. **`gui/sdl` と `gui/headless` の台本の実行は、`Game.Run.withEnvironment` を通す。** `CIRKA_GAME_FRAMES` (そのフレーム数で窓を閉じる) と `CIRKA_GAME_PNG` (最後のフレームの PNG の書き先) で、人のいない確認ができる (§10)。変数は `.env.sample` に空の値で書いてある (空は設定しないのと同じ。他の変数の「`VAR=` は使わない」と同じ規則で、compose が `.env` をコンテナに渡しても、ゲームは変わらない)。引数 (シードなど) は変えない。`tests/cross_build.rs` の `the_game_apps_run_through_the_environment` が、`apps/**/gui/sdl` と `apps/**/gui/headless` の `Main.cirka` のどれもが `R.withEnvironment env` を通し `main` が `Cap Environment` を取ることを、(注釈を除いて) 静的に確かめる。確かめる関数は、よい例・通さない例・注釈にだけ書いた例・能力を取らない例で自分も試され (悪い例が落ちること)、GUI の app (ソリティア・チェス・シューティングのそれぞれの `gui/sdl` と `gui/headless`) が見つかることも確かめる。
3. **`gui/headless` の app は、論理の大きさの CPU の参照の絵を PNG に書く方法を持つ** (ソリティアは §12.1.1 の `reference`)。GPU を使わず、窓の app の既定の引数で同じ始めの絵が得られる。`tests/cross_build.rs` の `the_headless_game_apps_have_the_reference_mode` が、`apps/**/gui/headless` のどれもの `Main.cirka` が語 `reference` を `Headless.Reference` に渡し、そのモジュールが `Game.Test.render` で描いて PNG を書くことを静的に確かめる (確かめる関数は悪い例でも試され、ソリティア・チェス・シューティングの app が見つかることも確かめる)。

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
     - 一覧への足し方 (U1b): `ci-cross: windows-tests` の `scripts/build-win-tests.sh` が、`apps/games-core/solitaire/gui/sdl` を `tests-win/gui/solitaire_sdl.exe` に、見本と同じ `SDL3.lib`・`vulkan.lib` でリンクする。`scripts/check-cross-artifacts.py --tests` は、この実行ファイルを必須にし (`GUI_GAMES`)、`SDL3.dll` と `vulkan-1.dll` を取り込むこと、C ランタイムの DLL を取り込まないこと、`vulkan-1.dll` から取り込む関数がローダの輸出するものだけ (核の関数と `VK_KHR_surface`・`VK_KHR_swapchain` の 10 個) であること、`SDL3.dll` が隣にあることを確かめる。チェスの `apps/games-core/chess/gui/sdl` も同じに `tests-win/gui/chess_sdl.exe` として作り、必須にする (U2b、FEAT-0339。`GUI_REQUIRED_DLLS` に同じ 2 つの DLL。スクリプトの一覧は `<名前>:<ディレクトリ>` の対の並びで、`tests/cross_build.rs` がすべての対を見る)。固定画面のシューティングの `apps/games-core/shooter/gui/sdl` も `tests-win/gui/shooter_sdl.exe` として同じに足した (U3c、FEAT-0340。`GUI_GAMES = ("solitaire_sdl", "chess_sdl", "shooter_sdl")`)。ローグライク (U4c、FEAT-0341) と弾幕の `apps/games-core/bullet-hell/gui/sdl` (`tests-win/gui/bullet_hell_sdl.exe`、U5c、FEAT-0342)、横スクロールのアクションの `apps/games-core/platformer/gui/sdl` (`tests-win/gui/platformer_sdl.exe`、U6c、FEAT-0343) と麻雀の `apps/games-core/mahjong/gui/sdl` (`tests-win/gui/mahjong_sdl.exe`、U7w、FEAT-0344) も同じに足した。後の単位のゲームは、この一覧 (`GUI_GAMES`・`GUI_REQUIRED_DLLS` とスクリプトの対) に足す。
     - macOS: CI のクロスのジョブは、プログラムをリンクしない (Mac で `cirka` がビルドする)。`scripts/mac-gui-smoke.sh` が `solitaire_sdl` と `chess_sdl` の名前で、同じ引数 (`-L` と rpath) で作り、名前を指したときだけ動かす。CI は動かさない。動かし方は下の「Mac の無人の確認」。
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
- **結果** (U1b-3、2026-12-28、FEAT-0338): 窓の絵 (1280 × 1088) と参照 (320 × 272) は倍率 4 で画素まで同じだった。この実行の余白は 0 だったので、Mac で余白が黒いことは確かめていない (余白は Linux の画面なしの試験で確かめている)。MoltenVK は成果物から直接つないだ (Vulkan の loader なし、検証の層なし)。窓が画面に見えたか・マウスで遊べるかは未確認。
- チェス (U2b、FEAT-0339): `sh scripts/mac-gui-smoke.sh WORK ARTIFACT chess_sdl` が、`chess_sdl` (`apps/games-core/chess/gui/sdl`、引数なし = 白が下・深さ 3) を同じ `CIRKA_GAME_FRAMES=180` と `CIRKA_GAME_PNG=<実行のディレクトリ>/chess_sdl.png` で動かし (上限 120 秒、終了コード 0 と PNG で合格)、続けて `chess_reference` (画面なしの app の `reference PATH`、引数なし = 同じ始め) を動かして CPU の参照の PNG を `results/` に写す。比較はここでもスクリプトではしない。窓の絵は、白が下で誰も指さない間は始めの局面のままなので、参照と比べられる (窓の絵は的の画素の大きさ、参照は 320 × 240)。人が遊ぶ実行は `chess_play` (名指ししたときだけ、上限 300 秒)。確かめること・確かめないことはソリティアと同じ。
- **結果** (U2、2026-12-28、FEAT-0339): Mac には 16:58 UTC に接続できず、main に入った後の 19:34 UTC に接続できた。u2-full3 (実行 52328220121) の成果物で `chess_sdl` と `chess_reference` が通り、窓の絵 (1280 × 960) と参照 (320 × 240) は倍率 4 で画素まで同じだった (余白は 0 なので、余白が黒いことは確かめていない)。`bench/chess-step` は Mac (arm64) で 1 回測り、深さ 3 の最悪の刻みは 3130 マイクロ秒 (4 ミリ秒未満) だった (FEAT-0339)。確かめていないのは、マウス (`chess_play`、人が遊ぶ)。Windows で確かめたのは、CUI の 181 件と `chess_sdl.exe` の取り込みの表まで (窓とマウスは未確認)。
- シューティング (U3c、FEAT-0340): `sh scripts/mac-gui-smoke.sh WORK ARTIFACT shooter_sdl` が窓の app を同じ形で動かし、続けて `shooter_reference` を、窓の app が出した刻みの数で動かす。`shooter_replay` は再生の app を Mac で作ってケースを比べる (§12.2.1 の「窓の app」と「x86-64 と arm64 の一致の確かめ方」)。人が遊ぶ名前 (`shooter_play`) は足していない。
- **結果** (U3c、2026-12-28、FEAT-0340): a16 (実行 52380660983) の成果物で、21:52 UTC に `shooter_sdl`・`shooter_replay`・`shooter_reference` が通った。窓の絵 (1024 × 960) と参照 (256 × 240) は倍率 4 で画素まで同じだった (余白は 0 なので、余白が黒いことは確かめていない)。`shooter_replay` は再生の 27 本がすべて期待の出力と同じで、arm64 で動かしたハッシュが x86-64 と同じことを示した。確かめていないのは、窓が画面に見えたか・キーとパッドで遊べるか・音が聞こえるか。Windows で確かめたのは、235 件 (再生の 54 行を含む) と `shooter_sdl.exe` の取り込みの表まで (窓・キー・パッド・音は未確認)。
- ローグライク (U4c、FEAT-0341): `sh scripts/mac-gui-smoke.sh WORK ARTIFACT dungeon_sdl` が、`dungeon_sdl` (`apps/games-core/dungeon/gui/sdl`、引数なし = シード 1・5 階・怪物あり) を同じ `CIRKA_GAME_FRAMES=180` と `CIRKA_GAME_PNG=<実行のディレクトリ>/dungeon_sdl.png` で動かし (上限 120 秒、終了コード 0 と PNG で合格)、続けて `dungeon_reference` (画面なしの app の `reference PATH`、引数なし = 同じ既定) を動かして CPU の参照の PNG を `results/` に写す。比較はここでもスクリプトではしない。手番の遊びで押下がなければ状態は変わらないので、窓の最後の絵は始めの場面で、参照と比べられる (窓の絵は的の画素の大きさ、参照は 480 × 270)。再生の名前 (`shooter_replay` の形) と人が遊ぶ名前は足していない (§12.1.3 の「Mac」)。確かめないことはシューティングと同じ (窓が画面に見えたか・キーとパッドで遊べるか)。
- **結果** (U4c、2026-12-29、FEAT-0341): a28 (実行 52438529372) の成果物で、04:25 UTC に `dungeon_sdl` と `dungeon_reference` が通った。窓の絵 (1920 × 1080) と参照 (480 × 270) は倍率 4 で画素まで同じだった (余白は 0 なので、余白が黒いことは確かめていない)。確かめていないのは、窓が画面に見えたか・キーとパッドで遊べるか。Windows で確かめたのは、`dungeon_sdl.exe` の取り込みの表 (DLL は 3 つで C ランタイムなし、`vulkan-1.dll` の関数は 91) まで (窓・キー・パッドは未確認)。
- 弾幕 (U5c、FEAT-0342): `sh scripts/mac-gui-smoke.sh WORK ARTIFACT bullet_hell_sdl` が、`bullet_hell_sdl` (`apps/games-core/bullet-hell/gui/sdl`、引数なし = 波 1) を同じ `CIRKA_GAME_FRAMES=180` と `CIRKA_GAME_PNG=<実行のディレクトリ>/bullet_hell_sdl.png` で動かし (上限 120 秒、終了コード 0 と PNG で合格)、最後の行 `bullet-hell-sdl: wave W, steps K, score C` から刻みの数 `K` を読み、続けて `bullet_hell_reference` (画面なしの app の `reference PATH 1 K`) を動かして CPU の参照の PNG を `results/` に写す (窓は実時間で刻むので、180 フレームの刻みの数は機械で変わる。シューティングの `shooter_sdl` と同じ形)。行がなければ `bullet_hell_reference` は動かさずに失敗にする。比較はここでもスクリプトではしない (窓の絵は的の画素の大きさ、参照は 256 × 320)。`bullet_hell_replay` は再生の app (`apps/games-core/bullet-hell/cui`) を Mac で作って `tests/cases/` の 34 ケースを比べる (`shooter_replay` と同じ関数 `run_replay`、結果は `results/bullet_hell_replay.tsv`)。`bullet_hell_bench` は `bench/bullet-hell` を `-O2` とリリースのランタイムで作って `600` で動かし (上限 300 秒)、終了コード 0 と標準出力が `bench/bullet-hell/expect` と同じなら合格。終了コードが 0 でなければ `600 cpu` で動かし直し、結果は失敗で、GPU の層の終了コードと標準エラーの最初の行を書く (バグとして起票する。`cpu` の行も残る)。標準出力と標準エラーは `results/bullet_hell_bench.txt` に写す。どれも名指ししたときだけ動き、人が遊ぶ名前は足していない。確かめないことはシューティングと同じ (窓が画面に見えたか・キーとパッドで遊べるか・音が聞こえるか)。
- **結果** (U5c、2026-12-29、FEAT-0342): a36 (実行 52473826951) の成果物で、08:58 UTC から `bullet_hell_sdl`・`bullet_hell_replay`・`bullet_hell_bench`・`bullet_hell_reference` が通った (4 つで 88 秒)。窓は 180 フレームで 14 刻み進み (`bullet-hell-sdl: wave 1, steps 14, score 0`)、窓の絵 (1024 × 1280) と参照 (256 × 320、`reference PATH 1 14`) は倍率 4 で画素まで同じだった (余白は 0 なので、余白が黒いことは確かめていない)。`bullet_hell_replay` は再生の 34 本がすべて期待の出力と同じで、arm64 で動かしたハッシュが x86-64 と同じことを示した。`bullet_hell_bench` は GPU の道 (MoltenVK) で終了コード 0、標準出力は `expect` と同じ。その後、同じ実行ファイルを `600` で 3 回・`3000` で 1 回・`600 cpu` で 1 回、順に直接動かし、どれも終了コード 0 で標準出力は `expect` と同じだった。時間は、GPU の道の 5 回のうち 4 回で目標を超えた (§12.2.2 の「Mac の値と目標」、BUG-0337)。確かめていないのは、窓が画面に見えたか・キーとパッドで遊べるか・音が聞こえるか。Windows で確かめたのは、実機での 303 件 (再生の 68 行を含む、a31 の成果物) と `bullet_hell_sdl.exe` の取り込みの表 (DLL は 3 つで C ランタイムなし、`vulkan-1.dll` の関数は 91) まで (窓・キー・パッド・音は未確認)。
- 横スクロールのアクション (U6c、FEAT-0343): `sh scripts/mac-gui-smoke.sh WORK ARTIFACT platformer_sdl` が、`platformer_sdl` (`apps/games-core/platformer/gui/sdl`、引数なし = 面 1) を同じ `CIRKA_GAME_FRAMES=180` と `CIRKA_GAME_PNG=<実行のディレクトリ>/platformer_sdl.png` で動かし (上限 120 秒、終了コード 0 と PNG で合格)、最後の行 `platformer-sdl: level N, steps K, score C` から刻みの数 `K` を読み、続けて `platformer_reference` (画面なしの app の `reference PATH 1 K`) を動かして CPU の参照の PNG を `results/` に写す (弾幕の `bullet_hell_sdl` と同じ形。何も押さなくても敵は歩き、自機に当たれば死んで面を始め直すが、乱数はないので、同じ刻みの数なら同じ状態になる)。行がなければ `platformer_reference` は動かさずに失敗にする。比較はここでもスクリプトではしない (窓の絵は的の画素の大きさ、参照は 320 × 240)。`platformer_replay` は再生の app (`apps/games-core/platformer/cui`) を Mac で作って `tests/cases/` の 38 ケースを比べる (`bullet_hell_replay` と同じ関数 `run_replay`、結果は `results/platformer_replay.tsv`)。どれも名指ししたときだけ動き、人が遊ぶ名前とベンチの名前は足していない (このゲームにベンチはない)。確かめること: 本物の Mac で作れ、窓を開き、180 フレームを描き、最後の絵が参照と同じ (回収した後で比べる)、再生のハッシュが arm64 でも x86-64 と同じ。確かめないことはシューティングと同じ (窓が画面に見えたか・キーとパッドで遊べるか・音が聞こえるか)。
- **結果** (U6c、2026-12-29、FEAT-0343): a42 (実行 52521592183) の成果物で、13:58 UTC の最初の実行は `platformer_replay` だけが通った。`platformer_sdl` は最後のフレームを PNG に書くところで `stack overflow` (終了コード 2) で止まり、最後の行がないので `platformer_reference` は動かなかった。窓の絵が倍率 2.0 で 1920 × 1440 と大きく、PNG の書き出しがファイルのバイトごとに再帰するためで (BUG-0338)、PNG を書かなければ既定のスタックで通る。14:08 UTC に、サンプルに `CIRKA_STACK_SIZE=2G` を付けて動かし直し (BUG-0338 が直るまでの回避策)、3 つが通った (3 つで 108 秒)。窓は 180 フレームで 189 刻み進み (`platformer-sdl: level 1, steps 189, score 0`)、窓の絵 (1920 × 1440) と参照 (320 × 240、`reference PATH 1 189`) は倍率 6 で画素まで同じだった (余白は 0 なので、余白が黒いことは確かめていない)。レビューが別に書いたモデルで面 1 を 189 刻み動かした絵とも、違う画素は 0 だった。`platformer_replay` は再生の 38 本がすべて期待の出力と同じで、arm64 で動かしたハッシュが x86-64 と同じことを示した。既定のスタックでの確認は、BUG-0338 を直した後にやり直す。確かめていないのは、窓が画面に見えたか・キーとパッドで遊べるか・音が聞こえるか。Windows で確かめたのは、実機での 379 件 (このゲームの再生の 76 行を含む、a42 の成果物) と `platformer_sdl.exe` の取り込みの表 (DLL は 3 つで C ランタイムなし、`vulkan-1.dll` の関数は 91) まで (窓・キー・パッド・音は未確認)。
- 麻雀 (U7w、FEAT-0344): `sh scripts/mac-gui-smoke.sh WORK ARTIFACT mahjong_sdl` が、`mahjong_sdl` (`apps/games-core/mahjong/gui/sdl`、引数なし = シード 1・親は席 0) を同じ `CIRKA_GAME_FRAMES=180` と `CIRKA_GAME_PNG=<実行のディレクトリ>/mahjong_sdl.png` で動かし (上限 120 秒、終了コード 0 と PNG で合格。窓は終わりに何も出さない)、続けて `mahjong_reference` (画面なしの app の `reference PATH`、引数なし = 同じ既定) を動かして CPU の参照の PNG を `results/` に写す。比較はここでもスクリプトではしない。親が席 0 で押下がなければ状態は変わらないので、窓の最後の絵は始めの場面で、参照と比べられる (窓の絵は的の画素の大きさで 1920 × 1080 の見込み、参照は 480 × 270)。ただし、窓の上でポインタが手牌の牌の上で動けば印が動くので、一致を期待するのはポインタのない人のいない確認だけである。再生の名前と人が遊ぶ名前と刻みの数を読む仕組みは足していない (新しい再生の app がなく、コアの CUI は Windows でも動いている。§12.1.4 の「Mac」)。確かめること: 本物の Mac で作れ、窓を開き、180 フレームを描き、最後の絵が参照と同じ (回収した後で比べる)。確かめないこと: 窓が画面に見えたか・キーとパッドとマウスで遊べるか・ポインタが窓の牌の上にあるときの絵。
- **結果** (U7w、2026-12-30、FEAT-0344): 全体の実行 52746090960 (main 91a4c170) の成果物 `cross-macos` で、本物の Mac に無人で `scripts/mac-gui-smoke.sh` を動かした (14:35 UTC に始め、U7w の麻雀の確認と U8 の 7 本を一緒に動かした。20 本すべてが通り、321 秒)。`mahjong_sdl` は 180 フレームの後に終了コード 0 で PNG を書き、`mahjong_reference` は CPU の参照 (シード 1・親は席 0) を書いた。窓の絵 (1920 × 1080) と参照 (480 × 270) は倍率 4 で画素まで同じだった (違う画素は 0、チャンネルの差の最大も 0)。余白は 0 なので、Mac で余白が黒いことは確かめていない (余白は Linux の画面なしの試験で確かめている)。MoltenVK 1.4.2 は成果物から直接つないだ (Vulkan の loader なし、検証の層なし)。確かめていないのは、窓が画面に見えたか (絵は描画の的から読む)・マウスで遊べるか。Windows (§10 の条件 1〜3): 条件 1 は同じ成果物 `cross-windows-tests` を実機で `scripts/win-run-tests.ps1` で動かし (14:46〜14:49 UTC)、一覧は 379 行、`379 run: 379 passed, 0 failed, 0 skipped` (7 つのゲームの CUI の app を release と debug のランタイムで、とランタイムの試験)。標準エラーは 24 件 (12 ケース × 2 つのランタイム) を比べて 24 件が同じで、違いは 0 だった。条件 2 は、全体の実行の取り込みの確かめで、7 つの `gui/<ゲーム>_sdl.exe` (`mahjong_sdl.exe` を含む) がどれも PE x86-64 のコンソールのプログラムで、`vulkan-1.dll`・`SDL3.dll`・`KERNEL32.dll` の 3 つだけを取り込み (C ランタイムなし)、`vulkan-1.dll` の関数は 91 だった (確かめの ok の行は 90 → 91、not-ok は 0。Mac の確かめは ok が 11 行)。条件 3 は、同じ GUI のコードが Linux の画面なし (lavapipe、apps-gui-2 の `mahjong/gui/headless` の 23 ケース) と上の本物の Mac で動いたこと。Windows の窓・入力は未確認。
- **結果** (U8、2026-12-30、FEAT-0345): 7 本の窓の app を、U7w と同じ実行 (全体の実行 52746090960、main 91a4c170 の成果物 `cross-macos`) で、本物の Mac に無人で動かした (14:35 UTC に始め、20 本すべてが通り、321 秒)。7 本とも、窓の絵と参照の絵を Mac の上で `png-compare.py` で比べ、違う画素は 0、チャンネルの差の最大は 0、余白は 0 だった (余白が黒いことは Mac では確かめていない。Linux の画面なしの試験で確かめている)。MoltenVK 1.4.2 は成果物から直接つないだ (Vulkan の loader なし、検証の層なし)。Apple clang 17.0.0。

| ゲーム | 窓の絵 | 参照 | 倍率 |
|---|---|---|---|
| ソリティア | 1280 × 1088 | 320 × 272 | 4 |
| チェス | 1280 × 960 | 320 × 240 | 4 |
| シューティング | 1024 × 960 | 256 × 240 | 4 |
| ローグライク | 1920 × 1080 | 480 × 270 | 4 |
| 弾幕 | 1024 × 1280 | 256 × 320 | 4 |
| アクション | 1920 × 1440 | 320 × 240 | 6 |
| 麻雀 | 1920 × 1080 | 480 × 270 | 4 |

  - 窓の app の標準出力: シューティングは `shooter-sdl: seed 1, steps 8, score 0`、弾幕は `bullet-hell-sdl: wave 1, steps 10, score 0`、アクションは `platformer-sdl: level 1, steps 21, score 0`。ほかの 4 本は何も出さない。参照は同じ引数 (刻みの数を含む) で動かした。
  - 再生の app (`shooter_replay`・`bullet_hell_replay`・`platformer_replay`) は、27・34・38 ケースがすべて期待の出力と同じ。
  - `bullet_hell_bench` (`-O2`、リリースのランタイム): `bench: bullet-hell total (us): median 271, p99 1132, max 1328, frames over 8000: 0`。値の読み方は 16-performance.md §4.4。
  - 見本: `gui_audio_tone` は `pushed 48000 frames`・`played 48000 frames, underrun 1516 frames` で終了コード 0 (誰も聴いていない)、`gui_triangle` は 120 フレーム・作り直し 1 回・検証の層なし。
  - **確かめたこと**: 7 本が本物の Mac で作れ、窓を開き、180 フレームを描き、最後の絵が CPU の参照と画素まで同じ。再生の app の arm64 でのハッシュが x86-64 と同じ。音の装置を開いて標本を送れる (`gui_audio_tone` が 48000 標本を送り、再生を報告した)。
  - **確かめていないこと**:
    - 窓が本当に画面に見えたか (絵は描画の的から読む。画面からではない)。
    - マウスやキーで遊べるか。Mac の前に人はいない。台本の入力は、Linux の画面なしの試験の台本のケースと再生の app が確かめている。
    - ゲームの自分の音 (シューティング・弾幕・アクションの効果音と旋律)。音の装置を使うのは見本 `gui_audio_tone` だけで、その報告も標本の数であり、聴いた人はいない。
  - Windows (§10 の条件 1〜3) は下の「U8 の Windows の結果」、人が遊んで確かめる任意の手順は「所有者の任意の手動の確認」。
- 人が遊んで確かめるのは任意のまま (上) で、完了の条件ではない。U8 の 7 本も同じ形で (`CIRKA_GAME_FRAMES`・`CIRKA_GAME_PNG`、各ゲームの参照の絵)、同じ「確かめること・確かめないこと」を書く。

### U8 の Windows の結果 (FEAT-0345、2026-12-30)

完了の条件 (上の 1〜3) の結果。どれも全体の実行 52746090960 (main 91a4c170) の成果物で、IR の門 52747200379 は基準 52691869424 と同一だった。

1. **条件 1 (規則と状態が Windows でも同じ出力)**: 成果物 `cross-windows-tests` を Windows の実機で `scripts/win-run-tests.ps1` で動かした (14:46〜14:49 UTC)。マニフェストは 379 行で、`# skipped` のコメントはない。結果の行は `win-run-tests: 379 run: 379 passed, 0 failed, 0 skipped` (7 つのゲームの CUI の app を release と debug のランタイムで、とランタイムの試験)。前の U6 の実行 (main 4ab1a4f5) も 379 だった。
   - **標準エラーの比べ**: Windows は標準エラーを比べない (§10 条件 1) ので、親 (Linux の側) が、実行の結果の `results/` と、リポジトリの `.stderr` を比べた。24 件 (`.stderr` のある 12 ケース × 2 つのランタイム) を比べて、24 件が同じで、違いは 0。`.stderr` のあるケースで、Windows の側のブロックがないものはない。
   - 「`.stderr` のない出力」と出た行が 1 つ (`solitaire_cui-won`) あるが、遠隔の道具が最後のブロックの終わりに足す `log:` の行で、プログラムの出力ではない (U5・U6 の実行も同じ行を出した)。
2. **条件 2 (GUI の実行ファイルが作れ、取り込みが想定どおり)**: 全体の実行の `check-windows.log` で、`gui/<ゲーム>_sdl.exe` の 7 本 (ソリティア・チェス・シューティング・ローグライク・弾幕・アクション・麻雀) すべてが PE x86-64 のコンソールのプログラムで、取り込む DLL は `vulkan-1.dll`・`SDL3.dll`・`KERNEL32.dll` の 3 つだけ (C ランタイムの DLL なし)、`vulkan-1.dll` から取り込む関数は 91 だった。確かめの ok の行は 91、not-ok は 0。

   | 実行ファイル | PE | 取り込む DLL | `vulkan-1.dll` の関数 |
   |---|---|---|---|
   | `gui/solitaire_sdl.exe` | x86-64 コンソール | 3 | 91 |
   | `gui/chess_sdl.exe` | x86-64 コンソール | 3 | 91 |
   | `gui/shooter_sdl.exe` | x86-64 コンソール | 3 | 91 |
   | `gui/dungeon_sdl.exe` | x86-64 コンソール | 3 | 91 |
   | `gui/bullet_hell_sdl.exe` | x86-64 コンソール | 3 | 91 |
   | `gui/platformer_sdl.exe` | x86-64 コンソール | 3 | 91 |
   | `gui/mahjong_sdl.exe` | x86-64 コンソール | 3 | 91 |

3. **条件 3 (同じ GUI のコードが Linux の画面なしと Mac で動く)**: Linux の画面なし (lavapipe) は、全体の実行 (成功) の中で、7 本の GUI のライブラリの画面なしの app のケース (`requires: vulkan`) が通った。Mac の実機 (MoltenVK) は上の U8 の結果。

**Windows の窓は未確認。** 窓を開くこと、入力 (キー・パッド・マウス)、実機のドライバでの描画、音、フレームの時間は、Windows では確かめていない。確かめたのは、規則と状態の出力 (379 件) と、GUI の実行ファイルの取り込みの表までである。残る危険は、DLL の置き場所 (`SDL3.dll` が実行ファイルの隣になければ起動しない)、SDL3 の Windows の層と実機のドライバの組み合わせ、時計の精度 (フレームの刻みの安定)。上の任意の手動の確認が、窓を Windows で確かめる唯一の道だが、遠隔の規則 (15 §3.4) で無人にはできない。

**一覧の漏れの防止** (U8): `tests/cross_build.rs` の `every_game_is_in_the_cross_lists_and_the_mac_smoke` が、`apps/games-core/*/gui/sdl` と `apps/games-core/*/cui` をゲームの名前を書かずに探し、窓の app が `check-cross-artifacts.py` の `GUI_GAMES`・`build-win-tests.sh` のリンクの一覧・`mac-gui-smoke.sh` の `<ゲーム>_sdl` と `<ゲーム>_reference` (作る名前の case と指せる名前の一覧) にあり、CUI の app が `CUI_GAMES` にあることを確かめる。`build-win-tests.sh` の CUI の app はスクリプトが自分で探すので、名前の一覧はなく、確かめない。

### 所有者の任意の手動の確認 (U8)

**任意であり、5A の完了の条件ではない。** 7 本を、窓のある実機で人が遊んで確かめるための手順で、1 本に 10 分ほど。ここで見つかった問題は、バグのチケットに起票する (結果の書き方は決まりがない。FEAT-0345 のメモに足してよい)。

- **作り方** (どのゲームも同じ。SDL3 と Vulkan が動く、画面のある環境が要る。Mac は MoltenVK): `scripts/mac-gui-smoke.sh` の `build_sample` と同じ引数で作る。

  ```
  cirka build --runtime=release -L<SDL3 のライブラリのディレクトリ> -L<Vulkan のローダ (Mac は MoltenVK) のディレクトリ> \
      -Wl,-rpath,<SDL3 のディレクトリ> -Wl,-rpath,<Vulkan のディレクトリ> \
      -o <出力のファイル> apps/games-core/<ゲーム>/gui/sdl
  ```

  ソリティアとチェスは、`sh scripts/mac-gui-smoke.sh WORK ARTIFACT solitaire_play` と `... chess_play` で、同じ作り方と起動を Mac の実機でまとめてできる (名前を指したときだけ。窓を閉じると終了コード 0、上限 300 秒)。
- **起動と終わり**: `CIRKA_GAME_FRAMES` と `CIRKA_GAME_PNG` を **設定しない** で動かす (設定すると、窓が自分で閉じる無人の形になる)。窓の閉じるボタンで終わる (Esc では終わらない)。終了コードは 0。シューティング・弾幕・アクションは、終わりに最後の状態の 1 行を標準出力に出す。
- キー・パッドは `Game.Input` の割り当て (§12 の各ゲームの表)。以下は、キーボードとマウスだけで足りる手順。パッドがあれば表のボタンも試せる。

| ゲーム | 起動 (引数) | 操作 | 見る・聴くこと |
|---|---|---|---|
| ソリティア | `solitaire-sdl [SEED [DRAW]]` (SEED 既定 1、DRAW は 1 か 3)。1 回目は引数なし、2 回目は `7 3` | マウスだけ。山札の押下で 1 枚 (DRAW 3 なら 3 枚) を捨て札へ。表の札を押したままドラッグして、場札の列か組札へ離す。山札が尽きたら山札の場所を押して捨て札を戻す。置けない手を離す | 札を持つと、その上の札が一緒に動く。置けない手は札が元に戻り、状態の行に理由 (`Cards cannot go there.` など) が出る。表の札・裏の札・空の枠の絵が読める。全部を組札に上げると `You won in N moves!` の帯 (長いので、勝ちは確かめなくてよい)。音はない |
| チェス | `chess-sdl [SIDE] [DEPTH]` (SIDE は `white`・`black`・`both`、DEPTH は 1〜4。既定は白が下・深さ 3)。1 回目は引数なし、2 回目は `black 2`、3 回目は `both 1` | マウスだけ。駒を押して選び、行き先の升を押す (2 回の押下)。または、駒をドラッグして離す。e2 から e4 を指す。ポーンを 8 段目まで進めて成りの選択 (枠の中の駒を押す)。右上の `New` ボタン | 選んだ駒と行き先の印。計算機が考える間 (`The computer is thinking.`) も窓が止まらず、閉じるボタンが効く。違法な手は理由の文が出て盤が変わらない。状態の行 (`White to move.` など)。音はない |
| シューティング | `shooter-sdl [SEED]` (SEED 既定 1) | `←` `→` (または `A` `D`) で動く。`Space` (または `↑` `W`) で撃つ (押し続けると連射、画面の弾は 2 発まで)。隊列を倒し、わざと敵の弾に当たって残機を 0 にし、`GAME OVER` の後、約 2 秒待って `Space` で始め直す | 自機・隊列・弾の動き。撃つ・当てる・敵の弾・倒れる・急降下・面を越える・残機が増える・終わり・面の始めの音 (短い自作の音と旋律)。音が画面と合っているか、途切れないか。終わりの行 `shooter-sdl: seed 1, steps K, score C` |
| ローグライク | `dungeon-sdl [--seed N] [--floors N] [--no-monsters] [--scenario NAME]` (既定は シード 1・5 階・怪物あり)。1 回目は引数なし、2 回目は `--floors 2` | 矢印 (または `H` `J` `K` `L` の vi のキー、テンキー) で歩く。斜めは `Y` `U` `B` `N`、または `Shift` を押しながら矢印。`S` か `Space` で休む。`G` で拾う。`A` で使う、`D` で置く (`Tab` と数字の `1`〜`8` で枠を選ぶ)。`Return` で階段を降りる。怪物に当たって倒れ、`Return` で新しいゲーム | 歩いた所だけ地図が明るくなり、離れると暗い「覚えた」色になる (視界)。壁にぶつかる・空の枠などの文がログ (画面の下) に出る。床・体力・級・経験・食べ物の欄と持ち物の枠。倒れると `You were slain by the ...`。音はない |
| 弾幕 | `bullet-hell-sdl [WAVE]` (WAVE 1〜999、既定 1)。1 回目は引数なし、2 回目は `5` | 矢印 (または `W` `A` `S` `D`) で動く。`Space` か `Z` で撃つ。`Shift` を押している間は低速 (自機の当たりの点が見える)。弾の模様をよけ、わざと当たって終わりにし、`GAME OVER` の後、約 2 秒待って `Space` で始め直す | 弾の数が多い波でも動きが滑らかで、入力が遅れない。撃つ・倒す・当たる・波の始め・波を越える・終わり・大太鼓の音。終わりの行 `bullet-hell-sdl: wave W, steps K, score C` |
| アクション | `platformer-sdl [LEVEL]` (LEVEL 1〜999、既定 1) | `←` `→` (または `A` `D`) で歩く。`Space` (または `↑` `W`) で跳ぶ (押している間は高く、早く離すと低い)。光る種を拾い、苔玉や石虫を上から踏み、茨を避ける。灯の石まで行って面を越える。わざと敵に当たって死に、面が始め直されることを見る | 画面が自機を追って動く。足場に乗る・頭を打つ・壁に当たる動き。跳ぶ・頭を打つ・種・踏む・死ぬ・面を越える・面の始め・終わりの音。終わりの行 `platformer-sdl: level N, steps K, score C`。初めて動かすときは、面の大きさが画面より広いことも見る |
| 麻雀 | `mahjong-sdl [--seed N] [--dealer D] [--wall TILES]` (既定はシード 1・親は席 0)。1 回目は引数なし、2 回目は `--seed 7 --dealer 2` | 自分の番: `←` `→` (または `A` `D`) で印の牌を動かし、`Return` か `Space` で切る。マウスは、手牌の上で動かすと印が付き、牌を押すと切る。`W` で和了 (ツモ・ロン)。`R` か `Tab` でリーチを選び (切れる牌だけ)、もう一度で取り消す。`K` でカン。他家の捨て牌への申し出 (ロン・ポン・チー・カン・見送り) は、`←` `→` かボタンの押下で選び、`Return` で決め、`Esc` で見送る。局が終わると `Return` で新しい局 | 計算機の手が約 0.4 秒ごとに 1 手ずつ見える。手牌・河・鳴き・ドラ・点の表示と、34 種の牌と裏の絵が読める。ボタンの並びと焦点の動き。断りの理由の文 (切れない牌を切ろうとしたとき)。終わりの枠 (役・点・`Press Return for a new hand.`)。音はない |

- Windows では、遠隔からは窓を見られない (15 §3.4)。窓を確かめるなら、CI の成果物 `cross-windows-tests` の `gui/<ゲーム>_sdl.exe` を、隣の `SDL3.dll` と一緒に Windows の機械へ持って行き、その機械の前で動かす (Vulkan のドライバが要る)。5A は、この結果を待たない。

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
| U5 | 弾幕シューティング。弾の模様を時刻の純粋な関数にする。多数のスプライトと当たりの判定の速さ。単位は U5-0 (`Game.Test.layered`)・U5a (コアと再生の app)・U5b (GUI のライブラリと画面なしの app)・U5c (窓の app・クロスの一覧・Mac の名前・`bench/bullet-hell`・文書) | FEAT-0342 |
| U6 | 横スクロールのアクション。タイルとの当たり、重力と跳躍、画面の追いかけ、自作の面のデータ。単位は U6-d (設計)・U6a (コア・面のデータ・再生の app)・U6b (GUI のライブラリと画面なしの app)・U6c (窓の app・クロスの一覧・Mac の名前・文書) | FEAT-0343 |
| U7 | 麻雀の GUI。牌 34 種と裏の自作の絵、手牌・河・鳴き・リーチ・点数の表示。単位は U7-d (設計)・U7a (コアの小さな変更・GUI のライブラリの前半)・U7b (ライブラリの後半)・U7c (画面なしの app と 23 のケース)・U7w (窓の app・クロスの一覧・Mac の名前・文書) | FEAT-0344 |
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

- コアは変えず (麻雀だけは例外で、結果を変えずに、`settle` の前で止まる関数を公開する。§12.1.4)、`Text`・`View` など CUI のモジュールは使わない。`<game>/gui/` が、コアの状態と規則の関数を呼び、`view` で場面を作り、マウスやキーを規則の入力に変える。
- 規則は伝統的なもので、権利はない。絵・名前・見た目は自作する (18 §1.1)。
- ソリティア (FEAT-0338): 入力はマウスだけ。札の自作の絵、場と山と捨て札の配置、ドラッグか 2 回の押下による移動、勝ちの表示。
  - 作り (FEAT-0338 の第 2 部 (b)、ADR-399) は §12.1.1。
- チェス (FEAT-0339): マウスでの指し手、成りの選択、駒の自作の絵。エンジンの探索がフレームを止めないこと: スレッドを使わず、根の手を 1 フレームに 1 つずつ探す (ADR-410)。
  - 作りは §12.1.2。
- ローグライク (FEAT-0341): タイルの地図、視界、ログの文字、キーの割り当て (U3 の割り当てを使う)。
  - 作りは §12.1.3。
- 麻雀 (FEAT-0344): 牌 34 種と裏の絵、手牌・河・鳴き・リーチ・点数の表示。UI の量が最大。
  - 作りは §12.1.4。窓の app・Windows の一覧・Mac の名前は U7w で足した。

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

| ケース | 中身 | `.opts` の `timeout` (`.opts` がなければ既定の 60 秒、`tests/apps.rs` の `DEFAULT_TIMEOUT_SECS`) |
|---|---|---|
| `won` | CUI の `won.stdin` の配りと 76 手を、ドラッグとクリックにしたもの (206 フレーム) | 120 秒 |
| `refusals` | シード 1 の配りで、コアの断り 4 種・GUI の断り 2 種・黙って戻す場合・伏せた札・絵の外 (41 フレーム) | 90 秒 |
| `longdrag` | 札を持ったまま 9998 フレーム動かして落とす (10002 フレーム、§8 の 5)。`memcheck: skip` (debug で 35.6 秒、50 倍で約 30 分。CI の実行 52285589031) | 180 秒 (`memcheck: skip`) |
| `longdrag-short` | 同じ入力を 100 回の移動で。valgrind でも動かす | 90 秒 |
| `badscript` | 台本の誤り: `script line 3: unknown command bogus`、終了コード 2 | 60 秒 (`.opts` なし。既定) |
| `pixels` | 上の画素の比較 | 120 秒 |
| `reference` | `reference /dev/null`: `wrote /dev/null: 320 x 272, seed 1, draw 1`。GPU を使わない | 120 秒 |
| `reference-unwritable` | 作れない場所 (`/nonexistent-solitaire-reference/x.png`): 終了コード 1 と上の 1 行 | 120 秒 |
| `reference-usage`・`reference-baddraw` | 引数なし、`DRAW` が 2: 使い方の 1 行と終了コード 2 | 60 秒 (`.opts` なし。既定) |
| `framelimit` | 環境 `CIRKA_GAME_FRAMES=5` で `wait 20` の台本: `summary: … frames 5` (数は期待どおり 5。環境の読みと上限の経路を通す) | 90 秒 |
| `badframes` | 環境 `CIRKA_GAME_FRAMES=0`: `CIRKA_GAME_FRAMES must be a whole number from 1 to 999999999, not '0'` と終了コード 2 | 60 秒 (`.opts` なし。既定) |

- valgrind の時間の大半は、窓と GPU の起動である。5 フレームだけの `framelimit` が、debug で 0.5 秒、valgrind で 108.9 秒かかった (CI の実行 52285589031 の `[apps-time]` の行。BUG-0333 の見積もりの 35 秒より大きい)。チェスの画面なしのケースは、CI の実行 52318771023 の `[apps-time]` の行で、debug が 0.7〜1.0 秒、valgrind が 104〜125 秒 (`longrun-short` は 1.2 秒と 138.1 秒) だった。`reference*` は GPU を使わないので valgrind でも 15〜18 秒、`badfen` などの誤りのケースは 3〜4 秒である。ケースごとの値は各 `.opts` のコメントに書いてある。
- **`apps` の時間と分割** (FEAT-0339): この 2 つの GUI の app (`gui`・`gui/headless`・`gui/sdl`) の検査は、`apps` のテストの valgrind の時間 3988 秒のうち 2097 秒 (52.6 %。チェス 1447 秒、ソリティア 650 秒) を占め、1 つの関数で 1438.79 秒かかって、取り決めた 1300 秒を超えた。ゲームが増えるたびに伸びるので、`tests/apps.rs` を `apps_gui` (パスが `apps/games-core/<ゲーム>/gui` かその下のプロジェクト) とそれ以外の `apps` に分け、CI のシャード `apps-gui` と `apps` で動かす (10-testing.md §6)。残りは 1891 秒 (47.4 %) で、ほぼ半分ずつになる。その後 GUI の関数が実行 52372117204 で 1108 秒 / 限度 1300 秒に達したので、`apps_gui` を `apps_gui_1` と `apps_gui_2` に分け (シャード `apps-gui-1` と `apps-gui-2`)、どちらが取るかをゲームの名前から `tests/apps.rs` の表 `GUI_SHARDS` だけで決める (FEAT-0341 の U4-s。今は `chess`・`dungeon` が 1、`shooter`・`solitaire` が 2、`bullet-hell`・`platformer` が 3。3 つ目の組 `apps-gui-3` は FEAT-0342 の U5-s で足した。§12.2.2 の「`apps` の組と時間」)。
- `Game.Run` の枠の試験は `tests/cirkalang/run/v010/game_run_limit.cirka` (`requires: vulkan`): 上限が描いたフレームだけを数えること (最小化の回を挟んでちょうど 5 フレーム)、窓を閉じる要求が上限より先なら 3 フレームで終わること、最後のフレームの PNG の大きさと、CPU の参照の PNG とのバイトの一致、書けない場所の誤り、環境の値の読み (純粋な部分。空の値は未設定と同じ、空白だけの `CIRKA_GAME_FRAMES` は誤り)。どの設定も付けない挙動は、これまでの `game_run` がそのまま確かめる。期待の出力は規則から手で書いた。

#### 12.1.2 チェスの GUI (FEAT-0339、ADR-410)

§12.1.1 と同じ形で作る。ここに書いていない点は §12.1.1 に従う。

**プロジェクト** (`apps/games-core/chess/gui/`)

| パス | パッケージ | 中身 |
|---|---|---|
| `gui/` | ライブラリ `chess-gui` (`chess = { path = ".." }`) | 名前空間は `ChessGui`。`ChessGui.Layout` (配置・升と画素の変換・当たり)・`ChessGui.Art` (絵と絵の集まり)・`ChessGui.Think` (フレームに分けた探索)・`ChessGui.Play` (状態・`update`・`view`・`Game.Def`・場面の単体の試験) |
| `gui/headless/` | app `chess-headless` (`chess`・`chess-gui` に依存) | `Gui.Headless` の `main`。台本を標準入力から読む (`Headless.Script`。設定の行はこのモジュール、命令は `Game.Script`、下)。引数 `pixels` で画素の比較 (`Headless.Pixels`)、引数 `reference` で CPU の参照の絵の PNG (`Headless.Reference`、下)。台本の実行は `CIRKA_GAME_FRAMES`・`CIRKA_GAME_PNG` を受ける (`Game.Run.withEnvironment`、§9.3 の規則 2)。検証の層は要求する (`Vulkan.options`) |
| `gui/sdl/` | app `chess-sdl` (`chess-gui` に依存) | `Gui.Sdl` の `main`。引数は持つ側 (`white`・`black`・`both`、既定 `white`) と深さ (1〜4、既定 3)。持つ側だけ、深さだけ (持つ側は白)、両方の 3 通りで、ほかの引数は `usage: chess-sdl [white\|black\|both] [DEPTH] (DEPTH is 1 to 4)` を出して終了コード 2 (読みは `ChessGui.Args`、`chess-headless` の `reference` と共有する)。窓は論理の大きさの 2 倍 (640 × 480、倍率 2)。**検証の層は要求しない** (`Vulkan.MkOptions "chess" False`、§9.3 の規則 1)。`CIRKA_GAME_FRAMES`・`CIRKA_GAME_PNG` を受け (`Game.Run.withEnvironment`、規則 2)、`CIRKA_GAME_FRAMES` が誤りなら終了コード 2、最後の絵が書けなければ 1。Linux ではリンクしない (`tests/build.opts` の `link: no`、18 §1.2)。Windows 向けは `build-win-tests.sh` が `chess_sdl.exe` にリンクし、取り込みの表を静的に確かめる (§10) |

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
- **既定の深さ**: `ChessGui.Play.defaultDepth` は **3** (CUI の既定は 2 のまま。CUI はフレームを持たない)。ベンチ (下) の CI の実行 (9y、実行 52299499670、`dbb3839d` を自分自身と比べる `ci-bench`) の結果、最悪の刻みが CI の機械で 4 ミリ秒未満の、一番深い深さを取った:
  - 深さ 2: 最悪の刻み 761 / 738 マイクロ秒 (base / head の実行。一番重い局面は 46 手の中盤)。
  - 深さ 3: 最悪の刻み 3397 / 3346 マイクロ秒 (48 手の中盤、根の手 45 番目。その探索全体は約 50 ミリ秒を 48 刻みで)。ほかは 46 手の中盤 3206 / 3215、取る手の多い局面 2244 / 2227、始めの局面 705 / 722、終盤 203 / 204 マイクロ秒。深さ 3 は 2 回とも 4 ミリ秒を満たした。
  - callgrind の `Ir` 5,876,787,421 (引数 1)、実時間 769.5 / 774.0 ミリ秒 (各 20 回)。IR の確認: `Main.timedStep$io$c$w$slow` と、インライン化された `Main.timedRuns$io$w$c` で、最初の `Std.Time.monotonic` の呼び出し、`ChessGui.Think.stepRoots$w`、2 つ目の時計の呼び出しの順になっている。
  - **余裕は約 15 %** (3.4 ミリ秒対 4 ミリ秒)。これは CI の x86-64 の実時間の値。Mac の実機 (arm64) では、main に入った後に 1 回測り、深さ 3 の最悪の刻みは 3130 マイクロ秒 (46 手の中盤、根の手 30 番目)、余裕は約 22 % だった (深さ 2 は 1090 マイクロ秒。値は FEAT-0339 のメモ)。
  - 値を変えるのは 1 つの定数 (`defaultDepth`) だけで、既定を使うケースは `defaultdepth` の 1 つだけ (ほかはどれも `depth` を明示する、下)。測った値と決めた深さは FEAT-0339 のメモにも書く。
  - 4 ミリ秒の規則が覆うのは既定の深さ (3) だけである。`chess-sdl` と台本は深さ 1〜4 を受け付けるが、既定より深い探索では刻み 1 つ (根の手 1 つの部分木) が 1 フレームより長くなりえ、絵がつかえる (止まりはせず、手は `bestMove` と同じ)。FEAT-0339 の「探索がフレームを止めない」は、既定の深さまでの約束とする。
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

**参照の絵** (`main` の引数 `reference PATH [持つ側] [深さ]`、`Headless.Reference`、§9.3 の規則 3): 始めの局面の場面 (`chessGame` の `defInit` の状態の `defView`) を、`Game.Test.render` (CPU) で倍率 1・窓が論理の大きさ (320 × 240、帯なし) として描き、`PATH` に PNG で書く。GPU は使わない。持つ側と深さの既定と検査は窓の app と同じ (`ChessGui.Args`: 既定は白と 3、深さは 1〜4)。

- 出力 (標準出力): `wrote PATH: 320 x 240, side S, depth D` (`S` は `white`・`black`・`both`)。
- 終了コード: 0 は書けた。1 は絵が作れない (絵の集まりの誤り) か、`PATH` に書けない (`cannot write PATH: cannot open PATH`)。2 は使い方の誤り (`usage: chess-headless reference PATH [white|black|both] [DEPTH] (DEPTH is 1 to 4)`、`PATH` がない・持つ側が違う・深さが 1〜4 でない・引数が多い)。どの誤りも標準出力に 1 行出す。
- **窓の app の絵と一致するのは、既定 (白が下) のとき**: 窓の app は 180 フレームを描くが、白が下なら誰も指さない間は状態が変わらず、最後のフレームは始めの局面である。黒が下だと計算機が白を指し始めるので、窓の絵は始めの局面ではなくなる (参照の絵は始めの局面のまま)。使い道は §10 の Mac の無人の確認で、引数を付けない実行を比べる。

**画素の比較** (引数 `pixels`): ライブラリの描き方と絵の集まりで作った小さな場面 3 つを `Game.Test.gpuRender` で描き、`agreement`・`bars`・手で選んだ画素・参照の絵のハッシュを出す。どれも倍率 1 で、上下左右に 2 画素の帯がある。

| 場面 | 論理 / 窓 | 中身 | 画素 × 描く数 |
|---|---|---|---|
| 升と駒 | 48 × 48 / 52 × 52 | 明るい升 (0, 0)、暗い升 (24, 0)、選んだ升 (0, 24)、王手の升 (24, 24)、黒の女王 (2, 2) とその上の四隅 (0, 0)、点 (33, 9)、白のナイト (2, 26)、白の王 (26, 26) | 2704 × 9 = 約 2.4 万 |
| 下の端の成り | 24 × 96 / 28 × 100 | 枠 (0, 0) と黒のナイト・ビショップ・ルーク・女王を (2, 2)・(2, 26)・(2, 50)・(2, 74) | 2800 × 5 = 1.4 万 |
| 終わり | 120 × 32 / 124 × 36 | 帯を `(−60, 4)`、`Stalemate. The game is drawn.` を `(−56, 12)` (左右にはみ出す) | 4464 × 30 = 約 13.4 万 |

- 混ぜる画素はないので、比較は全体で許し 0 (`0 blended`)。手で選んだ画素 (駒の縁と中、四隅の鉤、点、帯の縁と中、字のインク、帯の画素) とその理由は `Headless/Pixels.cirka` の注釈に書く。
- ハッシュは、§8 の規則の Python のモデル (U1a の第 2 部 (b) の `pixels.py` と同じもの。絵の行は `ChessGui.Art` のソースから読む) で求め、実行から写さない。盤全体は、画素ではなく場面の単体の試験で確かめる。

**ケース** (`gui/headless/tests/cases/`。`badscript`・`badfen` のほかは `requires: vulkan`)

どの台本も `depth` を書く (出力を既定の深さに依らせないため)。書かないのは、計算機が指さない `badfen`・`framelimit`・`badframes` と、**`defaultdepth`** だけ (既定の深さ 3 を `chess-headless` が使うことを示す。深さ 2 と 3 で違う手になる局面を選んだ)。`computer-mate` は、既定の深さが 2 から 3 になったとき、`depth 2` の行を足した (その出力は深さ 2 でも 3 でも同じ: コアの試験 `the player finds a mate in one` が両方で `a1a8` だが、既定を使うケースは `defaultdepth` に任せる)。`depth` の行を足しても `script line N` の番号は変わらない: 番号を期待する `badscript` は `depth 2` を持ち (4 行目の `side black` が誤り)、`badfen` は `depth` の行を持たず、誤りは `fen` の行 (2 行目) である。

`.opts` の `timeout` は、ソリティアの画面なしのケースの CI の実測 (debug の実行 0.5〜1.3 秒、valgrind の実行は 126〜213 倍、BUG-0335 の確認) から決めた値で、valgrind の上限は `timeout` の 5 倍 (`tests/apps.rs` の `MEMCHECK_FACTOR`)。チェスのケースの実測 (CI の実行 52318771023、debug が 0.7〜1.0 秒、valgrind が 104〜125 秒で、どれも上限の 450〜600 秒に収まる) は、各 `.opts` のコメントにある (この表には書かない)。

| ケース | 中身 | `.opts` の `timeout` (`.opts` がなければ既定の 60 秒、`tests/apps.rs` の `DEFAULT_TIMEOUT_SECS`) |
|---|---|---|
| `thinking` | `depth 2`・`side white`。e2e4 をドラッグ (フレーム 1〜3、`frame 3: you e2e4`)。探索はフレーム 4〜23 (黒の根の手 20)。その間のクリック (フレーム 6) が `frame 6: refused: The computer is thinking.`、`frame 23: computer b8c6 after 20 frames` (押下はその回の刻みより先に読むので、フレーム 23 の押下はまだ断られる。次の命令は 24 から)。g1f3 を 2 回の押下で (24〜27、`frame 26: you g1f3`)、探索 27〜48 (22 手) で `frame 48: computer g8f6 after 22 frames`。d2d4 をドラッグ (49〜51)、探索 52〜75 (24 手) で `frame 75: computer f6e4 after 24 frames`。`close` は 76。`fen: r1bqkb1r/pppppppp/2n5/8/3Pn3/5N2/PPP2PPP/RNBQKB1R w KQkq - 0 4`、`summary: moves 6, thinking no, banner no, frames 77`。手は CUI の `game` のケース (深さ 2) と同じ。状態の行の `Black is thinking: D of N.` が進むことは場面の単体の試験で確かめる | 120 秒 |
| `newgame` | `depth 2`・`side white`。e2e4 をドラッグ (フレーム 1〜3、`frame 3: you e2e4`)、古い探索はフレーム 4 から刻む。`wait 6` (4〜9、6 手まで) の後、ボタン (288, 16) をクリック (10・11): `frame 10: new game`。もう一度 e2e4 をドラッグ (12〜14、`frame 14: you e2e4`)、新しい探索は 15〜34 で `frame 34: computer b8c6 after 20 frames` (`wait 20` が 15〜34)。g1f3 をドラッグ (35〜37、`frame 37: you g1f3`)、その探索 (黒の根の手 22) はフレーム 38 から 59 までかかるが、`wait 5` (38〜42) の後の `close` (43) で途中で終わる。`fen: r1bqkbnr/pppppppp/2n5/8/4P3/5N2/PPPP1PPP/RNBQKB1R b KQkq - 2 2` (コアの `toFen`: Nf3 は歩の 2 歩でないので e.p. の升は `-`、半手は e4 で 0・Nc6 で 1・Nf3 で 2、手数は黒の Nc6 の後の 2。scratchpad の Python のモデルでも確かめた)、`summary: moves 3, thinking yes, banner no, frames 44`。**このケースが確かめるのは代の比べ**: 2 つの探索はどちらも e2e4 の後の同じ局面から始まるので、`toFen` の比べでは区別できない。古い探索を捨て忘れると、それがフレーム 23 (4 + 20 − 1) に b8c6 を出すか、フレームの数が変わる。`.stdin` の注釈にそう書く | 90 秒 |
| `computer-mate` | `depth 2`・`side black`・`fen 6k1/5ppp/8/8/8/8/5PPP/R5K1 w - - 0 1` (黒が下)。探索はフレーム 0〜19 (白の根の手 20)。フレーム 1 のクリックは `refused: The computer is thinking.`、`frame 19: computer a1a8 after 20 frames`・`frame 19: end: Checkmate. White wins.`、その後のクリック (フレーム 23) は `refused: The game is over.`。`close` は 25。`fen: R5k1/5ppp/8/8/8/8/5PPP/6K1 b - - 1 1`、`summary: moves 1, thinking no, banner yes, frames 26` | 90 秒 |
| `mate` | `depth 2`・`side both`。短い対局の詰み: f2f3 (ドラッグ)・e7e5 (2 回の押下)・g2g4・d8h4 で `end: Checkmate. Black wins.`。その後の押下は `refused: The game is over.`。`fen: rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3` (コアの試験の詰みの局面)、`moves 4`、`banner yes` | 90 秒 |
| `castling` | `depth 2`・`side both`・`fen r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1`。e1 から e3 へのドラッグは `refused: That move is not legal.`。e1g1 をドラッグ、e8c8 を 2 回の押下で。`fen: 2kr3r/8/8/8/8/8/8/R4RK1 w - - 2 2` | 90 秒 |
| `enpassant` | `depth 2`・`side both`・`fen 4k3/3p4/8/4P3/8/8/8/4K3 b - - 0 1`。d7d5、e5d6 (アンパッサン。行き先 d6 は点)。`fen: 4k3/8/3P4/8/8/8/8/4K3 b - - 0 2` | 90 秒 |
| `promotion` | `depth 2`・`side both`・`fen 8/P1P5/4k3/8/3K4/8/5p1p/8 w - - 0 1`。a7a8 で枠を開き、枠の外を押して取りやめる (行なし、歩は a7 のまま)。もう一度 a7a8 で女王 (上の端)、f2f1 でルーク (下の端の枠: 区画は f1 が女王、f2 がルーク)、c7c8 でナイト、h2h1 でビショップ。4 種を 1 回ずつ。`fen: Q1N5/8/4k3/8/3K4/8/8/5r1b w - - 0 3` | 90 秒 |
| `refusals` | `depth 2`・`side white`・始めの局面。黒の駒 (e7) の押下 `It is White's turn.`、空いた升 (d4) の押下は行なし、e1 の押下 `That piece cannot move.`、e2 を選んで e5 `That move is not legal.`、e2 を選んで黒の駒 d7 `That move is not legal.`、e2 を選んで d2 を押すと選び直し (行なし)、盤の外の押下で選びを消す (行なし)、e2 を窓の外へドラッグ (戻って選んだまま、行なし)、e2 をもう一度押して離す (選びをやめる、行なし)、e2 を選んで e4 を押す (`you e2e4`)、探索の間の押下 `The computer is thinking.`、`computer b8c6 after 20 frames` | 90 秒 |
| `longrun` | `depth 2`・`side white`。e2 の歩を持ったまま 9998 フレーム動かし (`repeat 4999 move 200 60; move 172 164`)、e4 で離す (フレーム 10000、`you e2e4`)、探索 10001〜10020 で `frame 10020: computer b8c6 after 20 frames`、`wait 20` の後の `close` は 10021 (フレーム 10022)。初めは `memcheck: skip` | 180 秒 (`memcheck: skip`) |
| `longrun-short` | 同じ入力を 100 回の移動で (離すのはフレーム 102、計算機の手はフレーム 122、`close` は 123、フレーム 124)。valgrind でも動かす | 90 秒 |
| `badscript` | `depth 2`、`click 76 20`、`side black` の順: `script line 4: side must come before the first command`、終了コード 2 (1 行目は注釈) | 60 秒 (`.opts` なし。既定) |
| `badfen` | `fen 8/8/8/8/8/8/8/8 w - - 0 1` (王がない): `script line 2: fen: not a FEN of a legal position`、終了コード 2 | 60 秒 (`.opts` なし。既定) |
| `defaultdepth` | **`depth` の行がない** (既定の深さ 3 を `chess-headless` が使うことを示す)・`side black`・`fen 8/8/4R3/8/8/K7/8/1k6 w - - 0 1` (白の王 a3・ルーク e6、黒の王 b1。計算機は白)。白の合法手は 17 (王 3: a4・b3・b4 (a2・b2 は黒の王に隣り合う)、ルーク 14)。深さ 3 (白・黒・白) は 2 手詰め `e6c6` (黒の王は a1 しかない: a2・b2 は白の王の隣、c1・c2 はルークの c ファイル。次に c6c1 で詰み) を見つけて指す。深さ 2 では 17 手とも 500 点 (駒の取り合いがない) で、先に来る手 (起点の升が一番小さい a3 の王の手) を指すので、**既定が 2 のままなら別の手になる**。`frame 16: computer e6c6 after 17 frames`、`fen: 8/8/2R5/8/8/K7/8/1k6 b - - 1 1`、`summary: moves 1, thinking no, banner no, frames 19` (`wait 17`、`close` は 18)。2 手詰めが唯一であることと、深さ 2 の違いは、scratchpad の Python の探索のモデル (`Chess.Search` と同じ規則。歩・キャスリング・アンパッサンなし) でも確かめた | 90 秒 |
| `reference` | `reference /dev/null`: `wrote /dev/null: 320 x 240, side white, depth 3`。GPU を使わない (`requires: vulkan` なし) | 120 秒 |
| `reference-black` | `reference /dev/null black 2`: `wrote /dev/null: 320 x 240, side black, depth 2` | 120 秒 |
| `reference-unwritable` | 作れない場所 (`/nonexistent-chess-reference/x.png`): 終了コード 1 と `cannot write … : cannot open …` の 1 行 | 120 秒 |
| `reference-usage`・`reference-baddepth` | 引数なし、`reference /dev/null black 5` (深さが 1〜4 でない): `usage: chess-headless reference PATH [white\|black\|both] [DEPTH] (DEPTH is 1 to 4)` と終了コード 2 | 60 秒 (`.opts` なし。既定) |
| `framelimit` | 環境 `CIRKA_GAME_FRAMES=5` で `wait 20` の台本: `summary: moves 0, thinking no, banner no, frames 5` (その前の `fen:` 行は始めの局面)。環境の読みと上限の経路を通す | 90 秒 |
| `badframes` | 環境 `CIRKA_GAME_FRAMES=0`: `CIRKA_GAME_FRAMES must be a whole number from 1 to 999999999, not '0'` と終了コード 2 | 60 秒 (`.opts` なし。既定) |
| `pixels` | 上の画素の比較 | 90 秒 |

- 計算機の手と探索のフレームの数: 始めの局面から e2e4 の後の黒の合法手は 20 (`b8c6`)、1. e4 Nc6 2. Nf3 の後は 22 (歩 7 本 × 2、c6 のナイト 5、g8 のナイト 2、a8 のルーク 1。`g8f6`)、3. d4 の後は 24 (歩 6 本 × 2、c6 のナイト 5、f6 のナイト 5、a8 と h8 のルーク 1 ずつ。`f6e4`)、詰みの局面の白は 20 (a1 のルーク 12、王 2、歩 6。`a1a8`)。手は CUI の `game` と `goundo` のケースの値。
- 台本の画素は、白が下の升の中央 `(76 + 24 f, 188 − 24 r)` (黒が下は `(244 − 24 f, 20 + 24 r)`)。各ケースのフレームの番号は `Game.Script` の命令の表から数え、`.stdin` の注釈に書く。
- 各ケースの `.opts` には、§12.1.1 と同じく実測 (debug と valgrind の時間と CI の実行の番号) と `timeout` を書く (`thinking` は 120、`longrun` は 180)。
- `longrun` の `memcheck: skip` は、ソリティアの `longdrag` と同じ規則で決める: debug の時間の 50 倍が 5 分以下なら skip を外し、余裕のある `timeout` を付ける。前の「valgrind で 25 分ほど」は、BUG-0335 の修正 (`Gui.Headless` が毎フレーム残りの台本をすべて読んでいた) の前の見積もりである。測った結果 (CI の実行 52318771023): `longrun` は debug で 42.1 秒で、50 倍は約 35 分と 5 分を大きく超えるので、`memcheck: skip` のままにする。同じ入力の `longrun-short` (debug で 1.2 秒、valgrind で 138.1 秒) が valgrind を受け持つ。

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
2. `chess-sdl` を Windows 向けに作り (`scripts/build-win-tests.sh` が `tests-win/gui/chess_sdl.exe` にリンクする)、取り込む DLL (`SDL3.dll`・`vulkan-1.dll`) と記号を CI で静的に確かめる (`scripts/check-cross-artifacts.py` の `GUI_GAMES`・`GUI_REQUIRED_DLLS`、`tests/cross_build.rs`。ソリティアの U1b-1 と同じ。U2b)。チェスの CUI は U1b-4 の Windows の CUI の一覧にすでにある (`apps/games-core/*/cui` を名前を書かずに探す)。
3. 同じ `chess-gui` のコードを、Linux の画面なしのケースと Mac の実機 (`scripts/mac-gui-smoke.sh` の `chess_sdl`・`chess_reference`・`chess_play`、名指ししたときだけ。窓は 180 フレームで自分で閉じ、最後の絵を書く) で動かす。Windows の窓は未確認と報告する。

**引数は 8 個以下 (§9.1)**: 描くもの 1 つごとに呼ぶ関数は、升の左上 (`Facing` と升、2 個)、升の絵 (局面の見え方の記録と升、2 個)、駒の描くもの (記録・升、2 個)、行き先の印 (記録・升、2 個) と `Game.Font.text` (4 個) で、どれも 4 個以下にする。見え方 (下にする色・選び・最後の手・王手の升・行き先の一覧) は記録 `Look` にまとめて渡す。根の手 1 つごとに呼ぶ `stepSearch` の中の関数は、`Search` の記録と `k` (2 個) を取る。コアの `negamax` (5 個)・`searchMoves` (7 個) はコアのもので、変えない。

#### 12.1.3 ローグライクの GUI (FEAT-0341、ADR-412)

§12.1.1・§12.1.2 と同じ形で作る。ここに書いていない点は §12.1.1 に従う。U4 の単位の分け方は FEAT-0341 のメモに書く。

**プロジェクト** (`apps/games-core/dungeon/gui/`)

| パス | パッケージ | 中身 |
|---|---|---|
| `gui/` | ライブラリ `dungeon-gui` (`dungeon = { path = ".." }`) | 名前空間は `DungeonGui`。`DungeonGui.Art` (絵と絵の集まり)・`DungeonGui.Look` (場面: 地図・欄・ログ・持ち物・終わりの帯。場面の単体の試験)・`DungeonGui.Controls` (割り当てと、入力から命令への変換と繰り返し)・`DungeonGui.Play` (状態・`update`・`view`・`Game.Def`・記録)・`DungeonGui.Args` (窓の app と `reference` が共有する引数の読み) |
| `gui/headless/` | app `dungeon-headless` (`dungeon`・`dungeon-gui` に依存) | `Gui.Headless` の `main`。モジュールは `Main`・`Headless.Script` (設定の行。命令は `Game.Script`)・`Headless.Report` (要約の行とハッシュ)・`Headless.Pixels`・`Headless.Reference`。検証の層を要求する (`Vulkan.options`) |
| `gui/sdl/` | app `dungeon-sdl` (`dungeon-gui` に依存) | `Gui.Sdl` の `main`。検証の層を要求しない (§9.3 の 1)。Linux ではリンクしない (`tests/build.opts` の `link: no`)。`Main` が `Dungeon.*` を取り込むなら `dungeon` にも依存する (パッケージは直接の依存のモジュールだけを取り込める。U3c)。作った形 (U4c): `Main` は `DungeonGui.*` だけを取り込むので、依存は `dungeon-gui` だけ |

- コア (`dungeon` の `src/` と `cui/`) は変えない。GUI が使うのは、`Dungeon.Game` (`newGame`・`play`・`Action` の構成子・`clearLog`・`logOf`・`getS` と `sX` などの欄・`status`・`packOf`・`floorOf`・`exploredOf`・`monstersOf`・`pickupsOf`・`mKind`・`mX`・`mY`・`mHp`・`mSleep`・`pickupItem`・`pickupX`・`pickupY`・`nthMonster`・`nthPickup`・`monsterIndexAt`・`pickupIndexAt`・`visibleAt`・`heroAtk`・`heroDef`・`monsterName`・`itemName`・`packLimit`)、`Dungeon.Map` (`widthOf`・`heightOf`・`tilesOf`・`tileAt`)、`Dungeon.Scenario` (`scenarioGame`・`isScenario`・`scenarioNames`) の公開の関数だけ。コアに `private` の関数はない。
- 文字のモジュールは使わない: `Dungeon.View` (地図の文字・状態の行・終わりの文・持ち物の文) と、`Dungeon.View` を取り込む `Dungeon.Keys` (1 バイトのキーの読み)。`Dungeon.Scenario` は `Dungeon.Game` だけを取り込む地図のデータなので使う。
- コアに足りないもの: 空腹の語 (`View.hungerWord` の閾値 100・30・0) と倒したものの名前の選び (`View.killerText`) は `View` にしかない。どちらも数行で、GUI の `Look` に写す (コアの規則ではなく見せ方)。ほかに足りないものはない。
- 1 回の行動は、コアの `play` を 1 回呼ぶこと。GUI は規則を書き直さない (壁・空の枠・階段のない所の断りも、コアの文をそのまま出す)。
- `update` は時刻にも刻みの数にも依らない (`PerFrame`、§4.4)。キーの繰り返しはフレームの数で数える (下)。音の合図は出さない (下)。
- 題名は付けず、ジャンルの言葉で呼ぶ (窓の題名は `Dungeon`)。絵はすべて自作で、既存の作品のタイル・姿・配色・画面の並びをまねない。

**画面** (論理の画素。原点は左上)

- 論理の解像度は **480 × 270** (倍率 4 で 1920 × 1080)。
- **地図**: タイルは **8 × 8**。床 1 つの全体 (生成した床は 45 × 21) を **動かさずに** 置く (追いかけない)。タイル `(x, y)` の左上は **`(4 + 8x, 4 + 8y)`** で、地図は `x` が 4〜363、`y` が 4〜171。原点は床の大きさによらず同じ (小さな試しの地図は左上に寄る)。`x < 45` かつ `y < 21` のタイルだけを描く (コアの床はどれも収まる。生成は 45 × 21、試しの地図は 11 × 6 まで)。
- **欄** (地図の右): `x = 372`、行 `i` (0〜15) の `y` は `4 + 10i`。1 行は 13 字 (104 画素、372〜475) まで。

| 行 | 文 | 色 |
|---|---|---|
| 0 | `Floor F/N` (`sFloor`・`sFloors`) | 白 |
| 1 | `HP H/M` (`sHp`・`sMaxHp`) | `4H ≤ M` なら赤、ほかは白 |
| 2 | `Lv L` | 白 |
| 3 | `Xp X/N` (`N = 10L`) | 白 |
| 4 | `Atk A` (`heroAtk`) | 白 |
| 5 | `Def D` (`heroDef`) | 白 |
| 6 | `Food F` | 白 |
| 7 | 空腹の語: `F > 100` は `Fed`、`> 30` は `Hungry`、`> 0` は `Weak`、ほかは `Starving` | 語ごとの色 (下) |
| 8 | `Turn T` | 白 |
| 9 | `Kills K` | 白 |
| 10 | `Pack P/8` (`P` は持ち物の数、8 は `packLimit`) | 白 |
| 11 | なし | |
| 12・14 | `Weapon`・`Armour` | 灰 |
| 13・15 | 持っている武器・着ている鎧の名前 (`itemName`。どれも 12 字以下)、なければ `none` | 白 |

- **ログ** (地図の下): 4 行。行 `k` (0〜3) を `(4, 178 + 10k)` に。1 行は 59 字 (472 画素) まで。
  - GUI は自分のログを持つ: 最後の 4 つの文と、それぞれが新しいかの印。行動 (コアの呼び出し) のたびに、まず持っている文をすべて古くし、`clearLog` したゲームで `play` を呼び、返ったゲームの `logOf` を逆にした文 (起きた順) を新しい文として後に足し、最後の 4 つを残す。コアの呼び出しのない入力 (枠の選び) はログを変えない。新しいゲームでログを空にする。
  - 折り返し: 文を空白で語に分け、語を足しても 59 字以下なら同じ行に、超えれば次の行に置く (59 字を超える語は 59 字で切る。コアの文にはない)。コアの一番長い文 `The hush bell rings; every monster on the floor falls asleep.` (61 字) は `… on the floor falls` (53 字) と `asleep.` の 2 行になる。ほかの文はどれも 54 字以下で 1 行。
  - 4 つの文を折り返した行のうち、**最後の 4 行** を上から並べる (文が少なければ上から詰め、下が空く)。新しい文の行は白、古い文の行は灰。
- **持ち物** (ログの下): 枠 `s` (0〜7) の行の左 `x0 = 4 + 240 (s div 4)`、`y = 226 + 10 (s mod 4)`。枠ごとに、選んだ枠なら印 `>` を `(x0, y)` (黄)、番号 `s + 1` を `(x0 + 8, y)` (物があれば白、なければ灰)、物があればその絵を `(x0 + 24, y)` と名前を `(x0 + 40, y)` (白。一番長い `surveyor's chart` は 16 字で、`x0 + 167` まで)。
- **終わりの帯** (`status` が 0 でないとき): 352 × 40 の帯の絵を `(8, 68)` に (地図の中央 `(184, 88)` に合わせる)。3 行の文を白で、中央 184 に揃えて `(184 − 4 · 字数, y)` に置く。
  - `y = 74`: 倒れた (`status` 1) なら `You were slain by the <monsterName>.` (一番長い `lamp wraith` で 34 字)、飢えた (`sKiller` が −1) なら `You starved to death.`。勝った (`status` 2) なら `The Lantern Heart is yours!`。
  - `y = 84`: `Floor F, turn T, level L, kills K.`
  - `y = 94`: `Press Return for a new game.`
  - 帯の中に収まるのは 43 字まで (`x ≥ 12`)。2 行目は 9 階・99999 手・99 級・999 体でも 41 字。
- 色 (どれもアルファ 255): 白は `Draw` の既定、灰 `(136, 136, 136)`、黄 `(255, 224, 96)`、赤 `(224, 72, 64)`。空腹の語は `Fed` `(144, 208, 120)`・`Hungry` `(232, 200, 96)`・`Weak` `(232, 144, 64)`・`Starving` 赤。覚えているタイルの色 (下) は `(160, 160, 176)` (レビューの決定)。
- 地図の外の画面は黒 (フレームを黒で消す。背景の絵は描かない)。

**視界** (コアの規則をそのまま描く。CUI の `View.cellCode` と同じ選び)

- 見えている: `visibleAt g x y` (勇者の隣の 8 タイルと、勇者のいる部屋とその壁)。覚えている: `exploredOf` の値が 1 (見えたことがある。地図の巻物で全部が 1 になる)。
- タイル: 覚えているタイルだけを描く。絵は `95 + tile` (0 岩 → 95 壁、1 部屋の床 → 96、2 通路 → 97、3 階段 → 98、4 灯の心臓 → 99)。見えていれば色は白、見えていなければ覚えているタイルの色 (暗くする)。覚えていないタイルは描かない (黒)。見えているタイルは、ターンの終わりの `explore` で覚えているタイルになっているので、見えていて覚えていないタイルはない。
- タイルの上のもの: 見えているタイルだけ。1 つのタイルには 1 つだけ描き、優先は 勇者 > 怪物 > 物 (CUI と同じ)。物は `pickupIndexAt` の最初の 1 つ (同じタイルに 2 つあっても 1 つ)。見えていないタイルの怪物と物は、覚えていても描かない (CUI と同じ)。
- 勇者の下の物は描かない (踏んだときのコアの文 `You see a … here.` が知らせる)。

**描く順** (どれも層 0、列の順)

1. タイル: 行 `y` = 0〜20 (上から)、各行は `x` = 0〜44 (左から)。覚えているタイルだけ。
2. タイルの上のもの: 同じ順で、見えていて勇者のいないタイルの怪物 (`101 + 種類`) か、なければ物 (`106 + 物`)。
3. 勇者 (100) を `(4 + 8 sX, 4 + 8 sY)`。
4. 欄 (行 0〜15 の順)。
5. ログ (上の行から)。
6. 持ち物 (枠 0〜7、各枠は 印・番号・絵・名前 の順)。
7. 終わりの帯と 3 行の文。

- 1 フレームの描くものは多くて約 1700 (タイル 945・上のもの 40 ほど・勇者 1・欄 208・ログ 236・持ち物 153・帯 130)。`setup` の上限 4096 より少ない。
- `view` はタイルの列 (`tilesOf`) と覚えの列 (`exploredOf`) を一緒にたどる (1 回の走査。`at` でタイルごとに数えると 945 × 945 / 2 回の歩みになる)。

**絵の集まりの絵の番号** (`DungeonGui.Art`。`packAtlas 480` でこの順に詰める)

| 番号 | 絵 | 大きさ |
|---|---|---|
| 0〜94 | 字形 (`Game.Font`、空白が 0) | 8 × 8 |
| 95〜99 | タイル: 壁・部屋の床・通路・階段・灯の心臓 | 8 × 8 |
| 100 | 勇者 | 8 × 8 |
| 101〜105 | 怪物 (コアの種類 0〜4 の順: 苔のなめくじ・灰の鼠・宵の蛾・骨の蟹・灯の亡霊) | 8 × 8 |
| 106〜113 | 物 (コアの物 0〜7 の順: パン・薬・白墨の短剣・鐘の槌・綿入れの上着・錫の板・測量図・静めの鐘) | 8 × 8 |
| 114 | 終わりの帯 (縁 2 画素 `(200, 160, 72)`、中 `(24, 20, 48)`。関数で作る) | 352 × 40 |

- 詰め方 (Python で §4.5 の規則を写して確かめた): 1 棚に `floor((480 + 1) / 9) = 53` 個。字形 0〜52 が `y = 0`、53〜94 と絵 95〜105 が `y = 9` (95 は `(378, 9)`、105 は `(468, 9)`)、106〜113 と帯が `y = 18` (113 は `(63, 18)`、帯は `(72, 18)`)。絵の集まりは **480 × 58**。Vulkan の絵の大きさの保証の最小 4096 (`maxImageDimension2D`、15 §2) より十分小さい。
- 絵は `ChessGui.Art` と同じく、文字の行とパレットでソースに書く (帯は同じ色の行を関数で作る)。行は U4a が描き、レビューで既存の作品に似ていないことを確かめる。決めること:
  - タイル (95〜99) は 8 × 8 のすべての画素が不透明 (覚えているタイルの色を掛けても穴が空かない)。壁は石の積み (目地 `(56, 52, 64)`、石 `(112, 108, 124)`)、床は暗い地 `(44, 40, 48)` に点 `(76, 70, 82)`、通路は `(58, 50, 40)` に点 `(90, 78, 60)`、階段は床の地に右下へ狭まる 4 段 (明 `(176, 168, 148)`、暗 `(96, 90, 80)`)、灯の心臓は床の地に提げ灯 (枠 `(120, 88, 40)`、硝子 `(255, 208, 96)`、芯 `(255, 248, 200)`)。
  - 覚えているタイルの色 `(160, 160, 176)` を掛けた色 (`round(t·x / 255)`、Python で求めた): 壁の目地 (35, 33, 44)・石 (70, 68, 86)、床の地 (28, 25, 33)・点 (48, 44, 57)、通路の地 (36, 31, 28)・点 (56, 49, 41)、階段の明 (110, 105, 102)・暗 (60, 56, 55)、心臓の枠 (75, 55, 28)・硝子 (160, 131, 66)・芯 (160, 156, 138)。見えている壁の石 (112, 108, 124) とも、見えていない黒とも分かれる。前の案の `(104, 104, 120)` では床の地が (18, 16, 23)・点が (31, 29, 39)・通路の点が (37, 32, 28) で、黒とほとんど分からなかった。U4b の `reference` の絵がまだ読みにくければ、タイルの元の色を明るくしてよい。
  - 勇者・怪物・物 (100〜113) は地が透明 (`.`) で、下のタイルが見える。勇者は頭巾と外套 `(72, 120, 200)`・顔 `(232, 196, 160)`・手の蝋燭 `(240, 236, 220)` と炎 `(255, 224, 96)`。怪物は種類が色と形で見分けられること: なめくじ (緑 `(96, 168, 72)`、角 `(40, 88, 32)`)、鼠 (灰 `(150, 146, 140)`、尾 `(208, 140, 140)`)、蛾 (翅 `(148, 112, 196)`、胴 `(72, 56, 96)`)、蟹 (骨 `(228, 220, 196)`、影 `(150, 140, 120)`)、亡霊 (淡 `(176, 220, 236)`、中の灯 `(255, 240, 160)`)。物: パン (皮 `(176, 112, 48)`、明 `(224, 176, 104)`)、薬 (瓶 `(170, 200, 220)`、中 `(208, 48, 64)`、栓 `(140, 100, 60)`)、短剣 (刃 `(236, 236, 228)`、柄 `(120, 84, 48)`)、槌 (頭 `(180, 150, 70)`、柄 `(120, 84, 48)`)、上着 (`(120, 72, 120)`、縫い目 `(180, 130, 180)`)、板 (`(176, 184, 196)`、鋲 `(96, 100, 112)`)、測量図 (紙 `(232, 216, 168)`、線 `(96, 72, 48)`)、静めの鐘 (`(212, 180, 80)`、舌 `(120, 96, 40)`)。
  - 絵はすべて不透明か完全に透明の画素だけで、色はどれもアルファ 255。覚えているタイルの色もアルファ 255 なので、混ぜる画素はなく (テクセルのアルファ × 色のアルファは 0 か 255·255)、画素の比較は全体を許し 0 になる (`0 blended`、§8 の 4)。

**入力** (`DungeonGui.Controls`。キーとパッドの割り当ては U3 の `Game.Input`、§12.2.1)

- マウスは使わない。
- `bindings : List Binding` (動作の番号 → 元。スキャンコードは SDL3 のもので、`Gui` に名前のないものは数で書く):

| 動作 (番号) | 命令 | キー (スキャンコード) | 台本の名前 | パッド |
|---|---|---|---|---|
| 西 (0) | `Walk (−1) 0` | `scanLeft` (80)・H (11)・テンキーの 4 (92) | `left` | `padDpadLeft` (13)・`AxisLow axisLeftX` |
| 東 (1) | `Walk 1 0` | `scanRight` (79)・L (15)・テンキーの 6 (94) | `right` | `padDpadRight` (14)・`AxisHigh axisLeftX` |
| 北 (2) | `Walk 0 (−1)` | `scanUp` (82)・K (14)・テンキーの 8 (96) | `up` | `padDpadUp` (11)・`AxisLow axisLeftY` |
| 南 (3) | `Walk 0 1` | `scanDown` (81)・J (13)・テンキーの 2 (90) | `down` | `padDpadDown` (12)・`AxisHigh axisLeftY` |
| 北西 (4)・北東 (5)・南西 (6)・南東 (7) | `Walk (−1) (−1)`・`Walk 1 (−1)`・`Walk (−1) 1`・`Walk 1 1` | Y (28)・U (24)・B (5)・N (17)、テンキーの 7 (95)・9 (97)・1 (89)・3 (91) | なし | 斜めの切り替え (23) と 0〜3 (下) |
| 休む (8) | `Rest` | `scanS` (22)・`scanSpace` (44)・`.` (55)・テンキーの 5 (93) | `s`・`space` | `padNorth` (3) |
| 拾う (9) | `Grab` | G (10)・`,` (54) | なし | `padSouth` (0) |
| 降りる (10) | `Descend`。終わった後は新しいゲーム | `scanReturn` (40)・テンキーの Enter (88) | `return` | `padEast` (1) |
| 使う (11) | `Apply (選んだ枠 + 1)` | `scanA` (4) | `a` | `padWest` (2) |
| 置く (12) | `Toss (選んだ枠 + 1)` | `scanD` (7) | `d` | `padBack` (4) |
| 次の枠 (13)・前の枠 (14) | 枠の選び (GUI だけ) | `scanTab` (43)・`scanBackspace` (42) | `tab`・`backspace` | `padRightShoulder` (10)・`padLeftShoulder` (9) |
| 枠 1〜8 (15〜22) | 枠の選び (GUI だけ) | 数字の 1〜8 (30〜37) | なし | なし |
| 斜めの切り替え (23) | 押している間だけ効く | 左と右の Shift (225・229) | なし | `AxisHigh axisLeftTrigger` (左のトリガー) |

  - 1 つの元は 1 つの動作にだけ結ぶ。スティックの不感帯 250・閾値 500 (`Game.Input`)。
  - CUI の `>` (降りる) と `.` (休む) は同じキーの位置 (スキャンコード 55) で、`Game.Input` はシフトを見ないので、降りるは Return にした。CUI の `i` (持ち物の文) は作らない (持ち物はいつも画面にある)。
- **命令** (1 フレームの `update`): `sourceChanges` の変化を届いた順に読み、`Down` ごとに、その元を結んだ動作の命令を 1 つ行う (結んでいない元は読み飛ばす)。1 フレームに押下が 2 つあれば、2 つの命令を順に行う。`Up` と `Dropped` は命令にならない。
  - 斜めの切り替え: 動作 0〜3 の押下のとき、切り替え (23) を押していれば (`sourcesAtStart` から、それまでの変化をたどった値)、45 度右に回す: 北 → 北東、東 → 南東、南 → 南西、西 → 北西。切り替えの押下そのものは命令ではない。
  - 行動 (0〜12) は `play (clearLog g) a` を 1 回呼ぶ。コアは、壁 (`You bump into the rock.`)・空の枠 (`You have no item N.`)・階段のない所などでは文だけを足して手番を進めない。GUI はどの場合も同じ形で呼び、文をログに足す。
  - 枠の選び: 選んだ枠 `c` は、いつも `0 ≤ c < max(1, 持ち物の数)`。次の枠は `(c + 1) mod n`、前の枠は `(c + n − 1) mod n` (`n = max(1, 持ち物の数)`)。数字の `k` は `k ≤ 持ち物の数` のときだけ `c = k − 1` (ほかは何もしない)。どのコアの呼び出しの後も `c` を `max(0, 持ち物の数 − 1)` 以下に切る (使った・置いた物が最後の枠なら 1 つ上がる。鎧や武器を替えると前の物が持ち物の最後に戻るので、数は変わらない)。
  - 終わった後 (`status` が 0 でない): 降りる (10) だけが働き、**新しいゲーム** にする: 同じ設定で、シードを `(シード + 1) mod 1000000000` にしたゲーム (試しの地図ならその地図をそのシードで)。ほかの押下は何もしない (コアも呼ばない)。選んだ枠を 0、ログを空、繰り返しをなしにする。
- **キーの繰り返し** (GUI が数える。OS の繰り返し `KeyDown … True` は `Game.Input` が変化にしない):
  - 繰り返せる命令は、方角 (0〜7、回した後の向き) と休む (8)。押下で命令を行い、そのコアの呼び出しが文を 1 つも足さず、ゲームが終わっていなければ、繰り返しを `(動作の番号, 命令, 0)` で始める。ほかの押下 (切り替え 23 のほかのすべて) は繰り返しを止める (繰り返せる命令なら新しく始める)。
  - 押下のないフレーム: 繰り返しの動作のビットが `heldMask` (フレームの終わりに押している) にあれば数を 1 足す。数が **30** になったフレームと、その後 **6** フレームごと (30・36・42 …) に、同じ命令を行う。行ったコアの呼び出しが文を足したか、ゲームが終わったら止める。ビットがなければ止める (離した・焦点を失った)。
  - 60 Hz の画面で、最初の繰り返しは押下の 0.5 秒後、その後は 1 秒に 10 回。144 Hz では 0.21 秒後と 1 秒に 24 回。**限り**: 240 Hz の画面では、最初の繰り返しは押下の 125 ミリ秒後に来る (ふつうの 1 回の押下の長さに近く、1 回の押下が 2 歩になりうる)。30 と 6 は、120 Hz・144 Hz でも 1 回の押下が 2 歩にならないよう選んだ (レビューの決定。15 と 4 では 120 Hz で 125 ミリ秒、144 Hz で 104 ミリ秒で、手番の遊びでは余分な 1 歩で負けうる)。文で止めるので、通路を走るときは、物・階段・壁・戦い・空腹の文で止まる。
- **押下のないフレーム**: 繰り返しの数を進める (上) だけで、コアを呼ばない。怪物も動かない (手番の遊び)。`view` は同じ場面を描く。
- **回し方は `PerFrame`** (`Game.Run.run`・`runWith`)。理由: 手番の遊びで、状態は押下でしか変わらず、時間の刻みが要らない (§4.4 の計画どおり)。画面なしの台本はフレームの番号から手で数えられる。`Fixed` にすると `runFixed` が音の装置を開き、1 フレームに 800 標本を作る (valgrind で 1 フレームが重くなる)。繰り返しの速さは画面の速さに依る (限りは上の「キーの繰り返し」、決定は下)。
- **音**: 鳴らさない。`PerFrame` の `run` は合図を集めるだけで鳴らさず (§4.5)、音には `runFixed` が要る。`update` は合図を返さない (空の列)。

**状態と記録** (`DungeonGui.Play`)

- `data Start { MkStart Int Int Bool (Maybe String); }`: シード (0〜999999999、既定 1)・床の数 (1〜9、既定 5)・怪物がいるか (既定 `True`)・試しの地図の名前 (既定 `Nothing`)。CUI の `--seed`・`--floors`・`--no-monsters`・`--scenario` と同じ既定と範囲。`startGame : Start -> Game` は `scenarioGame` か `newGame`。
- `Play`: 始めの設定 (シードは新しいゲームで変わる)・コアの `Game`・ログ (最後の 4 つの文と新しいかの印)・選んだ枠・繰り返し・そのフレームの記録。
- 記録 `data Note { Did String; Said String; Slot Int; Restarted Int; }`: 行った命令の名前 (`west`・`east`・`north`・`south`・`north-west`・`north-east`・`south-west`・`south-east`・`rest`・`grab`・`descend`・`use N`・`drop N`、繰り返しなら後に ` (repeat)`)・コアの文 (起きた順)・選んだ枠が変わった (1 から)・新しいゲーム (シード)。`update` の初めに空にし、起きた順に足す。
- `dungeon : Start -> Def Play`: 解像度 480 × 270。`init s` は `Start` のシードを `s` に替えて始める。`main` は `Start` のシードを `run` に渡す。

**画面なしの `main`** (`dungeon-headless`。窓は 480 × 270 で倍率 1・左上 (0, 0)。マウスの命令は何もしない)

- 台本: 設定の行 (`Headless.Script`。最初の命令より前だけ。同じ語が 2 度あれば後のもの) の後に `Game.Script` の命令 (キーとパッドの命令を含む)。
  - `seed N` (0〜999999999)・`floors N` (1〜9)・`calm` (怪物なし、CUI の `--no-monsters`)・`scenario NAME` (`cell`・`heart`・`arena`・`ambush`)。
  - 誤り (`script line N: …`、窓を開かずに終了コード 2): `usage: seed N (0 to 999999999)`・`usage: floors N (1 to 9)`・`usage: calm`・`usage: scenario NAME`・`unknown scenario X (known: cell, heart, arena, ambush)` (`scenarioNames` を使う)・`<語> must come before the first command` と、`Game.Script` の誤り。
- 出力: 各フレームの記録を、起きた順に 1 行ずつ。行の頭はフレームの番号 (描いたフレームを 0 から)。
  - `frame F: <命令の名前>` (`Did`)、`frame F: say <文>` (`Said`)、`frame F: slot N` (`Slot`)、`frame F: new game, seed S` (`Restarted`)。
  - 最後に 3 行:
    - `end: floor F/N, at X,Y, hp H/M, level L, xp X, food D, turn T, kills K, status playing|dead|won, seen E, hash H` (`seen` は `exploredOf` の和)。
    - `pack: <名前>, <名前>, … | empty; wield <名前|nothing>; wear <名前|nothing>`。
    - `summary: frames F, banner yes|no` (`banner` は最後のフレームの場面に帯 (114) があるか)。
- 誤り: 台本の誤りは窓を開かずに `script line N: …` と終了コード 2。絵の集まりが作れなければその文と終了コード 1。`GuiError` は `Game.Run.errorText` の文と終了コード 1。`CIRKA_GAME_FRAMES` の誤りは §12.1.1 と同じ文と終了コード 2。
- ハッシュ (`Headless.Report`): `Game.Hash.fnvInts` に、欄 (`slotsOf` の 18 個、乱数の状態を含む)、持ち物の数と各物、床の幅・高さ・タイル、覚えの列、怪物の数と各々の種類・x・y・体力・眠り、落ちている物の数と各々の物・x・y を、この順に渡す。ログは入れない。
- 期待の出力は台本とコアの規則から書き、実行の結果から写さない。
  - CUI のケースと同じ行動の列のケース (双子: `arena`・`seed3`・`ambush`・`starve`) は、`end:` の数 (床・体力・級・経験・食べ物・手番) が CUI の最後の状態の行と同じになる。CUI は 1 行の文を最後の 12 個しか残さない (`logLimit`) ので、`arena` の 3 行目 (27 の行動) の文は CUI の出力にない。
  - 文の行・ハッシュ・CUI の出力にない文は、U4b が scratchpad に書く **コアの Python のモデル** (地図の生成・置き方・戦い・怪物・空腹・物の規則と、CUI の文。設計とコアのソースから写す) で求める。モデルは使う前に、CUI の 20 のケースの標準出力と標準エラーと終了コードを **1 バイトも違わずに** 再現することを確かめる (レビューで決めた出力と同じことが、モデルの正しさの根拠)。GUI の割り当て・繰り返し・枠・場面の規則も同じモデルに足す。

**参照の絵** (`reference PATH [OPTIONS]`、`Headless.Reference`、§9.3 の 3): 始めの状態 (`dungeon` の `defInit` の状態の `defView`) を、`Game.Test.render` で倍率 1・窓が論理の大きさ (480 × 270、帯なし) として描き、PNG で書く。GPU は使わない。`OPTIONS` は窓の app と同じ (`DungeonGui.Args`)。

- 出力: `wrote PATH: 480 x 270, seed S, floors N, monsters yes|no, scenario NAME|none`。
- 終了コード: 0、1 (`cannot write PATH: …` か絵の集まりの誤り)、2 (`usage: dungeon-headless reference PATH [--seed N] [--floors N] [--no-monsters] [--scenario NAME]`)。どの誤りも標準出力に 1 行。
- 窓の app の絵と一致する: 窓の app は押下がなければ状態が変わらない (手番の遊び) ので、180 フレームの後も始めの場面のまま。

**窓の app** (`dungeon-sdl`。§9.3 の 1・2)

- 引数 `[--seed N] [--floors N] [--no-monsters] [--scenario NAME]` (`DungeonGui.Args`。CUI と同じ名前・範囲・既定で、同じ名前が 2 度あれば後のもの)。ほかは `usage: dungeon-sdl [--seed N] [--floors N] [--no-monsters] [--scenario NAME]` と終了コード 2。
- 窓は 960 × 540 (倍率 2)、題名 `Dungeon`。`Vulkan.MkOptions "dungeon" False`。`Game.Run.withEnvironment` を通し、`CIRKA_GAME_FRAMES` の誤りは終了コード 2、最後の絵が書けなければ 1。実行の誤りは `Game.Run.errorText` と終了コード 1。終わりに何も出さない (参照の絵に刻みの数は要らない)。
- 作った形 (U4c): ゲームは画面なしの app と同じ `DungeonGui.Play.dungeon` の `Def` と `DungeonGui.Art.dungeonAtlas` で、`Game.Run.run` (`PerFrame`) に始めのシード (`startSeed`) を渡す。使い方の行・`CIRKA_GAME_FRAMES` の誤り・絵の集まりの誤り (終了コード 1)・実行の誤りは、チェスとシューティングの窓の app と同じく標準エラーに 1 行で出す。

**画素の比較** (引数 `pixels`): 小さな場面 3 つを `Game.Test.gpuRender` で描き、`agreement`・`bars`・手で選んだ画素・参照の絵のハッシュを出す。どれも倍率 1 で、上下左右に 2 画素の帯がある。

| 場面 | 論理 / 窓 | 中身 | 画素 × 描く数 |
|---|---|---|---|
| タイル | 40 × 16 / 44 × 20 | 95〜99 を `(8i, 0)`、同じ 5 つを覚えているタイルの色で `(8i, 8)` (`i` = 0〜4) | 880 × 10 = 約 0.9 万 |
| 勇者・怪物・物 | 112 × 8 / 116 × 12 | 100〜113 を `(8i, 0)` (`i` = 0〜13) | 1392 × 14 = 約 1.9 万 |
| 帯 | 120 × 48 / 124 × 52 | 帯 (114) を `(−116, 4)` (左右にはみ出す)、`Press Return for a new game.` を `(−52, 30)` (左右にはみ出す) | 6448 × 29 = 約 18.7 万 |

- 混ぜる画素はないので、比較は全体で許し 0 (`0 blended`)。色を掛けたタイルも不透明である (上)。手で選んだ画素 (壁の目地と石、色を掛けた床、階段の段、心臓の芯、勇者の顔、怪物ごとの色、物ごとの色、帯の縁と中、字のインク、帯の画素) と理由は `Headless/Pixels.cirka` の注釈に書く。
- ハッシュは、§8 の規則の Python のモデル (`pixels.py`。絵の行は `DungeonGui.Art` のソースから読む) で求め、実行から写さない。

**場面の単体の試験** (`DungeonGui.Look` の `test`。描くものの位置・絵の番号・色・順を、上の規則から手で書く。状態はコアの `gameFromText`・`scenarioGame`・`newGame`・`play`・`withPack` で作る)

1. 試しの地図 `heart` の始め (シード 1、5 階): 地図 7 × 3 は全部が見えている (部屋は内側 5 × 1 で、壁まで見える)。描くものは 121 (タイル 21・勇者 1・欄 90 字・持ち物の印 1 と番号 8)。最初は壁 (95) を (4, 4)、勇者のタイルは床 (96) を (12, 12)、心臓 (99) を (44, 12)、タイルの後に勇者 (100) を (12, 12)。欄の最初の字 `F` (38) を (372, 4)。持ち物の印 `>` (30) を (4, 226) (黄)、番号 `1` (17) を (12, 226)・`5` (21) を (252, 226) (どちらも灰)。
2. 試しの地図 `arena` の始め (シード 7、2 階、怪物あり): 描くものは 169 (タイル 66・上のもの 3・勇者 1・欄 90・持ち物 9)。タイルの後に、なめくじ (101) を (28, 20)、パン (106) を (52, 20)、短剣 (108) を (60, 20) の順、次に勇者を (20, 20)。階段 (98) は (68, 36)。
3. 生成した床 (シード 3、3 階、怪物あり) で東に 4 歩の後 (CUI の `seed3` の 2 枚目の画面と同じ状態): 描くタイルは 41 (覚えているタイル。CUI の地図の空白でない字の数)。勇者は (24, 16) で (196, 132) に。見えているのは (23〜25, 15〜17) の 9 タイルで白: 通路 (97) を (188, 132) と (204, 132)、壁 (95) を (188, 124)。部屋の床 (18, 15) は覚えているタイルの色で (148, 124)。部屋のパン (18, 16) と測量図 (19, 16) は見えていないので描かない。描くものは 152 (タイル 41・勇者 1・欄 90・持ち物 20: 印 1・番号 8・パンの絵 1・`bread loaf` 10)。
4. ログの折り返しと古い文: 試しの地図 `arena` (怪物なし) で持ち物を `[7]` (静めの鐘) にし、`Apply 1` の後、ログは `The hush bell rings; every monster on the floor falls` を (4, 178)、`asleep.` を (4, 188) (どちらも白)。続けて北へ 1 回 ((2, 1) へ動く。文なし) と、北へ 3 回 (どれも壁): 文は 4 つで行は 5 つになり、最後の 4 行 `asleep.` (灰)・`You bump into the rock.` (灰)・同じ (灰)・同じ (白) を (4, 178)・(4, 188)・(4, 198)・(4, 208)。勇者が動いて手番を使った行動のときも、前の文は灰になる。
5. 持ち物と枠: 持ち物 `[0, 2, 6]`、選んだ枠 1: `1` (白) を (12, 226)・パン (106) を (28, 226)・`bread loaf` を (44, 226)。印 `>` を (4, 236)、`2` を (12, 236)・短剣 (108) を (28, 236)・`chalk dagger` を (44, 236)。`3` を (12, 246)・測量図 (112) を (28, 246)・`surveyor's chart` を (44, 246)。`4` (灰) を (12, 256)、`5`〜`8` (灰) を (252, 226)〜(252, 256)。欄の行 10 は `Pack 3/8`。
6. 倒れた (試しの地図 `ambush`、シード 1 で休むを 5 回。CUI の `ambush` と同じ): 帯 (114) を (8, 68)、`You were slain by the lamp wraith.` (34 字) を (48, 74)、`Floor 1, turn 5, level 1, kills 0.` (34 字) を (48, 84)、`Press Return for a new game.` (28 字) を (72, 94)。欄の `HP 0/20` は赤。亡霊 (105) を (20, 12)。
7. 勝った (試しの地図 `heart` で東に 4 回): ログの 1 行目 `You lift the Lantern Heart. Its light fills the vault.` (54 字、白)、帯、`The Lantern Heart is yours!` (27 字) を (76, 74)、`Floor 1, turn 3, level 1, kills 0.` を (48, 84)。勇者は (44, 12) で、心臓 (99) のタイルの上に描く。

**`DungeonGui.Controls` と `DungeonGui.Play` の試験** (事象の列を `Game.Input.frameInput` にかけ、`update` を続ける。`Game.Test.runFrames` でもよい)

- 割り当て: 表のすべての元 (台本で押せないキー H J K L Y U B N・G・`,`・`.`・テンキー・数字・Shift を含む) の `KeyDown … False` が、その動作の命令になる。表の元はどれも 1 つの動作にだけ結ばれている。
- 斜めの切り替え: Shift か左のトリガーを押したままの方角が 45 度回る。同じフレームで切り替えを先に押せば効き、後なら効かない。
- 1 フレームに押下 2 つ (持ち越した事象) で、命令が 2 つ順に行われる。
- 繰り返し: 押したまま 40 フレームで命令は 3 回 (押下・数 30・数 36)。文の出た命令の後は繰り返さない。`keyrepeat` は押下にならない。焦点を失うと止まる。切り替えの押下では止まらない。
- 枠: 次・前の枠が持ち物の数で回る。空の持ち物では 0 のまま (`Slot` の記録なし)。数字が持ち物の数を超えれば何もしない。使って最後の枠が空けば 1 つ上がる (`Slot` の記録)。
- 終わった後: 降りるで新しいゲーム (シード + 1)、ほかの押下は記録なし。

**ケース** (`gui/headless/tests/cases/`。valgrind で動かす Vulkan のケースは 6 つ (FEAT-0341 のメモ、レビューの決定)。ほかの窓を開くケースは debug のリーク検査だけにし、`.opts` に `memcheck: skip` と理由を書く。窓を開かないケースは valgrind でも短いので、そのまま動かす)

見積もりは測っていない。§12.1.1 の実測 (窓と GPU の起動が valgrind で約 105 秒、1 フレームがソリティアで約 0.33 秒・チェスで約 0.27 秒) から、論理の画素が 1.7 倍なので、1 フレームを valgrind で 0.5 秒・debug で 5 ミリ秒と見る。U4b の最初の CI の実行で直し、`.opts` の注釈に書く。`timeout` の valgrind の上限は 5 倍 (`MEMCHECK_FACTOR`)。

| ケース | 台本と確かめること | valgrind | `timeout` | 見積もり (debug / valgrind) |
|---|---|---|---|---|
| `arena` | `scenario arena`・`seed 7`・`floors 2`。CUI の `arena` と同じ行動: 東 3 回 (なめくじへの攻撃)、`repeat 13` で拾う (`pad south`) と東、使う (`tap a`) 2 回 (パンを食べ、短剣を持つ)、南 2 回・西 1 回、降りる (`tap return`) で 2 階 (生成した床) へ。移動・戦い・拾う・使う・階段 (約 72 フレーム) | する | 120 | 0.4 秒 / 141 秒 |
| `seed3` | `seed 3`・`floors 3`。CUI の `seed3` と同じ行動 (`i` を除く): 矢印の 4 方角を 4 回ずつ、`repeat 10 tap s`、拾う (何もない)、降りる (階段なし)、左のトリガーを押して (`axis lefttrigger 1000`) 十字キーで北東・南西・南東・北西を 4 回ずつ。生成した床・覚えているタイル・壁・斜め (約 92 フレーム) | する | 120 | 0.5 / 151 |
| `controls` | `scenario arena`・`calm`。表の元のうち台本で押せるもの (矢印・`s`・`space`・`return`・`a`・`d`・`tab`・`backspace`・十字キー・スティック・`north`・`south`・`east`・`west`・`back`・肩のボタン・トリガー。`east` (降りる) は階段 (8, 4) の上で押す) と、繰り返し (押したまま 40 フレームで 3 回、物の文で止まる)、`keyrepeat`、`unfocus` での停止 (その後 35 フレーム待っても繰り返さない)、枠の選びと使う・置く (約 125 フレーム) | する | 120 | 0.6 / 168 |
| `heart` | `scenario heart`。東 4 回で勝つ (フレーム 7)、その後の東は何もしない、`tap return` で `new game, seed 2`、また東 4 回で勝つ。`end: … status won`、`banner yes` (約 22 フレーム) | する | 120 | 0.1 / 116 |
| `ambush` | `scenario ambush`。`repeat 6 tap s`: 5 回目で倒れ、6 回目は何もしない。CUI の `ambush` と同じ文と状態。`status dead`、`banner yes` (14 フレーム) | する | 120 | 0.1 / 112 |
| `pixels` | 上の画素の比較 | する | 120 | 1 / 110 |
| `starve` | `scenario cell`。`s` を押したままの繰り返しで休み、空腹の文 (手番 200・270・300) で止まるたびに押し直し、手番 301〜320 は毎回 `Hunger gnaws at you.` で止まるので `repeat 20 tap s`。手番 320 で飢えて倒れる (CUI の `starve` と同じ最後の状態)。繰り返しの止まり方と長めの回し。押したままの 3 つの区切り (手番 1〜200・201〜270・271〜300) の押下の後の待ちは `30 + 6 (n − 2)` で 1218・438・198、合わせて 1854 フレーム。全体は約 1900 フレーム | しない (`memcheck: skip`: 6 つの枠の外。同じ経路は `controls` が valgrind で通す) | 120 | 10 / — |
| `longrun` | `scenario arena`・`calm`。`tap up` で壁の前へ出た後、`repeat 2499 tap up; wait 2` (毎回 `You bump into the rock.`。手番を使わないので飢えない) と `tab`。ログの入れ替えと描くもの (10002 フレーム、§8 の 5) | しない (`memcheck: skip`: debug の 50 倍が 5 分を超える、§12.1.2 の規則) | 180 | 50 / — |
| `framelimit` | 環境 `CIRKA_GAME_FRAMES=5`、`wait 20`: `summary: frames 5, banner no` | しない (`memcheck: skip`: 6 つの枠の外。`withEnvironment` と上限の経路は、ほかの 3 本のゲームの `framelimit` が valgrind で通す) | 120 | 0.5 / — |
| `badscript` | `calm`・`tap right`・`seed 2`: `script line 3: seed must come before the first command`、終了コード 2 | 窓を開かない | 既定 | 0.0 / 4 |
| `badscenario` | `scenario moon`: `script line 1: unknown scenario moon (known: cell, heart, arena, ambush)`、終了コード 2 | 窓を開かない | 既定 | 0.0 / 4 |
| `badframes` | 環境 `CIRKA_GAME_FRAMES=0`: §12.1.1 と同じ文と終了コード 2 | 窓を開かない | 既定 | 0.0 / 4 |
| `reference` | `reference /dev/null`: `wrote /dev/null: 480 x 270, seed 1, floors 5, monsters yes, scenario none` | 窓を開かない (CPU) | 120 | 1 / 20 |
| `reference-unwritable` | 作れない場所 (`/nonexistent-dungeon-reference/x.png`): 終了コード 1 と `cannot write … : cannot open …` の 1 行 | 窓を開かない (CPU) | 120 | 1 / 18 |
| `reference-usage` | 引数 `reference`: 使い方の 1 行と終了コード 2 | 窓を開かない | 既定 | 0.0 / 4 |

- valgrind で動かす窓のケースは `arena`・`seed3`・`controls`・`heart`・`ambush`・`pixels` の 6 つ (約 798 秒)。窓を開かないケースは約 54 秒。debug は全部で約 78 秒。
- 受け入れ条件との対応: 移動・戦い・階段は `arena` (と `seed3`・`heart`・`ambush`・`starve`)、場面は `DungeonGui.Look` の試験、リーク 0 はすべてのケース (長い回しは `longrun` と `starve`、debug のリーク検査)、画素は `pixels`。
- 各ケースのフレームの番号は `Game.Script` の命令の表から数え、`.stdin` の注釈に書く。

**`apps` の組と時間** (FEAT-0341 の U4-s の表 `GUI_SHARDS`)

- ローグライクは **`apps-gui-1`** (チェス) に入れる: `GUI_SHARDS` に `("dungeon", 1)` (レビューの決定、2026-12-29。U4a のコミットでは `("dungeon", 2)` だった)。ローグライクの見積もりは (valgrind 約 852 秒 + debug 約 78 秒) ÷ 同時の約 2.8 = 約 332 秒に、プロジェクトの段 (fmt・lint・test・build) の約 30 秒で、約 362 秒 (U4-d)。`apps-gui-2` は、U4a のライブラリの段を足した実行 52409208248 で 648.52 秒で、組 2 のままだと 1000 秒に近い。`apps-gui-1` (チェス) は 302〜423 秒なので、組 1 に入れると約 750 秒と約 640 秒で釣り合う。
- `dungeon/gui` のディレクトリを作るコミットで、`GUI_SHARDS` の行も足す (表にないゲームの GUI は試験を失敗にする。U4-s の決まり)。`REQUIRED_GUI` には、プロジェクトができる単位ごとに `gui`・`gui/headless`・`gui/sdl` を足す (12 個になる)。
- 3 つ目の組は、U5 (FEAT-0342) の実測を見て U5-s で足した (弾幕が入る。§12.2.2 の「`apps` の組と時間」)。

**IR の門**: `lib/cirkalang` を変えないので、既存のプログラムの IR は変わらない (新しい app が増えるだけ)。

**Windows (§10 の 1〜3)**

1. 規則と状態: ローグライクは既存のコアで、新しい再生の app を持たない。コアと CUI は変わらず、`dungeon_cui`・`dungeon_cui-debug` の各ケースは U1b-4 からすでに Windows の一覧にあり (`CUI_GAMES` に `dungeon`)、Linux と同じ出力を出す。新しいものはない。GUI の命令の変換は純粋な関数で、Linux の試験が確かめる。
2. `dungeon-sdl` を `tests-win/gui/dungeon_sdl.exe` に作る (U4c が `build-win-tests.sh` の対の並びに `dungeon_sdl:apps/games-core/dungeon/gui/sdl` を足し、`check-cross-artifacts.py` の `GUI_GAMES` と `GUI_REQUIRED_DLLS` に `dungeon_sdl` を足す)。確かめること (§12.2.1 の U3c の形): 取り込む DLL は `KERNEL32.dll`・`SDL3.dll`・`vulkan-1.dll` の 3 つで、C ランタイムの DLL はない。`vulkan-1.dll` から取り込む関数は、どれも核の関数か `VULKAN_LOADER_KHR` の 10 個で、それ以外の名前と序数での取り込みは失敗にする (数は決めず、その行に出す)。`tests/cross_build.rs` の §9.3 の 3 つの静的な試験は `apps/**/gui/sdl` と `apps/**/gui/headless` をすべて見るので、規則に足すものはなく、ローグライクの app が見つかることだけを足す。
3. 同じ `dungeon-gui` のコードを、Linux の画面なし (lavapipe) と Mac の実機で動かす。Windows の窓・入力は未確認と報告する。

**Mac** (§10 の「Mac の無人の確認」、22 §11 の U4 の後の確認): U4c が `scripts/mac-gui-smoke.sh` に名前を足す (名指ししたときだけ)。作った形 (U4c): `dungeon_sdl` を名指しすると、チェスと同じく `dungeon_reference` も後に動く (`dungeon_reference` だけを名指しすれば、それだけが動く)。名前の一覧にない `dungeon_play`・`dungeon_replay` は使い方の誤り (終了コード 2)。

- `dungeon_sdl`: 窓の app を引数なし (シード 1・5 階・怪物あり) で `CIRKA_GAME_FRAMES=180`・`CIRKA_GAME_PNG` で動かす (上限 120 秒、終了コード 0 と PNG で合格)。
- `dungeon_reference`: 画面なしの app の `reference PATH` (同じ既定) で CPU の参照の PNG を `results/` に写す。押下がなければ状態は変わらないので、窓の最後の絵は始めの場面で、参照と比べられる (比較は Mac の外で。窓の絵は的の画素の大きさ、参照は 480 × 270)。
- 再生の確かめ (`shooter_replay` の形) は要らない: 新しい再生の app がなく、コアの CUI は Windows でも動いている。人が遊ぶ名前は足さない。

**引数は 8 個以下 (§9.1)**: 描くもの 1 つごとに呼ぶ関数は、タイル (x・y・タイル・見えているか、4 個)、上のもの (ゲーム・x・y、3 個)、持ち物の枠 (枠・物・選んだ枠、3 個)、欄とログの行 (`Game.Font.text`、4 個)。地図をたどる関数は、ゲーム・y・x・残りのタイル・残りの覚え (5 個)。どれも 8 個以下。

**レビューの決定** (2026-12-28。設計で読みを選んだ所と、決めきれなかった所)

1. 画面: 480 × 270 で床の全体を動かさずに見せる (8 × 8 のタイル)。試しの地図は中央に寄せず左上に置く。書いたとおり。
2. 台本で押せるキー: `Game.Script` にキーの名前を足さない。H J K L Y U B N・G・`,`・`.`・数字・テンキー・Shift は、事象を作る単体の試験で足りる。`cirkalang-rest` と IR の門は要らないまま。
3. 斜めの切り替え (Shift か左のトリガーで方角を 45 度右に回す): 書いたとおり。
4. キーの繰り返しは `PerFrame` のままフレームで数え、最初は 30 フレーム、その後 6 フレームごと (上の「キーの繰り返し」。240 Hz の限りもそこに書いた)。文の出た命令で止める。
5. 音は鳴らさない: 書いたとおり。
6. 新しいゲームのシードは `+ 1`: 書いたとおり。
7. ログ (行動ごとに `clearLog`、コアの 12 個の上限は CUI の 1 行と同じ): 書いたとおり。
8. 1 つのタイルには 勇者 > 怪物 > 物 の 1 つ、見えていない怪物と物は描かない: 書いたとおり。
9. 空腹の語と倒したものの名前の選びを `Dungeon.View` から GUI に写す: 書いたとおり。足すこと: 写した空腹の語を、境の値 101・100・31・30・1・0 で単体の試験が確かめ、試験の注釈に写した元の関数 (`Dungeon.View.hungerWord`) の名前を書く (コアの `View` が変わったときに気づくため)。
10. 窓の題名は `Dungeon`: 書いたとおり。
11. valgrind の 6 つは、窓を開く Vulkan のケースだけを数える。窓を開かないケース (誤りと `reference`) は valgrind で動かす。
12. `view` はまず毎フレーム描く。時間を測ってから決める (場面を状態に持つ形は、測った後に要れば考える)。
13. 期待の出力は、CUI の 20 のケースを 1 バイトも違わずに再現したコアの Python のモデルで求める (U4b): 書いたとおり。

#### 12.1.4 麻雀の GUI (FEAT-0344、ADR-416)

§12.1.1〜§12.1.3 と同じ形で作る。ここに書いていない点は §12.1.1 に従う。単位の分け方 (U7a〜U7c と U7w) は FEAT-0344 のメモに書く。

**プロジェクト** (`apps/games-core/mahjong/gui/`)

| パス | パッケージ | 中身 |
|---|---|---|
| `gui/` | ライブラリ `mahjong-gui` (`mahjong = { path = ".." }`) | 名前空間は `MahjongGui`。`MahjongGui.State` (型だけ: 状態・動作の状態・記録)・`MahjongGui.Layout` (配置・当たり)・`MahjongGui.Art` (絵と絵の集まり)・`MahjongGui.Result` (終わりの画面の中身)・`MahjongGui.Look` (場面。場面の単体の試験)・`MahjongGui.Rules` (計算機の 1 手 `aiStep`)・`MahjongGui.Controls` (割り当てと、入力から命令への変換)・`MahjongGui.Play` (`update`・`view`・`Game.Def`・記録)・`MahjongGui.Args` (窓の app と `reference` が共有する引数の読み) |
| `gui/headless/` | app `mahjong-headless` (`mahjong`・`mahjong-gui` に依存) | `Gui.Headless` の `main`。モジュールは `Main`・`Headless.Script` (設定の行。命令は `Game.Script`)・`Headless.Report` (行とハッシュ。`Mahjong.Table` を取り込む)・`Headless.Pixels`・`Headless.Reference`。検証の層を要求する (`Vulkan.options`) |
| `gui/sdl/` | app `mahjong-sdl` (`mahjong-gui` に依存) | `Gui.Sdl` の `main`。検証の層を要求しない (§9.3 の 1)。Linux ではリンクしない (`tests/build.opts` の `link: no`)。`Main` が取り込むのは `MahjongGui.*` だけなので、依存は `mahjong-gui` だけ。壁の検査 (`--wall` の牌が 5 枚以上でないか) は `MahjongGui.Args` が持つ。`Main` が `Mahjong.*` を取り込むなら `mahjong` も足す (パッケージは直接の依存のモジュールだけを取り込める。U3c)。作った形 (U7w): `Main` が取り込むのは `Game.Run`・`Game.Shaders`・`Gui`・`Gui.Sdl`・`MahjongGui.Args`・`MahjongGui.Art`・`MahjongGui.Play`・`MahjongGui.State`・`Std.*`・`Vulkan` で、`Mahjong.*` は取り込まない。`cirka.toml` の依存は `mahjong-gui` だけ |

- コア (`mahjong` の `src/` と `cui/`) は、下の「コアの小さな変更」のほかは変えない。例外の範囲は **「結果を変えずに、`settle` の前で止まる関数を公開する」** だけである。GUI が使うのは公開の関数と型だけで、コアに `private` の関数はない。
  - `Mahjong.Tiles`: `tileName`・`wallWithPrefix`・`compactTiles`・`countOf`・`removeOne`・`takeN`・`dropN`・`insertSorted`・`nthOr`。
  - `Mahjong.Win`: `Meld` (`meldKind`・`meldTile`・`meldTiles`)。
  - `Mahjong.Score`: `scoreFor` が返す `Score` の `scoreHan`・`scoreFu`・`scoreYakuman`・`scoreYaku`・`yakuName`・`yakuHan`・`limitName`。
  - `Mahjong.Table`:
    - 状態: `Table`・`Player` とその欄 (`tPhase`・`tLive`・`tDead`・`tKans`・`tDealer`・`tRound`・`tPlayers`・`tLog`・`pHand`・`pMelds`・`pDiscards`・`pRiichi`・`pPoints`・`pDrawn`)。
    - 見るもの: `playerAt`・`seatName`・`seatLabel`・`seatWind`・`doraIndicators`・`uraIndicators`・`riichiCount`・`isTenpai`・`tenpaiNames`・`tenpaiText`・`logLines`・`clearLog`。
    - 1 手: `humanTsumo`・`humanRon`・`humanPon`・`humanChi`・`humanOpenKan`・`humanKan`・`aiTurn`・`MkTable`、と新しい `startTable`・`discardStep`・`passStep` (下)。
    - 手の候補と文: `canTsumo`・`canRon`・`ponOk`・`kanOk`・`chiStarts`・`kanTiles`・`riichiProblem`・`dedupe`・`scoreFor`・`scoreSummary`・`winHeader`・`isOver`。
    - 試験の相手 (GUI の道では呼ばない): `humanDiscard`・`humanPass`・`newTable` (どれも新しい 3 つの結果に `settle` をかけたもの)・`settle`。
- 文字のモジュールは使わない。`cui/src/Main.cirka` は app の `Main` なので、取り込めない (使い方・`help`・`show`・`offerText`・`turnText`・`statusText`・命令の読み・`loop` は文字の app だけにある。引数の読みは `MahjongGui.Args` が同じ文・範囲・既定で書き直す)。
- 1 つの入力は、コアの 1 手 (または手の拒否) になる。GUI は規則を書き直さない (下の「コアの小さな変更」の 3 つの関数をコアが持つので、GUI にコアの本体の写しはない)。
- `update` は時刻にも刻みの数にも依らない (`PerFrame`、§4.4)。音の合図は出さない (下)。
- 題名は付けず、ジャンルの言葉で呼ぶ (窓の題名は `Mahjong`)。牌の絵はすべて自作する。伝統の 3 種 (数牌・風牌・三元牌) と裏の絵で、既存の牌の絵・色・牌の並びを写さない。

**コアの形** (GUI の設計の前提)

- 1 局だけを持つ。`newTable wall dealer round` が 1 局の卓を作る。点は 25000 で始まり、局が終わると `Over`。連荘・本場・親の移動・半荘の終わりはない。供託の棒は卓の数ではなく、リーチをかけている人の数 (`riichiCount`) で、和了のときにその分の 1000 点を和了者が取る。
- 牌は種類 (0〜33。万 0〜8・筒 9〜17・索 18〜26・風 27〜30・三元 31〜33) だけで、赤牌と牌の個体の区別はない。
- 席は 0〜3。席 0 が利用者 (`You`)、1〜3 が計算機 (`P1`〜`P3`)。手番は 0 → 1 → 2 → 3 の順で、画面では 1 が右、2 が向かい、3 が左に座る。席 3 の打牌だけがチーできる。
- 手牌は並べた種類の列で、引いた牌 (`pDrawn`、なければ −1、リーチ宣言の直後は −2) も列に入っている。副露は `Meld` で、種類 (0 チー・1 ポン・2 大明槓・3 暗槓・4 加槓) と牌だけを持つ (どの牌を誰から鳴いたかは持たない)。河は新しいほうが先。鳴かれた牌は河から消える。
- 計算機は鳴かない (ポン・チー・カンをしない)。和了 (ツモとロン) とリーチはする。ロンは、席 0 が先に聞かれ、答えを待つ (`Offering d 牌 0`)。鳴きは席 0 だけの申し出 (`Offering d 牌 1`、席 0 が打牌した牌には出ない)。
- `Phase`: `Acting s` (席 s が牌を持って打つところ)・`Offering d 牌 段` (段 0 はロン、段 1 は鳴き)・`Over 種類 勝者 敗者` (種類 0 は流局、1 はツモ、2 はロン)。
- 局の結果は、和了のときも流局のときも、点の移動と文のログに書かれるだけで、構造として持たない。GUI は終わった卓から、`scoreFor` で役・翻・符を求め直し (終わった卓の勝者の手牌・副露・ドラ表示牌は和了の前と同じ)、点の変化は下の規則で求める。ロンの牌は敗者の河の先頭、ツモの牌は勝者の `pDrawn` である。
- **点の変化の規則** (`MahjongGui.Result`): 終わった卓 `fin` と、局を終わらせた 1 手の前の卓 `prev` から、席 `s` の変化 = `pPoints fin s − pPoints prev s`。ただし、`pRiichi prev s` が真で `pRiichi fin s` が偽の席は、変化から 1000 を引く。
  - 理由: `winByRon` は、ロンされた打牌がリーチの宣言なら (`pDrawn` が −2)、先に `refundRiichi` でその席にリーチの 1000 点を返し、リーチを偽にする。コアのログの `Points:` の行 (`deltas`) は、返した分を含まない。差だけでは、2000 点のロンで −1000 になる (ログは −2000)。1000 を引くと、4 人の変化の和が 0 に戻る。
  - 利用者が宣言した打牌が同じ 1 手でロンされたときは、`prev` (その打牌の前) で利用者はリーチをかけていないので、引かない。差は 1000 を払って返された後の値で、すでにログの `Points:` と同じ。
  - 計算機の宣言をロンする場合 (利用者のロン、見送りの後の別の席のロン) は、`prev` が申し出の卓で、その席のリーチは真なので、引く。
  - リーチのまま残る席 (宣言から先の打牌がロンされた) は、返されないので引かない。
- CUI の `Main.cirka` が文字だけでやること: 引数 `--seed N`・`--dealer 0..3`・`--wall TILES` の読み、命令の読み (`d`・`riichi`・`tsumo`・`ron`・`pon`・`chi`・`kan`・`pass`・`show`・`help`・`quit`)、牌の名前と位置の読み、`show` の文。コアの 1 手を呼ぶのは、`humanDiscard`・`humanTsumo`・`humanRon`・`humanPon`・`humanChi`・`humanOpenKan`・`humanKan`・`humanPass` の 8 つ。

**コアの小さな変更と 1 手ずつ進める** (`Mahjong.Table` と `MahjongGui.Rules`)

コアの `humanDiscard`・`humanPass`・`newTable` は、返す前に `settle` で計算機の手を最後まで (利用者の番か申し出か局の終わりまで) 進める。そのまま使うと、計算機の打牌が 1 つも見えない。GUI は `settle` を呼ばず、計算機の手を 1 つずつ進める。そのために、コアに次の小さな変更を 1 つ入れる。

- **コアの変更** (麻雀だけの例外。範囲は **「結果を変えずに、`settle` の前で止まる関数を公開する」** だけで、ほかは変えない):
  - `Mahjong.Table` に 3 つの関数を足す。
    - `startTable(wall, dealer, round) -> Table`: 今の `newTable` の本体から最後の `settle` を除いたもの (`MkTable` に `dealPlayers`・牌山の分け方・`Acting dealer` を入れ、`drawTile t dealer` まで)。
    - `discardStep(t, k, riichi) -> Result String Table`: 今の `humanDiscard` の判定 (`It is not your turn to discard.`・`You do not hold that tile.`・`After riichi you can only discard the tile you drew.`、リーチなら `riichiProblem t p k`) を通れば `Ok (discardTile t 0 k riichi)`、通らなければ `Err 文`。`settle` はしない。
    - `passStep(t) -> Result String Table`: 今の `humanPass` から `settle` を除いたもの (段 0 は `scanRon t d 牌 (5 − d)`、段 1 は `drawTile t ((d + 1) % 4)`、申し出でなければ `Err "There is nothing to pass."`)。
  - `newTable w d r` は `settle (startTable w d r)` に、`humanDiscard t k riichi` は `discardStep` の `Ok t2` を `Ok (settle t2)` にして `Err` はそのまま返す形に、`humanPass t` も同じ形に書き直す。3 つとも結果は変わらない。CUI の 19 のケースの期待の出力は 1 バイトも変わらない。`lib/cirkalang` は変えない。
  - 試験: `Mahjong.Table` の `tests` に 1 つ足す。計算機の席が次に打つ局面 (親が席 1 の始め、席 0 の打牌の後、席 1 の打牌への見送り) で、`startTable`・`discardStep`・`passStep` がそれぞれ `settle` の前の卓 (`Acting s`、`s ≠ 0`) を返し、`settle` をかけた卓が `newTable`・`humanDiscard`・`humanPass` の卓と同じになること。
  - **この変更と試験は、U7a の最初のコミットにする。GUI のコードと分ける。**
- GUI は `startTable`・`discardStep`・`passStep` を直接呼ぶ (`MahjongGui.Rules` は `aiStep` のほか、これらを 1 手の呼び出しに包む)。呼ぶ前に `clearLog` した卓を渡す。断りの文は `discardStep` の `Err` から取る (GUI に判定の写しは持たない)。
- 計算機の 1 手 (`aiStep t`): `Acting s` (s ≠ 0) のとき `aiTurn t s`。1 回の呼び出しで、ツモ和了か、打牌 (ロンの判定・鳴きの申し出・次の人のツモまで) が起きる。`settle` の 1 回り分と同じ。親が席 0 以外なら、最初の計算機の打牌も `startTable` の後に 1 手ずつ進む。
- 試験 (`MahjongGui.Rules` の `test`):
  - `startTable`・`discardStep`・`passStep` の後を `aiStep` で利用者の番か申し出か局の終わりまで進めた卓が、`settle` をかけた卓と同じ。同じとは、`Headless.Report` と同じ形の卓のハッシュ (下) が合うこと。壁は CUI の 19 のケースの壁・親・シードと、シード 1〜20 (親 0〜3)。
  - 毎回引いた牌を切るだけで局が終わるまで続けて (申し出は見送る)、河の牌の数の最大が 21 以下であること。

**画面** (論理の画素。原点は左上)

- 論理の解像度は **480 × 270** (倍率 4 で 1920 × 1080)。窓は 960 × 540 (倍率 2)。窓の絵を PNG に書くときの的の大きさがローグライクと同じなので、BUG-0338 の既定のスタックの確認は同じ形で通る見込みである。
- 画面は、卓 (x 0〜367) と、右の欄 (x 372〜475、13 字まで) に分ける。背景は卓の絵 (203) を `(0, 0)` に 1 枚。
- **牌の大きさ**:
  - 小さい牌: 11 × 15。河・副露・ドラ表示牌・計算機の手牌 (裏)・終わりの画面。
  - 倒した小さい牌: 15 × 11。リーチの牌・鳴いた牌・左右の席の手牌 (裏)。
  - 大きい牌: 18 × 26。利用者の手牌だけ。
- **利用者の手牌**: 引いた牌を除いた列 (`removeOne drawn hand`。引いた牌がなければ全部) を `n` 牌とする (13 以下)。
  - 牌 `i` (0〜`n − 1`) の左上は `(6 + 18 i, 240)`。絵は大きい牌 `163 + 種類`。
  - 引いた牌 (`pDrawn ≥ 0`) は離して `(6 + 18 n + 6, 240)` に。13 牌のとき `x = 246`。
  - 動作の状態が「自分の番」のとき、印の牌 (下の `cursor`) だけ 4 画素上の `y = 236` に描く。
  - 牌の当たりの矩形は、どれも `x` は牌の左から 18 画素、`y` は 236 から 30 画素 (上げた牌も同じ)。
  - リーチの選びのとき (下) 選べない牌と、リーチ後の引いた牌以外は、色 `(112, 112, 112)` を掛けて暗く描く。
- **利用者の副露** (`pMelds`、最大 4 つ): 副露 `j` (0〜3) の左上は `(268 + 49 (j mod 2), 240 + 15 (j div 2))`。副露の牌は小さい牌で、左から右へ。倒した牌は 15 × 11 で、枠の下端に合わせて `y + 4` に置く。
  - チー: 鳴いた牌を倒して一番左に、残りの 2 枚を小さい順に。鳴いた牌は直前の打牌で、席 3 から。
  - ポン・大明槓: 鳴いた牌を倒す位置は元の席で決める。席 3 (左) は一番左、席 2 (向かい) は左から 2 つ目、席 1 (右) は一番右。
  - 暗槓: 裏・牌・牌・裏 (4 枚とも小さい牌)。
  - 加槓: ポンと同じ 3 枚の後ろに、4 枚目を小さい牌で足す (積み重ねない)。
  - 幅は 3 枚で最大 37、4 枚で最大 48。
  - 鳴いた牌と元の席は GUI が持つ (下の `Called`)。持っていない副露 (手作りの卓) は、元の席を 3 として扱う。
- **計算機の手牌** (裏): 引いた牌を除いた枚数 (13) を並べ、`Acting s` の席だけ引いた牌を離して 1 枚足す (14 枚目)。
  - 席 1 (右): 倒した裏 (198) を `(349, 24 + 11 i)`、離した 1 枚は `(349, 171)`。
  - 席 2 (向かい): 小さい裏 (197) を `(112 + 11 i, 4)`、離した 1 枚は `(259, 4)`。
  - 席 3 (左): 倒した裏を `(4, 24 + 11 i)`、離した 1 枚は `(4, 171)`。
- **河** (小さい牌、1 行 6 枚、最大 4 行 = 24 枚): 起点 `(x0, y0)` は、席 0 が `(149, 172)`、席 1 が `(276, 100)`、席 2 が `(149, 24)`、席 3 が `(24, 100)`。どの席も向きを回さず、左上から右へ、行は下へ。
  - `j` 番目 (古いほうから 0) の牌は、行 `j div 6` に置く。左は、その行の前の牌の幅の和 (小さい牌 11、リーチの牌 15) を `x0` に足した値。
  - 上は `y0 + 15 (j div 6)` (小さい牌)。倒した牌は `y0 + 15 (j div 6) + 4`。
  - リーチの牌 (その席のリーチを宣言した打牌) は倒した牌 (`129 + 種類`)。リーチの印は `riichiAt` (下) で持つ。2 つの場合を決める。
    - 宣言の牌が鳴かれた (利用者のポン・チー・大明槓): 牌は河から消えるが、`riichiAt` はそのままで、次にその席が打つ牌 (河の同じ番号) を倒す。本来の作法どおり (意図)。鳴かれた直後は倒した牌がない。
    - 宣言の牌がロンされてリーチが取り消された (`refundRiichi`): 牌は河に残り、倒したまま描く。リーチは偽なので棒は描かず、欄の点の行に `riichi` もなく、`Sticks` の数に入らない。
  - 25 枚目以降は描かない。コアの規則での見積もり: 生きている壁は 70 枚で、1 人の河は、鳴かれたものを除いて 21 枚を超えない (計算機は鳴かない。利用者が最大 4 回鳴いて、ほかの席の番を飛ばしても、1 人の席が打つ回数は 1 周が 1 枚の周りが最大 4 つと、1 周が 4 枚の周り ⌊(70 − 4) / 4⌋ = 16 の合わせて 20 回に初めの 1 回を足した 21 回以下)。見積もりなので、`Rules` の試験が見張る (下)。
  - リーチの棒 (199、28 × 4): リーチをかけている (`pRiichi` が真の) 席の河の起点 `(x0 + 21, y0 − 4)` に、河の牌の後に描く。
  - 直前の打牌 (下の `last`) は、色 `(255, 224, 96)` を掛けて描く。
- **欄** (x = 372、文字は `Game.Font`):

| `y` | 文 | 色 |
|---|---|---|
| 4 | `Round X` (`X` は `tileName (tRound t)`: `E`) | 白 |
| 14 | `Wall N` (`N` は `length (tLive t)`) | 白 |
| 24 | `Sticks N` (`N` は `riichiCount t`) | 白 |
| 38 | `Dora` | 灰 |
| 48 | ドラ表示牌 5 枠: 枠 `j` (0〜4) を `(372 + 14 j, 48)` に。`j < length (doraIndicators t)` なら小さい牌 `95 + 種類`、ほかは小さい裏 (197) | |
| `70 + 22 k` (`k` は席 0〜3) | 席の行: `> ` か 2 つの空白 + `seatLabel t k` (`You (E)`・`P1 (S)`)。印 `>` は手番の席 (`Acting s` の `s`、`Offering d …` の `d`)。手番の席の行は黄、ほかは白 | 黄・白 |
| `80 + 22 k` | `showInt 点` に、リーチなら ` riichi` を足す (最大 `100000 riichi` で 13 字) | 白 |
| `170 + 10 i` (`i` は 0〜9) | ログ: 最後の 10 行 (下) | 白 |

  - ログ: GUI は自分のログ (コアの文の列) を持つ。1 手ごとに `clearLog` した卓で進め、返った卓の `logLines` (起きた順) を足す。足した後、全部の文を 13 字で折り返し (空白で分け、語を足しても 13 字以下なら同じ行、超えれば次の行。13 字を超える語は 13 字で切る)、最後の 10 行を上から並べる (少なければ上から詰める)。新しいゲームで空にする。
  - 局が終わる 1 手 (`Over` になる手) は、勝ちの文 (和了なら末尾の 6 行、流局なら 2 行。`settleWin`・`exhaustiveDraw` が足す) を足さない。結果は終わりの画面が見せる。
- **中央** (x = 100〜267、`Game.Font`):
  - `y = 90`: 状態の文 (白)。次のいずれか。
    - 自分の番: `Your turn.`。リーチを選んでいる間は `Riichi: pick a tile.`
    - 計算機の番を待っている間: `P2 is playing.` (`seatName s ++ " is playing."`)
    - ロンの申し出: `P1 discarded 4m. Ron?` (21 字)
    - 鳴きの申し出: `P1 discarded 4m.`
    - 終わり: `The hand is over.`
  - `y = 100・110・120`: 断りの理由 (黄)。21 字で折り返した最大 3 行。次の入力か 1 手で消す。
  - 申し出と自分の番のボタン (下): 枠 `s` (0〜5) の左上は `(100 + 54 (s mod 3), 134 + 18 (s div 3))`。48 × 16 の絵 (200) を置き、ラベルを白で `(左 + (48 − 8 字数) / 2, 上 + 4)` に。
- **ボタンの並び**:
  - 自分の番: `Tsumo` (`canTsumo`)・`Riichi` (リーチできる牌があるとき。`riichiProblem` が空になる種類がある)・`Kan X` (`kanTiles` の種類ごと)。
  - ロンの申し出 (段 0): `Ron`・`Pass`。
  - 鳴きの申し出 (段 1): `Pon` (`ponOk`)・`Chi X` (`chiStarts` の最低の牌 `X` ごと、小さい順)・`Kan` (`kanOk`)・`Pass`。
  - どれも 6 つ以内 (鳴きの申し出は、ポン 1・チー 3・カン 1・見送り 1 が最大)。`Riichi` は、リーチを選んでいる間、黄 (255, 224, 96) を掛ける。申し出の間、動作の状態の `focus` のボタンに同じ黄を掛ける。
- **終わりの画面** (`Over` のとき。ほかの絵の上に重ねる): 344 × 238 の枠 (202) を `(12, 16)` に。文は `Game.Font`、白。
  - `y = 22`: `x = 20` に見出し (42 字まで)。和了は `winHeader` (`Winner: You by ron on 4m from P1`)、流局は `Exhaustive draw. Tenpai: <tenpaiText>.`
  - **和了**:
    - `y = 38`: 勝者の手牌 (小さい牌) を `x = 20 + 11 i` に (閉じた牌。引いた牌かロンの牌を除く)、その後に 6 画素あけて和了の牌 (ツモなら引いた牌、ロンなら敗者の河の先頭)、さらに 8 画素あけて副露 (利用者の副露と同じ形)。
    - `y = 60`: `Dora` (灰) を `(20, 64)` に、ドラ表示牌 5 枠を `(60 + 14 j, 60)` に (上と同じ)。勝者がリーチなら、`Ura` (灰) を `(180, 64)` に、裏ドラ表示牌 (`uraIndicators`、5 枠の列) を `(212 + 14 j, 60)` に。
    - 役の行 `i` (0〜11): 名前 (`yakuName`) を `(20, 82 + 10 i)` に、翻 (`showInt (yakuHan y)`) を右揃えで、右端 `x = 148` に。名前は 13 字まで (`Kokushi musou`)。役は最大 12 行 (ドラ 1 行・三元牌 3 行・場風・自風・対々和・三暗刻・混一色・リーチ・ツモ)。
    - 点の行 `k` (0〜3、席の順): `(176, 82 + 10 k)` に `<席の名前を 3 字に右を空白で埋める> <点の変化を 6 字に右揃え> <新しい点を 6 字に右揃え>` (17 字。例 `You  +2000  27000`)。変化は `signed` の形 (`+2000`・`-2000`・`0`)。
    - `y = 206`: `x = 20` に `scoreSummary` (`2 han 30 fu`・`5 han 30 fu (Mangan)`)。
  - **流局**: 手牌を見せる席は聴牌の席 (`tenpaiNames` の順)。行 `m` の `y = 38 + 20 m` に、席の名前を `x = 20` に、手牌 (閉じた牌と副露、小さい牌) を `x = 52` から。誰も聴牌でなければ `Nobody is tenpai.` を `(20, 38)` に。点の行は `(20, 130 + 10 k)` に (和了と同じ形)。
  - 終わりの 2 つ: `y = 228` に `Press Return for a new hand.` (`x = 20`)、広いボタン (72 × 16、絵 201) を `(264, 224)` に、ラベル `New hand` を `(268, 228)` に。

**動作の状態** (`MahjongGui.State`。`Play` が持つ)

- `Mode`:
  - `Mine`: 卓が `Acting 0`。
  - `Ask f`: 卓が `Offering …`。`f` はボタンの番号 (0 から)。
  - `Wait n`: 卓が `Acting s` (s ≠ 0)。次の計算機の 1 手まで、あと `n` フレーム。
  - `Done`: 卓が `Over`。
- ほかの欄:
  - 卓。
  - `cursor`: 手牌の印 (0 〜 牌の数。最後は引いた牌)。
  - `riichiMode`: 真ならリーチを選んでいる。
  - `reason`: 断りの理由。
  - ログ。
  - `riichiAt`: 席ごと、リーチの牌が河の何番目か (なければ −1)。
  - `last`: 直前の打牌の席と番号 (`Maybe`)。
  - `calls`: 利用者の副露ごとの `Called 元の席 鳴いた牌` (暗槓は元の席 −1)。
  - 点の変化の元になる、直前の 1 手の前の卓 (4 人の点と、4 人のリーチ)。
  - 始めの設定 (`Start`)。
- `data Start { MkStart Int (List Int) Int; }`: シード (0〜999999999、既定 1)・壁の先頭の牌 (`--wall`、既定は空)・親の席 (0〜3、既定 0)。CUI の `--seed`・`--wall`・`--dealer` と同じ名前・既定。CUI より狭く、シードは 9 桁まで (`+ 1` で次の局のシードを作るため。壁は 31 ビットに丸められるので、遊びの幅は同じ)。
- **1 手のあとの決め方** (`afterStep`。どの 1 手の後も同じ): コアの 1 手の前後の卓を比べて次を更新し、`Mode` を決める。
  - リーチ: 席のリーチが偽から真になったなら、`riichiAt` をその席の河の長さ − 1 にする。それ以外では `riichiAt` を変えない (鳴かれて河が縮んでも、取り消されても。上の 2 つの場合)。
    - リーチを宣言した打牌が同じ 1 手の中でロンされたとき (利用者自身の宣言、または計算機の宣言を別の計算機がロン) は、1 手の前の卓でも後の卓でもリーチは偽なので、`riichiAt` は決まらず、その牌は立てたまま描く。「取り消されても倒したまま」とは違うが、終わりの画面が河を覆うので見えない。コードは変えない。
  - 直前の打牌: 河が伸びた席があれば、その席と番号。鳴かれて縮んだら `Nothing`。
  - 副露: 利用者の副露が増えたら `Called` を足す (ポン・大明槓は元の席と牌、チーは席 3 と牌、暗槓は −1)。加槓は副露の数が変わらない。
  - 卓の `Phase` で `Mode`:
    - `Acting 0` → `Mine`。`cursor` を最後の牌 (引いた牌があればそれ) に、`riichiMode` を偽に。
    - `Acting s` (s ≠ 0) → `Wait 24`。
    - `Offering …` → `Ask 0`。
    - `Over …` → `Done`。
- **待ちの数え方**: `Wait n` の `update` で、`n > 1` なら `Wait (n − 1)`。`n = 1` なら、そのフレームで `aiStep` を 1 回行い、`afterStep`。したがって `Wait 24` にしたフレームを `f` とすると、計算機の手は `f + 24` のフレームで起きる。親が席 0 以外の始めは `Wait 24` から始まり、最初の手は 24 番目のフレーム (フレーム 23) に起きる。待っている間の入力は読み飛ばす。ポインタの位置だけは更新する。
- 回し方は **`PerFrame`** (`Game.Run.run`・`runWith`)。理由: 状態は入力か待ちの数でしか変わらず、時間の刻みが要らない。決まった数のフレームが、1 つの計算機の手を 1 つずつ見せる。画面なしの台本はフレームの番号から手で数えられる。`Fixed` にすると `runFixed` が音の装置を開き、1 フレームに 800 標本を作る (valgrind で 1 フレームが重くなる)。限り: 待ちの長さはフレームの数なので、144 Hz の画面で約 0.17 秒、240 Hz で 0.1 秒になる (60 Hz で 0.4 秒)。
- **音**: 鳴らさない。`update` は合図を返さない (空の列)。

**入力** (`MahjongGui.Controls`。キーとパッドは U3 の `Game.Input`、§12.2.1)

- `bindings : List Binding` (動作の番号 → 元。スキャンコードは SDL3 のもの):

| 動作 (番号) | 命令 | キー (スキャンコード) | 台本の名前 | パッド |
|---|---|---|---|---|
| 左 (0) | 印・焦点を 1 つ左へ | `scanLeft` (80)・A (4) | `left`・`a` | `padDpadLeft` (13)・`AxisLow axisLeftX` |
| 右 (1) | 1 つ右へ | `scanRight` (79)・D (7) | `right`・`d` | `padDpadRight` (14)・`AxisHigh axisLeftX` |
| 決める (2) | 自分の番は印の牌を切る、申し出は焦点のボタンを押す、終わりは新しい局 | `scanReturn` (40)・`scanSpace` (44) | `return`・`space` | `padSouth` (0) |
| 和了 (3) | ツモ (自分の番)・ロン (段 0) | `scanW` (26) | `w` | `padNorth` (3) |
| リーチ (4) | リーチを選ぶ・やめる | `scanR` (21)・`scanTab` (43) | `tab` | `padWest` (2) |
| カン (5) | 印の牌の種類で暗槓か加槓 (自分の番)、大明槓 (段 1) | `scanK` (14) | なし | `padLeftShoulder` (9) |
| 見送り (6) | 申し出を見送る | `scanEscape` (41) | `escape` | `padEast` (1) |

  - 1 つの元は 1 つの動作にだけ結ぶ。スティックの不感帯 250・閾値 500 (`Game.Input`)。台本で押せないキーは `scanR` と `scanK` だけで、この 2 つの元は事象を作る単体の試験で確かめる (`Game.Script` にキーの名前を足さない。`lib/cirkalang` と IR の門は変わらない)。
- **命令** (1 フレームの `update`): 次の順に、届いた順に 1 つずつ行う。
  1. ポインタが前のフレームと違う位置にあり、自分の番なら、手牌の矩形に入っているとき `cursor` をその牌にする (動かしていないポインタは `cursor` を変えない。キーで動かした後に、止まったポインタで戻さないため)。
  2. `sourceChanges` の `Down` ごとに、その元を結んだ動作の命令を 1 つ。結んでいない元と `Up`・`Dropped` は読み飛ばす。
  3. マウスの `Press` ごとに、押した位置の命令を 1 つ。位置は、ボタンの矩形 (ボタンの命令)、手牌の矩形 (その牌を切る)、終わりの `New hand` の矩形 (新しい局)。ほかは何もしない。
  - 命令を行って `Wait`・`Done` になったら、そのフレームの残りの命令は読み飛ばす (`Wait` の間は入力を読まない)。
- **1 つの入力 = コアの 1 手**:

| 状態 | 命令 | コアの呼び出し |
|---|---|---|
| `Mine` | 牌を切る (決める・牌のクリック) | `discardStep t k riichiMode` (`k` は印かクリックした牌の種類)。断りなら `reason` に文 |
| `Mine` | 和了 | `humanTsumo t`。`Err` なら文 |
| `Mine` | リーチ | `riichiMode` を逆に。リーチできる牌が 1 つもなければ、印の牌の `riichiProblem` の文を `reason` に |
| `Mine` | カン | `humanKan t k` (`k` は印の牌の種類)。`Err` なら文 |
| `Ask f` (段 0) | `Ron` | `humanRon t` |
| `Ask f` (段 1) | `Pon`・`Chi X`・`Kan` | `humanPon t`・`humanChi t X`・`humanOpenKan t` |
| `Ask f` | `Pass` (見送り・ボタン) | `passStep t` |
| `Ask f` | 左・右 | `f` をボタンの数で回す (コアは呼ばない) |
| `Ask f` | 決める | `f` のボタンの命令 |
| `Ask f` | 和了 | 段 0 は `humanRon t`、段 1 は `humanRon t` の `Err` の文 (`You cannot ron that tile.`) |
| `Ask f` | カン | `humanOpenKan t`。できなければ (段 0 を含む) `Err` の文 |
| `Ask f` | リーチ・牌のクリック | 読み飛ばす |
| `Done` | 決める・`New hand` のクリック | 新しい局 (下) |

  - リーチの選びの間 (`riichiMode`)、切れる牌は `riichiProblem` が空の牌だけ。ほかの牌のクリックと決めるは、その `riichiProblem` の文を `reason` に出す (切らない)。リーチ後 (`pRiichi`) は引いた牌以外が暗く、ほかの牌を切ろうとすると `discardStep` の `Err` の文 (`After riichi you can only discard the tile you drew.`)。
  - 同じ手牌の同じ種類の牌 (2 枚の `5m`) は、どちらをクリックしても同じ種類を切る。
  - **新しい局**: シードを `(シード + 1) mod 1000000000`、壁の先頭は空、親は同じ。点は 25000 に戻る。ログと `reason` を空にする。
- 命令の記録 `data Note { Did String; Said String; Refused String; Asked String; Ended String; }` を、`update` の初めに空にし、起きた順に足す (下の画面なしの出力)。

**絵の集まりの絵の番号** (`MahjongGui.Art`。`packAtlas 480` でこの順に詰める)

| 番号 | 絵 | 大きさ |
|---|---|---|
| 0〜94 | 字形 (`Game.Font`、空白が 0) | 8 × 8 |
| 95〜128 | 小さい牌 (種類 0〜33 の順) | 11 × 15 |
| 129〜162 | 倒した小さい牌 (種類の順) | 15 × 11 |
| 163〜196 | 大きい牌 (種類の順) | 18 × 26 |
| 197 | 小さい裏 | 11 × 15 |
| 198 | 倒した小さい裏 | 15 × 11 |
| 199 | リーチの棒 | 28 × 4 |
| 200 | ボタン | 48 × 16 |
| 201 | 広いボタン | 72 × 16 |
| 202 | 終わりの枠 | 344 × 238 |
| 203 | 卓 | 480 × 270 |

- 詰め方 (Python で §4.5 の規則を写して確かめた): 1 棚に字形 53 個 (`floor((480 + 1) / 9)`)。棚は `y` = 0・9・25・41・68・95・122・361 から。
  - 字形は `y = 0` に 0〜52、`y = 9` に 53〜94。95 は `(378, 9)`、128 は `(300, 25)`、129 は `(312, 25)`、162 は `(368, 41)`、163 は `(384, 41)`、196 は `(57, 95)`。
  - 197 は `(76, 95)`、198 は `(88, 95)`、199 は `(104, 95)`、200 は `(133, 95)`、201 は `(182, 95)`、202 は `(0, 122)`、203 は `(0, 361)`。
  - 絵の集まりは **480 × 631**。Vulkan の絵の大きさの保証の最小 4096 (`maxImageDimension2D`、15 §2) より十分小さい。
- 牌の絵は、牌の体 (`MahjongGui.Art` の文字の行) と、飾りの絵 (数字・印・文字・三元牌の印) を、**関数で 1 枚に合わせる** (`compose`。絵の画素の関数)。倒した牌 (129〜162) は、小さい牌 (95〜128) を時計回りに 90 度回した絵で、`turn` が作る (幅 `w`・高さ `h` の絵 `p` から、幅 `h`・高さ `w` の `q(x, y) = p(y, h − 1 − x)`)。計算機の裏の倒した絵 (198) も 197 から同じ関数で作る。
  - 体: 小さい牌 11 × 15 と大きい牌 18 × 26 は、縁 1 画素 `(52, 48, 40)`、面 `(240, 236, 220)`、右と下の 1 画素の影 `(196, 188, 164)`。四隅は縁の内側を 1 画素丸める。
  - 数牌 (種類 0〜26。数 `n`、種 `s`):
    - 小さい牌: `Game.Font` の字形 `'1'`〜`'9'` を `(2, 1)` に、種ごとの色で。種の印 (5 × 5、種ごとに 1 つ) を `(3, 9)` に。
    - 大きい牌: 大きい数字 (8 × 12、1〜9 の 9 つ、文字の行) を `(5, 3)` に、種の印 (10 × 10) を `(4, 16)` に。
    - 印の位置と縁・影 (U7a で決めた): 体の縁は四辺、影は縁の内側の右の列と下の行。小さい牌の印 (5 × 5) の最下行は影の行に重なり (縁には重ならない)、大きい牌の印は 10 × 10 の枠の最下行を空にして (行 25 の縁に重ならない) 最下のインクを影の行に置く。飾りの不透明な画素が体の画素に勝つ。
    - 色は万 `(196, 40, 40)`・筒 `(36, 84, 190)`・索 `(30, 130, 66)`。印の形は、万は四角の枠に十字、筒は輪に点、索は縦の棒に節。
  - 風牌 (27〜30): 字 `E`・`S`・`W`・`N` を色 `(30, 30, 36)` で。小さい牌は `Game.Font` の字形を `(2, 3)` に。大きい牌は大きい字 (10 × 14、4 つ) を `(4, 5)` に。
  - 三元牌 (31 白・32 發・33 中): 小さい牌は 7 × 11 の印を `(2, 2)` に、大きい牌は 12 × 20 の印を `(3, 3)` に。白は青の細い枠 `(60, 80, 160)`、發は緑 `(30, 130, 66)` の葉の印、中は赤 `(196, 40, 40)` の炎の印。
  - 数字・印の形は、種類が見分けられることだけを決める。既存の牌の絵をまねない。日本語の字は使わない (§1)。
- 裏 (197): 縁 `(220, 224, 236)`、面 `(46, 78, 150)`、中に 1 画素の格子の模様 `(70, 104, 176)`。
- リーチの棒 (199): 面 `(236, 236, 228)`、中央の 4 × 4 に赤 `(196, 40, 40)`。ボタン (200・201): 縁 1 画素 `(200, 200, 184)`、面 `(60, 70, 90)`。終わりの枠 (202): 縁 2 画素 `(200, 160, 72)`、面 `(24, 36, 48)` (関数で作る)。卓 (203): `(28, 92, 64)` の 1 色。
- 色は白 (`Draw` の既定)、灰 `(136, 136, 136)`、黄 `(255, 224, 96)`、暗くする色 `(112, 112, 112)`。どれもアルファ 255。
- 絵はすべて不透明か完全に透明 (飾りを合わせた後の牌は全画素が不透明) で、色のアルファは 255。混ぜる画素はなく、画素の比較は全体を許し 0 になる (`0 blended`、§8 の 4)。
- 描くものの数は、多くて約 1000 (基本の約 560 に、終わりの画面の約 400)。`setup` の上限 4096 より少ない。

**描く順** (どれも層 0、列の順)

1. 卓 (203) を `(0, 0)`。
2. 欄: `Round`・`Wall`・`Sticks`・`Dora`・ドラ表示牌 5 枠・席の行 (席 0〜3、各席は 1 行目・2 行目)・ログ (上の行から)。
3. 計算機の手牌: 席 1・席 2・席 3 の順 (各席は並べた裏、離した 1 枚)。
4. 河: 席 1・席 2・席 3・席 0 の順。各席は、牌 (古いほうから)、リーチの棒。
5. 中央: 状態の文、断りの理由 (上から)、ボタン (枠の順に、絵とラベル)。
6. 利用者の副露: 副露 0〜3 の順、各副露は左から。
7. 利用者の手牌: 引いた牌を除いた列を左から、離した引いた牌。
8. 終わりの画面 (`Over` のとき): 枠・見出し・手牌・ドラ・役・点・要約・案内・ボタン。

**場面の単体の試験** (`MahjongGui.Look` の `test`。描くものの位置・絵の番号・色・順を、上の規則から手で書く。状態はコアの `startTable`・`discardStep`・`passStep`・`wallWithPrefix`・`MkTable`・`newPlayer` と `MahjongGui.Rules` の `aiStep` で作る。描くものの数は、欄の文字を空白も含めて数える)

1. `tsumo` の始め (CUI の `tsumo` と同じ壁・親 0・シード 1): 自分の番。手牌は `1m 2m 3m 4m 5m 6m 7m 8m 9m 1p 2p 5s 5s` と引いた `3p`。描くものは 161 (卓 1・欄 26 + ドラ表示 5 + 席の行 53・裏 39・状態 10・ボタン 13・手牌 14)。
   - 卓 (203) を `(0, 0)`。ドラ表示牌 `2p` (種類 10 → 絵 105) を `(372, 48)`、残り 4 枠は裏 (197) を `(386, 48)`・`(400, 48)`・`(414, 48)`・`(428, 48)`。
   - 席の行: `> You (E)` が黄、ほかは白。
   - ボタン: `Tsumo` (200) を `(100, 134)`、ラベル `Tsumo` を `(104, 138)`。`Riichi` (200) を `(154, 134)`、ラベル `Riichi` を `(154, 138)`。
   - 手牌: `1m` (163) を `(6, 240)`、`9m` (171) を `(150, 240)`、`1p` (172) を `(168, 240)`、`2p` (173) を `(186, 240)`、`5s` (185) を `(204, 240)` と `(222, 240)`。離した引いた `3p` (174) を、印の牌なので `(246, 236)` に (4 画素上)。
2. リーチの宣言の後 (CUI の `riichi` の最後と同じ。壁・親 0・シード 1、`riichi N` の後、席 1〜3 が `E` を切った): 自分の番、手牌は `1m … 9m 1p 2p 5s 5s` と引いた `6p`、点 24000 で `riichi`、壁 65、供託 1。描くものは 230 (ログ 70 字・河の牌 4 とリーチの棒 1・状態 10・ボタンなし・手牌 14)。
   - 席の行 2 行目: `24000 riichi` (12 字) と、ほかは `25000`。
   - 席 0 の河: `N` (種類 30) が最初のリーチの牌なので倒した牌 (`129 + 30 = 159`) を `(149, 176)` に。棒 (199) を `(170, 168)` に。
   - 席 1 の河: `E` (種類 27 → 絵 122) を `(276, 100)`、席 2 を `(149, 24)`、席 3 を `(24, 100)`。席 3 の `E` は直前の打牌なので、色 `(255, 224, 96)` で描く。
   - 手牌の主の列 13 枚 (絵 163〜) は、色 `(112, 112, 112)` で暗く。離した `6p` (引いた牌、種類 14 → 絵 177) は、白で `(246, 236)`。
   - ログ: `You declare` `riichi.` `You discard` `N.` `P1 discards` `E.` `P2 discards` `E.` `P3 discards` `E.` が `(372, 170)`〜`(372, 260)` に (10 行)。
3. ロンの申し出 (CUI の `ron`: 親 1、壁は CUI のとおり、席 1 が `4m` を切った直後): `Offering 1 3 0`。手牌は `2m 3m 5m 6m 7m 3p 4p 5p 5p 5p 6s 7s 8s` (13 枚、引いた牌なし)、ドラ表示 `9m`、壁 69。描くものは 182 (ログ 14 字・河 1・状態 21・ボタン 9・手牌 13)。
   - 席の行: `> P1 (E)` が黄 (申し出の元の席)。席 0 は `  You (N)`。
   - 席 1 の河: `4m` (種類 3 → 絵 98) を `(276, 100)` に、直前の打牌の色で。
   - 状態: `P1 discarded 4m. Ron?` を `(100, 90)` から。
   - ボタン: `Ron` (200) を `(100, 134)`、ラベル `Ron` を `(112, 138)`、`Pass` (200) を `(154, 134)`、ラベル `Pass` を `(162, 138)`。焦点 0 の `Ron` の絵は黄の色で描く。
   - ログ: `P1 discards` `4m.` を `(372, 170)`・`(372, 180)`。
4. ポンの後 (CUI の `pon`: 親 1、席 1 の `4m` をポンした直後): `Acting 0`、引いた牌なし。手牌は `1p 2p 3p 4p 5p 6p 7s 8s 9s Rd Rd` (11 枚)、副露は `pon 4m` (元の席 1)。描くものは 180 (ログ 32 字・河なし・副露 3・手牌 11)。
   - 席 1 の河は空 (鳴かれた)。直前の打牌なし。
   - 副露 0: `4m` (種類 3 → 絵 98) を `(268, 240)` と `(279, 240)`、倒した `4m` (絵 `129 + 3 = 132`) を右の `(290, 244)` に (元の席 1 は右)。
   - 手牌: 印は最後の牌 (`Rd`、種類 33 → 絵 196) で、`(186, 236)` に。ほかは `y = 240`。
   - ログ: `P1 discards` `4m.` `You pon 4m` `from P1.`。
5. 副露の並び (手作りの卓。副露 4 つ): チー `3m 4m 5m` (鳴いた牌 `4m`・元の席 3)、暗槓 `E`、ポン `5p` (元の席 2)、大明槓 `Wh` (元の席 1)。
   - 副露 0: 倒した `4m` (132) を `(268, 244)`、`3m` (97) を `(283, 240)`、`5m` (99) を `(294, 240)`。
   - 副露 1: 裏 (197) `(317, 240)`、`E` (122) `(328, 240)` と `(339, 240)`、裏 `(350, 240)`。
   - 副露 2: `5p` (108) を `(268, 255)`、倒した `5p` (142) を `(279, 259)`、`5p` (108) を `(294, 255)`。
   - 副露 3: `Wh` (126) を `(317, 255)`・`(328, 255)`・`(339, 255)`、倒した `Wh` (160) を `(350, 259)`。
   - 加槓にすると、副露 2 の 3 枚 (268 + 11 + 15 + 11 = 305 まで) の後ろに、4 枚目の `5p` (108) が `(305, 255)` に足される。
6. 鳴きの申し出 (手作りの卓。席 3 が `4m` を切った。手牌は `2m 3m 4m 4m 5m 6m` を含む): ボタンは `Pon`・`Chi 2m`・`Chi 3m`・`Chi 4m`・`Pass` の順で 5 つ。
   - 枠 0 は `(100, 134)`、枠 1 は `(154, 134)`、枠 2 は `(208, 134)`、枠 3 は `(100, 152)`、枠 4 は `(154, 152)`。
   - `Chi 4m` (6 字) のラベルは `(100, 156)` から (48 画素ちょうど)。
7. 終わりの画面 (和了。CUI の `ron` の最後): 絵は 3 の続き (ロンの後、`Done`、点 `27000 23000 25000 25000`)。描くものは 3 の卓の部分 (ログは `P1 discards` `4m.` のまま、状態 `The hand is over.` 17 字、ボタンなし) の 169 に、終わりの画面の 185 を足した 354。
   - 枠 (202) を `(12, 16)`、見出し `Winner: You by ron on 4m from P1` (32 字) を `(20, 22)`。
   - 勝者の手牌: `2m` (96) を `(20, 38)`、… 13 枚目 `8s` を `(152, 38)`、和了の牌 `4m` (98) を `(169, 38)`。副露なし。
   - `Dora` を `(20, 64)`、ドラ表示牌 `9m` (103) を `(60, 60)`、裏 (197) を `(74, 60)`・`(88, 60)`・`(102, 60)`・`(116, 60)`。`Ura` はなし。
   - 役: `Tanyao` を `(20, 82)`、`1` を `(140, 82)`。`Pinfu` を `(20, 92)`、`1` を `(140, 92)`。
   - 点: `You  +2000  27000` を `(176, 82)`、`P1   -2000  23000` を `(176, 92)`、`P2       0  25000` を `(176, 102)`、`P3       0  25000` を `(176, 112)`。
   - 要約 `2 han 30 fu` を `(20, 206)`、案内 `Press Return for a new hand.` を `(20, 228)`、広いボタン (201) を `(264, 224)`、ラベル `New hand` を `(268, 228)`。
8. 終わりの画面 (流局。手作りの卓で `live` が空、席 0 と席 2 が聴牌): 見出し `Exhaustive draw. Tenpai: You, P2.` を `(20, 22)`。`You` を `(20, 38)` に手牌 (小さい牌) を `(52 + 11 i, 38)`、`P2` を `(20, 58)` に手牌を `(52 + 11 i, 58)`。点の行を `(20, 130)`〜`(20, 160)`。点は `You +1500`・`P1 -1500`・`P2 +1500`・`P3 -1500` (聴牌 2 人で 3000 点を分ける)。聴牌がなければ `Nobody is tenpai.` を `(20, 38)` に。役・ドラ・要約の行はない。
9. 状態の文と待ち: `Wait` のとき `P2 is playing.`、リーチの選びのとき `Riichi: pick a tile.`、断りの理由 (`After riichi you can only discard the tile you drew.` 52 字) は 21 字で折り返した 3 行 (`After riichi you can` `only discard the tile` `you drew.`) を `(100, 100)`・`(100, 110)`・`(100, 120)` に黄で。
10. リーチの宣言の牌が鳴かれた後 (手作りの卓): 席 1 が 24000 でリーチ、`riichiAt` は 0 (河の最初の牌が宣言の牌)。利用者が鳴いて、席 1 の河は空。続けて席 1 が `S` (種類 28) を打つと、河の 0 番目なので倒した牌 (`129 + 28 = 157`) を `(276, 104)` に。棒 (199) を `(297, 96)` に (席 1 はリーチのまま)。2 番目の打牌 `W` (種類 29) は小さい牌 (`95 + 29 = 124`) で `(291, 100)` に (前の牌の幅 15)。
11. リーチの宣言の牌がロンされて取り消された後 (手作りの卓。席 1 の `4m` が宣言の牌で、`riichiAt` は 0、利用者がロンした): 席 1 の河は `4m` を倒した牌 (`129 + 3 = 132`) で `(276, 104)` に。棒は描かない。席 1 の 2 行目は `riichi` のない点 (`23000`)、`Sticks 0`。

**`Result` の試験** (手作りの卓から作る。期待は、コアのログの `Points:` の行 (`deltaFrom`) の値と同じ):

1. 計算機 (席 1) がリーチを宣言した打牌 (`4m`) を利用者が 2000 点でロンする (手牌は CUI の `ron` と同じ 2 han 30 fu の手で、`2m 3m` の `1m`・`4m` 待ち。`E` では和了できない)。`prev` は申し出の卓 (席 1 は 24000 でリーチ)、`fin` は席 1 が 23000・リーチなし。変化は `You +2000`・`P1 -2000`・`P2 0`・`P3 0` (差は −1000 に 1000 を引いた値)。和は 0。
2. 利用者がリーチを宣言した打牌を、席 1 が 2000 点でロンする (席 1 は親でない。親なら 2 han 30 fu は 2900 点)。`prev` は利用者が 25000 でリーチなしの卓、`fin` は利用者が 23000・リーチなし。変化は `You -2000`・`P1 +2000`・`P2 0`・`P3 0` (引かない)。和は 0。
3. 比べる: どちらも、`fin` の卓のログ (コアが足した `Points:` の行) を読んだ値と、同じ 4 つの数になる。

**`Rules`・`Controls`・`Play` の試験** (事象の列を `Game.Input.frameInput` にかけ、`update` を続ける。`Game.Test.runFrames` でもよい)

- `aiStep` の繰り返しと `settle` の一致、河の牌の数の最大 (上)。
- 割り当て: 表のすべての元 (台本で押せない `scanR`・`scanK` を含む) の `KeyDown … False` が、その動作の命令になる。表の元はどれも 1 つの動作にだけ結ばれている。
- 待ち: `Wait 24` から、23 フレーム何も起きず、24 番目に `aiStep`。待ちの間の押下は卓を変えない。親が席 0 以外の始めは、フレーム 23 に最初の手。
- リーチの牌: 計算機のリーチの宣言で `riichiAt` が決まる。その牌を利用者が鳴いた後、次の打牌が同じ番号の倒した牌になる (`afterStep` が `riichiAt` を変えない)。宣言の牌がロンされて取り消されても、`riichiAt` は変わらず、リーチの欄は偽になる。
- 自分の番: ポインタの位置で印が動く (動かさないポインタでは変わらない)。クリックで切り、リーチの選びではリーチの牌を切る。リーチ後は引いた牌だけ切れて、ほかは断り。
- 申し出: 焦点が回り、決めるでボタンの命令になる。ロン・ポン・チー (始めの牌が選べる)・カン・見送り。段 0 の見送りの後に、席 2・3 のロンの確かめ (`scanRon`) が続く。
- 終わり: 決めるで新しい局 (シード + 1)。ほかの押下は何もしない。
- 記録 (`Note`) が、起きた順に出る。ログの折り返しと「局が終わる 1 手の文を足さない」規則。
- 焦点を失う (`FocusLost`): 押している元を離すだけで、卓は変えない。

**画面なしの `main`** (`mahjong-headless`。窓は 480 × 270 で倍率 1・左上 (0, 0)。台本の画素は論理の画素)

- 台本: 設定の行 (`Headless.Script`。最初の命令より前だけ。同じ語が 2 度あれば後のもの) の後に `Game.Script` の命令 (マウス・キー・パッドの命令を含む)。
  - `seed N` (0〜999999999)・`dealer D` (0〜3)・`wall TILES` (CUI の `--wall` と同じ書き方。壁の先頭)・`live N` (1〜70。試験用: 局の始めの後、生きている壁を先頭の `N` 枚に減らす。流局の局面を短い台本で作る)。
  - 誤り (`script line N: …`、窓を開かずに終了コード 2): `usage: seed N (0 to 999999999)`・`usage: dealer D (0 to 3)`・`usage: wall TILES (compact notation such as 123m456p11z)`・`usage: live N (1 to 70)`・`wall: the tiles are not possible (a tile is used more than four times)`・`<語> must come before the first command` と、`Game.Script` の誤り。
- 出力: 各フレームの記録を、起きた順に 1 行ずつ。行の頭はフレームの番号 (描いたフレームを 0 から)。
  - `frame F: did <命令>`: `discard 5m`・`riichi 5m`・`tsumo`・`ron`・`pon`・`chi 3m` (始めの牌)・`kan 5m`・`kan` (大明槓)・`pass`・`new hand, seed S`。
  - `frame F: ai P1` (計算機の 1 手。席の名前)。
  - `frame F: say <コアの文>`: 新しく足したログの文 (局を終える手の勝ちの文は出さない)。
  - `frame F: ask ron 4m from P1`・`frame F: ask call 4m from P1: pon, chi 3m, pass` (申し出が始まったとき。ボタンの順)。
  - `frame F: refused <文>`。
  - `frame F: over win|draw` (局が終わったとき)。
  - 最後に 3 行 (終わっていれば `result:` を 1 行足して 4 行):
    - `end: mode mine|wait|ask|done, wall W, kans K, points P0 P1 P2 P3, riichi R0 R1 R2 R3, discards C0 C1 C2 C3, melds M, hash H` (`R` は 0 か 1、`C` は河の牌の数、`M` は利用者の副露の数)。
    - `result: tsumo by S on T, han H, fu F, yakuman Y, delta D0 D1 D2 D3` (ロンは `ron by S from L on T, …`、流局は `draw, tenpai S … | nobody, delta …`)。
    - `summary: frames F, panel yes|no, buttons B` (`panel` は最後のフレームの場面に終わりの枠 (202) があるか、`buttons` はそのフレームのボタンの数)。
- 誤り: 台本の誤りは窓を開かずに `script line N: …` と終了コード 2。絵の集まりが作れなければその文と終了コード 1。`GuiError` は `Game.Run.errorText` の文と終了コード 1。`CIRKA_GAME_FRAMES` の誤りは §12.1.1 と同じ文と終了コード 2。
- ハッシュ (`Headless.Report`): `Game.Hash.fnvInts` に、次をこの順に渡す。
  - 親・場風・槓の数・`Phase` の符号 (`Acting s` は 0 s、`Offering d 牌 段` は 1 d 牌 段、`Over k w l` は 2 k w l)。
  - 席 0〜3 の順に、点・リーチ (0 か 1)・引いた牌・手牌の数と各牌・副露の数と各 (種類・牌)・河の数と各牌 (新しい順)・鳴かれた牌の数と各牌。
  - 生きている壁の数と各牌・死んだ壁の各牌 (14)。
  - ログと GUI の欄は入れない。
- 期待の出力は台本とコアの規則から書き、実行の結果から写さない。
  - 双子 (`pon`・`riichi`・`ron`・`tsumo`・`ronpass`・`ponpass`・`dealer`・`seed`) は、CUI のケースと同じ壁・親・シードで、同じ行動の列 (切る牌・鳴き・見送り・和了) を GUI の入力にしたもの。`end:` の数 (壁・点・河・副露) が CUI の最後の状態の行と同じになる。
  - 文の行・ハッシュ・CUI の出力にない手 (GUI は計算機の手を 1 手ずつ見せるので、同じ最後の状態になる) は、U7c が scratchpad に書く **コアの Python のモデル** (牌山の混ぜ方・配牌・シャンテン数・計算機の打牌・ロンの判定・役と符・点・流局。設計とコアのソースから写す) で求める。モデルは使う前に、CUI の 19 のケースの標準出力と標準エラーと終了コードを **1 バイトも違わずに** 再現することを確かめる。GUI の割り当て・待ち・場面の規則も同じモデルに足す。

**参照の絵** (`reference PATH [OPTIONS]`、`Headless.Reference`、§9.3 の 3): 始めの状態 (`defInit` の状態の `defView`) を、`Game.Test.render` で倍率 1・窓が論理の大きさ (480 × 270、帯なし) として描き、PNG で書く。GPU は使わない。`OPTIONS` は窓の app と同じ (`--seed N`・`--dealer D`・`--wall TILES`、`MahjongGui.Args`)。

- 出力: `wrote PATH: 480 x 270, seed S, dealer D, wall tiles N` (`N` は `--wall` の枚数。なければ 0)。
- 終了コード: 0、1 (`cannot write PATH: …` か絵の集まりの誤り)、2 (`usage: mahjong-headless reference PATH [--seed N] [--dealer D] [--wall TILES]`)。どの誤りも標準出力に 1 行。
- 窓の app の絵と一致する: 親が席 0 (既定) なら始めは自分の番で、押下がなければ状態が変わらないので、180 フレームの後も始めの場面のまま。

**窓の app** (`mahjong-sdl`。§9.3 の 1・2)

- 引数 `[--seed N] [--dealer D] [--wall TILES]` (`MahjongGui.Args`。CUI と同じ名前・文・既定で、同じ名前が 2 度あれば後のもの。シードの範囲だけ 0〜999999999)。誤りは標準エラーに `mahjong: <文>` と使い方で、終了コード 2。壁の牌が不可能 (`wallWithPrefix` が `Nothing`) なら `mahjong: the --wall tiles are not possible (a tile is used more than four times)` で終了コード 2。
- 窓は 960 × 540 (倍率 2)、題名 `Mahjong`。`Vulkan.MkOptions "mahjong" False`。`Game.Run.withEnvironment` を通し、`CIRKA_GAME_FRAMES` の誤りは終了コード 2、最後の絵が書けなければ 1。実行の誤りは `Game.Run.errorText` と終了コード 1。終わりに何も出さない。
- ゲームは画面なしの app と同じ `MahjongGui.Play.mahjong` の `Def` と `MahjongGui.Art.mahjongAtlas` で、`Game.Run.run` (`PerFrame`) に始めのシードを渡す。後端は `Gui.Sdl.backend`。
- Mac の無人の確認 (U7w が `mac-gui-smoke.sh` に足す。名指ししたときだけ。ローグライクの `dungeon_sdl` と同じ形、下の「Mac」と §10): `mahjong_sdl` を `CIRKA_GAME_FRAMES=180`・`CIRKA_GAME_PNG` で動かし (上限 120 秒、終了コード 0 と PNG で合格)、続けて `mahjong_reference` を動かす。終わりに行を出さないので、刻みの数は読まない。比較はスクリプトでしない。確かめること・確かめないことは §10 と同じ。
- **作った形** (U7w): `Main.cirka` はローグライクの窓の app の形を写した。引数は `MahjongGui.Args.optionsOf` で読み、`Mistake m` なら標準エラーに `mahjong: m` の 1 行と `usageText "mahjong-sdl"` (3 行の選択肢の説明。使い方の文は `MahjongGui.Args` の試験が確かめる) を出して終了コード 2。`Chosen st` なら `MahjongGui.Args.wallOf st` が `Nothing` のとき (壁の牌が不可能) に標準エラーに `mahjong: ` と `impossibleWall` の 1 行 (使い方は出さない。文字の app と同じ) を出して終了コード 2。どちらも窓を開く前。窓は `G.windowOptions "Mahjong" 960 540`、`Vk.MkOptions "mahjong" False`、`R.withEnvironment env` の後 (`CIRKA_GAME_FRAMES` の誤りは標準エラーに 1 行で終了コード 2)、絵の集まりが作れなければ標準エラーとコード 1、`R.run su a (mahjong st) (startSeed st)` の誤りは `R.errorText` と終了コード 1、成功は何も出さず 0。`tests/build.opts` は `link: no`。`link: no` なのでケースはなく、apps のハーネスではプロジェクトの段 (fmt・lint・test・build) だけが増える。`REQUIRED_GUI` は 21 個になった。§9.3 の 3 つの静的な試験 (`tests/cross_build.rs`) は、麻雀の `gui/sdl` と `gui/headless` が見つかることも確かめる (`gui/headless` はこの単位で試験の一覧に足した。それまでは一覧になかった)。

**画素の比較** (引数 `pixels`): 小さな場面 3 つを `Game.Test.gpuRender` で描き、`agreement`・`bars`・手で選んだ画素・参照の絵のハッシュを出す。どれも倍率 1 で、上下左右に 2 画素の帯がある。

| 場面 | 論理 / 窓 | 中身 | 画素 × 描く数 |
|---|---|---|---|
| 小さい牌 | 272 × 56 / 276 × 60 | 小さい牌 34 を `(16 i, 0)`・`(16 i, 16)` (種類 `i` = 0〜16 と 17〜33)、倒した牌 34 を `(16 i, 32)`・`(16 i, 44)` | 165 × 34 + 165 × 34 = 約 1.1 万 |
| 大きい牌 | 323 × 54 / 327 × 58 | 大きい牌 34 を `(19 i, 0)`・`(19 i, 28)` (`i` = 0〜16 と 17〜33) | 468 × 34 = 約 1.6 万 |
| 部品 | 100 × 60 / 104 × 64 | 終わりの枠 (202) を `(−250, −190)` (左上にはみ出す)、小さい裏 `(4, 4)`、倒した裏 `(20, 8)`、小さい牌 `4m` `(40, 4)`、棒 `(60, 4)`、ボタン `(4, 24)` と `Pon` `(16, 28)`、広いボタン `(4, 42)` と `New hand` `(4, 46)` | 約 1.1 万 |

- 混ぜる画素はないので、比較は全体で許し 0 (`0 blended`)。手で選んだ画素 (牌の縁・面・影、数字のインク、種の印、風の字、三元牌の印、倒した牌の向き、裏の格子、棒の赤、ボタンの縁と面、枠の縁と面、帯) と理由は `Headless/Pixels.cirka` の注釈に書く。
- ハッシュは、§8 の規則の Python のモデル (`pixels.py`。絵の行は `MahjongGui.Art` のソースから読む) で求め、実行から写さない。

**ケース** (`gui/headless/tests/cases/`。valgrind で動かす Vulkan のケースは 6 つ (FEAT-0344 のメモ、§12.1.3 の決定と同じ)。ほかの窓を開くケースは debug のリーク検査だけにし、`.opts` に `memcheck: skip` と理由を書く。窓を開かないケースは valgrind でも短いので、そのまま動かす)

見積もりは測っていない。§12.1.3 の実測と同じ式を使う: 窓と GPU の起動が valgrind で約 105 秒、1 フレームは約 0.4 秒 (描くものが約 550。ローグライクの約 1700 で 0.5 秒)、計算機の 1 手は約 1 秒 (シャンテン数の計算)。debug は 1 フレーム約 4 ミリ秒。U7c の最初の CI の実行で直し、`.opts` の注釈に書く。`timeout` の valgrind の上限は 5 倍。

| ケース | 台本と確かめること | valgrind | `timeout` | 見積もり (debug / valgrind) |
|---|---|---|---|---|
| `pon` | CUI の `pon`: `dealer 1`・`wall …`・`seed 1`。始めの待ち (フレーム 23 に席 1 が `4m`)、鳴きの申し出 (ポンとパス)、`Pon` を押して副露、`1p` を切り、席 1〜3 の 3 手を 24 フレームずつ見る、次に引いた `5p`。申し出・ポン・副露の描き・待ちの数え方・切る (約 112 フレーム) | する | 120 | 0.5 秒 / 154 |
| `riichi` | CUI の `riichi`: `dealer 0`・同じ壁。`pad west` でリーチを選び、リーチできない牌 (`1m`) をクリックして断り、`N` をクリックして宣言、席 1〜3 の 3 手、引いた `6p` 以外をクリックして断り (約 100 フレーム)。リーチ・棒・倒した牌・暗い牌・待ち・リーチ後の断り | する | 120 | 0.4 / 148 |
| `ron` | CUI の `ron`: `dealer 1`。待ちの後にロンの申し出、`Ron` を押して和了、終わりの画面 (`Tanyao 1`・`Pinfu 1`・`2 han 30 fu`・`You +2000`・`P1 -2000`)、`tap escape` (終わりでは何もしない) で終える (約 30 フレーム)。CUI と同じ最後の状態の `end:` と `result:`、`panel yes` (U7c で決めた: 新しい局は `tsumo` の `pad south` と `longrun` が通す) | する | 120 | 0.4 / 139 |
| `tsumo` | CUI の `tsumo`: `dealer 0`。キーとパッドの割り当て: `left`・`right`・`a`・`d` で印を動かし (ポインタも)、`pad west` でリーチを選んで `tab` でやめ、`pad leftshoulder` で印の牌のカンを試して断り、`unfocus`・`focus`、`pad east` (自分の番では何もしない)、`w` でツモ和了、終わりの画面、`pad south` で新しい局 (約 25 フレーム。`end:` は新しい局の始めで、CUI の最後の状態ではない) | する | 120 | 0.2 / 123 |
| `chi-ankan` | `dealer 3`。モデルで探した壁 (席 3 の最初の打牌が利用者のチーの 2 通りに合い、利用者の最初の 13 枚に暗槓できる 4 枚がある)。始めの待ち、チーの申し出 (`Pon` なし、`Chi X`・`Chi Y`・`Pass`)、`right` で焦点を動かして `return`、切る、席 1〜3 の 3 手、自分の番で `Kan Z` を押して暗槓 (新しいドラ表示牌と補充)、切る。チー・暗槓・副露の描き・ドラ表示牌の増加 (約 170 フレーム) | する | 120 | 0.7 / 181 |
| `pixels` | 上の画素の比較 | する | 120 | 1 / 110 |
| `ronpass` | CUI の `ronpass`: ロンの申し出を `escape` で見送り、席 2・3 が続き、自分の番 (約 100 フレーム)。見送りの `scanRon` の続き | しない (`memcheck: skip`: 6 つの枠の外。同じ経路は `ron` が valgrind で通す) | 120 | 0.4 / — |
| `ponpass` | CUI の `ponpass`: 鳴きの申し出を `pass` で見送り、席 2 が続く (約 40 フレーム) | しない (`memcheck: skip`: 同上) | 120 | 0.2 / — |
| `dealer` | CUI の `dealer` (`--seed 5 --dealer 2`): 始めに席 2・席 3 の 2 手を 1 手ずつ見て、自分の番で切る (約 80 フレーム)。`newTable` の `settle` と同じ結果 | しない (`memcheck: skip`: 同上) | 120 | 0.4 / — |
| `seed` | CUI の `seed` (`--seed 7`): 先頭の牌を 6 回切る (約 500 フレーム) | しない (`memcheck: skip`: 同上) | 120 | 2 / — |
| `exhaust` | `seed 45`・`live 10`: 切り続けて壁が尽き、流局の画面 (聴牌の席 P2 の手牌・点の移動)。`result: draw, tenpai P2` (約 200 フレーム。U7c で決めた: シード 1 の `live 6` では誰も聴牌でないので、聴牌の席がある最も短い壁の最初のシードをモデルで探した) | しない (`memcheck: skip`: 同上) | 120 | 0.6 / — |
| `longrun` | 長い回し (§8 の 5)。`repeat 909 tap return; wait 3; tap escape; wait 4` (11 フレームの回りを 909 回、フレーム 1〜9999 と `close` の 10000、10001 フレーム): 自分の番では引いた牌を切り、申し出では焦点のボタン (ロン・ポン・最初のチー) か見送り、終わったら新しい局。局を何度も終えて、ログ・河・副露・終わりの画面を通す。4 フレームの回り (`repeat 2500 tap return; tap escape`) だと、計算機の待ち (24 フレーム) が 4 の倍数なので、手も申し出も `return` の押下のフレームに来て、そこでは入力が読み飛ばされる (待ちの間)。次の `escape` が通るだけで、申し出はすべて見送りになり、副露が 1 つもない。11 フレームの回りは位相がずれるので、申し出が答えを待つ間に `return` か `escape` が当たる。モデルの数 (`ask` の行を数えた): 申し出 14 (ポン 3・チー 7 を鳴き、4 を見送り)、新しい局 8、副露は同時に最大 3、最後は 2。自分のロン・カンは、試した回りのどれも届かなかったので通らない (ロンは `ron`・`ronpass`、カンは `chi-ankan` が通す) | しない (`memcheck: skip`: debug の 50 倍が 5 分を超える、§12.1.2 の規則) | 180 | 45 / — |
| `framelimit` | 環境 `CIRKA_GAME_FRAMES=5`、`wait 20`: `summary: frames 5, panel no, buttons 0` (シード 1・親 0 の始めの手はツモもリーチもカンもできない。U7c でモデルで数えて直した) | しない (`memcheck: skip`: 6 つの枠の外。`withEnvironment` と上限の経路は、ほかのゲームの `framelimit` が valgrind で通す) | 120 | 0.4 / — |
| `badscript` | `tap return`・`seed 2`: `script line 2: seed must come before the first command`、終了コード 2 | 窓を開かない | 既定 | 0.0 / 4 |
| `badseed` | `seed 1000000000`: `script line 1: usage: seed N (0 to 999999999)`、終了コード 2 | 窓を開かない | 既定 | 0.0 / 4 |
| `baddealer` | `dealer 4`: `script line 1: usage: dealer D (0 to 3)`、終了コード 2 | 窓を開かない | 既定 | 0.0 / 4 |
| `badwall` | `wall 12`: `script line 1: usage: wall TILES (compact notation such as 123m456p11z)`、終了コード 2 | 窓を開かない | 既定 | 0.0 / 4 |
| `toomany` | `wall 1m1m1m1m1m`: `script line 1: wall: the tiles are not possible (a tile is used more than four times)`、終了コード 2 | 窓を開かない | 既定 | 0.0 / 4 |
| `badlive` | `live 0`: `script line 1: usage: live N (1 to 70)`、終了コード 2 | 窓を開かない | 既定 | 0.0 / 4 |
| `badframes` | 環境 `CIRKA_GAME_FRAMES=0`: §12.1.1 と同じ文と終了コード 2 | 窓を開かない | 既定 | 0.0 / 4 |
| `reference` | `reference /dev/null`: `wrote /dev/null: 480 x 270, seed 1, dealer 0, wall tiles 0` | 窓を開かない (CPU) | 120 | 1 / 20 |
| `reference-unwritable` | 作れない場所 (`/nonexistent-mahjong-reference/x.png`): 終了コード 1 と `cannot write … : cannot open …` の 1 行 | 窓を開かない (CPU) | 120 | 1 / 18 |
| `reference-usage` | 引数 `reference`: 使い方の 1 行と終了コード 2 | 窓を開かない | 既定 | 0.0 / 4 |

- 台本のキー: `return`・`space`・`left`・`right`・`a`・`d`・`tab`・`escape`・`w` (台本の名前の表)。`scanR` と `scanK` は台本で押せないので、リーチは `pad west` か `tab`、カンは `pad leftshoulder`。
- `chi-ankan` の台本は壁が先に決まる (U7c がモデルで探す。探す条件は、席 3 の最初の打牌が利用者の手牌の 2 つ以上の組と合うこと、暗槓できる 4 枚が最初の 13 枚にあること)。壁は `.stdin` の注釈に書き、探した条件の確かめもモデルの試験にする。
- valgrind で動かす窓のケースは `pon`・`riichi`・`ron`・`tsumo`・`chi-ankan`・`pixels` の 6 つ (約 855 秒)。窓を開かないケースは約 70 秒。debug は全部で約 54 秒。
- 受け入れ条件との対応: 打牌・鳴き・リーチ・和了の表示は `pon`・`riichi`・`ron`・`tsumo`・`chi-ankan` (と `ronpass`・`ponpass`・`dealer`・`seed`・`exhaust`)、場面は `MahjongGui.Look` の試験、リーク 0 はすべてのケース (長い回しは `longrun`、debug のリーク検査)、画素は `pixels`。
- 各ケースのフレームの番号は `Game.Script` の命令の表と待ちの数え方から数え、`.stdin` の注釈に書く。

**`apps` の組と時間** (`GUI_SHARDS`)

- 麻雀は **`apps-gui-2`** に入れる (`GUI_SHARDS` に `("mahjong", 2)`)。`mahjong/gui` のディレクトリを作るコミット (U7a) で足す (表にないゲームの GUI は試験を失敗にする。U4-s の決まり)。`REQUIRED_GUI` には、プロジェクトができる単位ごとに `gui` (U7a)・`gui/headless` (U7c)・`gui/sdl` (U7w) を足す (19・20・21 個になる。U7w で 21 個になった)。
- 見積もり (実行 52521592183 の速さ): ケースの行の和は valgrind 約 925 秒 (窓のケース約 855 秒・窓を開かないケース約 70 秒)・debug 約 54 秒。(925 + 54) ÷ 同時の約 2.8 = 約 350 秒に、プロジェクトの段 (fmt・lint・test・build、3 つ) の約 30 秒で、約 380 秒。
  - この式は、a42 の `apps-gui-3` で確かめた: 弾幕と横スクロールのケースの行の和 約 1223 秒 ÷ 2.8 + 30 = 約 467 秒に対し、実測は 471.26 秒。
  - 現在の組は `apps-gui-1` が 609.96 秒 (チェス・ローグライク)、`apps-gui-2` が 465.96 秒 (シューティング・ソリティア)、`apps-gui-3` が 471.26 秒 (弾幕・横スクロール)。麻雀を足すと、組 1 が約 990 秒、組 2 が約 846 秒、組 3 が約 851 秒になる。上限 1000 秒の目標に収まるのは組 2 と組 3 で、`apps-gui-2` を選ぶ (差は小さく、どちらでもよい)。
  - 遅い実行機 (a34 の確かめのログは 52449117851 の約 1.36 倍) では、組 2 が約 1150 秒になる。最初の実行で 1000 秒を超えたら、新しい組を足さずに、ソリティア (約 230 秒) を組 3 に移す (組 2 が約 616 秒、組 3 が約 700 秒)。`GUI_SHARDS` の 1 行の変更で済む。
  - 4 つ目の組 (`apps-gui-4`) は足さない。組 2 で目標の 1000 秒に収まる見込みなので要らない。テストの行列は、組の数によらず 1 つのレーンで同時に 3 ジョブまで (`scripts/ci-plan.py` の `parallel`。2 つのレーンで 6) なので、組を足しても同時のジョブは増えない。ただし組を足すには、`tests/apps.rs`・`scripts/ci-plan.py`・10-testing.md を変える単位が 1 つ要る (U4-s・U5-s の形)。
- 麻雀のコア (`mahjong`) と文字の app (`mahjong/cui`) は GUI でないので、`apps` の組に入る (今まで通り。19 ケース)。

**IR の門**: `lib/cirkalang` を変えないので、既存のプログラムの IR は変わらない (新しい app が増えるだけ)。

**Windows (§10 の 1〜3)**

1. 規則と状態: 麻雀は既存のコアで、新しい再生の app を持たない。コアは `startTable`・`discardStep`・`passStep` を足すだけで (結果は変わらない。U7a の最初のコミット)、文字の app は変わらず、`mahjong_cui`・`mahjong_cui-debug` の各ケース (19 ケース × 2 つのランタイム = 38 行、`CUI_GAMES` に `mahjong` はすでにある) は U1b-4 から Windows の一覧にあり、Linux と同じ出力を出す。**新しいものはない。** `.environ`・`.setup/`・`.files/`・`requires:` を持つケースはなく、`# skipped` は 0 (引数が空・空白・引用符を含むケースもない: `--wall` の値は牌の記号だけ)。GUI の命令の変換と `aiStep` は純粋で、Linux の試験が確かめる。
2. `mahjong-sdl` を `tests-win/gui/mahjong_sdl.exe` に作る (U7w が `build-win-tests.sh` の対の並びに `mahjong_sdl:apps/games-core/mahjong/gui/sdl` を、`check-cross-artifacts.py` の `GUI_GAMES` と `GUI_REQUIRED_DLLS` に `mahjong_sdl` を足し (自己の試験の行も)、`tests/cross_build.rs` の一覧の試験も足した)。確かめること (§12.2.1 の U3c の形):
   - 取り込む DLL は `KERNEL32.dll`・`SDL3.dll`・`vulkan-1.dll` の 3 つで、C ランタイムの DLL はない。
   - `vulkan-1.dll` から取り込む関数は、どれも核の関数 (拡張の接尾辞のない名前) か `VULKAN_LOADER_KHR` の 10 個 (`VK_KHR_surface`・`VK_KHR_swapchain`)。それ以外の名前と序数での取り込みは失敗にする。数は決めず、その行に出す (ほかの 3 本は 91)。
   - `SDL3.dll` が隣にあること。
   - §9.3 の 3 つの静的な試験は `apps/**/gui/sdl` と `apps/**/gui/headless` をすべて見るので、規則に足すものはなく、麻雀の app が見つかることだけを足した。
   - 作った形 (U7w): `GUI_GAMES` は 7 本で `mahjong_sdl` が最後。`tests/cross_build.rs` は、見本の実行ファイルの組 (`write_gui_samples`) に `mahjong_sdl.exe` を足し、検査の試験に、ないとき (`mahjong_sdl.exe: missing`) と `vulkan-1.dll` を取り込まないとき (`does not import vulkan-1.dll`) の失敗、`build-win-tests.sh` の対と `GUI_GAMES` の行の確かめ、麻雀の `gui/sdl/cirka.toml` の有無を足した。`vulkan-1.dll` の関数の数は、CI の実行の結果をチケットに書く。
3. 同じ `mahjong-gui` のコードを、Linux の画面なし (lavapipe) と Mac の実機で動かす。Windows の窓・入力は未確認と報告する。

**Mac** (§10 の「Mac の無人の確認」、22 §11 の U7 の後の確認): U7w が `scripts/mac-gui-smoke.sh` に名前を足す (名指ししたときだけ)。`mahjong_sdl` を名指しすると、チェスと同じく `mahjong_reference` も後に動く (`mahjong_reference` だけを名指しすれば、それだけが動く)。名前の一覧にない `mahjong_play`・`mahjong_replay` は使い方の誤り (終了コード 2)。ほかに要るものはない。作った形 (U7w): 名前は `games` の最後に足し、ローグライクと同じ形の分岐 (`dungeon_sdl` の形。刻みの数を読まない) で、`mahjong_sdl` を `run_sample mahjong_sdl 120`、`mahjong_reference` を `run_sample mahjong_reference 120 reference "$work/runs/$name/$name.png"` (引数は PATH だけ) で動かす。窓の app だけが `CIRKA_GAME_FRAMES` と `CIRKA_GAME_PNG` を受け取り、参照は両方とも外す。作る先は `apps/games-core/mahjong/gui/sdl` と `apps/games-core/mahjong/gui/headless` で、実行の場所と結果は作業のディレクトリの中だけ。`tests/cross_build.rs` が名前・実行・PNG の複写・両方が失敗する場合 (PNG なし)・名前の誤りを確かめる。

- `mahjong_sdl`: 窓の app を引数なし (シード 1・親 0) で `CIRKA_GAME_FRAMES=180`・`CIRKA_GAME_PNG` で動かす (上限 120 秒、終了コード 0 と PNG で合格)。
- `mahjong_reference`: 画面なしの app の `reference PATH` (同じ既定) で CPU の参照の PNG を `results/` に写す。親が席 0 で押下がなければ状態は変わらないので、窓の最後の絵は始めの場面で、参照と比べられる (比較は Mac の外で。窓の絵は的の画素の大きさ、参照は 480 × 270)。ポインタが窓の牌の上で動けば印が動くので、人のいない確認でだけ一致を期待する (確かめないことに書く)。
- 再生の確かめ (`shooter_replay` の形) は要らない: 新しい再生の app がなく、コアの CUI は Windows でも動いている。人が遊ぶ名前は足さない。
- 窓の絵は 1920 × 1080 (的の画素。ローグライクと同じ) なので、既定のスタックで PNG を書ける見込みである (BUG-0338 は 1920 × 1440 で起きた)。

**引数は 8 個以下 (§9.1)**: 描くもの 1 つごとに呼ぶ関数は、牌の絵 (x・y・絵の番号・色、4 個)、河の牌 (席・起点・番号・前の牌の幅の和・牌、5 個)、副露の牌 (副露・牌・x・y・倒すか、5 個)、欄とログの行 (`Game.Font.text`、4 個)、ボタン (枠・ラベル・焦点、3 個)。コアの手を進める関数は、`discardStep` (卓・種類・リーチ、3 個)、`afterStep` (前の卓・後の卓・状態、3 個)、`Look` の各部分は状態 1 個。どれも 8 個以下。

**設計で選んだこと** (2026-12-29。読みを選んだ所と、決めきれなかった所は FEAT-0344 のメモの「開いた点」に書いた。レビューで直す)

1. 1 局を 1 つのゲームとする。局が終わったら Return で次のシードの新しい局 (点は 25000 に戻る)。連荘・本場・親の移動は、コアにないので作らない。
2. 計算機の手は 1 手ずつ見せる。待ちは 24 フレームで、`settle` は GUI の道では呼ばない。そのため、コアに 3 つの関数を足す (結果を変えず、`settle` の前で止まるだけ)。
3. 牌の絵は 2 つの大きさ (11 × 15・18 × 26) の合成で作り、数字と種の印で種類を見分ける。伝統の筒子・索子の点や棒の並びは描かない。
4. 河は席ごとに向きを回さない。
5. 音は鳴らさない。
6. 窓は 960 × 540 で、論理は 480 × 270。
7. コアの変更は、麻雀だけの例外として、`startTable`・`discardStep`・`passStep` を公開することに限る (`newTable`・`humanDiscard`・`humanPass` はこれらに `settle` をかけたものになる。結果は変わらない)。局の始めの卓は `startTable` で作る。GUI にコアの本体の写しを持つ案は、写しが規則の変更に追いつかなくなるので採らない。

### 12.2 新しいコア (シューティング 2 本とアクション)

どれも、`apps/games-core/<genre>/` に純粋なコアを置く。中身: 状態、1 刻みの更新、当たりの判定、敵と弾の動き、面のデータ、コアの `test` のブロック。再生の app は `<genre>/cui/` (既存のコアの CUI と同じ置き場。§10 の 1 の一覧に、新しいコードなしで入る)、GUI は `<genre>/gui/`。位置と速さは整数の副画素 (§9.2)。

- **固定画面のシューティング** (`shooter`、FEAT-0340): 固定の画面で、自機・敵の隊列・弾・点数。`Game.Step`・`Game.Synth`・`Game.Random`・キーとパッドの割り当てを、この単位で共通の層に足す。
- **弾幕シューティング** (`bullet-hell`、FEAT-0342): 縦の画面。弾の模様を時刻の純粋な関数にし、多数のスプライト (U1b のベンチの値を目安にする) と当たりの判定の速さを扱う。作りは §12.2.2。窓の app・Windows の一覧・Mac の名前・`bench/bullet-hell` は U5c で足した。
- **横スクロールのアクション** (`platformer`、FEAT-0343): タイルとの当たり、重力と跳躍、画面の追いかけ、自作の面のデータ。作りは §12.2.3。窓の app・Windows の一覧・Mac の名前は U6c で足した (ベンチはない)。

#### 12.2.1 固定画面のシューティング (FEAT-0340、ADR-411)

§12.1.1・§12.1.2 と同じ形で作る。ここに書いていない点は §12.1.1 に従う。新しいコアなので、コアと再生の app もこの節で決める。U3 の単位の分け方は FEAT-0340 のメモに書く。

**プロジェクト** (`apps/games-core/shooter/`)

| パス | パッケージ | 中身 |
|---|---|---|
| `shooter/` | ライブラリ `shooter` | 名前空間は `Shooter`。`Shooter.Units` (副画素・箱・重なり)・`Shooter.Stages` (面のデータ)・`Shooter.World` (状態と初めの状態)・`Shooter.Rules` (1 刻みの規則)・`Shooter.Setup` (設定の行の読み。2 つの app が共有する)・`Shooter.Digest` (要約の行・事象の行・ハッシュ)。コアの `test` のブロックもここ |
| `shooter/cui/` | app `shooter-cui` (`shooter` に依存) | 再生の app。台本を標準入力から読み、刻みを進め、事象・要約・ハッシュを出す。モジュールは `Main`・`Replay.Script`・`Replay.Report`。引数は取らない |
| `shooter/gui/` | ライブラリ `shooter-gui` (`shooter` に依存) | 名前空間は `ShooterGui`。`ShooterGui.Art` (絵と絵の集まり)・`ShooterGui.Look` (場面)・`ShooterGui.Sound` (音の表と曲)・`ShooterGui.Play` (状態・`update`・`view`・割り当て・`Game.Def`・場面と 3 通りの試験)・`ShooterGui.Args` (シードの引数の読み) |
| `shooter/gui/headless/` | app `shooter-headless` (`shooter`・`shooter-gui` に依存) | `Gui.Headless` の `main`。台本を標準入力から読む (`Headless.Script`: 設定の行は `Shooter.Setup`、命令は `Game.Script`)。引数 `pixels` で画素の比較 (`Headless.Pixels`)、`reference` で CPU の参照の絵 (`Headless.Reference`)。検証の層を要求する (`Vulkan.options`) |
| `shooter/gui/sdl/` | app `shooter-sdl` (`shooter`・`shooter-gui` に依存) | `Gui.Sdl` の `main`。引数はシード。検証の層を要求しない (§9.3 の 1)。Linux ではリンクしない (`tests/build.opts` の `link: no`)。パッケージは直接の依存のモジュールだけを取り込める (`cirka` の `Workspace::add_deps`) ので、`Shooter.World` の `defaultStart`・`worldSteps`・`worldScore` のために `shooter` にも依存する (U3c) |

- **コアと再生の app が取り込むもの**: Prelude と `Data.String` のほかは、`Game.Random`・`Game.Hash` (どちらも新しい純粋なモジュールで、`Gui`・`Vulkan`・`Float` を使わない、下) と、再生の app の `Std.IO`・`Std.Process` だけ。`Game.Def`・`Game.Input`・`Game.Test` は `Gui` を取り込むので、コアと再生の app は使わない。コアの音は合図の番号ではなく事象 (`Note`、下) で返し、GUI が合図に変える。
- 題名は付けず、ジャンルの言葉で呼ぶ (窓の題名は `Fixed Shooter`)。自機は灯りを積んだ小舟 (以下「自機」)、敵は 3 種の蛾 (塵の蛾・紙の蛾・燠の蛾)。どれも自作で、既存の作品の姿・配色・隊列・画面の並びをまねない。

**画面** (論理の画素。原点は左上)

- 論理の解像度は **256 × 240**。
- 状態の行: `y = 0`〜15。`Game.Font` の文字で、`SCORE dddddd` (6 桁、0 で埋める) を `(8, 4)`、`STAGE n` を `(112, 4)`、`SHIPS n` を `(200, 4)` に置く (どれも白)。`STAGE 999` (9 字、72 画素) は 112〜183 で `SHIPS` (200〜255) に届かない。
- 遊び場: `x = 0`〜255、`y = 16`〜239。地面の線 (256 × 2) を `(0, 230)` に描く (飾りで、当たりはない)。
- 自機の行: 自機の絵 (16 × 10) の上端は **216** で固定。

**単位: 整数の副画素** (§9.2)

- 1 画素 = **256 副画素** (`Shooter.Units.unit`)。位置と速さはすべて副画素の `Int` で持つ。
- 副画素 `p` の画素は `p >> 8` (`primShrInt p 8`。算術の右シフトなので、負の値も切り捨て: −1 → −1、−256 → −1、−257 → −2)。`p / 256` は 0 に向けて切るので使わない。CirkaLang の `>>` は LLVM の `ashr` (シフトの量は `and 63`)、`/` と `%` は `sdiv`・`srem` で、どの CPU でも同じ値になる (§4.4 の再生の決定性、下)。
- 速さ (副画素 / 刻み):

| もの | 速さ | 画素 / 刻み |
|---|---|---|
| 自機 (左右) | 384 | 1.5 |
| 自機の弾 (上へ) | 1536 | 6 |
| 隊列 (横) | 面のデータ: `base + (28 − 残り) × perKill` (残りは隊列と急降下の敵の数) | 0.25〜2.2 |
| 隊列の折り返しの下降 | 2048 (1 刻みで) | 8 |
| 敵の弾 (下へ) | 面のデータ `shotSpeed` (512〜1024) | 2〜4 |
| 急降下 (下へ) | 面のデータ `diveSpeed` (512〜1024) | 2〜4 |
| 急降下 (横、自機へ寄る) | 256 | 1 |

**状態** (`Shooter.World`。すべて `Int` と、その記録と列)

- `data Ship { MkShip Int Int Int; }`: 左端の x (副画素)・連射の待ち (刻み)・倒れている残り (刻み、0 は動ける)。
- `data Shot { MkShot Int Int; }`: 左上の x・y (副画素)。自機の弾と敵の弾は別の列。
- `data March { MkMarch Int Int Int; }`: 隊列の原点 (枠 0 の左上) の x・y (副画素) と向き (1 か −1)。
- 隊列の枠は `s = 7 r + c` (行 `r` 0〜3、列 `c` 0〜6) の 28 個。枠 `s` の敵の左上は `(fx + 20·256·c, fy + 16·256·r)`。種類は行で決まる: 行 0 は燠の蛾 (50 点)、行 1 は紙の蛾 (30 点)、行 2・3 は塵の蛾 (10 点)。
- `formation : List Int`: 隊列にいる枠 (小さい順)。
- `data Diver { MkDiver Int Int Int; }`: 急降下している敵の枠・左上の x・y (副画素)。列は急降下を始めた順。
- `data Burst { MkBurst Int Int Int; }`: 爆発の絵の左上 (画素) と残りの刻み (8 から)。
- `data Phase { Playing; Cleared; Over; }` と `timer` (`Cleared` は次の面までの残り、`Over` は経った刻み (120 で止まる))。
- `data World`: 段階・`timer`・面・点数・残機・増えた印 (1 回だけ)・乱数 (`Game.Random.Gen`)・自機・自機の弾・敵の弾・隊列・`March`・急降下・爆発・刻みの数・設定 (`calm`・`still`、下)・次の刻みに強いる動き (再生の試験用、下)。
- `data Start { MkStart Int Int Int Int (Maybe (List Int)) Int Bool Bool; }`: シード・面・残機・点数・`keep`・自機の x・`calm`・`still` (`Shooter.Setup` が設定の行から作る。既定は 1・1・3・0・`Nothing`・`120 × 256`・`False`・`False`)。
- `start : Start -> World`: 段階 `Playing`、`timer` 0、自機は x・待ち 0・倒れ 0、弾と急降下と爆発はなし、隊列は面のデータから (`keep` があればその枠だけ)、乱数は `Game.Random.gen シード`、刻みの数 0。

**入力**: `data Pad { MkPad Int Int; }`: 押している動作と、この刻みで押した動作のビットの集合。動作は 3 つで、左 (ビット 1)・右 (2)・発射 (4)。再生の app は台本から、GUI は `Game.Input` の割り当てから作る (下)。焦点を失った取り消しは、離したのと同じに扱う。

**1 刻みの規則** (`Shooter.Rules.step : Pad -> World -> (World, List Note)`。この順に行う。事象 `Note` は起きた順に並べる)

1. **入力**: `Pad` の `held` と `pressed`。
2. **自機**:
   - 倒れているとき (`down > 0`): `down` から 1 を引く。0 になり、残機が 1 以上なら、自機を x = 120 × 256・待ち 0 に戻す (`Respawned`)。動かず撃たない。
   - `Over` の段階: 何もしない。
   - ほかは、左右: `dx` = (右を押していれば 1) − (左を押していれば 1)。x を `clamp(4 × 256, 236 × 256, x + 384 dx)` にする (左右を両方押すと止まる)。
   - 発射: まず待ちが 1 以上なら 1 を引く。次に、段階が `Playing`・発射を押している・待ちが 0・自機の弾が 2 つ未満なら、弾を `(x + 7 × 256, 210 × 256)` に足し、待ちを 12 にする (`Fired`)。押し続けると 12 刻みごとに撃つ (画面の弾が 2 つなら、1 つ消えるまで待つ)。
3. **敵の動き** (`Playing` だけ):
   - 隊列 (`still` でなく、隊列が空でないとき): `v = base + (28 − 隊列の数 − 急降下の数) × perKill`。`fx += 向き × v`。次に、隊列にいる敵の列の最小 `cmin` と最大 `cmax` で、左端 `L = (fx >> 8) + 20 cmin`、右端 `R = (fx >> 8) + 20 cmax + 12` (右端は含まない)。向きが 1 で `R > 248` なら、`fx = (236 − 20 cmax) × 256`・向き −1・`fy += 2048`。向きが −1 で `L < 8` なら、`fx = (8 − 20 cmin) × 256`・向き 1・`fy += 2048`。
   - 急降下 (列の順): `y += diveSpeed`。中心を比べ (`x + 6 × 256` と自機の `x + 8 × 256`)、自機より 256 を超えて左なら `x += 256`、右なら `x −= 256`。`y ≥ 240 × 256` (遊び場の下に出た) なら、その枠を隊列に戻す (`Returned s`。位置は隊列の枠の位置になる)。
4. **乱数** (`Playing` で、自機が倒れていないときだけ):
   - 強いる動き (再生の app の `dive S`・`shoot S`、台本の順): 枠 `S` が隊列にいれば、急降下を始める (`Dived S`) か、弾を撃つ (`EnemyFired S`)。いなければ `NoSlot S`。これは試験の道具で、GUI からは作れない。この規則 4 の条件 (`Playing` で、自機が倒れていない) の刻みでだけ働き、ほかの刻みでは何もせず事象も出さずに消える。`maxDivers`・`maxShots` の上限は見ない (隊列にいる枠なら、上限を超えても急降下を始め、弾を撃つ)。
   - `calm` でなければ、2 回引く: `r1 = below 1000`、続いて `r2 = below 1000` (`Game.Random`)。
     - `r1 < diveChance`、急降下の数が `maxDivers` 未満、隊列が空でない: `k = below (隊列の数)`、隊列の `k` 番目 (小さい順、0 から) の枠が急降下を始める (隊列から除き、隊列の位置から。`Dived s`)。
     - `r2 < fireChance`、敵の弾が `maxShots` 未満、隊列が空でない: `j = below (敵のいる列の数)`、敵のいる列の `j` 番目 (小さい順) の、一番下の敵が撃つ。弾は敵の左上 `+ (5 × 256, 10 × 256)` (`EnemyFired s`)。
     - 発射の条件 (`maxShots` と、隊列が空でないこと) は、この刻みの乱数の急降下 (上) の後に見る。急降下で隊列が空になれば撃たない。
     - 引く回数は、1 刻みに 2 回と、成り立ったものごとに 1 回 (と、`below` の棄却、下)。条件が成り立たなくても 2 回は引く。
   - 強いる動きは、この刻みで使わなくても消す。
5. **弾と爆発の動き** (どの段階でも): 自機の弾は `y −= 1536` で、`y ≤ 10 × 256` (下端が 16 以下) なら消す。敵の弾は `y += shotSpeed` で、`y ≥ 240 × 256` なら消す。爆発は残りから 1 を引き、0 なら消す。この刻みに足した弾も動く。
6. **当たり** (`Playing` だけ、この順):
   1. 自機の弾と敵の弾 (自機の弾の順に、最初に重なる敵の弾): 両方を消す (`ShotsMet`)。
   2. 自機の弾と敵 (自機の弾の順に、隊列の枠の小さい順、次に急降下の列の順で、最初に重なる敵 1 つ): 弾と敵を消し、点を足し (急降下の敵は 2 倍)、爆発を敵の左上 (画素) に 8 で足す (`Hit s 点`)。点が 5000 以上になった最初のときに残機を 1 足す (9 まで。`ExtraShip 残機`。残機がすでに 9 でも、印を付けて `ExtraShip 9` を出す)。
   3. 自機が倒れていなければ、自機の箱と敵の弾 (どれか 1 つでも)、次に急降下の敵 (列の順で最初の 1 つ。その敵は消え、爆発を足す: `Rammed s`): どちらかが当たれば、残機を 1 引き、`down = 90`、敵の弾をすべて消し、急降下の敵をすべて隊列の枠に戻し (`Returned` の事象は出さない。`ShipDown` がこの戻りも表す。`Returned` は規則の 3 で遊び場の下に出たときだけ)、爆発を `(x >> 8, 216)` に足す (`ShipDown 残機`)。残機が 0 なら `Over` (`timer` 0、`GameOver`)。
   4. まだ `Playing` で、隊列が自機の行に着いた: 隊列にいる敵の下端 `(fy >> 8) + 16 r + 10` の最大が 216 以上なら `Over` (`Landed`・`GameOver`)。
   5. まだ `Playing` で、隊列も急降下もなくなった: `Cleared` (`timer` 120)。自機の弾と敵の弾を消す (`StageClear 面`)。
7. **段階** (この刻みの**初めの**段階で決める。規則の 6 で `Cleared` や `Over` になった刻みでは、ここは何もしない。`timer` は次の刻みから動く: `Cleared` の 120 は次の 120 刻みで 0 になり、`Over` の 0 は次の刻みの後に 1 になる):
   - 初めが `Cleared`: `timer` から 1 を引く。0 になったら、面に 1 を足し (999 で止まる)、隊列・`March`・急降下を新しい面のデータで作り直し (`keep` は最初の面だけ)、`Playing` にする (`StageStart 面`)。
   - 初めが `Over`: `timer ≥ 120` で、発射を押した (`pressed`) なら、点数 0・残機 3・面 1・増えた印なし・自機は初めの位置・弾と急降下と爆発なし・隊列は面 1 で作り直して `Playing` (`StageStart 1`)。乱数は続ける (作り直さない)。ほかは `timer = min(120, timer + 1)`。
8. **合図**: 事象の列をそのまま返す。刻みの数に 1 を足す。GUI は事象を合図に変える (`ShooterGui.Sound`、下)。

- 事象 `data Note` と、再生の app の行の書き方 (`Shooter.Digest.noteText`):

| 事象 | 行 | 合図 |
|---|---|---|
| `Fired` | `shot` | 0 |
| `Hit s p` | `hit slot S for P` | 1 |
| `EnemyFired s` | `fire from slot S` | 2 |
| `ShipDown n` | `ship down, ships N` | 3 |
| `Dived s` | `dive slot S` | 4 |
| `StageClear n` | `stage N clear` | 5 |
| `ExtraShip n` | `extra ship, ships N` | 6 |
| `GameOver` | `game over` | 7 |
| `StageStart n` | `stage N start` | 8 |
| `Returned s`・`Rammed s`・`ShotsMet`・`Landed`・`Respawned`・`NoSlot s` | `return slot S`・`rammed by slot S`・`shots met`・`landed`・`ship back`・`no slot S to force` | なし |

**当たり** (`Shooter.Units`)

- 箱は副画素の左上と幅・高さ。`overlap a b` は、`ax < bx + bw` かつ `bx < ax + aw` かつ `ay < by + bh` かつ `by < ay + ah` (どの辺も、左と上を含み右と下を含まない)。辺が接するだけ (`ax + aw = bx`) は当たらない。

| もの | 箱 (画素。左上からの位置と大きさ) |
|---|---|
| 自機 | 絵 (16 × 10) の `(2, 3)` から 12 × 6 |
| 自機の弾・敵の弾 | 2 × 6 (絵と同じ) |
| 敵 (隊列と急降下) | 12 × 10 (絵と同じ) |

- **すり抜けない**: 1 刻みに動く量の差 (2 つのものの相対の速さ) が、動く向きの 2 つの箱の長さの和より **真に小さい** ことを、すべての組と面で保つ (等しいと、`y` と `y − v` がちょうど両側に接して、どちらの刻みでも当たらない)。区間を掃く判定はしない。

| 組 | 最大の相対の速さ (副画素) | 長さの和 (副画素) |
|---|---|---|
| 自機の弾と隊列 (縦) | 1536 + 2048 (折り返しの下降) = 3584 | (6 + 10) × 256 = 4096 |
| 自機の弾と急降下 (縦) | 1536 + 1024 = 2560 | 4096 |
| 自機の弾と隊列 (横) | 553 (隊列の最速、下。弾は横に動かない) | (2 + 12) × 256 = 3584 |
| 自機の弾と敵の弾 (縦) | 1536 + 1024 = 2560 | (6 + 6) × 256 = 3072 |
| 敵の弾と自機 (縦) | 1024 | (6 + 6) × 256 = 3072 |
| 急降下と自機 (縦・横) | 1024・256 + 384 = 640 | (10 + 6) × 256 = 4096・(12 + 12) × 256 = 6144 |

  - `Shooter.Stages` の試験が、面 1〜999 のどの面のデータでも、この表の不等式が成り立つことを確かめる (速さの上限は下の「面」で決める)。
- **単体の試験** (`Shooter.Units` と `Shooter.Rules` の `test`):
  - 接する: 弾 `(x, y)` の右端が敵の左端にちょうど接する (`x + 512 = 敵の x`) と当たらない。1 副画素重ねる (`x + 512 = 敵の x + 1`) と当たる。右・上・下の辺も同じ (4 辺 × 2)。
  - 1 副画素離す: 弾の下端が敵の上端の 1 副画素上 (`y + 1536 = 敵の y − 1`) は当たらない。
  - 速い弾: 弾の速さを長さの和 (4096) にした仮の規則では、`y = 敵の y + 2560` (敵の下端に接する) から `y − 4096 = 敵の y − 1536` (敵の上端に接する) へ動き、どちらでも当たらない (すり抜ける) ことを示し、本物の速さ 1536 ではその間の刻みで当たることを示す。
  - 自機の弾 1 発の当たりの刻み (下の `hit` のケースと同じ値)。
  - 倒れたときに急降下している敵 (規則の 6 の 3): `calm`・`still`・`keep 0 3` で、刻み 0 に `dive 0` と `shoot 3` を強いる (台本の順)。枠 0 は `(62, 40)` から急降下を始め、刻み `k ≥ 1` の後は y が `40 + 2k` 画素。中心 `x + 6` が自機の中心 128 より 1 画素を超えて左の間は右へ 1 画素ずつ動き、`62 + 59 = 121` (中心 127) で止まる (刻み 59 から)。枠 3 の弾は `(127, 50)` から刻み `k` の後 `50 + 2 (k + 1)` で、刻み 81 に 214 になって自機の箱 (y 219〜224) に当たる。そのとき急降下の敵は `(121, 202)` で、箱 `[202, 212)` は自機の箱に届かない (体当たりは刻み 85 の `y = 210` からだが、その前に倒れる)。期待: 刻み 0 の事象は `Dived 0`・`EnemyFired 3`、刻み 81 の事象は `ShipDown 2` だけ (`Returned 0` も `Rammed 0` もない)。刻み 81 の後: 隊列は `[0, 3]`、急降下なし、敵の弾なし、残機 2、倒れの残り 90、爆発は `(120, 216)` の 1 つ (残り 8)、点数 0。刻み 81 の後の場面では、枠 0 は隊列の位置 `(62, 40)` に描かれる。

**点数・面・終わり**

- 点: 燠の蛾 50・紙の蛾 30・塵の蛾 10。急降下の敵は 2 倍。点数は 999999 で止まる。5000 で残機が 1 増える (1 回だけ)。残機は 3 から、9 まで。
- 面のデータ (`Shooter.Stages`、ソースの表。面 `n` の設計の面は `d = (n − 1) mod 4`、周回は `L = (n − 1) div 4`):

| 設計の面 `d` | 隊列の初めの y (画素) | `base` | `perKill` | `diveChance` (/1000) | `maxDivers` | `fireChance` (/1000) | `maxShots` | `shotSpeed` | `diveSpeed` |
|---|---|---|---|---|---|---|---|---|---|
| 0 | 40 | 64 | 8 | 4 | 1 | 10 | 2 | 512 | 512 |
| 1 | 48 | 80 | 9 | 6 | 1 | 14 | 2 | 576 | 576 |
| 2 | 56 | 96 | 10 | 8 | 2 | 18 | 3 | 640 | 640 |
| 3 | 64 | 112 | 11 | 10 | 2 | 22 | 3 | 704 | 704 |

  - 周回 `L` では速くする: `base` は `min(256, base + 16 L)`、`diveChance` は `min(30, + 2 L)`、`fireChance` は `min(40, + 2 L)`、`shotSpeed` と `diveSpeed` は `min(1024, + 64 L)`。ほかは変えない。最後の設計の面 (4) の後は、面 5 が周回 1 の設計の面 0 になる (最後の画面は作らない)。
  - 隊列の初めは、どの面も 28 体、原点は `(62 × 256, y × 256)` (幅 132 を中央に: `(256 − 132) / 2 = 62`)、向きは右。
  - 隊列の最速は `256 + 27 × 11 = 553` (周回で `base` が 256 に達し、残り 1 体)。
- 終わり: 残機が 0 になる (`ShipDown` の後の `GameOver`) か、隊列が自機の行に着く (`Landed`)。`Over` は 120 刻みの後、発射を押すと面 1 から始め直す。

**あふれ** (`Int` は 64 ビットで、`+`・`−`・`×` はラップする (spec-v0.0.1.md の `Int` の行。コード生成の `add`・`mul` に `nsw` はない)。ラップには頼らず、どの値も `2^62` より十分小さく保つ)

- 点数 ≤ 999999、面 ≤ 999、残機 ≤ 9、`timer` ≤ 120、乱数の状態 < 2^32 (`1664525 × 状態 + 1013904223 < 2^53`)。
- 位置: x は遊び場の近く (自機は 1024〜60416、急降下は自機へ寄るので遊び場の中、隊列は折り返しで 8〜248 画素)、y は `fy` が 216 画素 (着いて `Over`) まで、弾と急降下は 240 画素で消える。どれも `2^17` 未満。
- 刻みの数: 1 刻みに 1 足す。2^62 に届くのは 60 刻み毎秒で約 24 億年後。
- ハッシュ (FNV-1a): `h < 2^32` で、積 `(2^32 − 1) × 16777619` は `2^56` を少し超えるが `2^57` 未満なので、`Int` はあふれない (§4.5 の `hashText` と同じ式)。

**共通の層に足すもの** (U3-0a・U3-0b。§4.5 と同じく 1 行に 1 つ。型の `[implicit …]` は省く)

**`Game.Hash`** (新規、純粋。`Data.String` のほかは取り込まない)

- `fnvStart : Int` は 2166136261。`fnvByte : Int -> Int -> Int` は `((h xor b) × 16777619) mod 2^32` (§4.5 の `hashText` と同じ式)。
- `fnvInt : Int -> Int -> Int`: `n` の 64 ビットの 2 の補数を、下のバイトから 8 バイト (`k` 番目は `primAndInt (primShrInt n (8 k)) 255`) かける。負の値も同じ式でよい (算術の右シフトと `and`)。
- `fnvInts : List Int -> Int`: `fnvStart` から列の順に `fnvInt`。
- `hashText : String -> Int`: `Game.Test.hashText` と同じ値 (`Game.Test` は変えない。写しは 5 行)。

**`Game.Random`** (新規、純粋。§7.4)

- `data Gen deriving (Eq, Show) { private MkGen Int; }`: 状態は 32 ビット (`0 ≤ s < 2^32`)。
- `gen : Int -> Gen`: `((seed % 4294967296) + 4294967296) % 4294967296` (`%` は被除数の符号を持つので、負のシードも 0〜2^32 − 1 にする: −1 は 4294967295)。
- `genState : Gen -> Int`
- `next : Gen -> (Int, Gen)`: 線形合同法 `s' = (1664525 s + 1013904223) mod 2^32`。出力は上の 16 ビット `s' >> 16` (0〜65535)。下のビットは周期が短いので出さない。積は `2^32 × 2^21 = 2^53` 未満で、ラップしない。
- `below : Int -> Gen -> (Int, Gen)`: `0 ≤ r < n` を偏りなく。`n ≤ 1` は引かずに 0。`n > 65536` は 65536 とする。`limit = 65536 − (65536 % n)` とし、`next` の出力 `x` が `limit` 以上なら捨てて引き直し、`x % n` を返す (棄却法。`n = 1000` なら `limit = 65000` で、捨てる確率は 0.8 %)。
- 最初の値 (シード 1、scratchpad の Python のモデルで求め、最初の 1 つは手でも確かめた: `1664525 + 1013904223 = 1015568748`、`1015568748 div 65536 = 15496`):
  - 状態: 1015568748、1586005467、2165703038、3027450565、217083232、1587069247。
  - `next` の出力: 15496、24200、33046、46195、3312、24216。
  - `below 1000` を 6 回: 496、200、46、195、312、216 (どれも 65000 未満で、棄却はない)。
- 試験 (`tests/cirkalang/run/v010/game_step.cirka`): 上の値、`gen (0 − 1)` の状態 4294967295、`below 1`・`below 0` が引かないこと、`below 3` を 3 万回引いた各値の数が 9000〜11000 にあること、棄却が起きる状態 (出力 65000 以上を作る状態を 1 つ探して書く) で引き直すこと。

**`Game.Step`** (新規、純粋。§5)

- `data Config { private MkConfig Int Int Int; }`: `rate`・`maxSteps`・`maxElapsedUs`。
- `config : Int -> Int -> Int -> Result String Config`: 誤りは、この順に最初のもの:
  - `the rate must be 1 or more, not N`
  - `the most steps of a frame must be 1 or more, not N`
  - `the longest elapsed time must be 1 or more microseconds, not N`
  - `R steps a second for E microseconds does not fit in Int` (`E > (9223372036854775807 − 1000000) div R` のとき。§5.1 の `maxElapsedUs × rate + 1 000 000` が収まることを、掛けずに確かめる)
- `defaultConfig : Config`: 60・5・10 000 000。`configRate`・`configMaxSteps`・`configMaxElapsed`: その欄。
- `halfStep : Int` は 500000: 刻みの位相の初め (`Game.Run` の `Fixed` の最初の持ち越し、下)。
- `data Advance deriving (Eq, Show) { MkAdvance Int Int Int Int; }`: 刻み・持ち越し・捨てた刻み・切った時間 (§5.1 の 3)。`advanceSteps`・`advanceCarry`・`advanceDropped`・`advanceClipped`。
- `advance : Config -> Int -> Int -> Advance`: 持ち越しと経過 (マイクロ秒) から §5.1 のとおり。持ち越しが 0〜999999 の外なら、その範囲に切ってから使う。
- `idle : Int -> Advance`: 刻み 0・持ち越しそのまま・0・0 (フレームのない回の値)。
- `data Tally deriving (Eq, Show) { MkTally Int Int; }`: 捨てた刻みの合計と切った時間の合計。`tally : Tally` (0, 0)。`tallied : Advance -> Tally -> Tally`。
- **試験** (`game_step.cirka`、§5.4。数はどれも規則から手で書く):
  - 性質 1: `Game.Random.gen 20261228` から 300 回、`carry0 = below 1000 × 1000 + below 1000` (0〜999999)、部分の数 `k = below 8 + 1`、各部分 `e_i = below 65536` (0〜65535 マイクロ秒。`rate` 60 で `(999999 + 65535 × 60) div 10^6 = 4 ≤ maxSteps 5` なので捨てず、`maxElapsedUs` も超えない)。部分ごとに `advance` を続けた刻みの合計と最後の持ち越しが、`(carry0 + 60 Σe) div 10^6` と `mod 10^6` に等しく、`Σe` を `config 60 (5 k) 10000000` に 1 回で渡した結果とも等しい (合計は `(999999 + 3932100 k) div 10^6 ≤ 5 k` なので捨てない)。
  - 性質 2: `advance defaultConfig 0 100000` は刻み 5・持ち越し 0・捨てた 1・切った 0 (`100000 × 60 = 6 000 000`)。
  - 性質 3: `advance defaultConfig 0 20000000` は刻み 5・持ち越し 0・捨てた 595・切った 10 000 000。`advance defaultConfig 123 9000000000000000000` は刻み 5・持ち越し 123・捨てた 595・切った `9 × 10^18 − 10^7` (切ってから掛けるので、あふれない)。
  - 経過が 0 以下: `advance defaultConfig 999999 0` と `… (0 − 5)` は刻み 0・持ち越し 999999・0・0。
  - `halfStep` の性質: `Gui.Headless` の時計 (フレーム `n` は `n × 10^6 div fps`) で `fps = rate = 60` なら、フレーム `n` までの刻みの合計はちょうど `n` (`60 × floor(n × 10^6 / 60)` は `n × 10^6 − 59` 以上 `n × 10^6` 以下で、`500000` を足して `div 10^6` は `n`)。試験は `n` = 1〜1000 で確かめる。持ち越しが `rate − 1` 以上 `10^6 − 1` 以下ならどれも同じで、半分を選んだ。
  - `config` の 4 つの誤りの文と、`config 1 1 9223372036853775807` が通り `config 2 1 4611686018426887904` が通らないこと (境目)。

**`Game.Input` にキーとパッドを足す** (U3-0a。§7.3。`Input` と `Devices` の非公開の欄を足す。マウスの欄と規則は変えない)

- `data Source deriving (Eq, Show) { Key Int; Button Int; AxisLow Int; AxisHigh Int; }`: キー (SDL3 のスキャンコード: 物理の位置なので、配列が変わっても同じ場所)、パッドのボタン、軸の負と正の向き。
- `data Change deriving (Eq, Show) { Down Source; Up Source; Dropped Source; }`: 押した・離した・焦点を失って取り消した。
- `Input` に、フレームの初めに押していた元・変化の列 (届いた順)・終わりに押している元 (押した順) を足す。`Devices` に、押している元 (パッドの番号つき。キーボードは −1) と、軸ごとの状態を足す。
- `sourcesAtStart`・`sourceChanges`・`sourcesHeld : Input -> …`: その欄。
- `frameInput` が、マウスの事象に加えて次の事象を読む (どれも、ほかの事象と同じ 1 回の走査の中で、届いた順):
  - `KeyDown _ sc _ False`: `Key sc` を押す。`KeyDown … True` (繰り返し) は、押していても押していなくても変化にしない。`KeyUp _ sc _`: `Key sc` を離す。
  - `PadDown p b`・`PadUp p b`: パッド `p` の `Button b`。`PadRemoved p`: パッド `p` が押している元をすべて離し (`Up`)、その軸の状態を消す。`PadAdded p` は何もしない。
  - `PadAxis p a v`: `m = axisLevel v`。パッド `p` の軸 `a` の状態 (`Neutral`・`Low`・`High`・`Latched`) を変える。`Neutral` から: `m ≤ −500` で `Low` (`AxisLow a` を押す)、`m ≥ 500` で `High`。`Low` から: `m > −250` で `AxisLow a` を離し、続けて `m ≥ 500` なら `High`、ほかは `Neutral`。`High` も同じ (向きを逆に)。`Latched` から: `|m| < 250` で `Neutral`、ほかは変えない。
  - `FocusLost`: 押している元をすべて、押した順に `Dropped` にして離す。`Low`・`High` の軸は `Latched` にする (戻すには一度不感帯に入れる)。マウスの左ボタンの `Cancel` も今までどおり。`FocusGained` は何もしない。
  - 元は、どれかのパッド (またはキーボード) が押していれば押している。`Down` は押していない元が押されたとき、`Up`・`Dropped` は押している元が離れたときだけ変化になる。押していない元の `KeyUp`・`PadUp` は変化にしない (焦点を失った後の離す事象もこれ。§7.3)。
- `axisLevel : Float -> Int`: `floor(v × 1000 + 0.5)` を −1000〜1000 に切る。NaN は 0。`axisDeadZone : Int` は 250、`axisThreshold : Int` は 500 (どのゲームも同じ)。`Float` を整数に直すのはここだけで、ゲームの論理には整数だけが届く。台本の値 `v/1000` (`Game.Script` の `axis`、下) は、この式でちょうど `v` に戻る (`|v| ≤ 1000` で、`v/1000 × 1000` の誤差は 10^−12 より小さい)。
- `data Binding { Bind Int Source; }`: 動作の番号 (0〜62) と元。1 つの動作に元をいくつ結んでもよい。
- `heldMask : List Binding -> Input -> Int`: 終わりに押している動作のビット (動作 `a` はビット `2^a`)。`startMask` は初めの。
- `pressedMask`・`releasedMask`・`cancelledMask : List Binding -> Input -> Int`: 初めの元の集合から変化を順にたどり、動作が押していない → 押している、になったことがあればそのビット (`pressedMask`)。押している → 押していない、が `Up` によるなら `releasedMask`、`Dropped` によるなら `cancelledMask`。
- `settled : Input -> Input`: 変化 (マウスの `edges` も元の変化も) をなくし、初めを終わりと同じにしたもの (§5.3 の「押し続けているキーは、すべての刻みに効く」)。
- `joined : Input -> Input -> Input`: `a` の後に `b` が届いたものとして、変化を `a` の後に `b` を続け、初めは `a` の、終わりとポインタは `b` のものにする (ポインタも、`b` が `Nothing` でも `b` の。`Devices` が最後の位置を覚えているので、`b` が `Nothing` なのは、ポインタをまだ見ていないか絵の外に出たときだけで、両方のフレームの事象を 1 フレームで読んでも `Nothing` になる)。`Game.Run` が、刻みを実行しなかったフレームの入力を次のフレームに持ち越すのに使う (§5.3)。
- `holding : List Binding -> Int -> Int -> Input`: 前の刻みの動作 `prev` と今の `now` から、1 刻みの入力を作る (試験と 3 通りの試験用)。初めは `prev` の各動作の最初の元、変化は `prev` にあって `now` にない動作の `Up` (動作の番号の順)、次に `now` にあって `prev` にない動作の `Down`、終わりは `now` の各動作の最初の元。マウスは変化なし・押していない・ポインタなし。
- 試験 (`tests/cirkalang/run/v010/game_keys.cirka`。期待は規則から手で書く): キーの押す・繰り返し・離す、2 つのパッドが同じボタンを押して片方だけ離す (変化なし)、`PadRemoved`、軸の不感帯と閾値 (−400 は変化なし、−600 で `Down (AxisLow 0)`、−300 は押したまま、−200 で `Up`、600 で `Down (AxisHigh 0)`)、軸を −600 から 600 に 1 回で動かす (`Up (AxisLow 0)`、`Down (AxisHigh 0)` の順)、`FocusLost` (キー 2 つと軸を `Dropped`、その後の `KeyUp` は変化なし、`KeyDown … True` は変化なし、`KeyDown … False` で `Down`、`Latched` の軸は 0 を通るまで押せない)、`heldMask`・`pressedMask`・`cancelledMask`、`joined` と `settled`、`holding`。マウスの規則の既存の試験 (`game_run.cirka` などの期待の出力) は変えない。
- ソリティアとチェスの挙動は変わらない: どちらもキーとパッドの関数を使わず、マウスの欄の計算は同じ関数で同じ順に行う。新しい事象 (キー・パッド) を読んでも、マウスの欄は変わらない (今は読み飛ばしている事象)。`Input`・`Devices` の欄が増えるので、両方の IR は変わってよい (レビューで決めた)。代わりに下の「IR の門」の 3 つの条件を守る。

**`Game.Script` にキーとパッドの命令を足す** (U3-0a。U2-0 の `Game.Script` の命令の表の後に足す。どのゲームでも使える。どれも 1 フレームに事象 1 つ、§12.1.1 の規則に従う)

| 命令 | フレーム | 事象 |
|---|---|---|
| `key NAME` | 1 | `KeyDown k sc 0 False` |
| `keyup NAME` | 1 | `KeyUp k sc 0` |
| `keyrepeat NAME` | 1 | `KeyDown k sc 0 True` |
| `tap NAME` | 2 | `key NAME`、`keyup NAME` |
| `pad BUTTON` | 1 | `PadDown 0 b` |
| `padup BUTTON` | 1 | `PadUp 0 b` |
| `axis AXIS V` | 1 | `PadAxis 0 a (toFloat V / 1000.0)` (`V` は −1000〜1000 の整数) |
| `padadd`・`padremove` | 1 | `PadAdded 0`・`PadRemoved 0` |
| `unfocus`・`focus` | 1 | `FocusLost`・`FocusGained` |

- `NAME` は `left right up down space return escape backspace tab a d s w` で、`k` と `sc` は `Gui` の `keyLeft`・`scanLeft` など (同じ名前の 2 つ)。`BUTTON` は `south east west north back guide start leftstick rightstick leftshoulder rightshoulder dpadup dpaddown dpadleft dpadright` (`Gui.padSouth` など)、`AXIS` は `leftx lefty rightx righty lefttrigger righttrigger`。パッドの番号はいつも 0。
- 誤り (`script line N: …`): `unknown key X`、`unknown button X`、`unknown axis X`、`usage: key NAME` (語の数の誤り。`keyup`・`keyrepeat`・`tap`・`pad`・`padup` も同じ形で自分の名前)、`usage: axis AXIS VALUE (VALUE is -1000 to 1000)`、`usage: padadd` など引数を取らない命令に語があるとき。
- `repeat` の中にも書ける。今の命令 (マウスと `wait`・`repeat`・`close`) は変えないので、ソリティアとチェスの台本の読みは同じ。
- 試験は U2-0 の `Game.Script` の試験に足す (各命令の事象とフレーム、誤りの文)。

**`Game.Synth`** (新規、純粋。U3-0b。§7.1 の音。整数で合成し、`Float` にするのは `pushAudio` に渡す直前の 1 回だけ)

- 標本の速さは **48000 Hz**、モノラル (`Gui.audioSpec 48000 1`、待ち行列の容量は 4800 フレーム = 100 ミリ秒)。標本は `−32767`〜`32767` の `Int`。
- `toFloats : List Int -> List Float`: `toFloat s / 32768.0`。分母が 2 の冪で、`|s| < 2^24` なので、f64 でも f32 (`pushAudio` が丸める) でも割り算は丸めを含まず、どの CPU でも同じ値になる。逆は `floor(x × 32768.0 + 0.5)` でちょうど戻る (画面なしの試験が使う)。
- 音の高さ: MIDI の番号 `n` (24〜108) から千分の 1 Hz: C4〜B4 (60〜71) の表 `261626 277183 293665 311127 329628 349228 369994 391995 415305 440000 466164 493883` (平均律の値を整数に丸めたもの) を `o = (n − 60)` の 12 での切り捨ての商、`i = (n − 60) − 12 o` で引き、`o ≥ 0` なら `表[i] << o`、負なら `表[i] >> (−o)`。位相の増分は `mHz × 2^32 div 48000000` (積は `2^22 × 2^32 = 2^54` 未満)。例: 84 は 1046504 mHz で増分 93639592、72 は 46819796、69 は 39370533。
- 波 (位相 `p` は 32 ビット、`w` は −32767〜32767):
  - `Square d` (`d` は 1〜7、8 分の `d` の幅): `(p >> 29) < d` なら 32767、ほかは −32767。
  - `Triangle`: `q = p >> 16`。`q < 32768` なら `2q − 32767`、ほかは `32767 − 2 (q − 32768)`。
  - `Noise`: 15 ビットの LFSR `z` (初め 1)。`z` の最下位ビットが 1 なら 32767、ほかは −32767。位相が 2^32 を越えて回るたびに、`b = (z xor (z >> 1)) and 1`、`z = (z >> 1) or (b << 14)`。
- `data Wave deriving (Eq, Show) { Square Int; Triangle; Noise; }`
- `data Effect { MkEffect Int Wave Int Int Int Int Int; }`: 声 (0〜2)・波・始めの音の高さ・終わりの音の高さ・立ち上がり `A` (標本、1 以上)・減衰 `D` (標本、1 以上)・音量 `g` (0〜256)。
  - 標本 `t` (0 から) の包絡線は、`t < A` で `256 t div A`、`t < A + D` で `256 − quot(256 (t − A), D)`、それより後は音が終わる (声が空く)。
  - 増分は、始め `i0` と終わり `i1` の間を直線で: `i0 + quot((i1 − i0) t, A + D)` (`quot` は 0 に向けて切る CirkaLang の `/`。差が負でも同じ。積は `2^31 × 2^20` 未満)。
  - 標本 `t` の値は `(w × env × g) >> 16` (算術の右シフト。積は `32767 × 256 × 256 < 2^31`)。値を出した後に位相に増分を足す (`t = 0` の位相は 0)。
- `data Note { MkNote Int Int; }`: 音の高さ (0 は休み) と長さ (刻み 1 つ = 3000 標本、1 秒に 16)。曲の音は声 3 で、`Square 2`・音量 96・立ち上がり 96・減衰 `長さ × 3000 − 96` の `Effect` と同じ式で鳴らす (高さは変えない)。
- 範囲の外の値は切って使う (積の上限を守るため): 音の高さは 24〜108、立ち上がり `A` と減衰 `D` はそれぞれ 1〜524288 (`A + D ≤ 2^20` なので `t < 2^20`。増分の差は `2^30` 未満)、音量は 0〜256、曲の音の長さは 1〜174 (減衰が 524288 以下)、効果の声は 0〜2 (負は 0、2 より大きいものは 2)。`cue` の負の遅れは 0、`render` の負の数は 0 標本。
- `data Sound { Plays Effect; Tune (List Note); Quiet; }`
- `data Bank` (非公開)・`bank : List Sound -> Bank`: 合図の番号 `c` の音は列の `c` 番目。範囲の外は `Quiet`。
- `data Synth` (非公開): 声 4 つ (効果 0〜2、曲 3。それぞれ鳴っている音・`t`・位相・LFSR)・待っている合図 (残りの遅れ・番号) の列 (足した順)。
- `synth : Bank -> Synth`: 何も鳴らない。
- `cue : Int -> Int -> Synth -> Synth`: 遅れ (標本) と番号。
- `render : Int -> Synth -> (List Int, Synth)`: `n` 標本。各標本 `j` で、まず遅れが `j` の合図を足した順に始め (`Plays` はその声の音を替え、`t` と位相を 0、`Noise` の LFSR を 1 にする。`Tune` は声 3 を替える。`Quiet` は何もしない)、次に 4 つの声の値の和を `−32767`〜`32767` に切って出す。`n` で始まらなかった合図は、遅れから `n` を引いて残す。
- `hashSamples : List Int -> Int`: 標本ごとに 16 ビットの 2 の補数 (`s and 65535`) の下のバイト、上のバイトの順に FNV-1a (`Game.Hash`)。
- 例 (scratchpad の Python のモデル。最初の値は手でも確かめた): `Plays (MkEffect 0 (Square 4) 84 72 48 2400 64)` を遅れ 0 で始めると、標本は 0、159、319、511、671、831 (`t = 1` は `32767 × 5 × 64 >> 16 = 159`)、`t = 48`〜 は 8191 (`32767 × 256 × 64 >> 16`)、最後の `t = 2447` は 31。この 2448 標本の `hashSamples` は 1254731641。U3-0b の試験 (`tests/cirkalang/run/v010/game_synth.cirka`) は、これと、合図の列 (遅れの違う 3 つ、同じ声の上書き、曲、範囲の外の番号) から作った標本のハッシュを、この規則の Python のモデル (git の外) で求めた値と比べる。実行から写さない。

**`Game.Run` の `Fixed`** (U3-0b。§4.3・§4.4・§5.3。モジュールの末尾に足す)

- `pacing` は `Def` の欄ではなく、**入口の関数で選ぶ**。`run`・`runWith`・`frame` (`PerFrame`) は変えず、`Fixed` は新しい関数 `runFixed`・`runFixedWith`・`fixedFrame` にする (レビューで決めた)。`Pacing` は `PerFrame` だけのまま変えない。`runFixed` は `defPacing` を見ない (`Def` は `game` で作ったもので、その `pacing` は `PerFrame` のまま)。`Game.Def` の `Pacing` に `Fixed` を足すと、`Def` の表現と `game` が変わり、`Game.Def` を取り込むすべてのプログラムの IR が変わる。§4.2・§4.5 の「`Def` が `pacing` を持ち、U3 が `Fixed` を足す」は、U3-0b がこの形に書き直す。
- `data Pace { private MkPace Step.Config Int (Maybe In.Input) (Maybe Int); }`: 設定・持ち越し・刻みを実行しなかったフレームから持ち越した入力・前のフレームの時刻 (マイクロ秒)。
- `pace : Step.Config -> Pace`: 持ち越し `Step.halfStep`、持ち越しの入力なし、時刻なし。
- `data Fixed st { MkFixed (Framed st) Pace In.Devices Step.Advance; }`: 1 フレームの結果。`fixedFramed`・`fixedPace`・`fixedDevices`・`fixedAdvance`。
- `fixedFrame : D.Def st -> Sc.Viewport -> Pace -> In.Devices -> List G.Event -> Int -> st -> Fixed st` (最後の `Int` はその回の時刻 `tickTime`):
  1. `(i, dev') = frameInput v dev es`。持ち越しの入力 `p` があれば `i' = joined p i`、なければ `i' = i`。
  2. 経過 `e` は、前のフレームの時刻があれば `時刻 − 前の時刻`、なければ 0。`a = advance cfg 持ち越し e`、`n = advanceSteps a`。
  3. `n = 0`: `update` を呼ばない。状態はそのまま、場面は `view x`、合図なし。持ち越しの入力を `i'` にする (§5.3: 印を次に実行される刻みに渡す)。
  4. `n ≥ 1`: 入力の列 `i' :: (settled i' を n − 1 個)` で `fixedSteps` を呼び、場面は最後の状態の `view`。持ち越しの入力をなくす。
  5. `Framed` の入力は `i'`、合図は刻みの番号 (フレームの中で 0 から) つき。次の `Pace` は持ち越し `advanceCarry a` と、この回の時刻。
- `fixedSteps : D.Def st -> List In.Input -> st -> (st, List (Int, D.Cue))`: 入力の列の順に `update` を呼び、`k` 番目の刻みの合図に `k` を付けて順に並べる。`fixedFrame` と `Game.Test.runPaced` (下) が同じ関数を使う。
- 最初のフレームの経過は 0 なので、`halfStep` から刻みは 0 で、フレーム 0 は初めの状態を見せる (`PerFrame` のフレーム 0 と同じ)。`Gui.Headless` (60 fps) と `rate` 60 では、フレーム `F ≥ 1` がちょうど 1 刻み (全体で `F − 1` 番目の刻み) を実行する (`Game.Step` の試験の性質)。
- `data Paced st { MkPaced Int (Maybe (Framed st)) Step.Advance; }`: 観測者が見る 1 回。回の番号・フレームの計算・その回の `Advance` (フレームのない回は `Step.idle`)。
- `runFixed : Setup -> Sc.Atlas -> D.Def st -> Step.Config -> Synth.Bank -> Int -> IO (Result G.GuiError st)`
- `runFixedWith : Setup -> Sc.Atlas -> D.Def st -> Step.Config -> Synth.Bank -> Int -> r -> (r -> Paced st -> r) -> IO (Result G.GuiError (st, r))` (引数 8 個)。
  - 窓の開き方・絵の集まり・スプライトの束 2 つ・`withFrameLimit`・`withLastFrame`・窓を閉じる要求は `runWith` と同じ (同じ非公開の関数を使う)。
  - 音: `Setup` の後端で `G.openAudio b (G.audioSpec 48000 1)` を開き、`G.withWindowAudio` で窓に貸す。開けなければ (`AudioFailed`、音の装置のない後端) 音なしで `withWindow` を使い、ゲームは同じに動く。
  - フレームのある回: `fixedFrame` の後、そのフレームの合図 `(k, PlaySound c)` を順に `Synth.cue (k × perStep) c` に渡す (`perStep = 48000 div rate`、60 なら 800)。続いて `q = queuedSound`、`need = max(0, 2400 − q)` (目標は `rate` によらず 2400 標本 (約 50 ミリ秒)。待ち行列はフレームごとに減り、刻みごとには減らない。`rate` 30 で `3 × perStep` にすると 4800 で、容量のすべてになる)、`render need` を `toFloats` にして `pushSound`。`need` は容量 4800 より小さいので、押し込みはすべて入る (入らなかった分は捨て、試験の対象にしない)。待ち行列が空 (アンダーラン) なら 2400 を作る。多ければ作らない (`Synth` の時間は進まず、合図は待つ)。
  - フレームのない回: 事象を持ち越す (`PerFrame` と同じ)。音も作らない (待ち行列が尽きれば、装置が無音を鳴らしてアンダーランに数える)。
  - 統計: `Paced` の `Advance` を観測者が `Step.tallied` で足し、`Game.Stats.withTally` (下) で要約に入れる。
- 画面なしの音の流れ (`Gui.Headless` の `Sink`、60 fps): フレーム 0 で 2400、後はフレームごとに 800 を作り、装置はフレーム 1 から毎フレーム 800 を鳴らす。全体で `g` 番目の刻み (フレーム `g + 1`) の合図は、標本 `2400 + 800 g` から始まる。`F` フレームの実行で `Sink` に入るのは最初の `800 (F − 1)` 標本 (装置はフレーム 0 では鳴らさない。5 フレームなら 3200。§12.2.1 の画面なしのケースは、これを手で数える)。
- 試験 (`tests/cirkalang/run/v010/game_fixed.cirka`、GPU なし。`fixedFrame` を直接呼ぶ。期待は規則から手で書く):
  - §4.3: 時刻 0 のフレーム (刻み 0) の次に、1 フレームに 3 刻み (時刻 50000、経過 50000、`rate` 60: `(500000 + 3 000 000) div 10^6 = 3`) 進み、2 番目と 3 番目の刻みが合図を出す `update` で、合図は `[(1, c1), (2, c2)]` の順に 1 回ずつ。次のフレーム (経過 0) は刻み 0 で合図なし。
  - §5.3: 刻み 0 のフレームで押したキーは、次の刻みのあるフレームの最初の刻みにだけ `pressed` で届き、2 番目の刻みには `held` だけが届く。押したまま 2 フレーム続けても `pressed` は 1 回。
  - 最初のフレームの経過は 0。大きな経過 (最小化の後) で `Advance` が捨てた刻みと切った時間を返す。
  - `tests/cirkalang/run/v010/game_fixed_run.cirka` (`requires: vulkan`): `Gui.Headless` の `Sink` で 7 フレーム回し、最初と 3 番目の刻みが同じ合図 (声 0) を出す。各回の刻みが 0・1・1・1・1・1・1、`Sink` の標本が `800 × 6 = 4800`、合図の音の始まりが標本 2400 と 4000 (`2400 + 800 g`、`g` = 0・2) であること、`Sink` のハッシュ (Python のモデルで求める)。後のフレームが待ち行列の量を見ずに作りすぎる誤りも、2 つ目の合図の位置で見える。同じゲームを音の装置のない画面なしの後端でも回し (`openAudio` が失敗し、音なしの道を通る)、各回の行と最後の状態が音ありと同じであること。

**`Game.Stats`** (末尾に足す): `withTally : Step.Tally -> Summary -> Summary`: 捨てた刻みと切った時間の欄 (§4.5 で 0 にしていた 2 つ) を替える。`Stats` と `summary` は変えない (`bench/sprites` の IR を変えないため)。

**`Game.Test`** (末尾に足す。3 通りの試験の道具、§5.4)

- `data PacedRun st { MkPacedRun st (List (Int, D.Cue)) Int; }`: 最後の状態・合図 (全体の刻みの番号つき)・フレームの数。
- `runPaced : D.Def st -> Step.Config -> List Int -> List In.Input -> st -> Result String (PacedRun st)`: フレームごとの経過の列と、刻みごとの入力の列。フレームごとに `advance` で刻みの数 `n` を決め、入力の列から次の `n` 個を取って `Game.Run.fixedSteps` に渡す。合図の番号は、それまでの刻みの数を足して全体の番号にする。持ち越しの初めは `halfStep`。捨てた刻みか切った時間が出たら `Err "frame F dropped steps"`・`Err "frame F clipped time"` (性質 1 の条件の外)、入力が足りなければ `Err "frame F needs more inputs"`、最後に入力が残れば `Err "inputs left"`。
- `oneByOne : Step.Config -> Int -> List Int`・`randomSplit : Step.Config -> Int -> Int -> List Int`・`allAtOnce : Step.Config -> Int -> List Int`: `L` 刻みの経過の列。
  - (a) `oneByOne`: `e_k = floor((k + 1) × 10^6 / rate) − floor(k × 10^6 / rate)` (`k` = 0〜`L` − 1。各フレームちょうど 1 刻み)。
  - (b) `randomSplit cfg seed L`: `Game.Random.gen seed` から各フレームの刻みの数 `s = below (maxSteps + 1)` (0 も出る) を引き、残りの刻みを超えれば残りにし、合計が `L` になるまで。経過は、そのときの持ち越し `c` から、`s = 0` なら 0、ほかは `ceil((s × 10^6 − c) / rate)` (`c + rate × e` は `s × 10^6` 以上 `s × 10^6 + rate − 1` 以下なので、ちょうど `s` 刻み)。
  - (c) `allAtOnce`: 1 フレームで `ceil((L × 10^6 − halfStep) / rate)`。設定は試験の側で `config rate L (その経過)` にし、両方の上限を外す (§5.4)。
- (a)・(b) は `defaultConfig` で捨ても切りもない。3 つとも、最後の状態と合図の列 (全体の番号つき) が同じになる。

**IR の門** (§8.7)

- `Game.Input` の `Input` と `Devices` の欄が増えるので、`frameInput` を通るプログラムの IR は変わる: IR の門の `game_run`・`game_test`・`game_pixels`・`game_run_limit` (どれも `Game.Run.frame` か `Game.Test.runFrames` から `frameInput` を呼ぶ)、`bench/sprites` (`frameInput` に届くなら)、apps のソリティアとチェスの GUI の 3 つずつ。変わるのは記録の大きさとキー・パッドの事象の分岐で、出力は変わらない。U3-0a は `Game.Input` の変更を 1 つのコミットにし、門の結果 (変わったプログラムと、変わった関数が `frameInput` と `Input`・`Devices` を作る関数だけであること) を FEAT-0340 のメモに書く。
- ソリティアとチェスの IR は変わってよい (レビューで決めた)。代わりに次の 3 つを守る:
  1. ソリティアとチェスの期待の出力 (CUI と画面なしのケース) は 1 バイトも変わらない。
  2. IR の門で変わるのは、`Game.Input` を (直接か間接に) 取り込むプログラムだけ。基準は、U1b-3 と U1b-4 が main に入った後の 965 行のハッシュと、それに U2 が変えたもの。
  3. `bench/sprites` の時間を変更の前と後で比べ (`ci-bench`、基準は変更の前の木)、揺れを超える遅れがない (揺れの目安は §8 の 9 の中央値の違い、約 2 %)。
- ほかの追加 (`Game.Hash`・`Random`・`Step`・`Synth` は新しいモジュール、`Game.Run`・`Stats`・`Test` は末尾に足す、`Game.Def` は変えない) では、それらを使わない既存のプログラムの IR は変わらない (第 2 部 (a) と同じ形)。門がほかの違いを見せたら、その単位で理由を書く。

**再生の app** (`shooter-cui`。Vulkan なし・`Float` なし・時刻なし・OS の乱数なし)

- 台本 (標準入力、1 行に 1 つ。前後の空白は無視し、空の行と `#` で始まる行は読み飛ばす。語は空白で分ける。数の語 (設定の行・`hold`・`repeat`・`dive`・`shoot`) は、符号を含めて 18 字までの 10 進の整数 (読むときにあふれないため)。それより長い語は数ではなく、その語の `usage: …` の誤りになる。`hold` と `repeat` の数は 18 字までならいくつでもよく、10 000 000 刻みを超えれば下の `the script has more than 10000000 steps`):
  - **設定の行** (最初の命令より前だけ。同じ語が 2 度あれば後のもの。`Shooter.Setup` が読み、画面なしの app も同じものを使う): `seed N` (0〜999999999、既定 1)、`stage N` (1〜999、既定 1)、`lives N` (1〜9、既定 3)、`score N` (0〜999999、既定 0。5000 以上なら増えた印を付けて始める)、`keep S…` (隊列に残す枠、0〜27 を 1 つ以上。最初の面だけ。同じ枠を重ねて書いても 1 つと数える)、`shipx N` (自機の左端の副画素、1024〜60416、既定 30720)、`calm` (乱数を引かない: 急降下も敵の弾も強いたものだけ)、`still` (隊列が横に動かない)。再生の app だけの設定 `every N` (0〜10000000、既定 0: `N` 刻みごとに要約の行を出す。0 は出さない)。
  - **命令**:

| 命令 | 刻み | 中身 |
|---|---|---|
| `hold ACTIONS [N]` | N (既定 1) | `ACTIONS` は `L`・`R`・`F` の 1 字以上の並び (順は問わない、同じ字の重なりも可) か `-` (何も押さない)。その動作を押したまま `N` 刻み (0 以上) |
| `repeat N C1; C2; …` | N × (各命令の刻み) | Game.Script の `repeat` と同じ規則 (行は先に `;` で分け、中の `repeat` はその区切りだけを繰り返す。設定の語は入れられない) |
| `show` | 0 | その時点の要約の行を出す |
| `dive S`・`shoot S` | 0 | 次の刻みで、枠 `S` (0〜27) に急降下か弾を強いる (上の 1 刻みの規則の 4。`calm` でも効く) |

  - 刻みの入力: 刻み `i` の `held` はその刻みの動作、`pressed` は `held` のうち刻み `i − 1` (最初の刻みは何も押していない) で押していなかった動作。
  - 刻みの合計は 10 000 000 まで (超えると誤り)。台本を全部読んで誤りがないことを確かめてから、刻みを進める (途中まで動いた出力は出さない)。
- 出力 (標準出力、1 行ずつ):
  - 事象: `step S: <事象の行>` (`S` は 0 から数えた刻み。事象の行は上の表)。1 刻みの事象は起きた順。
  - 要約 (`show` と `every`): `at S: stage T, phase P, score C, ships L, ship X (XS), march MX,MY, enemies E, divers D, shots A/B` (`S` はそれまでの刻みの数、`P` は `playing`・`cleared`・`over`、`X` は自機の画素・`XS` は副画素、`MX,MY` は隊列の原点の画素、`E` は隊列と急降下の敵の数、`D` は急降下の数、`A`・`B` は自機の弾と敵の弾の数)。`every` の行は、その刻みの事象の行の後。
  - 最後に `end: steps S, stage T, score C, ships L, phase P, hash H`。
- **ハッシュ** (`Shooter.Digest.hash`): `Game.Hash.fnvInts` (各値を 8 バイトの 2 の補数、下のバイトから。32 ビットの FNV-1a) に、次の値をこの順に渡す。
  1. 刻みの数、段階 (0 `playing`・1 `cleared`・2 `over`)、`timer`、面、点数、残機、増えた印 (0/1)、乱数の状態 (`genState`)。
  2. 自機の x・待ち・倒れの残り。
  3. 隊列の原点の x・y (副画素)・向き、隊列の数と各枠 (小さい順)。
  4. 急降下の数と、各々の枠・x・y (列の順)。
  5. 自機の弾の数と各々の x・y、敵の弾の数と各々の x・y (列の順)。
  6. 爆発の数と各々の x・y (画素)・残り。
  - 設定 (`calm`・`still`) と強いる動きは入れない (台本で決まり、状態ではないため)。Python のモデルは同じ値の列を作り、`(n mod 2^64)` のバイトにかける。
- **誤り** (台本の誤りは、何も動かさず `script line N: <理由>` を標準出力に 1 行出し、終了コード 2。`N` は空の行と注釈の行も数えた行の番号):
  - `unknown command X`
  - `X must come before the first command` (命令の後の設定の語)
  - `usage: seed N (0 to 999999999)`・`usage: stage N (1 to 999)`・`usage: lives N (1 to 9)`・`usage: score N (0 to 999999)`・`usage: keep SLOT... (SLOT is 0 to 27)`・`usage: shipx N (1024 to 60416)`・`usage: every N (0 to 10000000)`・`usage: calm`・`usage: still`
  - `usage: hold ACTIONS [N] (ACTIONS of L, R and F, or -)`・`usage: repeat N C1; C2; ...` (`repeat` の中の空の命令と設定の語もこの文。`Game.Script` の `repeat: …` の文とは違ってよい)・`usage: show`・`usage: dive SLOT (SLOT is 0 to 27)`・`usage: shoot SLOT (SLOT is 0 to 27)`
  - `the script has more than 10000000 steps`
  - 引数があれば `usage: shooter-cui < SCRIPT` と終了コード 2。引数は Prelude の `argCount` で数える (`Std.Env` は環境変数を読む道も持つので、再生の app は取り込まない。静的な確かめも `Std.Env` を禁じたまま)。
- **Windows と arm64 でも同じ出力になる理由**:
  - コアと再生の app は整数だけで計算する。`Float` を使わない (取り込みは上のとおりで、`Game.Random`・`Game.Hash` も整数だけ)。`+`・`−`・`×` は 64 ビットのラップ (実際にはあふれない、上)、`/`・`%` は `sdiv`・`srem`、`>>` は `ashr` で、LLVM の意味は CPU に依らない。0 での割り算はない (`below` の `n ≥ 2`)。
  - 乱数は `Game.Random` だけで、シードは台本から。時刻も OS の乱数も環境変数も読まない。標準入力のほかに入力はない。
  - 出力の行は `showInt` と固定の文字だけ。
  - **静的な確かめ** (U3a、`tests/cross_build.rs` の `the_shooter_replay_uses_integers_only`): `apps/games-core/shooter/src/**`・`shooter/cui/src/**` と `lib/cirkalang/game/Game/{Random,Hash}.cirka` が、注釈の外に `Float`・`toFloat`・`floor`・`Std.Random`・`Std.Time`・`Std.Env`・`Cap Clock`・`Gui`・`Vulkan` を持たず、`import` が許した表 (`Data.String`・`Game.Random`・`Game.Hash`・`Shooter.*`・`Replay.*`、再生の app の `Std.IO`・`Std.Process`) の中だけであることを確かめる。U3c は `tests/targets.rs` に、再生の app を aarch64-apple-darwin 向けに -O2 で作り、最適化の後の IR の `define` の本体に浮動小数点の命令 (`fadd`・`fsub`・`fmul`・`fdiv`・`frem`・`fcmp`・`sitofp`・`uitofp`・`fptosi`・`fptoui`・`fneg`) がないことを確かめる試験を足す (`game_scene` の試験と同じ作り方。ランタイムの宣言 `declare` は見ない)。
    - 試験は `the_shooter_replay_has_no_floating_point_on_aarch64` (CI の misc の組)。`apps/games-core/shooter/cui` を、`cirka build DIR` と同じ前段 (`cirka::frontend` はディレクトリをパッケージとして依存ごと読む) で `cirka_mir_o2` に渡して MIR にし、`emit_for` と `optimized_for` (`game_scene` と同じ) で最適化の後の IR にする。
    - レビューで足した禁止: 命令 `fpext`・`fptrunc` と、名前の `.` で分けた部分が `f32`・`f64` (またはそのベクトル `v2f64` など) で終わる `@llvm.` の関数の呼び出し (`llvm.fma.f64`・`llvm.fmuladd.f64`・`llvm.sqrt.f64` …。最適化の後は、浮動小数点の計算が命令でなくこの形になりうる)。命令は名前の全体で比べる (`%x = ` の後の最初の語。`@fmulCount` のような関数名は当たらない)。
    - 確かめる関数は、先に植えた違反 2 つ (`fmul` の行 1 つと `@llvm.fmuladd.f64` の呼び出し 1 つ) で落ちることを試し、作った IR に `define` が 1 つもなければ失敗する。失敗の文は、規則を破った関数ごとに、その行を並べる。CI で、app の使わない関数 (Prelude など) が最適化の後に残って規則を破っても、条件は緩めず、名前をレビューに回す。
- **x86-64 と arm64 の一致の確かめ方** (CI のクロスのジョブは作るだけで、arm64 の実行機はない):
  - Linux x86-64 (CI): apps のハーネスが `cui/tests/cases/` を動かし、標準出力を期待と比べる (期待は規則と Python のモデルから書き、実行から写さない)。
  - Windows x86-64 (CI): U1b-4 の仕組みがそのまま拾う。`build-win-tests.sh` が `apps/games-core/shooter/cui` を `bin/shooter_cui.exe`・`bin/shooter_cui-debug.exe` に作り、`win-cui-manifest.sh` が各ケースをマニフェストに足す (`.environ`・`requires:` のないケースだけなので、全部入る)。U3a は `check-cross-artifacts.py` の `CUI_GAMES` に `shooter` を足す。
  - macOS arm64 (任意、AGENTS.md §4): `scripts/mac-gui-smoke.sh` に名前 `shooter_replay` を足す (名指ししたときだけ、U3c)。`cross-macos` の成果物の `cirka` で `apps/games-core/shooter/cui` を Mac の上で作り (arm64)、`cui/tests/cases/` の各ケース (`<ケース>.args` の 1 つ) を `.stdin` (無ければ入力なし) と `.args` の行を引数にして動かし (1 ケースの上限 120 秒、作業のディレクトリ `runs/shooter_replay` の中)、標準出力と終了コードを `.stdout`・`.exitcode` (無ければ空と 0) と比べる。`.stderr` のあるケースは、標準エラーから `cirka-stats:` の行を除いたものも比べる (レビューで決めた。今のケースに `.stderr` はない)。結果は `results/shooter_replay.tsv` (ケース・合否) で、全部が合えば (かつ 1 ケース以上あれば) 合格。結論は FEAT-0340 のメモに書く。CI と完了の条件には入れない。
  - CI が静的に確かめるのは、上の 2 つ (整数だけの源と、aarch64 の IR に浮動小数点の命令がないこと)。これは「同じになるはず」の根拠で、arm64 で動かした証明ではない。動かした一致は Mac の任意の確認だけが示す。

**GUI** (`shooter-gui`)

- `ShooterGui.Play`:
  - 状態は `Shooter.World` と、最後の刻みの事象 (`List Note`、画面なしの `main` が出す)。
  - `update : Input -> Play -> (Play, List Cue)`: 割り当て (下) で `Pad` (`held = heldMask`、`pressed = pressedMask`) を作り、`Shooter.Rules.step` を 1 回。合図は事象の順に `PlaySound` (上の表の番号。合図のない事象は飛ばす)。
  - `view`: `ShooterGui.Look.scene`。
  - `shooter : Start -> Def Play`: 解像度 256 × 240。`init s` は `Start` のシードを `s` に替えて `start` する。`main` は `Start` のシードを `runFixed` に渡す。
  - `stepConfig : Step.Config` は `Step.defaultConfig` (60・5・10 秒)。
  - `bindings : List Binding`:

| 動作 (番号) | キー (スキャンコード) | パッドのボタン | スティック |
|---|---|---|---|
| 左 (0) | `scanLeft` (80)・`scanA` (4) | `padDpadLeft` (13) | `AxisLow axisLeftX` (左のスティックを左へ) |
| 右 (1) | `scanRight` (79)・`scanD` (7) | `padDpadRight` (14) | `AxisHigh axisLeftX` |
| 発射 (2) | `scanSpace` (44)・`scanUp` (82)・`scanW` (26) | `padSouth` (0)・`padWest` (2) | なし |

  - スティックの不感帯 250・閾値 500 (`Game.Input`、千分の 1)。
- `ShooterGui.Sound`: `bank` (合図の番号の順の `Sound`)。どれも自作の短い音で、曲は既存の旋律に似せない (U3b のレビューで確かめる)。

| 合図 | 音 |
|---|---|
| 0 発射 | `Plays (MkEffect 0 (Square 4) 84 72 48 2400 64)` |
| 1 敵に当てた | `Plays (MkEffect 1 Noise 100 88 24 4800 96)` |
| 2 敵の弾 | `Plays (MkEffect 2 Triangle 60 48 48 3600 80)` |
| 3 自機が倒れた | `Plays (MkEffect 1 Noise 76 52 48 28800 128)` |
| 4 急降下 | `Plays (MkEffect 2 (Square 2) 72 84 96 9600 56)` |
| 5 面を越えた | `Tune` 76/2・79/2・81/2・86/4・84/2・79/2・81/6 (高さ/刻み) |
| 6 残機が増えた | `Plays (MkEffect 0 (Square 4) 84 96 48 7200 64)` |
| 7 終わり | `Tune` 69/4・65/4・62/4・57/8 |
| 8 面の始め | `Tune` 64/2・67/2・69/2・74/3・72/1・67/2・69/4 |

**絵の集まり** (`ShooterGui.Art`。`packAtlas 256` でこの順に詰める。絵はすべて不透明か完全に透明で、色のアルファは 255。混ぜる画素はなく、画素の比較は全体を許し 0、§8 の 4)

| 番号 | 絵 | 大きさ | 絵の集まりの中 (Python で詰め方を写して確かめた) |
|---|---|---|---|
| 0〜94 | 字形 (`Game.Font`、空白が 0) | 8 × 8 | 1 棚に `floor((256 + 1) / 9) = 28` 字。94 は (90, 27) |
| 95 | 自機 | 16 × 10 | (99, 27) |
| 96・97 | 自機の爆発の 2 枚 | 16 × 10 | (116, 27)・(133, 27) |
| 98 | 自機の弾 | 2 × 6 | (150, 27) |
| 99 | 敵の弾 | 2 × 6 | (153, 27) |
| 100・101 | 塵の蛾 (翅が上・下) | 12 × 10 | (156, 27)・(169, 27) |
| 102・103 | 紙の蛾 | 12 × 10 | (182, 27)・(195, 27) |
| 104・105 | 燠の蛾 | 12 × 10 | (208, 27)・(221, 27) |
| 106 | 敵の爆発 | 12 × 10 | (234, 27) |
| 107 | 星 | 1 × 1 | (247, 27) |
| 108 | 地面の線 | 256 × 2 | (0, 38) |
| 109 | 帯 (縁 2 画素 `(200, 160, 72)`、中 `(24, 20, 48)`) | 160 × 24 | (0, 41) |
| 110 | 背景 `(8, 8, 24)` | 256 × 240 | (0, 66) |

- 絵の集まりは 256 × 306。地面・帯・背景・星は、同じ色の文字を並べた行を関数で作る (ソースに 240 行を書かない)。
- パレット (文字 → 色。どれもアルファ 255。`.` は透明):
  - 自機: `#` 真鍮 `(200, 160, 72)`、`o` 灯り `(255, 224, 120)`、`w` 船体 `(120, 132, 156)`。
  - 爆発 (自機と敵): `x` `(255, 200, 96)`、`y` `(255, 255, 200)`。
  - 自機の弾: `s` `(255, 240, 180)`。敵の弾: `r` `(255, 96, 64)`。
  - 塵の蛾: `b` 胴 `(150, 140, 120)`、`w` 翅 `(200, 190, 160)`。紙の蛾: `b` `(90, 90, 110)`、`w` `(230, 230, 240)`。燠の蛾: `b` `(120, 40, 20)`、`w` `(255, 120, 40)`、`e` 目 `(255, 240, 160)`。星 `(200, 200, 220)`、地面 `(72, 64, 96)`。
- 文字の行 (名前・幅・高さの後に行。U3b はこれをソースに写す):

```
ship 16 10
.......##.......
......#oo#......
......#oo#......
.....##oo##.....
....#wwwwww#....
...#wwwwwwww#...
..#ww#wwww#ww#..
.#wwwwwwwwwwww#.
#wwwwwwwwwwwwww#
.##..........##.
down1 16 10
..x.....x....x..
...x...x...x....
x...x.yy..x...x.
.x...yyyy....x..
..xyyyyyyyyx....
.x...yyyy....x..
x...x.yy..x...x.
...x...x...x....
..x.....x....x..
................
down2 16 10
....x...x...x...
x....x..x..x....
.x....yyyy.....x
..x..yyyyyy...x.
....yyyyyyyy....
..x..yyyyyy...x.
.x....yyyy.....x
x....x..x..x....
....x...x...x...
................
pshot 2 6
ss
ss
ss
ss
ss
ss
eshot 2 6
r.
.r
r.
.r
r.
.r
mothA1 12 10
w..........w
ww........ww
www..bb..www
wwww.bb.wwww
.wwwbbbbwww.
..wwbbbbww..
....bbbb....
.....bb.....
....b..b....
............
mothA2 12 10
............
............
.....bb.....
....bbbb....
.wwwbbbbwww.
wwwwbbbbwwww
www..bb..www
ww...bb...ww
w...b..b...w
............
mothB1 12 10
.w........w.
www......www
wwww.bb.wwww
wwwwwbbwwwww
.wwwbbbbwww.
.wwwbbbbwww.
..w.bbbb.w..
.....bb.....
.....bb.....
............
mothB2 12 10
............
.....bb.....
.....bb.....
.wwwbbbbwww.
wwwwbbbbwwww
wwwwwbbwwwww
wwww.bb.wwww
www..bb..www
.w...bb...w.
............
mothC1 12 10
w...b..b...w
ww...bb...ww
www.beeb.www
wwwwbbbbwwww
wwwwbbbbwwww
.wwwbbbbwww.
..w.bbbb.w..
....b..b....
............
............
mothC2 12 10
............
.....bb.....
....beeb....
....bbbb....
.wwwbbbbwww.
wwwwbbbbwwww
wwwwbbbbwwww
www.b..b.www
ww........ww
w..........w
burst 12 10
x....x....x.
.x...x...x..
..x..y..x...
...x.y.x....
xxyyyyyyyxxx
...x.y.x....
..x..y..x...
.x...x...x..
x....x....x.
............
```

**場面** (`ShooterGui.Look.scene`。どれも層 0、列の順に描く。位置は画素で、副画素の位置は `>> 8`)

1. 背景 (110) を `(0, 0)`。
2. 星 (107) を 12 個、この順に: (20, 30)・(52, 180)・(90, 60)・(140, 22)・(200, 48)・(236, 130)・(30, 120)・(110, 150)・(170, 96)・(222, 200)・(76, 210)・(160, 190)。
3. 地面の線 (108) を `(0, 230)`。
4. 隊列の敵 (枠の小さい順): 枠 `s` を `((fx >> 8) + 20 c, (fy >> 8) + 16 r)` に、絵は種類 (燠 104・紙 102・塵 100) + 翅 `(刻みの数 >> 4) and 1`。
5. 急降下の敵 (列の順): `(x >> 8, y >> 8)` に、同じ絵。
6. 敵の爆発 (106) (列の順)。自機の爆発 (自機の倒れで足したもの) も同じ絵 106 で、`(x, 216)` に。
7. 敵の弾 (99)、8. 自機の弾 (98) (列の順)。
9. 自機: 段階が `Over` でなく倒れていなければ 95 を `(x >> 8, 216)`。倒れていれば (どの段階でも) `96 + (down div 8) and 1` を同じ所に。`Over` で倒れていなければ描かない。
10. 状態の行: `SCORE dddddd` `(8, 4)`、`STAGE n` `(112, 4)`、`SHIPS n` `(200, 4)` (白)。
11. 段階の表示: `Cleared` なら帯 (109) を `(48, 100)` と `STAGE n CLEAR` を `(128 − 4 · 字数, 108)` に。`Over` なら帯 (109) を `(48, 100)` (`Cleared` と同じ) と `GAME OVER` を `(92, 103)`、`timer = 120` なら `FIRE TO RESTART` (15 字) を `(68, 113)` に (白)。

- 1 フレームの描くものは多くて 1 + 12 + 1 + 28 (敵) + 29 (爆発) + 3 + 2 + 1 + 28 (状態の行) + 1 + 24 (帯の文) = 130。`setup` の上限 4096 より十分少ない。

**画面なしの `main`** (`shooter-headless`。窓は 256 × 240 で倍率 1・左上 (0, 0)。`Gui.Headless` の `Sink` (`H.newSink (H.withSinkLimit 1048576 H.settings)`) を後端にし、`runFixedWith` で回す)

- 台本: 設定の行 (`Shooter.Setup` の `seed`・`stage`・`lives`・`score`・`keep`・`shipx`・`calm`・`still`。`every` と `dive`・`shoot` は再生の app だけ) の後に、`Game.Script` の命令 (マウスの命令と、上で足したキー・パッドの命令)。誤りは窓を開かずに `script line N: …` と終了コード 2。
- フレーム `F ≥ 1` が刻み `F − 1` を実行する (上)。`F` は描いたフレームの 0 から数えた番号。観測者は、刻みを実行したフレームだけ、その刻みの事象を `frame F: step S: <事象の行>` で出す (刻みのないフレームは何も出さない)。あるフレームの刻みの数が、フレーム 0 で 0・ほかで 1 でなければ、そのフレームの事象の行の前に `pacing: frame F ran N steps` を出す (起きないはずの印)。
- 最後に、再生の app と同じ `end: …` の行 (同じハッシュ) と、`summary: frames F, audio N samples, audio hash A` (`F` は描いたフレームの数で、フレーム 0 を含むので最後のフレームの番号 + 1、`N` は `Sink` の標本の数、`A` はそれを整数に戻した `Synth.hashSamples`)。
- 期待の出力は台本とコアの規則から書く。`end:` の行は、同じ刻みの入力を持つ再生の app のケース (下の「双子」) と同じ文字列で、2 つの app の入力の経路 (台本 → 事象 → `Game.Input` → `Pad` と、台本 → `Pad`) が同じになることを確かめる。音のハッシュは、ケースの事象の行から合図の始まりの標本 (`2400 + 800 S`) を決め、`Synth` の Python のモデルで求める。

**参照の絵** (`reference PATH [SEED [STEPS]]`、`Headless.Reference`。§9.3 の 3): シード `SEED` (既定 1) の初めの状態から、何も押さずに `STEPS` 刻み (0〜1000000、既定 0) 進めた状態の場面を、`Game.Test.render` で倍率 1・窓が論理の大きさ (256 × 240、帯なし) として描き、PNG で書く。GPU は使わない。
- 出力: `wrote PATH: 256 x 240, seed S, steps K`。終了コード: 0、1 (`cannot write PATH: …` か絵の集まりの誤り)、2 (`usage: shooter-headless reference PATH [SEED [STEPS]]`)。
- 使い道: Mac の無人の確認。窓の app は実時間で刻むので、180 フレームで何刻み進むかは機械で決まる。窓の app は終わりに刻みの数を出し (下)、`mac-gui-smoke.sh` はその数を `STEPS` に渡して参照を作る。何も押さない実行なので、同じシードと刻みの数なら同じ状態になる。

**窓の app** (`shooter-sdl`。§9.3 の 1・2)

- 引数 `[SEED]` (0〜999999999、既定 1)。ほかは `usage: shooter-sdl [SEED] (SEED is 0 to 999999999)` と終了コード 2。
- 窓は 512 × 480 (倍率 2)、題名 `Fixed Shooter`。`Vulkan.MkOptions "shooter" False`。`Game.Run.withEnvironment` を通し、`CIRKA_GAME_FRAMES` の誤りは終了コード 2。後端は `Gui.Sdl.backend` (音も SDL3)。
- 終わりに標準出力へ `shooter-sdl: seed S, steps K, score C` (`K` は最後の状態の刻みの数) を出す。実行の誤りは `Game.Run.errorText` と終了コード 1。
- Mac の無人の確認 (U3c が `mac-gui-smoke.sh` に足す。名指ししたときだけ): `shooter_sdl` を `CIRKA_GAME_FRAMES=180`・`CIRKA_GAME_PNG` で動かし (上限 120 秒、終了コード 0 と PNG で合格)、標準出力の `steps K` を読んで `shooter_reference` (`reference PATH 1 K`) を動かす。`shooter_sdl` を名指しすると `shooter_reference` も、その後に動く (先に名指ししても後に回す)。`steps K` の行がなければ、`shooter_reference` は動かさずに失敗にする。`shooter_reference` だけを名指ししたときは `reference PATH 1 0` (始めの絵)。2 つの絵の比較はスクリプトでしない (§10 と同じ)。確かめること・確かめないことも §10 と同じで、さらに音が鳴ったかは確かめない (`AudioStats` は測るだけ)。

**画素の比較** (引数 `pixels`): 小さな場面 3 つを `Game.Test.gpuRender` で描き、`agreement`・`bars`・手で選んだ画素・参照の絵のハッシュを出す。どれも倍率 1 で、上下左右に 2 画素の帯がある。

| 場面 | 論理 / 窓 | 中身 | 画素 × 描く数 |
|---|---|---|---|
| 自機と弾 | 40 × 24 / 44 × 28 | 自機 (95) を (2, 2)、自機の弾 (98) を (20, 2)、敵の弾 (99) を (24, 2)、爆発 96 を (2, 13)・97 を (20, 13) | 1232 × 5 = 約 0.6 万 |
| 蛾 | 80 × 24 / 84 × 28 | 100〜105 を `(1 + 13 i, 1)` (`i` = 0〜5)、敵の爆発 (106) を (1, 13)、星 (107) を (20, 15) | 2352 × 8 = 約 1.9 万 |
| 帯 | 120 × 32 / 124 × 36 | 帯 (109) を `(−20, 4)` (左右にはみ出す)、`FIRE TO RESTART` を `(−4, 12)` (左にはみ出す) | 4464 × 16 = 約 7.1 万 |

- 混ぜる画素はないので、比較は全体で許し 0 (`0 blended`)。手で選んだ画素 (自機の灯りと縁、弾、蛾の翅と胴と目、爆発の中心、帯の縁と中、字のインク、帯の画素) と理由は `Headless/Pixels.cirka` の注釈に書く。
- ハッシュは、§8 の規則の Python のモデル (U1a の第 2 部 (b) の `pixels.py` と同じもの。絵の行は `ShooterGui.Art` のソースから読む) で求め、実行から写さない。

**3 通りの試験** (`ShooterGui.Play` の `test`、§5.4。FEAT-0340 の受け入れ条件の 3 と 4)

- 刻みごとの入力の台本: `seed 7` の初め (`calm` なし) から 600 刻み、`repeat 10 hold RF 30; hold LF 30` と同じ動作の列 (再生の app のケース `seeded` と同じ)。`Game.Input.holding bindings prev now` で刻みごとの `Input` にする。
- (a) `oneByOne`、(b) `randomSplit defaultConfig 20261228 600`、(c) `allAtOnce` (設定は `config 60 600 (その経過)`) で `Game.Test.runPaced` を動かし、3 つの最後の状態の `Shooter.Digest.hash` と合図の列 (全体の刻みの番号つき) が同じこと。(a) の合図の列の刻みの番号と、再生の app の `seeded` の事象の行の刻みの番号が合うこと (合図のある事象だけ) も確かめる。
- 別に、(b) で刻み 0 のフレームが 1 つ以上あり、1 フレームに 2 刻み以上のフレームも 1 つ以上あることを確かめる (分け方が本当に違うことの確かめ。ないなら試験のシードを替える)。

**場面の単体の試験** (`ShooterGui.Look` の `test`。描くものの位置・絵の番号・順を、上の規則から手で書く)

1. 初め (シード 1、面 1): 描くものは 69 (背景 1・星 12・地面 1・蛾 28・自機 1・`SCORE 000000` 12・`STAGE 1` 7・`SHIPS 3` 7)。最初の蛾は燠の蛾 (104) を (62, 40)、枠 7 は紙の蛾 (102) を (62, 56)、最後の蛾 (枠 27) は塵の蛾 (100) を (182, 88)。自機は 95 を (120, 216)。`S` (51) を (8, 4)、`1` (17) を (160, 4) (`STAGE 1` の 7 字目)。
2. `calm`・`still` で 16 刻みの後: 蛾の絵がそれぞれ 1 大きい (105・103・101)。
3. `calm`・`still`・`keep 24` で `hold F` の 1 刻みの後: 蛾 1 つ (100 を (122, 88))、自機の弾 (98) を (127, 204)、自機は (120, 216)。描く順は背景・星・地面・蛾・弾・自機・文字。
4. 同じ設定で 19 刻みの後 (刻み 18 で当てて `Cleared`): 蛾なし、敵の爆発 (106) を (122, 88)、帯 (109) を (48, 100)、`STAGE 1 CLEAR` (13 字) を (76, 108)、`SCORE 000010`。
5. `lives 1` で倒れた直後 (下の `over` のケースの刻み 81 の後): 自機の絵は `96 + ((90 div 8) and 1) = 97` (倒れの残りは 90) を (120, 216)、爆発 106 を (120, 216)、帯 (109) を (48, 100)、`GAME OVER` を (92, 103)。`FIRE TO RESTART` はまだない (`timer` 0)。
6. `Over` で `timer` 120 のとき: `FIRE TO RESTART` を (68, 113)。自機は倒れが 0 になった後は描かない。
7. 急降下: 下の `dive` のケースの 2 刻みの後 (刻み 0 で隊列の位置 (122, 88) から始め、刻み 1 で 2 画素下がる)、急降下の敵 (塵の蛾、枠 24) を (122, 90)、隊列の枠 23 を (102, 88)。

**ケース**

期待の出力は規則から手で書く。事象の行と要約の行は下の導きで、`end:` のハッシュと、乱数を引くケース (`seeded`・`long`・`longrun`) の行は、U3a が scratchpad に書く Python のモデル (この節の規則を写したもの。実行から写さない) で求める。導きは、この設計を書くときに同じ規則の Python のモデル (scratchpad) でも確かめた。見積もりは CI の全体の実行の `[apps-time]` の行 (U1b-3 の実行) から推したもので、測っていない: CUI のケースは debug で 0.0〜0.2 秒、valgrind で 2.8〜7.1 秒 (起動が約 3 秒)。画面なしのケースは、valgrind の起動 (窓と GPU) が約 105 秒 (ソリティアの `framelimit` の 5 フレームで 108.9 秒)、1 フレームが debug で約 3.6 ミリ秒・valgrind で約 0.35 秒 (`longdrag` 10002 フレームで 35.6 秒、`longdrag-short` 102 フレームで 142.2 秒)。シューティングは 1 フレームに音の 800 標本を作るので、1 フレームを debug で 5 ミリ秒・valgrind で 0.5 秒と見る。U3a・U3b の最初の CI の実行で直し、`.opts` の注釈に書く。

**再生の app のケース** (`cui/tests/cases/`。どれも `.args` は空、`.stdin` に台本。`requires:` も `.environ` もないので、すべて Windows の一覧に入る)

| ケース | 台本と確かめること | 見積もり (debug / valgrind) |
|---|---|---|
| `move` | `calm`・`still`・`keep 0`。`hold L 77`・`show`・`hold L`・`show`・`hold L 22`・`show`・`hold R 155`・`show`・`hold R 45`・`show`・`hold LR 10`・`show`。左右の端と両押し | 0.0 秒 / 3 秒 |
| `fire` | `calm`・`still`・`keep 0`、`hold F 70`。連射の待ちと画面の弾 2 つの上限 | 0.0 / 3 |
| `hit` | `calm`・`still`・`keep 24`。`hold F`・`hold - 17`・`show`・`hold -`・`show`・`hold - 120`・`show` (`at 18`・`at 19`・`at 139`)。当てる刻み・面を越える・次の面 | 0.0 / 3 |
| `edge-left-miss`・`edge-left-hit`・`edge-right-miss`・`edge-right-hit` | `calm`・`still`・`keep 24`・`shipx 28928` (`28929`・`32512`・`32511`)、`hold F`・`hold - 40`・`show`。箱の辺: 接すると外れ、1 副画素重なると当たる | 0.0 / 3 (各) |
| `march` | `calm` (`still` なし)。`hold - 219`・`show`・`hold -`・`show`・`hold - 432`・`show`・`hold -`・`show`。折り返しと下降 | 0.0 / 3 |
| `dive` | `calm`・`still`・`keep 23 24`・`dive 24`・`hold - 2`・`show`・`hold - 60`・`show`。急降下と体当たり | 0.0 / 3 |
| `down` | `calm`・`still`・`keep 3`・`shoot 3`・`hold - 82`・`show`・`hold - 90`・`show`。倒れて戻る | 0.0 / 3 |
| `over` | `lives 1` のほかは `down` と同じ設定。`shoot 3`・`hold - 182`・`hold F`・`hold - 30`・`hold F`・`hold -`・`show`。終わり、120 刻みの前の発射は効かない、始め直し | 0.0 / 3 |
| `landed` | `stage 4`・`calm`・`keep 21`、`hold - 1700`。隊列が自機の行に着いて終わる | 0.0 / 4 |
| `extra` | `score 4990`・`calm`・`still`・`keep 24`、`hold F`・`hold - 19`・`show`。5000 で残機が増える | 0.0 / 3 |
| `loop` | `stage 5`・`calm`、`hold - 10`・`show`。周回 1 の速さ | 0.0 / 3 |
| `seeded` | `seed 7`・`every 100`、`repeat 10 hold RF 30; hold LF 30` (600 刻み)。乱数の急降下と敵の弾 (3 通りの試験と同じ入力) | 0.0 / 4 |
| `mixed` | `seed 286`・`stage 8`・`lives 1`・`score 4950`・`keep 2 22`・`every 500`、`hold`・`shoot`・`dive` の 20 行 (950 刻み)。急降下 2 体・敵の弾 3 発までの面 (面 8・9) での乱数、`no slot` の行、`landed` のほかの 14 種の事象が 1 回の実行に出る。最後は `end: steps 950, stage 9, score 5070, ships 0, phase over, hash 1048194435` (U3a のモデルとレビューの独立のモデルが一致) | 0.0 / 4 |
| `keys-twin`・`pad-twin`・`focus-twin` | 画面なしの `keys`・`pad`・`focus` と同じ刻みの入力 (下)。`end:` の行が同じ | 0.0 / 3 (各) |
| `long` | `seed 1`・`every 1000`、`repeat 250 hold RF 20; hold LF 20` (10000 刻み、§8 の 5 の長い回し)。debug の時間の 50 倍が 5 分以下なので、valgrind でも動かす (`timeout: 120`)。debug が 6 秒を超えたら `memcheck: skip` にし、同じ入力の 1000 刻みの `long-short` を足す | 0.5 / 30 |
| `badcommand` | 2 行目の `jump 3`: `script line 2: unknown command jump`、終了コード 2 | 0.0 / 3 |
| `badactions` | `hold LX 3`: `script line 1: usage: hold ACTIONS [N] (ACTIONS of L, R and F, or -)` | 0.0 / 3 |
| `latesetup` | `calm`・`hold -`・`seed 2`: `script line 3: seed must come before the first command` | 0.0 / 3 |
| `badlives`・`badslot` | `lives 0`・`keep 28`: `usage: lives N (1 to 9)`・`usage: keep SLOT... (SLOT is 0 to 27)` (どちらも `script line 1: `) | 0.0 / 3 |
| `toolong` | `hold - 10000001`: `script line 1: the script has more than 10000000 steps` | 0.0 / 3 |
| `badargs` | 引数 `x`: `usage: shooter-cui < SCRIPT`、終了コード 2 | 0.0 / 3 |

導き (隊列の原点は `(62, 40)`、自機は x = 30720 (120 画素)、自機の箱は `(x + 2, 219)` から 12 × 6、自機の弾は `(x + 7, 210)` から上へ 6 画素):

- `move`: 左へ 1 刻みに 384。77 刻みで `30720 − 384 × 77 = 1152` (画素 4)、78 刻み目で 768 になり 1024 に切る (`at 78: … ship 4 (1024)`)。右へ 1024 から 154 刻みで 60160、155 刻み目 (全体の 255 刻み) で 60544 を 60416 (画素 236) に切る。両押しは動かない (`at 310` も 236)。`end: steps 310, stage 1, score 0, ships 3, phase playing, hash …`。
- `fire`: 待ちは 12。刻み 0 で撃ち、刻み 12 で待ちが 0 になって撃つ。弾は `210 − 6k` 画素 (`k` は動いた回数、撃った刻みも動く) で、`y ≤ 10` で消えるのは `k = 34`、撃った刻み `s` の弾は刻み `s + 33` で消える。刻み 24 は画面に 2 つあるので撃てず、刻み 33 は撃つ判定 (規則の 2) が消す動き (5) より先なのでまだ 2 つ、刻み 34 で撃つ。続いて 46 (刻み 45 で 12 の弾が消え、待ちも 0)、68 (刻み 67 で 34 の弾が消える)。行は `step 0: shot`・`step 12: shot`・`step 34: shot`・`step 46: shot`・`step 68: shot`。
- `hit`: 枠 24 (行 3・列 3) の敵は `(62 + 60, 40 + 48) = (122, 88)` から 12 × 10。弾の x は 127〜128 で重なる。縦は `[y, y + 6)` と `[88, 98)` が重なるのは `82 < y < 98` で、`y = 210 − 6k` が初めて 98 を下回るのは `k = 19` (`y = 96`)。19 回目の動きは刻み 18: `step 18: hit slot 24 for 10`・`step 18: stage 1 clear`。`at 18` は `enemies 1`・`score 0`、`at 19` は `phase cleared`・`enemies 0`・`score 10`。`timer` 120 は刻み 19〜138 で 0 になり `step 138: stage 2 start`、`at 139: stage 2, phase playing, …, march 62,48, enemies 28` (面 2 の初めの y は 48)。
- `edge-*`: 弾の x は `shipx + 1792`、敵の箱の x は `[31232, 34304)`。`28928`: 弾の右端 `28928 + 1792 + 512 = 31232` が敵の左端に接するだけで外れる (`at 41: … enemies 1, … score 0`)。`28929` は 1 副画素重なり、刻み 18 で当たる。`32512`: 弾の左端 `34304` が敵の右端に接するだけで外れる。`32511` は当たる。自機の画素は 113・113・127・126 (`32511 >> 8 = 126`)。
- `march`: 残り 28 で `v = 64`。原点の x は `15872 + 64 n` (`n` 刻みの後)。右端 `(fx >> 8) + 132` が 248 を超えるのは `fx ≥ 117 × 256 = 29952`、`n = 220`: 刻み 219 で `fx = (236 − 120) × 256` (画素 116)・向き −1・y 48。`at 219: … march 116,40`、`at 220: … march 116,48`。左へは `29696 − 64 j` で、左端 `fx >> 8` が 8 を下回るのは `j = 433` (`1984`、画素 7)、全体の 653 刻み目 (刻み 652): `fx = 8 × 256`・y 56。`at 652: … march 8,48`、`at 653: … march 8,56`。
- `dive`: 刻み 0 の規則の 4 で、枠 24 が隊列の位置 `(122, 88)` から急降下を始める (この刻みでは動かない、規則の 3 は先)。刻み `k ≥ 1` の後の y は `88 + 2k` 画素、中心はどちらも 128 で横に動かない。自機の箱の y `[219, 225)` と `[y, y + 10)` が重なるのは `y ≥ 210`、`k = 61`: `step 0: dive slot 24`・`step 61: rammed by slot 24`・`step 61: ship down, ships 2`。枠 23 が残るので面は越えない。`at 2: … enemies 2, divers 1`、`at 62: … ships 2, … enemies 1, divers 0`。
- `down`: 枠 3 は `(122, 40)`、弾は `(127, 50)` から 1 刻みに 2 画素 (撃った刻みも動く): 刻み `k` の後 `50 + 2 (k + 1)`。自機の箱と重なるのは `y + 6 > 219`、`y ≥ 214`、`k = 81`: `step 0: fire from slot 3`・`step 81: ship down, ships 2`。倒れの 90 は刻み 82〜171 で 0 になり `step 171: ship back`。
- `over`: 刻み 81 で `ship down, ships 0`・`game over`。`timer` は刻み 82 から 1 ずつ増え、刻み 182 の発射の判定のときは 100 で効かない (`timer` は 101 になる)。刻み 213 の判定のときは 120 (刻み 201 で 120 に止まる) で、`step 213: stage 1 start`。`at 215: stage 1, phase playing, score 0, ships 3, …, enemies 28`。
- `landed`: 1 体 (枠 21: 行 3・列 0) の隊列の速さは `112 + 27 × 11 = 409`。下端 `y + 48 + 10` が 216 以上になるのは y が 158 以上で、64 から 8 ずつの下降の 12 回目 (y = 160)。刻みの番号 (1687) は Python のモデルで数えた: `step 1687: landed`・`step 1687: game over`。
- `extra`: `hit` と同じ刻み 18 で点数が 5000: `step 18: hit slot 24 for 10`・`step 18: extra ship, ships 4`・`step 18: stage 1 clear`。
- `loop`: 面 5 は周回 1 の設計の面 0 で、`base = 64 + 16 = 80`。10 刻みで `15872 + 800 = 16672` (画素 65): `at 10: stage 5, …, march 65,40`。
- 双子: `keys-twin` は `calm`・`still`・`keep 24`、`hold F`・`hold - 21`・`hold L 10`・`hold - 2` (34 刻み): 刻み 18 で当てて面を越え、自機は `30720 − 3840 = 26880` (画素 105)。`pad-twin` は `calm`・`still`・`keep 0`、`hold -`・`hold L 4`・`hold -`・`hold F`・`hold -`・`hold R`・`hold - 2` (11 刻み): 刻み 6 で撃ち、自機は `30720 − 1536 + 384 = 29568` (画素 115)。`focus-twin` は同じ設定で `hold L`・`hold LF 4`・`hold - 4`・`hold L`・`hold - 2` (12 刻み): 刻み 1 で撃ち、自機は `30720 − 6 × 384 = 28416` (画素 111)。

**画面なしのケース** (`gui/headless/tests/cases/`。`badscript`・`badkey`・`badframes`・`reference-usage` のほかは `requires: vulkan`。`reference` の 2 つは GPU を使わないが、窓を開かないので `requires:` は付けない)

| ケース | 台本と確かめること | 見積もり (debug / valgrind) |
|---|---|---|
| `keys` | `calm`・`still`・`keep 24`。`key space` (フレーム 1)・`keyup space` (2)・`wait 20` (3〜22)・`key left` (23)・`wait 9` (24〜32)・`keyup left` (33)・`close` (34)。キーの押す・離す。出力は `frame 1: step 0: shot`・`frame 19: step 18: hit slot 24 for 10`・`frame 19: step 18: stage 1 clear`、`end:` は `keys-twin` と同じ、`summary: frames 35, audio 27200 samples, audio hash …` (`Sink` は 34 × 800。合図は刻み 0 の 0 番が標本 2400、刻み 18 の 1 番と 5 番が標本 16800 から) | 1 秒 / 125 秒 |
| `pad` | `calm`・`still`・`keep 0`。`axis leftx -400` (1、変化なし)・`axis leftx -600` (2、左)・`axis leftx -300` (3、押したまま)・`wait 2` (4・5)・`axis leftx -200` (6、離す)・`pad south` (7、撃つ)・`padup south` (8)・`pad dpadright` (9、右)・`padup dpadright` (10)・`close` (11)。不感帯と閾値。`frame 7: step 6: shot`、`end:` は `pad-twin` と同じ、`frames 12, audio 8800 samples` | 1 / 115 |
| `focus` | `calm`・`still`・`keep 0`。`key left` (1)・`key space` (2)・`wait 3` (3〜5)・`unfocus` (6、左と発射を取り消す)・`keyup left` (7、変化なし)・`keyrepeat left` (8、繰り返しは押下でない)・`focus` (9)・`key left` (10、また押す)・`keyup left` (11)・`close` (12)。`frame 2: step 1: shot`、`end:` は `focus-twin` と同じ、`frames 13, audio 9600 samples` | 1 / 115 |
| `longrun` | `seed 1`、`repeat 2499 key space; wait 2; keyup space` (9996 フレーム) と `close` (9997)。§8 の 5 の長い回し。`memcheck: skip` (valgrind では 80 分ほど)、`timeout: 180` | 50 / — |
| `longrun-short` | 同じ台本の `repeat 24` (96 フレームと `close`)。valgrind でも動かす | 1 / 155 |
| `badscript` | `calm`・`wait 1`・`seed 2`: `script line 3: seed must come before the first command`、終了コード 2 | 窓を開かない |
| `badkey` | `key ctrl`: `script line 1: unknown key ctrl`、終了コード 2 | 窓を開かない |
| `pixels` | 上の画素の比較 | 1 / 110 |
| `reference` | `reference /dev/null`: `wrote /dev/null: 256 x 240, seed 1, steps 0` | 1 / 20 |
| `reference-steps` | `reference /dev/null 7 300`: `wrote /dev/null: 256 x 240, seed 7, steps 300` (乱数を引いて 300 刻み進める経路) | 1 / 25 |
| `reference-usage` | 引数 `reference`: 使い方の 1 行と終了コード 2 | 窓を開かない |
| `framelimit` | 環境 `CIRKA_GAME_FRAMES=5`、`calm`・`wait 20`: `end: steps 4, …`・`summary: frames 5, audio 3200 samples, audio hash …` (無音の 3200 標本のハッシュ) | 1 / 110 |
| `badframes` | 環境 `CIRKA_GAME_FRAMES=0`: §12.1.1 と同じ文と終了コード 2 | 窓を開かない |

- `longrun` の `memcheck: skip` は §12.1.2 の規則で決める (debug の時間の 50 倍が 5 分以下なら外す)。
- `.opts` の `timeout` は、ソリティアと同じく valgrind の時間 (上限は 5 倍) で決める: `keys`・`pad`・`focus`・`pixels`・`framelimit` は 120、`longrun-short` は 120、`longrun` は 180。

**Windows (§10 の 1〜3)**

1. 規則と状態: 再生の app のケースは、U1b-4 の `build-win-tests.sh` と `win-cui-manifest.sh` で、新しいコードなしに `shooter_cui-<ケース>` と `shooter_cui-debug-<ケース>` になる (`.environ`・`requires:` のケースがないので `# skipped` は 0)。U3a は `check-cross-artifacts.py` の `CUI_GAMES` に `shooter` を足す。`long` は release と debug のどちらも 60 秒の上限に十分収まる (Linux の debug で 0.5 秒の見込み)。整数だけの計算なので、ハッシュまで Linux と同じになる。
2. `shooter-sdl` を `tests-win/gui/shooter_sdl.exe` に作り (U3c が `build-win-tests.sh` の GUI のゲームの一覧に、名前と場所の対 `shooter_sdl:apps/games-core/shooter/gui/sdl` を足す)、`check-cross-artifacts.py` の `GUI_GAMES`・`GUI_REQUIRED_DLLS` (`SDL3.dll`・`vulkan-1.dll`) に足して、次を確かめる。
   - 取り込む DLL: `SDL3.dll` と `vulkan-1.dll` を取り込み、C ランタイムの DLL を取り込まない。ソリティアとチェスの実行ファイルは、この 2 つと `KERNEL32.dll` の 3 つを取り込む (`KERNEL32.dll` はどの Windows の実行ファイルも取り込み、`crt_problem` が要求する)。シューティングも同じ 3 つになる見込み (C ランタイムの DLL はなし)。
   - `vulkan-1.dll` から取り込む関数: どれも、核の関数 (拡張の接尾辞のない名前) か、`VK_KHR_surface`・`VK_KHR_swapchain` の 10 個 (`VULKAN_LOADER_KHR`) のどれかである。それ以外の名前と序数での取り込みは失敗にする。数は決めず、その行に出す (チェスは 91 個)。
   - 音は SDL3 の中なので DLL は増えない。`tests/cross_build.rs` の §9.3 の 3 つの規則の試験は、`apps/**/gui/sdl` と `apps/**/gui/headless` をすべて見るので、規則の検査に足すものはない (U3c は、シューティングの app が見つかることを足した)。
3. 同じ `shooter-gui` のコードを、Linux の画面なし (lavapipe) と Mac の実機 (`shooter_sdl`、名指ししたときだけ) で動かす。Windows の窓・音・入力は未確認と報告する。

**引数は 8 個以下 (§9.1)**: 描くもの 1 つごとに呼ぶ関数は、隊列の敵 (`March`・枠・翅、3 個)、急降下 (翅・`Diver`、2 個)、弾 (絵・`Shot`、2 個)、爆発 (`Burst`、1 個)、自機 (`World`、1 個) と `Game.Font.text` (4 個)。当たりの組ごとの関数は `overlap` (箱 2 つ、2 個) と、弾ごとに敵を探す関数 (`Shot`・隊列・`March`・急降下、4 個)。標本ごとの関数 (`Game.Synth`) は、声 1 つの値 (声、1 個) と混ぜる関数 (声の列、1 個)。`fixedFrame` は 7 個、`runFixedWith` は 8 個 (どちらもフレームに 1 回)。

#### 12.2.2 弾幕シューティング (FEAT-0342、ADR-413)

§12.2.1 と同じ形で作る。ここに書いていない点は §12.2.1 (と、それが従う §12.1.1) に従う。新しいコアなので、コアと再生の app もこの節で決める。U5 の単位の分け方は FEAT-0342 のメモに書く。技術の狙いは 4 つで、これを先にする: 弾の模様を時刻の純粋な関数にする、多数の弾、弾の数に比べて線形の当たりの判定、一番重い場面のフレームの時間。

**半透明が重なる画素の決まり** (§8 の 4 が「U5 の前に決める」とした事。レビューの決定の候補 (b))

- **決定**: CPU の参照の式 (`Game.Test.blend`、§4.5) は **変えない**。代わりに、画素ごとの許しを **その画素の「深さ」`k`** にする。`k` は、その画素で、描く順の一番上の不透明な描くものより後 (上) にある半透明の描くものの数。`k = 0` の画素は許し 0、`k ≥ 1` の画素は許し `k` (色とアルファの各チャネルで `|GPU − 参照| ≤ k`)。
  - 描くもの 1 つの、その画素のテクセルを `x`、色を `t` として、`p = t_a × x_a` が `255 × 255` なら不透明 (深さを 0 に戻す)、0 なら透明 (変えない)、ほかは半透明 (深さに 1 を足す)。`ordered` の順に、その画素を覆う描くものだけを見る (帯の画素は描かないので、いつも `k = 0`)。場面から決め、結果の絵からは決めない (今の `agreement` の混ぜた画素と同じ)。
  - 今の 1 枚だけの場合は、今の規則と同じになる (`k = 1` で許し 1)。今の規則で「混ぜた画素」に数える、半透明の上に不透明が描かれた画素は `k = 0` で、今より厳しい (許し 0)。
- **整数の式** (参照の 1 枚、§4.5 のまま。`round(n / 255) = (n + 127) div 255`、`n ≥ 0`):
  - `s_c = round(t_c × x_c / 255)` (c は赤・緑・青)、`sa = round(t_a × x_a / 255)`。
  - `d'_c = round((s_c × sa + d_c × (255 − sa)) / 255)`、`d'_a = round((255 × sa + d_a × (255 − sa)) / 255)`。
  - フレームの的は 8 ビット (UNORM) で、描くものの間の値は整数。参照も、描くもの 1 つごとに整数に丸めた `d'` を次の描くものの `d` にする (GPU と同じく、描くものの間に 8 ビットの的を通す)。
- **なぜ許し `k` で GPU に合うか** (積み上げの証明):
  - GPU の 1 枚の計算は、浮動小数で `色 × テクスチャ` と `AlphaBlend` をし、8 ビットの的に丸めて書く。Vulkan は、混ぜる計算の精度を「的の成分の精度 (ここでは 8 ビット) 以上」としか決めず、浮動小数から UNORM への変換も「近い 2 つの整数のどちらか」を許す (最も近い方を勧めるだけ)。そのため、どの整数の式も、すべての実装の 1 枚の結果に一致するとは言えない。一致を約束できるのは差の上限だけである。
  - 前提 A (1 枚の差): 同じ下の色 `d` に対し、GPU の 1 枚の結果 `G'(d)` と参照 `R'(d)` の差は各チャネル 1 以下。これは §8 の 4 の「半透明が 1 枚の画素の差は 1 以下」で、`vulkan_sprites` と `game_pixels` が CI (lavapipe) で確かめている前提である。
  - 性質 B (参照は縮む): `|R'(d1) − R'(d2)| ≤ |d1 − d2|`。丸めの前の値の差は `|d1 − d2| × (255 − sa)` で、`(n + 127) div 255` の差は `ceil(|d1 − d2| × (255 − sa) / 255) ≤ |d1 − d2|`。
  - 半透明の 1 枚の後の差 `e' = |G'(G) − R'(R)| ≤ |G'(G) − R'(G)| + |R'(G) − R'(R)| ≤ 1 + e` (A と B)。透明の描くもの (`p = 0`) は、GPU でも参照でも下の色をそのまま残す (`e' = e`)。前提 C (不透明の画素): 不透明の描くもの (`p = 255 × 255`) は、どちらも `t·x / 255` を整数にしたもので、`t·x / 255` は 255 が奇数なのでちょうど半分にならず、半分から `1/510` 以上離れている。最も近い整数に丸める実装なら、浮動小数の誤差があっても参照の `round` と同じ整数になる (`e' = 0`)。Vulkan の仕様は近い 2 つの整数のどちらも許すので、仕様だけではこれを約束しない。これは最も近い整数に丸める実装を前提にしたもので、前提 A と同じく `vulkan_sprites` と `game_pixels` が CI で確かめる (色を掛けた不透明の画素を許し 0 で比べる)。始め (フレームを黒で消した値) は同じ (`e = 0`)。したがって (前提 A と C の下で) 最後の差は `k` 以下。この上限には届く場合がある (レビューのモデルで、3 枚で差 3 の場合が見つかった) ので、許しを `k` より小さくしない。
  - 例 (scratchpad の Python のモデル `blend.py`。参照の式と、各層を正確な有理数で計算して 1 回だけ最も近い整数に丸める「理想の GPU」を比べた。どちらも 8 ビットの的を層の間に通す):
    - 黒 `(0, 0, 0, 255)` の上に、色が白 `(255, 255, 255, 255)` でテクセル `(255, 0, 0, 128)`、続けて `(0, 0, 255, 128)`。1 枚目: `sa = round(255·128/255) = 128`、赤 `round((255·128 + 0·127)/255) = 128`、アルファ `round((255·128 + 255·127)/255) = 255`。2 枚目: 赤 `round((0·128 + 128·127)/255) = round(63.75) = 64`、青 `round(255·128/255) = 128`。結果は `(64, 0, 128, 255)` で、理想の GPU も同じ (深さ 2、差 0)。
    - 下 `(140, 65, 3, 255)`、1 枚目は色 `(255, 255, 255, 125)`・テクセル `(204, 25, 138, 64)`、2 枚目は色 `(255, 255, 255, 69)`・テクセル `(216, 26, 242, 83)` の青のチャネル: 参照は 1 枚目 `sa = round(8000/255) = 31`、`round((138·31 + 3·224)/255) = round(19.41) = 19`、2 枚目 `sa = round(5727/255) = 22`、`round((242·22 + 19·233)/255) = round(38.24) = 38`。理想の GPU は 1 枚目 `sa = 31.373…`、`(138·31.373 + 3·223.627)/255 = 19.61` で 20、2 枚目 `sa = 22.459…`、`(242·22.459 + 20·232.541)/255 = 39.55` で 40。結果は参照 `(154, 57, 38, 255)`、理想 `(154, 57, 40, 255)` で差 2 = 深さ 2 (許しの中)。
    - 同じモデルで、半透明を 1〜4 枚重ねた 4 万の無作為の場合の参照と理想の差の最大は、1 枚で 1、2〜4 枚で 2 (どれも `k` 以下)。レビュー (2026-12-29) は 1〜6 枚の 60 万の無作為の場合を試し、どの差も `k` 以下で、3 枚で差 3 になる場合も見つけた (上限 `k` はちょうどで、緩められない)。
- **選ばなかった案 (a)** (参照を、層ごとに 1 回だけ最後に丸める式 `round((t·x·t_a·x_a + d·255·(255·255 − t_a·x_a)) / 255³)` に変える): 理想の GPU には層ごとに一致するが、Vulkan が許す 8 ビットの精度で混ぜる実装 (CI の lavapipe はその作りでありうる) では 1 枚ごとの差が残るので、重なりの許しはやはり要る。さらに `blend` を変えると、半透明の描くものを持つ `game_pixels` の参照の絵のハッシュと、`Game.Test` を取り込む IR の門のプログラムの IR が変わる。
- **API** (`Game.Test` の末尾に足す。`blend`・`render`・`agreement` は変えない):
  - `data Layered deriving (Eq, Show) { MkLayered Int Int Int Int; }`: 深さ 1 以上の画素の数・一番深い `k`・許しを超えた画素の数・差の最大 (チャネルの差の最大)。
  - `layered : Sc.Atlas -> Sc.Viewport -> Sc.Scene -> I.Picture -> Result String Layered`: `render` の参照と GPU の絵を、画素ごとの深さ `k` を許しにして比べる。画素ごとの関数は `agreement` と同じく `Canvas` の記録で位置と倍率を渡し、引数は 8 個以下 (§9.1)。
  - 合格は「許しを超えた画素の数が 0」。`game_pixels` と各ゲームの `pixels` は今のまま `agreement` を使う (どれも半透明を重ねない)。
- **変わる既存の出力**: なし。`game_pixels` (`tests/cirkalang/run/v010/game_pixels.cirka`) と、ソリティア・チェス・シューティング・ローグライクの画面なしの `pixels` のケース (どれも `0 blended` か 1 枚だけ) の期待の出力は変わらない (`agreement` と `blend` を変えないため)。IR の門で `Game.Test` を取り込むのは `game_test`・`game_pixels`・`game_paced`・`game_run_limit` で、`Game.Test` の末尾に関数を足すだけなので、これらの IR は変わらない (§12.2.1 の「IR の門」の末尾に足す形と同じ。門で確かめる)。門に増えるのは、新しい試験 `game_layers` の release と `#debug` の 2 行だけ。
- **試験** (`tests/cirkalang/run/v010/game_layers.cirka`、`requires: vulkan`): 倍率 1、窓 `20 × 12`、論理 `16 × 8` (上下左右に 2 画素の帯)。絵の集まりは、8 × 8 の 3 枚 (`(255, 0, 0, 128)` の一色・`(0, 0, 255, 128)` の一色・`(0, 255, 0, 255)` の一色)。描くもの (色は白 `(255, 255, 255, 255)`、指定のあるものを除く): 赤を (0, 0)、青を (4, 0) (赤と 4 × 8 が重なる、深さ 2)、緑を (8, 0) (x 8〜11 は青の上に不透明で深さ 0)、青をもう 1 つ (12, 0) に色 `(255, 255, 255, 200)` で (x 12〜15 は緑の上の半透明で深さ 1。右の 4 列は論理の画面の外で切れる。x 0〜3 は赤だけで深さ 1)。出力は `layered` の初めの 3 つの数と、4 つ目 (差の最大) が一番深い `k` 以下か、参照の絵のハッシュ、手で選んだ画素 (深さ 0・1・2 の各 1 つ) の参照の値と、GPU の値がその深さの許しの中か。差の最大と GPU の値そのものは GPU で変わるので、出力に書かない (U5-0 で決めた)。期待は上の規則の Python のモデルで求め、実行から写さない。`Game.Test` の `tests { }` には、深さを数える関数を手で書いた場面 (不透明で 0 に戻る・透明で変わらない・帯は 0) で試す。
- **作る単位**: U5-0 (FEAT-0342 のメモ)。弾幕の絵は、どれも不透明か完全に透明の画素だけで、描くものの色のアルファもいつも 255 なので (下の「絵の集まり」)、弾幕の画素の比較は `agreement` で全体を許し 0 (`0 blended`) のままでよい。U5-0 は、効果と後のゲーム (重なる半透明を描くもの) のために、決まりを先に入れておく単位で、U5a〜U5c はこれに依らない。

**プロジェクト** (`apps/games-core/bullet-hell/`。パッケージの名前は `cirka.toml` の規則 (`-` と `_` で分けた各部分が英字で始まり英数字だけ) に合い、名前空間は `namespace_of` で `BulletHell`・`BulletHellGui` になる。どちらも既存の名前空間と重ならない)

| パス | パッケージ | 中身 |
|---|---|---|
| `bullet-hell/` | ライブラリ `bullet-hell` | 名前空間は `BulletHell`。`BulletHell.Angle` (角度・正弦の表の規則・狙い)・`BulletHell.Units` (副画素・箱・重なり・遊び場の範囲)・`BulletHell.Patterns` (模様と弾の位置の関数)・`BulletHell.Waves` (波のデータと敵の道の関数)・`BulletHell.World` (状態と初めの状態)・`BulletHell.Rules` (1 刻みの規則)・`BulletHell.Setup` (設定の行の読み。2 つの app が共有する)・`BulletHell.Digest` (要約の行・事象の行・ハッシュ)。コアの `test` のブロックもここ |
| `bullet-hell/cui/` | app `bullet-hell-cui` (`bullet-hell` に依存) | 再生の app。モジュールは `Main`・`Replay.Script`・`Replay.Report`。引数は取らない |
| `bullet-hell/gui/` | ライブラリ `bullet-hell-gui` (`bullet-hell` に依存) | 名前空間は `BulletHellGui`。`BulletHellGui.Art`・`BulletHellGui.Look`・`BulletHellGui.Sound`・`BulletHellGui.Play`・`BulletHellGui.Args` (窓の app と `reference` が共有する引数の読み) |
| `bullet-hell/gui/headless/` | app `bullet-hell-headless` (`bullet-hell`・`bullet-hell-gui` に依存) | `Gui.Headless` の `main`。モジュールは `Main`・`Headless.Script`・`Headless.Pixels`・`Headless.Reference`。検証の層を要求する (`Vulkan.options`) |
| `bullet-hell/gui/sdl/` | app `bullet-hell-sdl` (`bullet-hell`・`bullet-hell-gui` に依存) | `Gui.Sdl` の `main`。検証の層を要求しない。Linux ではリンクしない (`tests/build.opts` の `link: no`) |
| `bench/bullet-hell/` | app `bullet-hell-bench` (`bullet-hell`・`bullet-hell-gui` に依存。`bench/chess-step` と同じプロジェクトのベンチ) | 一番重い場面のフレームの時間 (下の「一番重い場面とフレームの時間」) |

- **コアと再生の app が取り込むもの**: Prelude と `Data.String` のほかは `Game.Hash` と、再生の app の `Std.IO`・`Std.Process` だけ。乱数は使わない (模様と波はデータで決まり、同じ入力なら同じ弾が出る。ジャンルの「覚えて避ける」遊び方に合い、`Game.Random` も要らない)。コアの音は事象 (`Note`) で返す。
- 題名は付けず、ジャンルの言葉で呼ぶ (窓の題名は `Bullet Hell`)。自機は折り鶴、敵は小独楽・大独楽・大太鼓 (波 4 の大きな敵)、敵の弾は粒 (小) と菱 (大)、自機の弾は針。どれも自作で、既存の作品の姿・配色・弾の模様・画面の並びをまねない。
- `lib/cirkalang` に足すのは U5-0 の `Game.Test.layered` だけ。正弦の表は U6 の横スクロールのアクション (重力と跳躍で、角度を使わない) が使わないので、コアに置く。

**画面** (論理の画素。原点は左上)

- 論理の解像度は **256 × 320** (縦の画面)。窓の app は **512 × 640** (倍率 2)。
- **遊び場**: `x = 0`〜191、`y = 0`〜319 (192 × 320)。
- **欄**: `x = 192`〜255 (64 × 320)。欄の背景の絵を遊び場のものより後に描くので、遊び場の右の端からはみ出した弾の絵は欄に隠れる (帯ではないので `spriteOf` は切らない)。欄の文 (白、`Game.Font`、1 行 7 字まで、`x = 196`):

| `y` | 文 |
|---|---|
| 8 | `SCORE` |
| 20 | 点数 7 桁 (0 で埋める) |
| 40 | `LIVES` |
| 52 | 残機 (1 桁) |
| 72 | `WAVE` |
| 84 | 波の番号 (0 で埋めない、1〜3 桁) |
| 104 | `BULLETS` |
| 116 | 敵の弾の数 4 桁 (0 で埋める) |

**単位** (§9.2)

- 1 画素 = **256 副画素** (`BulletHell.Units.unit`)。画素は `p >> 8` (算術の右シフト。負は切り捨て: −1 → −1、−257 → −2)。`/` と `%` は 0 へ切るので、画素と位置の計算には使わない。
- 位置はすべて **中心** の副画素。箱は中心からの半分の幅で、`幅 w 画素` の箱は `[c − 128 w, c + 128 w)` (左と上を含み、右と下を含まない)。
- 角度は **1 周 1024** の整数。0 が右 (+x)、256 が下 (+y)、512 が左、768 が上 (画面の y は下向き)。

**正弦の表** (`BulletHell.Angle`。整数だけ)

- 4 分の 1 周の表 `T[i]` (`i` = 0〜256、257 個)、尺度 **16384** (`T[256] = 16384`)。値は次の整数の規則で決める (Bhaskara の有理式の近似を整数にしたもの。どの値も非負なので `div` は切り捨て):
  - `p = i × (512 − i)`、`T[i] = (16384 × 4 × p) div (327680 − p)` (327680 は `5 × 512² / 4`)。
  - 例: `T[0] = 0`、`T[1] = 102`、`T[32] = 3223`、`T[64] = 6284`、`T[128] = 11565`、`T[192] = 15123`、`T[224] = 16065`、`T[255] = 16383`、`T[256] = 16384`。257 個の和は 2677636 (表の全体の試験の値)。真の `16384 sin` との差は最大 26.7 (0.17 %) で、遊びには十分。`T` は真に増える。
  - 表は配列にせず、呼ぶたびに規則で求める (呼ぶのは弾を作るときと狙いのときだけで、1 回に割り算 1 つ。`Data.Array` を取り込まず、整数だけの取り込みの表を小さく保つ)。Python のモデルは同じ整数の式でビットまで同じ値になる (浮動小数を使わない)。
- 対称: `sine a`: `a' = a mod 1024` (負も 0〜1023 に)、`q = a' >> 8`、`r = a' and 255`。`q = 0` は `T[r]`、1 は `T[256 − r]`、2 は `−T[r]`、3 は `−T[256 − r]`。`cosine a = sine (a + 256)`。例: `cosine 384 = −11565`、`sine 768 = −16384`、`cosine 256 = 0`。
- **狙い** `aim dx dy` (弾を撃つ点から自機の中心への副画素の差。結果は 0〜1023):
  1. `dx = dy = 0` なら 256 (真下)。
  2. `ax = |dx|`、`ay = |dy|`、`f i = T[i] × ax − T[256 − i] × ay` (0〜256 で減らない)。
  3. 2 分探索: `lo = 0`、`hi = 256`。`lo < hi` の間 `mid = (lo + hi) div 2`、`f mid ≥ 0` なら `hi = mid`、ほかは `lo = mid + 1`。`i = lo` (`f i ≥ 0` の最小の `i`)。
  4. 近い方: `i = 0` か `−f (i − 1) > f i` なら `q = i`、ほかは `q = i − 1` (等しければ小さい方)。
  5. 象限: `dx ≥ 0`・`dy ≥ 0` は `q`、`dx < 0`・`dy ≥ 0` は `512 − q`、`dx < 0`・`dy < 0` は `512 + q`、`dx ≥ 0`・`dy < 0` は `(1024 − q) mod 1024`。
  - 例 (モデルで確かめた): `aim 1 0 = 0`、`aim 0 1 = 256`、`aim (−1) 0 = 512`、`aim 0 (−1) = 768`、`aim 1 1 = 128`、`aim (−1) (−1) = 640`、`aim 100 1 = 2`、`aim 3 4 = 151`、`aim (−5) 12 = 320`。
  - 積は `16384 × 2^17 = 2^31` 未満 (差は遊び場とその縁の中で `|dx|, |dy| < 2^17`)。

**模様と弾の位置** (`BulletHell.Patterns`。弾の位置は時刻の純粋な関数で、刻みごとに足していかない)

- 弾 `data Bullet { MkBullet Int Int Int Int Int Size; }`: 出た点の x・y (副画素)・出た刻み `t0`・速度 `vx = v × cosine a`・`vy = v × sine a` (副画素 × 16384 / 刻み)・大きさ (`Small` か `Big`)。
- **刻み `t` の位置**: `k = t − t0`、`x = ox + ((vx × k) >> 14)`、`y = oy + ((vy × k) >> 14)`。`>>` は算術の右シフトで、負の積も切り捨てる (例: 下の輪の角度 384 は `−29606400 >> 14 = −1808`、角度 128 は `+1807`)。`k = 0` (出た刻み) は出た点。
- 模様は、1 回の発射 (「斉射」、番号 `j` は 0 から) で出す弾の列 (`i` = 0〜`n − 1` の順) の、角度・速さ・大きさを決める関数。角度は 1024 で割った余り (0〜1023):

| 模様 | データの形 | 弾 `i` の角度 | 速さ |
|---|---|---|---|
| 線 | `Line A V N DV K` | `A` | `V + i × DV` |
| 輪 | `Ring N V ROT K` | `j × ROT + (1024 × i) div N` | `V` |
| 渦 | `Spiral ARMS V TURN K` | `j × TURN + (1024 × i) div ARMS` | `V` |
| 扇 (狙う) | `Fan N HALF V K` | `base + (2i − (N − 1)) × HALF`、`base = aim (自機の x − 出る点の x) (自機の y − 出る点の y)` | `V` |

  - 扇の自機の位置は、その刻みの規則の 2 で動いた後の中心。
  - 範囲 (データと再生の app の `volley` の両方): `A`・`ROT`・`TURN`・`HALF` は 0〜1023、`V` は 64〜960、`Line` の `N` は 1〜16・`DV` は 0〜256 で `V + (N − 1) DV ≤ 960`、`Ring` の `N` は 1〜64、`Spiral` の `ARMS` は 1〜8、`Fan` の `N` は 1〜16、`K` は `small` か `big`。
  - 波 `w ≥ 1` の周回 `L = (w − 1) div 4` では、どの弾の速さも `min(960, 速さ + 32 L)` にする (波 0 は変えない)。
- **消えるとき**: 規則の 5 で、刻み `t` の位置の中心が `x < −2048`・`x ≥ 51200`・`y < −2048`・`y ≥ 83968` (遊び場の外へ 8 画素。弾の絵は大きくて 8 × 8 なので、絵も全部出ている) のどれかなら消す。弾は遊び場の中で出て (下の「データの正しさ」)、`v ≥ 64` で真っすぐ遠ざかる (`k` に対して出た点からの距離が減らない) ので、一度外に出た弾は戻らない。消える刻みは同じ式から決まる (例: 下の `leave` のケース)。
- **境目の数**: `|vx|, |vy| ≤ 960 × 16384 < 2^24`。遊び場の中の点から縁の外までは多くて約 395 画素 (101120 副画素) で、表の近似でも方向の大きさは 0.99 以上なので、弾が消えるのは `k < 1600` (`101120 / (64 × 0.99) + 1`)。積は `2^24 × 2^11 = 2^35` 未満。

**敵の道** (`BulletHell.Waves`。敵の位置も年齢の純粋な関数)

- `data Path { MkPath Int Int Int Int Int Int Int Int; }`: 出る点 `sx`・`sy` (副画素)、入るときの速度 `vx`・`vy`、入る刻みの数 `in`、留まる刻みの数 `hold`、出るときの速度 `wx`・`wy` (副画素 / 刻み)。
- 年齢 `k = t − te` (`te` は敵が出た刻み) の位置: `m = min(k, in)`、`e = max(0, k − in − hold)`、`(sx + vx·m + wx·e, sy + vy·m + wy·e)`。
- 消えるとき: 出る段 (`k > in + hold`) で、中心が `x < −8192`・`x ≥ 57344`・`y < −8192`・`y ≥ 90112` (遊び場の外へ 32 画素) なら、規則の 4 で消す。入る段と留まる段では消さない (出る点は遊び場の外にあってよい)。
- 銃 `data Gun { MkGun Pattern Int Int; }`: 模様・初めの年齢 `start`・間隔 `period`。年齢 `k` が `start ≤ k < in + hold` で `(k − start) mod period = 0` の刻みに、斉射 `j = (k − start) div period` を、その刻みの敵の中心から撃つ。敵 1 つに銃は 3 つまで。
- 敵の種類:

| 種類 | 行の名前 | 絵 | 箱 (画素) | 体力 | 点 |
|---|---|---|---|---|---|
| `SmallTop` | `small top` | 16 × 16 | 12 × 12 | 3 | 100 |
| `BigTop` | `big top` | 24 × 24 | 20 × 20 | 30 | 1000 |
| `Drum` | `drum` | 32 × 32 | 28 × 28 | 300 | 10000 |

**波のデータ** (`BulletHell.Waves`、ソースの表。波 `w ≥ 1` の設計の波は `d = (w − 1) mod 4`。位置は画素で書き、ソースでは × 256 の副画素にする。速度は副画素 / 刻み。銃は `模様 (start/period)`)

| `d` | 刻み `at` | 種類 | 出る点 | 入る速度 | `in` | `hold` | 出る速度 | 銃 |
|---|---|---|---|---|---|---|---|---|
| 0 | 0 | 小独楽 | (48, −16) | (0, 512) | 40 | 120 | (0, −512) | `Fan 3 16 384 small` (40/40) |
| 0 | 0 | 小独楽 | (96, −16) | (0, 512) | 40 | 120 | (0, −512) | 同じ |
| 0 | 0 | 小独楽 | (144, −16) | (0, 512) | 40 | 120 | (0, −512) | 同じ |
| 0 | 150 | 小独楽 | (32, −16) | (0, 512) | 48 | 120 | (−512, 0) | `Line 256 256 4 64 small` (48/30) |
| 0 | 150 | 小独楽 | (96, −16) | (0, 512) | 48 | 120 | (0, −512) | 同じ |
| 0 | 150 | 小独楽 | (160, −16) | (0, 512) | 48 | 120 | (512, 0) | 同じ |
| 1 | 0 | 大独楽 | (96, −24) | (0, 384) | 64 | 240 | (0, −384) | `Ring 24 320 7 big` (64/48) |
| 1 | 60 | 小独楽 | (−16, 120) | (512, 0) | 32 | 90 | (−512, 0) | `Fan 5 24 448 small` (32/45) |
| 1 | 60 | 小独楽 | (208, 120) | (−512, 0) | 32 | 90 | (512, 0) | 同じ |
| 2 | 0 | 大独楽 | (64, −24) | (0, 512) | 48 | 300 | (0, −512) | `Spiral 3 320 37 small` (48/4) |
| 2 | 0 | 大独楽 | (128, −24) | (0, 512) | 48 | 300 | (0, −512) | `Spiral 3 320 987 small` (48/4) |
| 2 | 120 | 小独楽 | (−16, 200) | (512, 0) | 24 | 120 | (−512, 0) | `Fan 1 0 512 small` (24/20) |
| 2 | 120 | 小独楽 | (208, 200) | (−512, 0) | 24 | 120 | (512, 0) | 同じ |
| 3 | 0 | 大太鼓 | (96, −32) | (0, 256) | 128 | 1200 | (0, −256) | `Ring 32 256 9 small` (128/24)、`Fan 7 20 512 big` (140/60)、`Spiral 4 384 23 small` (128/6) |

- **波 0** (試しの波、遊びでは来ない。設定の行 `wave 0` だけで始まる。一番重い場面を作る): 刻み 0 に大太鼓を 4 つ、出る点 (48, 80)・(144, 80)・(48, 200)・(144, 200)、速度 (0, 0)、`in` 0、`hold` 1000000000、出る速度 (0, 0)、銃は `Ring 64 192 5 small` (0/8)。速さは周回で変えない。
- **データの正しさ** (`BulletHell.Waves` の試験が、波 0 と設計の波 0〜3、周回 0〜249 (波 999 まで) のすべてで確かめる): 留まる点 (`sx + vx·in`, `sy + vy·in`) が遊び場の中 (0〜191, 0〜319 画素)、どの銃も `start ≥ in`、模様の範囲 (上)、周回の後の速さが 64〜960、`|vx|, |vy|, |wx|, |wy| ≤ 512`、出る点が敵の縁の中、`hold ≥ 1`、波 0 のほかは出る速度が 0 でない (いつか消える)、銃は 3 つまで。

**状態** (`BulletHell.World`。すべて `Int` と、その記録と列)

- `data Player { MkPlayer Int Int Int Int Bool; }`: 中心の x・y (副画素)・連射の待ち (刻み)・無敵の残り (刻み)・低速 (最後の刻みで低速を押していたか。当たりの点を描く)。
- `data Shot { MkShot Int Int Int; }`: x・出た y `y0`・出た刻み `t0`。刻み `t` の y は `y0 − 2048 (t − t0)` (自機の弾も時刻の関数)。
- `data Enemy { MkEnemy Kind Int Int Path (List Gun); }`: 種類・出た刻み `te`・体力・道・銃。
- `data Burst { MkBurst Int Int Int; }`: 爆発の中心 (画素) と残りの刻み (16 から)。多くて 32 で、33 個目を足すときは一番古いもの (列の先頭) を除く。
- `data Phase { Playing; Over; }` と `timer` (`Over` で経った刻み、120 で止まる)。
- `data WaveState { InWave Int; Gap Int; }`: 波の中 (波の時計 `wt`) か、次の波までの残り。
- `data World`: 段階・`timer`・刻みの数・波の番号・`WaveState`・点数・残機・捨てた弾の数・幽霊の当たりの数・自機・自機の弾・敵・敵の弾・爆発・設定 (`ghost`・`quiet`・`empty`)・次の刻みに強いる `place` と `volley` (再生の app の試験の道具、台本の順)・前の刻みの押下 (押した印を作るため)。
- `data Start { MkStart Int Int Int Int Int Bool Bool Bool; }`: 波・残機・点数・自機の x・y・`ghost`・`quiet`・`empty` (`BulletHell.Setup` が設定の行から作る。既定は 1・3・0・24576・71680・`False`・`False`・`False`)。
- `start : Start -> World`: `Playing`、`timer` 0、刻み 0、その波の `InWave 0` (事象なし)、自機は位置・待ち 0・無敵 0・低速なし、弾・敵・爆発なし、捨てた数と幽霊の当たり 0。

**入力**: `data Pad { MkPad Int Int; }`: 押している動作と、この刻みで押した動作のビットの集合。左 (1)・右 (2)・上 (4)・下 (8)・発射 (16)・低速 (32)。焦点を失った取り消しは、離したのと同じ。

**1 刻みの規則** (`BulletHell.Rules.step : Pad -> World -> (World, List Note)`。`t` はこの刻みの前の刻みの数。この順に行い、事象は起きた順)

1. **入力**: `held` と `pressed`。
2. **自機** (`Playing` だけ):
   - 無敵の残りが 1 以上なら 1 を引く。
   - `dx` = 右 − 左、`dy` = 下 − 上 (押していれば 1)。速さ `s` は、`dx ≠ 0` かつ `dy ≠ 0` (斜め) なら 362 (低速 181)、ほかは 512 (低速 256)。x を `clamp(2048, 47104, x + s·dx)`、y を `clamp(2048, 79872, y + s·dy)` (中心が 8〜184 画素・8〜312 画素。絵 16 × 16 が遊び場に収まる)。低速の印を、低速を押しているかにする。
   - 発射: 待ちが 1 以上なら 1 を引く。次に、発射を押していて待ちが 0 なら、自機の弾を 2 つ `(x − 1280, y − 2048, t)`・`(x + 1280, y − 2048, t)` の順に足し、待ちを 4 にする (`Fired`)。押し続けると 4 刻みごと (0, 4, 8, …)。
3. **自機の弾と爆発** (どの段階でも): 刻み `t` の y が `y + 1024 ≤ 0` (箱の下端が遊び場の上の縁より上) の弾を消す。爆発の残りから 1 を引き、0 なら消す。この刻みに足した弾は `k = 0` で消えない (`y0 ≥ 0`)。
4. **波と敵** (`Playing` だけ):
   - `empty` でなければ: `InWave wt` なら、その波のデータで `at = wt` の行の敵を、表の順に足す (`te = t`、体力は種類のもの)。続けて `wt` に 1 を足す。`Gap g` なら、`g > 1` は `g − 1`、`g = 1` は次の波 `w' = min(999, w + 1)` を始める (`WaveStart w'`。`InWave 0` にして、`at = 0` の行を足し、`wt = 1`)。
   - 強いる `place` (台本の順): 動かない敵 (道は出る点がその位置、速度 0、`in` 0、`hold` 1000000000、出る速度 0) を、銃なしで足す。
   - 敵は多くて 32 で、それを超えて足す敵は足さない (事象なし)。
   - 出る段で縁の外に出た敵を消す (事象なし)。
5. **敵の弾**:
   - (どの段階でも) 刻み `t` の位置が外の弾を消す (上の「消えるとき」)。
   - (`Playing` だけ) 撃つ: まず強いる `volley` (台本の順)、次に `quiet` でなければ敵の銃 (敵の列の順、各敵の銃の順)。斉射の弾を `i` の順に、`(出る点, t, v·cosine a, v·sine a, 大きさ)` で列の後に足す。弾の数が **1024** (上限) なら、その弾は足さず、捨てた数に 1 を足す (事象なし)。
6. **当たり** (`Playing` だけ、この順):
   1. 自機の弾と敵: 自機の弾の列の順に、重なる最初の敵 (敵の列の順) を探す。あれば弾を消し、敵の体力から 1 を引く。0 になったら敵を消し、点数を `min(9999999, 点数 + 点)` にし、爆発を敵の中心 (画素) に足す (`Defeated 種類 点`)。
   2. 自機と敵の弾・敵の体: 無敵の残りが 0 なら、自機の箱が敵の弾のどれか、または敵の体のどれかと重なるかを見る。重なれば:
      - `ghost` のときは、幽霊の当たりの数に 1 を足すだけ (ほかは何も変えない。一番重い場面の測りで、判定の費用を残すため)。
      - ほかは、残機から 1 を引き (`PlayerHit 残機`)、敵の弾をすべて消し、無敵の残りを 120 にし、爆発を自機の中心 (画素) に足し、自機の中心を (24576, 71680) に戻す (設定の位置ではない)。残機が 0 なら `Over` (`timer` 0、`GameOver`) にし、敵と自機の弾も消す。
7. **波の進み** (`Playing` で `empty` でないとき): `InWave wt` で、`wt` (規則の 4 で足した後) がその波の `at` の最大より大きく、敵がいなければ (`place` の敵も数える)、`WaveClear w` を出し、`Gap 90` にする。次の波は、この刻みの 90 刻み後の刻みで始まる (規則の 4)。
8. **終わりと始め直し** (この刻みの**初め**の段階が `Over` のとき): `timer ≥ 120` で発射を押した (`pressed`) なら始め直す: 点数 0・残機 3・波 1 の `InWave 0`・自機は (24576, 71680)・待ち 0・無敵 0・低速の印なし・`timer` 0 (`start` と同じ)、弾・敵・爆発なし、`Playing` (`Restarted`、`WaveStart 1`)。捨てた数と幽霊の当たり、設定は続ける。ほかは `timer = min(120, timer + 1)`。最後に刻みの数に 1 を足す。

- 事象 `data Note` と、再生の app の行 (`BulletHell.Digest.noteText`) と合図:

| 事象 | 行 | 合図 |
|---|---|---|
| `Fired` | なし (行を出さない。4 刻みごとに出るので、行は要約の `shots` で見る) | 0 |
| `Defeated k p` | `defeated KIND for P` (`KIND` は種類の行の名前) | 小独楽・大独楽は 1、大太鼓は 6 |
| `PlayerHit n` | `hit, lives N` | 2 |
| `WaveStart w` | `wave W start` | 3 |
| `WaveClear w` | `wave W clear` | 4 |
| `GameOver` | `game over` | 5 |
| `Restarted` | `restart` | なし |

**当たり** (`BulletHell.Units`)

- `overlap a b` は §12.2.1 と同じ (左と上を含み右と下を含まない。辺が接するだけは当たらない)。箱は中心と半分の幅 (副画素):

| もの | 箱 (画素) | 半分の幅 (副画素) |
|---|---|---|
| 自機 | 3 × 3 (中心の点) | 384 × 384 |
| 粒 (小) | 3 × 3 | 384 × 384 |
| 菱 (大) | 5 × 5 | 640 × 640 |
| 自機の弾 (針) | 4 × 8 | 512 × 1024 |
| 小独楽・大独楽・大太鼓 | 12・20・28 の正方形 | 1536・2560・3584 |

- **弾の数に比べて線形**: 1 刻みの箱の判定は、敵の弾と自機で多くて `B` 回 (最初に当たれば止める。無敵の間はしない)、敵の体と自機で `E` 回、自機の弾と敵で多くて `S × E` 回。`S ≤ 20` (下)、`E ≤ 32` で、どちらも弾の数 `B` に依らない定数なので、全体は `O(B)`。敵の弾が当たりうるのは自機 1 つだけなので、格子も整列も要らない (格子が要るのは、多数の弾と多数の的の組のとき)。
  - 自機の弾の数の上限: 出た y は `≤ 79872 − 2048`、消えるのは `k = 39` (`77824 − 2048 k + 1024 ≤ 0`) までなので、生きている年齢は 0〜38 で、4 刻みごとの斉射は多くて 10 組、20 発。
- **すり抜けない**: §12.2.1 と同じく、1 刻みの相対の動き (軸ごと) が、その軸の 2 つの箱の長さの和より **真に小さい** ことを、すべての組で保つ。弾の軸ごとの動きは `ceil(|vx| / 16384) ≤ v ≤ 960`、自機は軸ごとに 512 以下、敵はデータで 512 以下。

| 組 | 最大の相対の動き (副画素) | 長さの和 (副画素) |
|---|---|---|
| 粒と自機 | 960 + 512 = 1472 | (3 + 3) × 256 = 1536 |
| 菱と自機 | 1472 | (5 + 3) × 256 = 2048 |
| 敵の体と自機 | 512 + 512 = 1024 | (12 + 3) × 256 = 3840 |
| 自機の弾と敵 (縦) | 2048 + 512 = 2560 | (8 + 12) × 256 = 5120 |
| 自機の弾と敵 (横) | 0 + 512 | (4 + 12) × 256 = 4096 |

  - 斜めに動く組では、この条件で、相手の箱の **中心を通る** 真っすぐな道は必ずどこかの刻みで重なる (道の両端がどちらも外なら、軸ごとの動きのどれかが長さの和以上になる)。角をかすめるだけの道は、外れることがある (区間を掃く判定はしない。§12.2.1 の軸に沿った動きの保証を、斜めにはこの形で書く)。
- **単体の試験** (`BulletHell.Units`・`Patterns`・`Angle`・`Rules` の `test`。値は下のケースと同じで、手で導いた):
  - 4 辺 × (接する・1 副画素重なる) を、自機と粒・自機と菱・自機の弾と小独楽で。
  - 位置: `k = 0` は出た点、負の積の切り捨て (輪の角度 384 で −1808、128 で +1807)。
  - 消える: 上へ `y = 2048` から 256 で `k = 16` は残り (`−2048` は外ではない)、`k = 17` で消える。右へ `x = 49144` から 257 で `k = 7` (50943) は残り、`k = 8` (51200) で消える (`x` は volley の範囲 0〜49151 の中から始める)。
  - 上限: 1024 個目は足し、1025 個目は捨てて数える。1 つの斉射の中では `i` の小さいものから足す。
  - 狙いの例 (上) と、`aim 0 0 = 256`。
  - 速い弾: 速さを 1536 にした仮の規則では、粒が自機の上で接する位置 (`y + 384 = 自機の y − 384`) から次の刻みで下で接する位置へ動き、どちらでも当たらないこと。本物の上限 960 ではその間の刻みで当たること。
  - 表: `T` の例の値と 257 個の和、`T` が真に増えること、`sine` の 4 つの象限の対称。

**点数・残機・波・終わり** (どの数にも上限がある)

- 点: 小独楽 100・大独楽 1000・大太鼓 10000。点数は 9999999 で止まる (7 桁)。残機は 3 から (設定で 1〜9)。増えない。
- 波は 999 で止まる (波 999 の後は波 999 を繰り返す)。
- 終わり: 残機が 0 (`GameOver`)。`Over` は 120 刻みの後、発射を押すと波 1 から始め直す。

**あふれ** (`Int` は 64 ビットで、`+`・`−`・`×` はラップする。ラップには頼らず、どの値も `2^62` より十分小さく保つ)

- 点数 ≤ 9999999、波 ≤ 999、残機 ≤ 9、`timer` ≤ 120、`Gap` ≤ 90、敵 ≤ 32、自機の弾 ≤ 20、爆発 ≤ 32、敵の弾 ≤ 1024。
- 位置: 自機は 2048〜79872、敵は縁 (32 画素) の中 (出る段は縁を出た刻みで消える。`place` の位置も縁の中に限る)、弾は 8 画素の縁を出た刻みで消える。どれも `|p| < 2^17`。
- 弾の積は `2^35` 未満 (上)。狙いの積は `2^31` 未満。
- 捨てた弾の数: 1 刻みの斉射は多くて 32 敵 × 3 銃 × 64 発 + 強いる `volley` (台本の 1 行に 1 つ) で、再生の app の 1000 万刻みでも `2^62` よりずっと小さい。窓の app で 1 年回しても 60 × 3600 × 24 × 365 × 6144 ≈ 1.2 × 10^13。幽霊の当たりは 1 刻みに 1 まで。
- 刻みの数: 1 刻みに 1。ハッシュは §12.2.1 と同じ (`h < 2^32`、積は `2^57` 未満)。

**敵の弾の上限: 1024** (U1b のベンチと 1 フレームの予算から)

- 1 フレームの描くものは多くて `B + 156` (背景 1・星 12・敵 32・自機の弾 20・自機 1・爆発 32・当たりの点 1・欄の背景 1・欄の文 36・帯 1・帯の文 19)。上限 1024 で 1180。
- U1b のベンチ (§8 の 9、CI の lavapipe) の 5000 個の値から、描くもの 1 つあたり、場面からスプライトまでと `setSprites` の合計が中央値 0.727・最大 1.017 マイクロ秒。弾 1 つの更新 (位置 2 つの積・縁の判定・自機の箱との判定・列の作り直し) は測っていないので、多めに 0.5 マイクロ秒と見る。
- 上限 `B` は、次の 2 つを満たす最大の 2 の冪にした:
  1. 描くもの `B + 156` が `Game.Run.setup` の既定の上限 4096 以下 (上限を上げない): `B ≤ 3940` で 2048 まで。
  2. CI での 1 フレームの最大の見積もり `(B + 156) × 1.017 + 0.5 B` マイクロ秒が、目安の 8 ミリ秒 (§13) の 4 分の 1 の 2000 以下: `B ≤ 1213` で 1024。4 分の 1 にした理由は、Mac の実機と CI の違い・測っていない描画の提出・画面なしのケースの debug と valgrind の時間 (下) の余裕。
- 上限 1024 での見積もり: CI で 1 フレームの中央値約 1.4 ミリ秒・最大約 1.7 ミリ秒 (描画は含まない)。測った値で直す (下の「一番重い場面とフレームの時間」)。
- 上限を超える弾は、規則の 5 のとおり捨てて数える (`dropped`)。遊びの波 (0〜3) は上限に届かない見込み (大太鼓の波で、生きている弾は 1 刻みに約 2 発出て約 200 刻み生きるので、約 400)。上限に届くのは試しの波 0 だけ。

**共通の層**: §12.2.1 のモジュール (`Game.Hash`・`Game.Step`・`Game.Synth`・`Game.Input` のキーとパッド・`Game.Script` のキーとパッドの命令・`Game.Run` の `runFixed`・`runFixedWith`・`Game.Test` の 3 通りの試験の道具) をそのまま使う。足すのは U5-0 の `Game.Test.layered` だけ (上)。IR の門は、U5-0 で `game_layers` の 2 行が増えるほかは変わらない (U5a〜U5c は `lib/cirkalang` を変えず、新しい app と `bench/bullet-hell` (プロジェクトのディレクトリなので門の対象外) が増えるだけ)。

**再生の app** (`bullet-hell-cui`。Vulkan なし・`Float` なし・時刻なし・乱数なし)

- 台本 (標準入力。行・空白・注釈・数の語 (18 字まで) と 1000 万刻みの上限は §12.2.1 と同じ):
  - **設定の行** (最初の命令より前だけ。同じ語が 2 度あれば後のもの。`BulletHell.Setup` が読み、画面なしの app も同じものを使う): `wave N` (0〜999、既定 1)、`lives N` (1〜9、既定 3)、`score N` (0〜9999999、既定 0)、`at X Y` (自機の中心の副画素、X 2048〜47104・Y 2048〜79872、既定 24576 71680)、`ghost` (自機が当たっても残機を引かず、幽霊の当たりを数える)、`quiet` (敵の銃が撃たない。強いた `volley` は撃つ)、`empty` (波を動かさない: 敵は `place` のものだけで、波を越えない)。再生の app だけの設定 `every N` (0〜10000000、既定 0)。
  - **命令**:

| 命令 | 刻み | 中身 |
|---|---|---|
| `hold ACTIONS [N]` | N (既定 1) | `ACTIONS` は `L`・`R`・`U`・`D`・`F`・`S` (左・右・上・下・発射・低速) の 1 字以上の並び (順は問わず、重なりも可) か `-`。押したまま `N` 刻み (0 以上) |
| `repeat N C1; C2; …` | N × (各命令の刻み) | §12.2.1 と同じ規則 |
| `show` | 0 | 要約の行 |
| `bullets` | 0 | `bullets at S: N` の行と、敵の弾ごとに `bullet I: X,Y (XS,YS)` (`I` は列の順に 0 から。位置は最後の刻み `S − 1` のもの。`S = 0` なら弾はない) |
| `place KIND X Y` | 0 | 次の刻みの規則の 4 で、動かない敵を足す。`KIND` は `small`・`big`・`drum`、`X` −8192〜57343・`Y` −8192〜90111 (敵の縁の中) |
| `volley X Y J PATTERN ARGS KIND` | 0 | 次の刻みの規則の 5 で、点 `(X, Y)` (遊び場の中: X 0〜49151・Y 0〜81919) から斉射 `J` (0〜1000000) を撃つ。`PATTERN ARGS` は `line A V N DV`・`ring N V ROT`・`spiral ARMS V TURN`・`fan N HALF V` (範囲は上の「模様」)、`KIND` は `small`・`big` |

  - 刻みの入力: 刻み `i` の `held` はその刻みの動作、`pressed` は `held` のうち刻み `i − 1` で押していなかった動作 (最初の刻みは何も押していない)。
  - 台本を全部読んで誤りがないことを確かめてから、刻みを進める。
- **出力** (標準出力):
  - 事象: `step S: <事象の行>` (`Fired` は出さない)。
  - 要約 (`show` と `every`): `at S: wave W, phase P, score C, lives L, player X,Y (XS,YS), inv I, enemies E, bullets B, shots A, dropped D, ghost hits G` (`P` は `playing`・`over`、`X,Y` は自機の中心の画素)。`every` の行はその刻みの事象の行の後。
  - 最後に `end: steps S, wave W, score C, lives L, phase P, dropped D, hash H`。
- **ハッシュ** (`BulletHell.Digest.hash`): `Game.Hash.fnvInts` に、次の値をこの順に渡す。
  1. 刻みの数、段階 (0 `playing`・1 `over`)、`timer`、波、波の状態 (0 `InWave`・1 `Gap`) とその数、点数、残機、捨てた弾の数、幽霊の当たりの数、前の刻みの押下のビット。
  2. 自機の x・y・待ち・無敵の残り・低速 (0/1)。
  3. 自機の弾の数と、各々の x・`y0`・`t0`。
  4. 敵の数と、各々の種類 (0 小独楽・1 大独楽・2 大太鼓)・`te`・体力・道の 8 つの値・銃の数・各銃の 8 つの値 (模様の番号 (0 線・1 輪・2 渦・3 扇)、その 4 つの数 (`Line` は `A V N DV`、`Ring` は `N V ROT 0`、`Spiral` は `ARMS V TURN 0`、`Fan` は `N HALF V 0`)、大きさ (0 小・1 大)、`start`・`period` の順で 8 つ)。
  5. 敵の弾の数と、各々の `ox`・`oy`・`t0`・`vx`・`vy`・大きさ。
  6. 爆発の数と、各々の x・y・残り。
  - 設定 (`ghost`・`quiet`・`empty`) と強いる命令の待ちは入れない。Python のモデルは同じ値の列を作り、`n mod 2^64` のバイトにかける。
- **誤り** (`script line N: <理由>` を標準出力に 1 行、終了コード 2、何も動かさない):
  - `unknown command X`、`X must come before the first command`
  - `usage: wave N (0 to 999)`・`usage: lives N (1 to 9)`・`usage: score N (0 to 9999999)`・`usage: at X Y (X is 2048 to 47104, Y is 2048 to 79872)`・`usage: ghost`・`usage: quiet`・`usage: empty`・`usage: every N (0 to 10000000)`
  - `usage: hold ACTIONS [N] (ACTIONS of L, R, U, D, F and S, or -)`・`usage: repeat N C1; C2; ...` (中の空の命令と設定の語も)・`usage: show`・`usage: bullets`・`usage: place KIND X Y (KIND is small, big or drum)` (語の数・種類・範囲のどれの誤りも)・`usage: volley X Y J PATTERN ARGS KIND` (語の数・模様の名前・範囲・大きさのどれの誤りも、この 1 つの文)
  - `the script has more than 10000000 steps`
  - 引数があれば `usage: bullet-hell-cui < SCRIPT` と終了コード 2 (`argCount`。`Std.Env` は取り込まない)。
- **Windows と arm64 でも同じ出力になる理由**: §12.2.1 と同じ (整数だけ、`sdiv`・`srem`・`ashr`、0 での割り算なし: 割るのは表の規則の分母 `327680 − p ≥ 262144` と斉射の `div N`・`div ARMS` (1 以上) と `mod period` (1 以上) だけ。乱数・時刻・環境変数を読まない)。
  - **静的な確かめ** (U5a): `tests/cross_build.rs` の `the_bullet_hell_replay_uses_integers_only` が、`apps/games-core/bullet-hell/src/**`・`bullet-hell/cui/src/**` と `lib/cirkalang/game/Game/Hash.cirka` が注釈の外に `Float`・`toFloat`・`floor`・`Std.Random`・`Std.Time`・`Std.Env`・`Cap Clock`・`Gui`・`Vulkan`・`Game.Random`・`Data.Array` を持たず、`import` が許した表 (`Data.String`・`Game.Hash`・`BulletHell.*`・`Replay.*`、再生の app の `Std.IO`・`Std.Process`) の中だけであることを確かめる。シューティングの確かめる関数を、ゲームごとの許す表を引数に取る形に広げて使う (シューティングの試験の挙動は変えない)。`tests/targets.rs` の `the_bullet_hell_replay_has_no_floating_point_on_aarch64` (U5c) は、シューティングのものと同じ作り方と禁止 (命令と `@llvm.*.f32/f64` の呼び出し) で、`apps/games-core/bullet-hell/cui` を見る。作った形: シューティングの検査を、検査器の植えた違反の試験 (`float_checker_on_planted_violations`) と、ゲームの名前を取る `replay_float_check` に分け、2 つの試験が共有する。
- **x86-64 と arm64 の一致の確かめ方**: §12.2.1 と同じ。Linux x86-64 は apps のハーネス、Windows は U1b-4 の仕組み (U5a が `check-cross-artifacts.py` の `CUI_GAMES` に `bullet-hell` を足す。実行ファイルは `bin/bullet-hell_cui.exe`・`bin/bullet-hell_cui-debug.exe`、マニフェストの行は `bullet-hell_cui-<ケース>`)、macOS arm64 は `scripts/mac-gui-smoke.sh` の名前 `bullet_hell_replay` (U5c。名指ししたときだけ、`shooter_replay` と同じ手順で `cui/tests/cases/` を比べ、`results/bullet_hell_replay.tsv`)。

**GUI** (`bullet-hell-gui`)

- `BulletHellGui.Play`:
  - 状態は `BulletHell.World` と、最後の刻みの事象。`update` は割り当てから `Pad` (`held = heldMask`、`pressed = pressedMask`) を作り、`BulletHell.Rules.step` を 1 回。合図は事象の順に `PlaySound` (上の表の番号。合図のない事象は飛ばす)。`view` は `BulletHellGui.Look.scene`。
  - `bulletHell : Start -> Def Play`: 解像度 256 × 320。`init` の引数 (シード) は使わない (`Start` から始める)。`stepConfig` は `Step.defaultConfig`。
  - `bindings : List Binding` (1 つの元は 1 つの動作だけに結ぶ。スティックの不感帯 250・閾値 500):

| 動作 (番号) | キー (スキャンコード) | パッドのボタン | 軸 |
|---|---|---|---|
| 左 (0) | `scanLeft` (80)・`scanA` (4) | `padDpadLeft` (13) | `AxisLow axisLeftX` |
| 右 (1) | `scanRight` (79)・`scanD` (7) | `padDpadRight` (14) | `AxisHigh axisLeftX` |
| 上 (2) | `scanUp` (82)・`scanW` (26) | `padDpadUp` (11) | `AxisLow axisLeftY` |
| 下 (3) | `scanDown` (81)・`scanS` (22) | `padDpadDown` (12) | `AxisHigh axisLeftY` |
| 発射 (4) | `scanSpace` (44)・Z (29) | `padSouth` (0) | `AxisHigh axisRightTrigger` |
| 低速 (5) | 左の Shift (225)・右の Shift (229) | `padEast` (1)・`padRightShoulder` (10) | `AxisHigh axisLeftTrigger` |

  - 台本で押せない Z と Shift は、事象を作る単体の試験で確かめる (§12.1.3 のレビューの決定 2 と同じ。`Game.Script` にキーの名前を足さない)。画面なしのケースは低速を `pad east` で押す。
- `BulletHellGui.Sound`: `bank` (合図の番号の順)。どれも自作の短い音 (U5b のレビューで、聞き覚えのある旋律でないことを確かめる)。

| 合図 | 音 |
|---|---|
| 0 発射 | `Plays (MkEffect 0 (Square 2) 96 90 24 1200 32)` |
| 1 小独楽・大独楽を倒した | `Plays (MkEffect 1 Noise 96 84 24 4800 96)` |
| 2 当たった | `Plays (MkEffect 1 Noise 72 48 48 24000 128)` |
| 3 波の始め | `Tune` 72/2・76/2・79/2・84/4 (高さ/刻み) |
| 4 波を越えた | `Tune` 79/2・77/2・79/2・84/6 |
| 5 終わり | `Tune` 67/4・63/4・60/8 |
| 6 大太鼓を倒した | `Plays (MkEffect 2 Triangle 48 36 96 28800 128)` |

**絵の集まり** (`BulletHellGui.Art`。`packAtlas 256` でこの順に詰める。絵はすべて不透明か完全に透明で、色のアルファは 255。描くものの色のアルファもいつも 255 (大太鼓の色を変える `tinted` もアルファ 255)。混ぜる画素はないので、画素の比較は `agreement` で全体を許し 0 (§8 の 4)。重なる弾も不透明なので、後に描いたものがそのまま残る)

| 番号 | 絵 | 大きさ | 絵の集まりの中 (Python で §4.5 の詰め方を写して求めた) |
|---|---|---|---|
| 0〜94 | 字形 (`Game.Font`、空白が 0) | 8 × 8 | 1 棚に 28 字。94 は (90, 27) |
| 95 | 自機 (折り鶴) | 16 × 16 | (99, 27) |
| 96 | 当たりの点 | 3 × 3 | (116, 27) |
| 97 | 自機の弾 (針) | 4 × 8 | (120, 27) |
| 98 | 粒 (小) | 6 × 6 | (125, 27) |
| 99 | 菱 (大) | 8 × 8 | (132, 27) |
| 100 | 小独楽 | 16 × 16 | (141, 27) |
| 101 | 大独楽 | 24 × 24 | (158, 27) |
| 102 | 大太鼓 | 32 × 32 | (183, 27) |
| 103 | 爆発 | 16 × 16 | (216, 27) |
| 104 | 星 `(200, 200, 220)` | 1 × 1 | (233, 27) |
| 105 | 帯 (縁 2 画素 `(200, 160, 72)`、中 `(24, 20, 48)`) | 160 × 24 | (0, 60) |
| 106 | 欄の背景 (左の 2 列 `(200, 160, 72)`、ほか `(28, 24, 44)`) | 64 × 320 | (161, 60) |
| 107 | 遊び場の背景 `(12, 12, 30)` | 192 × 320 | (0, 381) |

- 絵の集まりは **256 × 701** (Vulkan の最小の保証 4096 より小さい)。星・帯・欄・遊び場は、同じ色の文字を並べた行を関数で作る。
- パレット (文字 → 色、アルファ 255。`.` は透明): 折り鶴 `w` `(236, 236, 244)`・`g` `(150, 160, 190)`・`r` `(220, 60, 70)`。当たりの点 `r` `(255, 64, 64)`・`w` `(255, 255, 255)`。針 `n` `(200, 240, 255)`・`c` `(255, 255, 255)`。粒 `o` `(255, 120, 60)`・`y` `(255, 236, 180)`。菱 `b` `(90, 140, 255)`・`c` `(220, 235, 255)`。小独楽 `t` `(200, 90, 40)`・`s` `(250, 210, 90)`・`k` `(60, 40, 30)`。大独楽 `t` `(60, 130, 90)`・`s` `(230, 230, 140)`・`k` `(40, 40, 40)`。大太鼓 `d` `(150, 60, 40)`・`m` `(235, 215, 170)`・`k` `(40, 30, 30)`・`y` `(220, 180, 70)`。爆発 `x` `(255, 200, 96)`・`y` `(255, 255, 200)`。
- 文字の行 (名前・幅・高さの後に行。U5b はこれをソースに写す。独楽・太鼓・爆発の行は scratchpad の Python で円と扇形から一度だけ作り、ここに固定した。小独楽は、半径とともに曲がる 4 枚の羽根で、左右が対称でない (`FlipX` で 72 画素が変わり、回って見える)。爆発は上下左右に対称なので反転しない):

```
crane 16 16
.......rr.......
.......ww.......
......wwww......
......wggw......
.....wwggww.....
w....wwggww....w
ww..wwwggwww..ww
wwwwwwwggwwwwwww
.wwwwwwggwwwwww.
..wwwwwggwwwww..
....wwwggwww....
......wggw......
......wggw......
.....ww..ww.....
....ww....ww....
................
core 3 3
.r.
rwr
.r.
needle 4 8
.cc.
.cc.
nccn
nccn
nccn
nccn
.nn.
.nn.
grain 6 6
.oooo.
oyyyyo
oyyyyo
oyyyyo
oyyyyo
.oooo.
diamond 8 8
...bb...
..bccb..
.bccccb.
bccccccb
bccccccb
.bccccb.
..bccb..
...bb...
smalltop 16 16
.......tt.......
....tttttttt....
...ttsssttttt...
..tsssssstttst..
.tttttttssttstt.
.ttttttttsttsst.
.tttssskksttsst.
tttsstkkkkttsstt
ttssttkkkktssttt
.tssttskksssttt.
.tssttstttttttt.
.ttsttssttttttt.
..tstttsssssst..
...tttttssstt...
....tttttttt....
.......tt.......
bigtop 24 24
..........kkkk..........
.......kkkkttkkkk.......
.....kkttttttttttkk.....
....kkttttttssssttkk....
...kktttttttsssssstkk...
..kktttttttsssssssttkk..
..ktssttssstsssssttttk..
.kttssssstttssssstttttk.
.ktsssssttttssstssttttk.
.ktssssssttttttttsttttk.
kktsssssstkkkktttsttttkk
kttsssssstkkkkttttsttttk
kttttsttttkkkktssssssttk
kkttttstttkkkktsssssstkk
.kttttsttttttttsssssstk.
.kttttsstsssttttssssstk.
.ktttttssssstttsssssttk.
..kttttssssstsssttsstk..
..kkttssssssstttttttkk..
...kktsssssstttttttkk...
....kkttssssttttttkk....
.....kkttttttttttkk.....
.......kkkkttkkkk.......
..........kkkk..........
drum 32 32
..............dddd..............
..........ddyddddddydd..........
........dddyyddddddyyddd........
.......dddddmmmmmmmmddddd.......
.....dddddmmmmmmmmmmmmddddd.....
....dyydmmmmmmmmmmmmmmmmdyyd....
....dydmmmmmmmmmmmmmmmmmmdyd....
...dddmmmmmmmmmmmmmmmmmmmmddd...
..dddmmmmmmmmmmddmmmmmmmmmmddd..
..dddmmmmmmmddddddddmmmmmmmddd..
.dddmmmmmmmddmmmmmmddmmmmmmmddd.
.dydmmmmmmddmmmmmmmmddmmmmmmdyd.
.yymmmmmmddmmmmmmmmmmddmmmmmmyy.
.ddmmmmmmdmmmmmmmmmmmmdmmmmmmdd.
dddmmmmmmdmmmmmkkmmmmmdmmmmmmddd
dddmmmmmddmmmmkkkkmmmmddmmmmmddd
dddmmmmmddmmmmkkkkmmmmddmmmmmddd
dddmmmmmmdmmmmmkkmmmmmdmmmmmmddd
.ddmmmmmmdmmmmmmmmmmmmdmmmmmmdd.
.yymmmmmmddmmmmmmmmmmddmmmmmmyy.
.dydmmmmmmddmmmmmmmmddmmmmmmdyd.
.dddmmmmmmmddmmmmmmddmmmmmmmddd.
..dddmmmmmmmddddddddmmmmmmmddd..
..dddmmmmmmmmmmddmmmmmmmmmmddd..
...dddmmmmmmmmmmmmmmmmmmmmddd...
....dydmmmmmmmmmmmmmmmmmmdyd....
....dyydmmmmmmmmmmmmmmmmdyyd....
.....dddddmmmmmmmmmmmmddddd.....
.......dddddmmmmmmmmddddd.......
........dddyyddddddyyddd........
..........ddyddddddydd..........
..............dddd..............
burst 16 16
.......xx.......
.......xx.......
..xx...xx...xx..
..xxx..yy..xxx..
...xy.xxxx.yx...
.....xxxxxx.....
....xxyyyyxx....
xxxyxxyyyyxxyxxx
xxxyxxyyyyxxyxxx
....xxyyyyxx....
.....xxxxxx.....
...xy.xxxx.yx...
..xxx..yy..xxx..
..xx...xx...xx..
.......xx.......
.......xx.......
```

**場面** (`BulletHellGui.Look.scene`。どれも層 0、列の順に描く。`s` は状態の刻みの数で、時刻で動くものの位置は最後の刻み `t = s − 1` のもの (`s = 0` では敵も弾もない)。位置は画素)

1. 遊び場の背景 (107) を (0, 0)。
2. 星 (104) を 12 個、この順に: (14, 22)・(40, 140)・(66, 260)・(90, 40)・(118, 190)・(150, 300)・(176, 70)・(30, 210)・(104, 110)・(160, 160)・(180, 240)・(60, 84)。
3. 敵 (列の順): 中心 `(cx, cy)` の画素 `(cx >> 8, cy >> 8)` から、小独楽 (100) は −8、大独楽 (101) は −12、大太鼓 (102) は −16 を引いた所に。小独楽は `(t >> 2) and 1 = 1` のとき `FlipX`、大独楽は `(t >> 3) and 1 = 1` のとき `FlipX` (回って見える)。大太鼓は `(t >> 3) and 1 = 1` のとき色 `(255, 200, 200, 255)`、ほかは白。
4. 自機の弾 (97) (列の順): `((x >> 8) − 2, (y >> 8) − 4)` (`y` は刻み `t` の y)。
5. 自機 (95): `Playing` で、無敵の残り `n` が 0 か `(n >> 2) and 1 = 0` のとき、`((x >> 8) − 8, (y >> 8) − 8)` に (無敵の間は 4 刻みごとに点滅)。
6. 爆発 (103) (列の順): `(x − 8, y − 8)` に。反転しない (絵が上下左右に対称で、反転しても変わらないため)。
7. 敵の弾 (列の順): 粒 (98) は `((x >> 8) − 3, (y >> 8) − 3)`、菱 (99) は `((x >> 8) − 4, (y >> 8) − 4)`。自機より上に描く (弾を見落とさない)。
8. 当たりの点 (96): `Playing` で低速の印があれば `((x >> 8) − 1, (y >> 8) − 1)` に (点滅で自機を描かない刻みも描く。弾より上)。
9. 欄の背景 (106) を (192, 0) (遊び場からはみ出した絵を隠す)。
10. 欄の文 (上の表、白)。
11. 段階の表示 (白): `Gap` なら帯 (105) を (16, 148) と `WAVE W CLEAR` を `(96 − 4 · 字数, 156)` に。`Over` なら帯を (16, 148)、`GAME OVER` を (60, 151)、`timer = 120` なら `PRESS FIRE` を (56, 161) に。

- 描くものは多くて 1180 (上の「上限」)。`view` は敵の弾の列を 1 回たどる (弾 1 つに 1 つの描くもの、関数の引数は 2 個)。

**画面なしの `main`** (`bullet-hell-headless`。窓は 256 × 320 で倍率 1・左上 (0, 0)。§12.2.1 と同じ `Sink` の後端と `runFixedWith`)

- 台本: 設定の行 (`BulletHell.Setup` の `wave`・`lives`・`score`・`at`・`ghost`・`quiet`・`empty`。`every`・`show`・`bullets`・`place`・`volley` は再生の app だけ) の後に `Game.Script` の命令。誤りは窓を開かずに `script line N: …` と終了コード 2。
- 出力: §12.2.1 と同じ形。刻みを実行したフレームだけ `frame F: step S: <事象の行>` (`Fired` は出さない)、フレームの刻みの数がフレーム 0 で 0・ほかで 1 でなければ `pacing: frame F ran N steps`、最後に再生の app と同じ `end: …` と `summary: frames F, audio N samples, audio hash A`。
- 期待の出力は台本とコアの規則から書く。`end:` の行は、同じ刻みの入力を持つ再生の app のケース (双子) と同じ文字列。音のハッシュは、事象から合図の始まりの標本 (`2400 + 800 S`) を決め、`Synth` の Python のモデルで求める。

**参照の絵** (`reference PATH [WAVE [STEPS]]`、`Headless.Reference`。§9.3 の 3): 波 `WAVE` (0〜999、既定 1) の初めの状態 (ほかの設定は既定) から、何も押さずに `STEPS` 刻み (0〜1000000、既定 0) 進めた状態の場面を、`Game.Test.render` で倍率 1・窓が論理の大きさ (256 × 320、帯なし) として描き、PNG で書く。GPU は使わない。

- 出力: `wrote PATH: 256 x 320, wave W, steps K`。終了コード: 0、1 (`cannot write PATH: …` か絵の集まりの誤り)、2 (`usage: bullet-hell-headless reference PATH [WAVE [STEPS]]`)。どれも標準出力に 1 行。
- 何も押さない実行は決定的 (乱数がない) なので、同じ波と刻みの数なら窓の app と同じ状態になる。

**窓の app** (`bullet-hell-sdl`。§9.3 の 1・2)

- 引数 `[WAVE]` (`BulletHellGui.Args`。1〜999、既定 1。波 0 は試しの波なので窓の app では選べない)。ほかは `usage: bullet-hell-sdl [WAVE] (WAVE is 1 to 999)` と終了コード 2。
- 窓は 512 × 640 (倍率 2)、題名 `Bullet Hell`。`Vulkan.MkOptions "bullet-hell" False`。`Game.Run.withEnvironment` を通す (`CIRKA_GAME_FRAMES` の誤りは終了コード 2、最後の絵が書けなければ 1)。後端は `Gui.Sdl.backend` (音も SDL3)。
- 終わりに `bullet-hell-sdl: wave W, steps K, score C` (`W` は始めの波、`K` は最後の状態の刻みの数)。実行の誤りは `Game.Run.errorText` と終了コード 1。
- Mac の無人の確認 (U5c が `mac-gui-smoke.sh` に足す。名指ししたときだけ。§12.2.1 の `shooter_sdl` と同じ形): `bullet_hell_sdl` を `CIRKA_GAME_FRAMES=180`・`CIRKA_GAME_PNG` で動かし (上限 120 秒、終了コード 0 と PNG で合格)、`steps K` を読んで `bullet_hell_reference` (`reference PATH 1 K`) を動かす。比較はスクリプトでしない。確かめること・確かめないことは §10 と同じで、音が鳴ったかも確かめない。
- **作った形** (U5c): `Main.cirka` は `BulletHellGui.Args` の `waveOf` と `windowUsage` (使い方の行は標準エラー、終了コード 2) を使い、`BulletHell.World.MkStart wave 3 0 24576 71680 False False False` (波のほかは `defaultStart` と同じ。`reference` と同じ始め) から `Game.Run.runFixed su a (bulletHell st) stepConfig bank 0` を動かす (種は使わない)。終わりの行は標準出力、実行の誤りと絵の集まりの誤りは標準エラーで終了コード 1 (`R.withEnvironment` の誤りは終了コード 2)。パッケージは `bullet-hell` と `bullet-hell-gui` だけに依存する (`cirka.toml`)。`tests/build.opts` は `link: no`。`REQUIRED_GUI` は 15 個になった。

**画素の比較** (引数 `pixels`): 小さな場面 3 つを `Game.Test.gpuRender` で描き、`agreement`・`bars`・手で選んだ画素・参照の絵のハッシュを出す。どれも倍率 1 で、上下左右に 2 画素の帯がある。混ぜる画素はないので、比較は全体で許し 0 (`0 blended`)。

| 場面 | 論理 / 窓 | 中身 |
|---|---|---|
| 自機と弾 | 48 × 24 / 52 × 28 | 自機 (95) を (2, 2)、当たりの点 (96) を (9, 9) (自機の中心の上)、針 (97) を (22, 2) と (28, 2)、粒 (98) を (22, 14)、菱 (99) を (32, 12)、爆発 (103) を (36, 4) (右へ 4 列はみ出して切れる) |
| 敵 | 96 × 36 / 100 × 40 | 小独楽 (100) を (2, 2) と `FlipX` で (2, 20)、大独楽 (101) を (20, 2)、大太鼓 (102) を色 `(255, 200, 200, 255)` で (46, 2) と白で (80, 2) (右へ 16 列はみ出す)、星 (104) を (20, 30) |
| 欄と重なる弾 | 120 × 64 / 124 × 68 | 遊び場の背景 (107) を (−40, −100) (全体がはみ出して切れる)、粒 64 個を `(4 + 5c, 4 + 5r)` (`c`・`r` は 0〜7、行ごとに左から。隣と 1 画素重なり、後のものが上)、欄の背景 (106) を (43, −10) (最後の列の粒の右の 2 列 (x = 43・44) を隠す。上へはみ出す)、`BULLETS` を (90, 20) (右へはみ出す)、帯 (105) を (−20, 44) (左右にはみ出す) |

- 小独楽の反転は、行が左右で違う画素で確かめる: 絵の行 2・列 5 は `s`、その `FlipX` は `t` なので、論理の (7, 4) は `(250, 210, 90, 255)`、`FlipX` で (2, 20) に描いたものの論理の (7, 22) は `(200, 90, 40, 255)` (窓の画素は帯の 2 を足す)。
- 手で選んだ画素 (鶴の冠と翼、当たりの点の中心、針の芯、粒の輪と芯、菱の縁と中、独楽の縞と軸、色を変えた太鼓の皮、爆発の中心、重なった粒の境、欄の縁、字のインク、帯の画素) と理由は `Headless/Pixels.cirka` の注釈に書く。ハッシュは §8 の規則の Python のモデル (`pixels.py`。絵の行は `BulletHellGui.Art` のソースから読む) で求め、実行から写さない。

**3 通りの試験** (`BulletHellGui.Play` の `test`、§5.4)

- 刻みごとの入力: `wave 1` の初めから 600 刻み、`repeat 10 hold RF 30; hold LF 30` と同じ動作の列 (再生の app の `play` と同じ)。`Game.Input.holding bindings prev now` で刻みごとの `Input` にする。
- (a) `oneByOne`、(b) `randomSplit defaultConfig 20261228 600`、(c) `allAtOnce` (`config 60 600 (その経過)`) で `Game.Test.runPaced` を動かし、3 つの最後の状態の `BulletHell.Digest.hash` と合図の列 (全体の刻みの番号つき) が同じこと。(a) の合図の刻みの番号と、再生の app の `play` の事象の行の刻みの番号が合うこと (行のある事象だけ)。(b) の分け方は §12.2.1 と同じ設定・シード・刻みの数なので、刻み 0 のフレームと 2 刻み以上のフレームを含む (`randomSplit` はゲームに依らない)。

**場面の単体の試験** (`BulletHellGui.Look` の `test`。描くものの位置・絵の番号・反転・色・順を、上の規則から手で書く。状態は `start` と `step` で作る)

1. 初め (`wave 1`、刻み 0): 描くものは 49 (背景 1・星 12・自機 1・欄の背景 1・欄の文 34: `SCORE` 5・`0000000` 7・`LIVES` 5・`3` 1・`WAVE` 4・`1` 1・`BULLETS` 7・`0000` 4)。自機 (95) を (88, 272)、欄の背景を (192, 0)、`S` (51) を (196, 8)、`3` (19) を (196, 52)。
2. `empty` で輪 (`volley 24576 40960 0 ring 8 256 0 small`) の後 11 刻み: 粒 8 つを (103, 157)・(100, 164)・(93, 167)・(85, 164)・(83, 157)・(85, 149)・(93, 147)・(100, 149) の順 (下の `ring` のケースの画素から −3)。自機の後、欄の背景の前。`BULLETS` の数は `0008`。
3. `empty`・`hold S` の 1 刻み: 当たりの点 (96) を (95, 279)、自機の後。
4. `empty`・`place small 24576 25600` の 1 刻みの後: 小独楽 (100) を (88, 92)、反転なし。5 刻みの後 (`t = 4`): `FlipX`。`place drum 24576 25600` の 9 刻みの後 (`t = 8`): 大太鼓 (102) を (80, 84)、色 `(255, 200, 200, 255)`。
5. `empty`・`hold F` の 1 刻み: 針 (97) を (89, 268) と (99, 268) (`23296 >> 8 = 91`、`25856 >> 8 = 101`、`69632 >> 8 = 272`)。順は 背景・星・針・自機・欄。
6. 当たった直後 (下の `edge-hit` の刻み 78 の後): 自機は無敵 120 (`(120 >> 2) and 1 = 0`) なので (88, 272) に描き、爆発 (103) を (88, 272) に (反転なし)。刻み 79 の後は無敵 119 (`29 and 1 = 1`) で自機を描かない。弾は消えている。
7. `Over` (`lives 1` で刻み 78 の後): 帯 (105) を (16, 148)、`GAME OVER` を (60, 151)、自機なし。刻み 198 の後 (`timer` 120): `PRESS FIRE` を (56, 161)。
8. `Gap` (下の `wave` の刻み 375 の後): 帯を (16, 148)、`WAVE 1 CLEAR` (12 字) を (48, 156)。
9. 欄との境: `empty` で `volley 48640 40960 0 line 256 64 1 0 small` の 1 刻みの後、粒 (98) を (187, 157) (中心 190 画素、絵は 187〜192 で欄に 1 列かかる) に、欄の背景より前に描く。

**一番重い場面とフレームの時間** (FEAT-0342 の作業内容の 4 と受け入れ条件「一番重い場面のフレームの時間が記録されている」)

- **一番重い場面**: 設定 `wave 0`・`ghost` (ほかは既定)、何も押さない。刻み 24 で弾が上限の 1024 に届き (斉射は刻み 0・8・16・24 に 4 × 64 = 256 発ずつ)、刻み 32 から捨て始める。最初に弾が消えるのは刻み 75 (下の `cap` の導き)。その後は消える弾を 8 刻みごとの斉射が埋め、刻み 200〜799 の弾の数は 953〜1024 (scratchpad のモデル)。測りは、刻み 200 の後の状態から始める (弾 981・捨てた 4798・幽霊の当たり 18。描くものは 1034: 背景 1・星 12・大太鼓 4・自機 1・弾 981・欄の背景 1・欄の文 34)。
- **測るもの**: `bench/bullet-hell/` (U5c。`bench/chess-step` と同じプロジェクトのベンチで、`bench/sprites` (§8 の 9) と同じ測り方)。
  - 刻み 0〜199 を測らずに進めた後、`N` フレーム (第 1 引数、`args` は 600、`args.small` は 60) を、フレームごとに 1 刻みで回す。各フレームで単調な時計 (`Std.Time.monotonic`) で、(1) `BulletHell.Rules.step` 1 回 (`step`)、(2) `view` と `Game.Scene.sprites` (`scene`)、(3) `Vulkan.setSprites` (`setSprites`)、(4) その合計 (`total`) を測り、部分ごとの `Game.Stats` (大きさ `N` の輪) に入れる。描画の段 (`drawSprites`) は返さない (描く段階と待ちを測りに入れない。`setSprites` の中のステージングへの書き込みと複写の待ちは入る)。窓は 256 × 320、倍率 1、`Gui.Headless` の空の台本の 1 つの `Gui.loop` (`bench/sprites` と同じ)。
  - 第 2 引数 `cpu` を付けると、`Gui` と Vulkan を開かずに (1) と (2) だけを測る (`total` は 2 つの和。GPU の層が動かない機械のため)。
  - 標準エラーに `bench: bullet-hell <部分> (us): median M, p99 P, max X, frames over 8000: K` を 4 本 (`cpu` は 3 本、`total` の行は `total (no GPU)`)。標準出力は引数に依らない 1 行 `heaviest: wave 0, step 200, bullets 981, draws 1034, dropped 4798, ghost hits 18, hash H` (`H` は刻み 200 の後の `BulletHell.Digest.hash`)。`bench/bullet-hell/expect` に、コアの Python のモデルで求めた値を書く (実行から写さない)。`ir.skip` (GPU を開くので callgrind はしない) と `llvm.keep` を置き、§8 の 9 と同じく、測る計算が時計の読みの間にあることを最適化の前と後の LLVM の IR で確かめてから値を写す (`step` と `view` は純粋な式なので、最適化が読みの外へ動かしうる)。
- **作った形** (U5c): `bench/bullet-hell/` は `cirka.toml` (パッケージ `bullet-hell-bench`、`bullet-hell` と `bullet-hell-gui` に依存)・`src/Main.cirka`・`args` (`600`)・`args.small` (`60`)・`expect`・`ir.skip`・`llvm.keep` で、`scripts/bench-compare.sh` と `--list` は `cirka.toml` のあるディレクトリを 1 つのプロジェクトとして見つける (`bench/chess-step` と同じ。新しい規則はない)。引数は `[FRAMES [cpu]]` (FRAMES は 1〜100000、誤りは使い方の行と終了コード 2)。刻み 0〜199 は `BulletHell.Rules.step` を何も押さずに 200 回呼んで進め (測らない)、その状態の行を標準出力の 1 行に出す (`wave`・`step` は世界から読む。`draws` は `Look.scene` の描くものの数)。測りは、フレームごとに `step` (1 回)・`scene` (`Look.scene` と `Game.Scene.sprites`)・`setSprites` (`Vulkan.setSprites`)・`total` (3 つの和。部分の間の時計の読みの時間は含まない) を `Std.Time.monotonic` で測って `Game.Stats` の輪 (大きさ `N`) に入れる。スプライトの入れ物は `Game.Run` の既定と同じ 4096 で、フレーム `n` は入れ物 `n mod 2` に書く。`cpu` では GPU を開かず、`step` と `scene` を同じ形で測る (`scene` で作ったスプライトは捨てるので、最適化で測る計算が消えていないことは `llvm.keep` の IR で確かめる)。`expect` の行 `heaviest: wave 0, step 200, bullets 981, draws 1034, dropped 4798, ghost hits 18, hash 2463502453` は、U5a のコアの Python のモデル (`core.py`) の `start(wave=0, ghost=True)` を 200 回 `step(w, 0, 0)` して `digest` で求めた (弾 981・捨てた 4798・幽霊の当たり 18 は、この節の見積もりと同じ。描くものの 1034 は上の内訳の和)。実行から写していない。測る計算が時計の読みの間にあるかの IR の確認は、最初の `ci-bench` の実行で行った (次の項目)。BUG-0337 の測りのために、FRAMES の後に語 (`cpu`・`sprites N`・`split`・`interval US`・`sleep`・`nopresent`・`bare`・`trace`) を足した (語のない回の標準出力・`bench:` の行・測り方は変えない。語と行は BUG-0337 の「測り方」)。
- **IR の確認と値** (U5c。`ci-bench` 52467197289。基準と head はどちらも 6812351b の同じ木。CI の機械の lavapipe の値で、実機の GPU ではない):
  - 測る区間: 最適化の後の IR (`ir/bullet-hell.cirka.opt.ll`) のどの経路でも、`step` の 2 つの読みの間に `BulletHell.Rules.step` (展開されて `playerRule`・`strikeRule`・`enemyTouches` の呼び出し) があり、`scene` の 2 つの読みの間に `BulletHellGui.Look.scene` と `Game.Scene.sprites` (展開されて `ordered` の `mergeAll`、`spriteOf` の `map`、`justs`) がある。経路は、GPU のフレーム (`tickOf` と `gpuFrame` を展開した `main` の中のラムダ) と、`cpu` のループの 3 つの版 (`Main.cpuNext` の特殊化 `$u`・`$slow`・`$slow$u`)。`setSprites` はその後の 2 つの読みの間に展開され、スプライトが 1 個以上で入れ物に収まる経路は複写 (`vkCreateFence` から `vkWaitForFences` まで) を含む。読みの外へ動いた計算も、消えた計算もない。
  - 経路の違い: `cpu` ではスプライトの列をその後に使わないので、列の解放が `scene` の 2 つ目の読みの前に置かれ、`scene` に入る。GPU の経路では列は `setSprites` に渡り、その中で解放される (`setSprites` に入る)。どちらの `total` にも解放は 1 回だけ入る。`cpu` の `scene` を GPU の `scene` と比べるときは、`cpu` の側が解放の分だけ重い。
  - 値 (600 フレーム。1 フレームのマイクロ秒で、中央値・p99・最大。head の側): `step` 19・66・75、`scene` 175・200・213、`setSprites` 232・264・323、`total` 431・508・550。8000 を超えたフレームは、どの部分も 0。同じ木の基準の側の `total` は 420・479・579 (2 回の差が揺れの目安)。
- **どこで測るか**:
  - 記録: CI の `ci-bench` (U5c の後の実行。`-O2` とリリースのランタイム、CI の lavapipe)。基準にはこの題材を含むコミットを選ぶ (同じ木との比で、絶対値を読む)。値を FEAT-0342 のメモと §13 に書く (実行の番号、部分ごとの中央値・p99・最大)。これで受け入れ条件の「記録」を閉じる。
  - 目標の確かめ: Mac の実機 (U8 の無人の確認、§11。U5c の時点で Mac に接続できれば U5c でも)。`scripts/mac-gui-smoke.sh` の名前 `bullet_hell_bench` (U5c が足す。名指ししたときだけ) が、`cross-macos` の成果物の `cirka` で `bench/bullet-hell` を Mac の上で `-O2`・リリースのランタイムで作り、`600` で動かす。終了コードが 0 でなければ `600 cpu` で動かし直し、GPU の層の失敗を結果に書く (バグとして起票する)。標準出力が `expect` と同じで終了コード 0 なら合格。標準出力と標準エラーを `results/bullet_hell_bench.txt` に写す。
- **目標の値の決め方** (§13):
  - 目標の量は、Mac の実機の、一番重い場面の 1 フレームの CPU の時間 (`total`: 更新・場面・スプライト・`setSprites`。描画と提示は含まない) の p99。目標の値は 8000 マイクロ秒 (8 ミリ秒) で、測った結果によって変えない (U5c でレビューと決めた、§13)。
  - 満たしたかどうかは、Mac で同じ実行ファイルを `600` で 3 回以上と `3000` で 1 回、順に動かし、最初の回を含む全部の回を並べて判断する (良い回だけを選ばない)。全部の回で `total` の p99 が 8000 以下なら「満たした」と書き、測った値と余裕を FEAT-0342 と §13 に書く。CI の値は目安として並べて書き、門にはしない (§8 の 6)。
  - `3000` の回の 8000 を超えたフレームの数から、超えたのが始めのフレームか (数は `600` の回とほぼ同じ)、続くフレームの揺れか (数はフレームの数に比例して増える) を読む。どちらとも言えない数なら「分からない」と書く。
  - 1 回でも 8000 を超えたら、目標は緩めない。超えた部分 (`step`・`scene`・`setSprites`) を名指しした性能のバグを起票し、「目標は 8 ミリ秒、実機では回によって超える」と書く。上限はすぐには下げない: 原因 (弾の数か、GPU の複写の待ちか、など) を票で調べてから、直し方と上限をレビューで決める (上限は `BulletHell.Rules` の定数 `bulletCap` (1024) で、変えると期待の出力が変わるケースを同じ単位で直す)。
  - GPU の道が失敗して `cpu` でしか測れなかったときは、その値で目標を決めない (`total (no GPU)` は `setSprites` を含まない)。GPU の層の失敗をバグとして起票し、目標は未決のままレビューで決める。Mac に届かないまま U5c を閉じるときは、CI の `total` の p99 で仮に判断し (8000 以下なら仮に満たす)、Mac の値は U8 で足す。
- **Mac の値と目標** (U5c、2026-12-29。a36 = 実行 52473826951 の `cross-macos` の `cirka` で `-O2` とリリースのランタイム、MoltenVK 1.4.2。同じ実行ファイルを同じ Mac で順に 6 回動かした: 1 回目は `mac-gui-smoke.sh` の中、2〜6 回目は直接で、どの回もリークの確かめと統計はなし。1 フレームのマイクロ秒で、中央値・p99・最大と、8000 を超えたフレームの数):
  - 1 回目 `600`: `step` 57・285・317・0、`scene` 568・1017・1067・0、`setSprites` 1209・7006・77423・6、`total` 1888・7933・78544・6。
  - 2 回目 `600`: `step` 50・238・350・0、`scene` 457・1050・1080・0、`setSprites` 1083・12242・239874・9、`total` 1643・13284・240841・14。
  - 3 回目 `600`: `step` 68・321・407・0、`scene` 634・1124・1145・0、`setSprites` 1502・11549・12587・14、`total` 2271・12079・13846・17。
  - 4 回目 `600`: `step` 43・238・341・0、`scene` 455・1061・1089・0、`setSprites` 1119・9782・240135・10、`total` 1723・10026・240550・11。
  - 5 回目 `3000`: `step` 73・351・414・0、`scene` 726・1108・1315・0、`setSprites` 1527・10129・266831・66、`total` 2358・10945・268152・86。
  - 6 回目 `600 cpu`: `step` 23・74・101・0、`scene` 215・318・332・0、`total (no GPU)` 238・353・433・0 (`setSprites` を含まない)。
  - どの回も終了コード 0 で、標準出力は `expect` と同じ。
  - **判断:** 目標は 8 ミリ秒に決めた。GPU の道の 5 回のうち 4 回 (2〜5 回目) で `total` の p99 が 8000 を超えたので、満たしていない: **目標は 8 ミリ秒、実機では回によって超える** (BUG-0337)。8000 以下だったのは 1 回目 (7933、余裕 67) だけ。
  - 超えた部分は `setSprites` だけ: `step` と `scene` は 8000 を超えたフレームが 0 で、p99 の和は約 1.3〜1.5 ミリ秒 (最大でも 414 と 1315)。
  - 8000 を超えたフレームの数は、`600` の回で 6・14・17・11 (1.0〜2.8%)、`3000` で 86 (2.9%)。数はフレームの数とともに増え、割合は `600` の回と同じくらいなので、始めのフレームだけではなく、続くフレームの揺れと読む。最大 (1 回目 78、2・4・5 回目 240〜268、3 回目 14 ミリ秒) が始めのフレームかは、この出力 (部分ごとの要約だけ) からは分からない。
  - GPU の道の `step` と `scene` の中央値 (43〜73 と 455〜726) は、`cpu` の回 (23 と 215) の 2〜3 倍。`cpu` の値は CI (lavapipe の機械、19 と 175) に近い。CI の値は門にしない (§8 の 6)。
  - 上限 (`bulletCap`、1024) はすぐには下げない。原因を BUG-0337 で調べてから、直し方と上限をレビューで決める (上の決め方)。

**ケース**

期待の出力は規則から手で書く。事象の行と要約の行は下の導きで、`end:` のハッシュと長いケース (`play`・`long`・`longrun` など) の行は、U5a が scratchpad に書くコアの Python のモデル (この節の規則を写したもの。実行から写さない) で求める。下の導きは、この設計を書くときに同じ規則の Python のモデル (scratchpad の `core.py`) でも確かめた。

見積もりは測っていない。CI の `[apps-time]` の行 (U4a の確かめの実行 `u4a-check` と `u4a-fix` のログ) から推した: シューティングの再生のケースは debug で 0.0 秒、valgrind で 2.2〜2.6 秒 (`long` の 1 万刻みで 3.0 秒)。画面なしのケースは、valgrind の起動 (窓と GPU) が約 103〜106 秒 (`pixels` 103.3 秒・`framelimit` 106.0 秒)、1 フレームが valgrind で約 0.2〜0.25 秒 (`keys` 35 フレームで 112.6 秒、`longrun-short` 98 フレームで 128.6 秒)・debug で約 3.5 ミリ秒 (`longrun` 9998 フレームで 35.3 秒)。弾幕は弾が多いので、弾 1 つの更新と描くものを多めに見て、再生は弾 1 つ・1 刻みを debug で 0.1 マイクロ秒・valgrind で 3 マイクロ秒、画面なしの重いフレーム (弾約 1000) を debug で 8 ミリ秒・valgrind で 0.5 秒と見る。U5a・U5b の最初の CI の実行で直し、`.opts` の注釈に書く。

**再生の app のケース** (`cui/tests/cases/`。どれも `.args` は空、`.stdin` に台本。`requires:` も `.environ` もないので、すべて Windows の一覧に入る)

| ケース | 台本と確かめること | 見積もり (debug / valgrind) |
|---|---|---|
| `move` | `empty`。`hold L 44`・`show`・`hold L`・`show`・`hold R 88`・`show`・`hold U 136`・`show`・`hold D 10`・`hold SL 4`・`show`・`hold UL 10`・`show`・`hold SDR 4`・`show`・`hold LR 5`・`show`。速さ・低速・斜め・端・両押し | 0.0 秒 / 3 秒 |
| `fire` | `empty`。`hold F 37`・`show`・`hold F 3`・`show`・`hold - 40`・`show`。4 刻みごとの 2 発と消える刻み | 0.0 / 3 |
| `line`・`ring`・`spiral`・`fan` | `empty`。`volley` 1 つ (下)・`hold - 11`・`bullets`。各模様の刻み 10 の位置 | 0.0 / 3 (各) |
| `leave` | `empty`。上へ `volley 24576 2048 0 line 768 256 1 0 small`、右へ `volley 49144 40960 0 line 0 257 1 0 big`、`hold - 8`・`show`・`hold -`・`show`・`hold - 8`・`show`・`hold -`・`show`。消える刻みの境 | 0.0 / 3 |
| `cap` | `wave 0`・`ghost`。`hold - 24`・`show`・`hold -`・`show`・`hold - 8`・`show`・`hold - 42`・`show`・`hold -`・`show`。上限・捨てた数・最初に消える刻み | 0.0 / 4 |
| `edge-miss`・`edge-hit` | `empty`。`volley 25344 51200 0 line 256 256 1 0 small` (`25343`)・`hold - 80`・`show`。粒と自機の箱の辺 | 0.0 / 3 (各) |
| `edge-big-miss`・`edge-big-hit` | 同じ形で `volley 25600 …` (`25599`) の `big`。菱と自機 | 0.0 / 3 (各) |
| `shot-edge-miss`・`shot-edge-hit` | `empty`・`at 27392 71680` (`27393`)。`place small 30720 25600`・`hold F 30`・`show`。針と小独楽の辺 | 0.0 / 3 (各) |
| `defeat` | `empty`。`place small 24576 25600`・`hold F 30`・`show`。倒す刻みと点 | 0.0 / 3 |
| `body` | `empty`。`place small 24576 67840`・`hold U 4`・`show`。敵の体との当たり | 0.0 / 3 |
| `over` | `empty`・`lives 1`。`volley 25343 51200 0 line 256 256 1 0 small`・`hold - 120`・`hold F`・`hold - 78`・`hold F`・`hold -`・`show`。終わり・120 刻みの前の発射は効かない・始め直し | 0.0 / 3 |
| `wave` | `quiet`。`hold - 466`・`show`。波 1 を越える刻みと、90 刻み後の波 2 | 0.0 / 3 |
| `loop` | `wave 5`・`ghost`。`hold - 42`・`bullets`。周回 1 の速さ (扇 384 + 32) | 0.0 / 3 |
| `bosses` | `empty`・`score 9998000`。`place big 24576 25600`・`hold F 80`・`place drum 24576 25600`・`hold F 610`・`show`。大独楽と大太鼓を倒す・点数の上限 | 0.0 / 4 |
| `play` | `every 100`、`repeat 10 hold RF 30; hold LF 30` (600 刻み)。波 1 の遊び (3 通りの試験と同じ入力) | 0.0 / 4 |
| `play-twin` | `hold F`、`repeat 10 hold RF 29; hold F; hold LF 29; hold F`、`hold F` (602 刻み)。画面なしの `play` と同じ刻みの入力 (`Game.Script` は 1 フレームに 1 つの事象なので、右と発射を同じ刻みで押し始められず、右から左へ 1 刻みで替えられない。間に発射だけの刻みを置く)。`end:` の行が画面なしの `play` と同じ | 0.0 / 4 |
| `keys-twin`・`pad-twin`・`focus-twin` | 画面なしの `keys`・`pad`・`focus` と同じ刻みの入力 (下)。`end:` の行が同じ | 0.0 / 3 (各) |
| `long` | `ghost`・`every 1000`、`repeat 250 hold UF 20; hold DF 20` (10000 刻み、§8 の 5 の長い回し)。debug の 50 倍が 5 分以下なので valgrind でも動かす (`timeout: 120`)。debug が 6 秒を超えたら `memcheck: skip` にし、同じ入力の 1000 刻みの `long-short` を足す | 0.3 / 15 |
| `badcommand` | 2 行目の `jump 3`: `script line 2: unknown command jump`、終了コード 2 | 0.0 / 3 |
| `badactions` | `hold LX 3`: `script line 1: usage: hold ACTIONS [N] (ACTIONS of L, R, U, D, F and S, or -)` | 0.0 / 3 |
| `latesetup` | `empty`・`hold -`・`wave 2`: `script line 3: wave must come before the first command` | 0.0 / 3 |
| `badwave`・`badplace`・`badvolley` | `wave 1000`・`place huge 0 0`・`volley 0 0 0 ring 8 32 0 small` (速さ 32): `script line 1: ` と、それぞれの `usage:` の文 | 0.0 / 3 (各) |
| `toolong` | `hold - 10000001`: `script line 1: the script has more than 10000000 steps` | 0.0 / 3 |
| `badargs` | 引数 `x`: `usage: bullet-hell-cui < SCRIPT`、終了コード 2 | 0.0 / 3 |

- 合わせて 34 ケース。valgrind は約 124 秒、debug は約 1 秒 (`apps` の組で、同時の約 2.8 で約 45 秒増える)。

導き (自機は (24576, 71680) = (96, 280) 画素、箱は中心 ±384。どれも `core.py` と一致):

- `move`: 左へ 512 で、44 刻みで `24576 − 22528 = 2048` (`at 44: … player 8,280 (2048,71680)`)、もう 1 刻みは端で止まる。右へ 88 刻みで 47104 (`at 133`)。上へ 136 刻みで `71680 − 69632 = 2048` (`at 269`)。下へ 10 で 7168、低速の左 4 で `47104 − 1024 = 46080` (`at 283: … player 180,28 (46080,7168)`)。斜め (左上) は 362 で 10 刻み: `(42460, 3548)` (`at 293`)。低速の斜め (右下) は 181 で 4 刻み: `(43184, 4272)` (`at 297`)。左右の両押しは動かない (`at 302` も同じ)。
- `fire`: 斉射は刻み 0・4・8・…。刻み `s` の針は `y = 69632 − 2048 k` で、`y + 1024 ≤ 0` になる `k = 35` (刻み `s + 35`) で消える。`at 37` (最後の刻み 36) は斉射 4〜36 の 9 組で `shots 18`、`at 40` (刻み 39) は 8〜36 の 8 組で `shots 16`、`at 80` は 0。行は出ない (`Fired` は行を出さない)。
- 模様 (斉射は刻み 0、`hold - 11` の後の `bullets` は刻み 10 の位置、`k = 10`。`cosine`・`sine` は表の規則から: `cos 128 = sin 128 = 11565`、`cos 224 = 3223`・`sin 224 = 16065`、`cos 74 = 14707`・`sin 74 = 7193`、`cos 415 = −13545`・`sin 415 = 9178`、`cos 756 = −1222`・`sin 756 = −16339`):
  - `line` (`volley 24576 25600 0 line 256 128 3 64 small`): 角度 256 (`cos 0`、`sin 16384`) で速さ 128・192・256: `y = 25600 + 1280`・`+ 1920`・`+ 2560`。`bullet 0: 96,105 (24576,26880)`・`bullet 1: 96,107 (24576,27520)`・`bullet 2: 96,110 (24576,28160)`。
  - `ring` (`volley 24576 40960 0 ring 8 256 0 small`): 角度 0・128・…・896。角度 128 は `vx = vy = 256 × 11565 = 2960640`、`(2960640 × 10) >> 14 = 1807` (1807.03)、角度 384 は `vx = −2960640` で `−29606400 >> 14 = −1808` (切り捨て)。`106,160 (27136,40960)`・`103,167 (26383,42767)`・`96,170 (24576,43520)`・`88,167 (22768,42767)`・`86,160 (22016,40960)`・`88,152 (22768,39152)`・`96,150 (24576,38400)`・`103,152 (26383,39152)`。
  - `spiral` (`volley 24576 40960 2 spiral 3 192 37 small`): 角度 `74 + 341 i` で 74・415・756。角度 74: `(192 × 14707 × 10) >> 14 = 1723`、`(192 × 7193 × 10) >> 14 = 842`。`102,163 (26299,41802)`・`89,164 (22988,42035)`・`95,152 (24432,39045)`。
  - `fan` (`volley 24576 25600 0 fan 3 16 256 small`): 狙いは `aim 0 46080 = 256`、角度 224・256・288。角度 224: `(256 × 3223 × 10) >> 14 = 503`、`(256 × 16065 × 10) >> 14 = 2510`、角度 288 の x は `−504`。`97,109 (25079,28110)`・`96,110 (24576,28160)`・`94,109 (24072,28110)`。
- `leave`: 上へは `y = 2048 − 256 k` で、`k = 16` は −2048 (外ではない)、`k = 17` で消える。右へは `x = 49144 + 257 k` で、`k = 8` (51200) で消える。`at 8` は `bullets 2`、`at 9` は 1、`at 17` は 1、`at 18` は 0。
- `cap`: 刻み `t ≤ 74` の後の弾は `min(1024, 256 (t div 8 + 1))`、捨てた数は `256 × max(0, t div 8 − 3)`。`at 24` (刻み 23): `bullets 768, … dropped 0`。`at 25`: 1024・0。`at 33`: 1024・256。`at 75` (刻み 74): 1024・1536。最初に消えるのは刻み 75 で、(48, 80)・(48, 200) から左 (角度 512) と (144, 80)・(144, 200) から右 (角度 0) へ出た 4 発 (`x = 12288 − 192 k` は `k = 75` で −2112)。`at 76: … bullets 1020, … dropped 1536, ghost hits 0`。`enemies 4`。
- `edge-*`: 粒が真下へ `y = 51200 + 256 k`。縦に重なるのは `y + 384 > 71296` の `k = 78` (`k = 77` は `71296` で接するだけ)。横は粒の箱が `[x − 384, x + 384)` で、`x = 25344` は自機の右の辺 24960 に接するだけで外れ (`at 80: … lives 3, … bullets 1`)、`25343` は 1 副画素重なり `step 78: hit, lives 2` (`at 80: … lives 2, … inv 119, … bullets 0`)。菱 (±640) は `25600` で接し、`25599` で `step 77: hit, lives 2` (縦は `y + 640 > 71296` の `k = 77`)。
- `shot-edge-*`: 右の針の x は `自機の x + 1280`。`27392` では針の箱の右 `28672 + 512 = 29184` が小独楽の左 `30720 − 1536` に接するだけ (`at 30: … score 0, … enemies 1`)。`27393` では重なり、針は `y = 69632 − 2048 k` が `y < 28160` になる `k = 21` で当たる。斉射 0・4・8 の右の針で体力 3 が 0 になる: `step 29: defeated small top for 100` (`at 30: … score 100, … enemies 0`)。
- `defeat`: 左右の針 (x 23296 と 25856) がどちらも当たる。刻み 21 に 2 発 (体力 1)、刻み 25 に左の針で 0: `step 25: defeated small top for 100`、右の針はそのまま飛ぶ。`at 30: … score 100, … enemies 0`。
- `body`: 小独楽の箱の下は `67840 + 1536 = 69376`。自機の箱の上 `y − 384` がそれより小さくなるのは `y = 69632` (上へ 4 回目の動き、刻み 3): `step 3: hit, lives 2`。自機は (24576, 71680) に戻る (`at 4: … player 96,280 (24576,71680), inv 120, enemies 1`)。体に当たっても敵は減らない。
- `over`: `step 78: hit, lives 0`・`step 78: game over`。`timer` は刻み `78 + n` の後に `n`。刻み 120 の発射のときは 41 で効かない。刻み 198 の後に 120 になり、刻み 199 の発射 (前の刻みは押していない) で `step 199: restart`・`step 199: wave 1 start`。`at 201: wave 1, phase playing, score 0, lives 3, …, enemies 0` (`empty` なので敵は出ない)。
- `wave`: 波 1 の 6 体は撃たずに出ていく。最初の 3 体は (y 64 から上へ) `16384 − 512 e < −8192` の `e = 49`、年齢 209 (刻み 209) で消える。刻み 150 の 3 体: 左は `8192 − 512 e < −8192` の `e = 33`、年齢 201 (刻み 351)、右は `40960 + 512 e ≥ 57344` の `e = 32`、年齢 200 (刻み 350)、中は `20480 − 512 e < −8192` の `e = 57`、年齢 225 (刻み 375)。`step 375: wave 1 clear`、`step 465: wave 2 start`。`at 466: wave 2, …, enemies 1` (大独楽)。
- `loop`: 波 5 は周回 1 の設計の波 0 で、扇の速さは 416。中の小独楽は年齢 40 で (96, 64) にいて、狙いは真下 (256)。`bullets at 42: 9` の `bullet 4: 96,65 (24576,16800)` (`16384 + 416`)。ほかの 8 発はモデルで求める。
- `bosses`: 大独楽の箱 (±2560) には左右の針が当たり、縦は `y < 29184` の `k = 20`。斉射 0〜56 の 15 組 30 発で体力 30 が尽き、`step 76: defeated big top for 1000` (点 9999000)。刻み 80 に置く大太鼓 (±3584) には、`k = 20` で斉射 60 から当たる (刻み 80 に年齢 20 の斉射 60 も当たる)。150 組で体力 300 が尽き、斉射 656 の右の針で `step 676: defeated drum for 10000`。点数は 9999999 で止まる (`at 690: … score 9999999, …, enemies 0`)。
- 双子: `keys-twin` は `empty`、`hold F`・`hold -`・`hold L 10`・`hold -`・`hold U 5`・`hold - 2` (20 刻み): 自機は `(24576 − 5120, 71680 − 2560) = (19456, 69120)`。`pad-twin` は `empty`、`hold -`・`hold L 3`・`hold -`・`hold S`・`hold SU`・`hold S`・`hold -`・`hold F`・`hold - 2` (12 刻み): `(23040, 71424)`。`focus-twin` は `empty`、`hold L`・`hold LF 4`・`hold - 4`・`hold L`・`hold - 2` (12 刻み): `(21504, 71680)`、斉射は刻み 1 の 1 組。

**画面なしのケース** (`gui/headless/tests/cases/`。窓を開くケースは `requires: vulkan`。§12.1.3 のレビューの決定と同じく、valgrind で動かす窓のケースは 6 つで、ほかの窓のケースは debug のリーク検査だけ (`.opts` に `memcheck: skip` と理由)。窓を開かないケースは valgrind でも動かす)

| ケース | 台本と確かめること | valgrind | `timeout` | 見積もり (debug / valgrind) |
|---|---|---|---|---|
| `keys` | `empty`。`key space` (1)・`keyup space` (2)・`key left` (3)・`wait 9` (4〜12)・`keyup left` (13)・`key up` (14)・`wait 4` (15〜18)・`keyup up` (19)・`close` (20)。`end:` は `keys-twin` と同じ、`summary: frames 21, audio 16000 samples, audio hash …` (合図は刻み 0 の 0 番、標本 2400 から) | する | 120 | 0.6 秒 / 110 秒 |
| `pad` | `empty`。`axis leftx -400` (1、変化なし)・`axis leftx -600` (2)・`wait 2` (3・4)・`axis leftx -200` (5、離す)・`pad east` (6、低速)・`pad dpadup` (7)・`padup dpadup` (8)・`padup east` (9)・`pad south` (10、撃つ)・`padup south` (11)・`close` (12)。`end:` は `pad-twin` と同じ、`frames 13, audio 9600 samples` | する | 120 | 0.6 / 107 |
| `focus` | `empty`。`key left` (1)・`key space` (2)・`wait 3` (3〜5)・`unfocus` (6、左と発射を取り消す)・`keyup left` (7、変化なし)・`keyrepeat left` (8、押下でない)・`focus` (9)・`key left` (10)・`keyup left` (11)・`close` (12)。`end:` は `focus-twin` と同じ、`frames 13, audio 9600 samples` | する | 120 | 0.6 / 107 |
| `cap` | `wave 0`・`ghost`。`wait 40`・`close` (41)。弾 1024 の場面を GPU で 17 フレーム以上描く。`end: steps 41, wave 0, score 0, lives 3, phase playing, dropped 512, hash …`、`summary: frames 42, audio 32800 samples, audio hash …` (無音) | する | 120 | 1 / 126 |
| `pixels` | 上の画素の比較 | する | 120 | 0.5 / 105 |
| `longrun-short` | `ghost`。`repeat 24 key space; wait 2; keyup space` と `close` (98 フレーム: 24 × 4 と `close` の 97 にフレーム 0)。波 1 の遊び | する | 120 | 1 / 135 |
| `longrun` | `ghost`。`repeat 2499 key space; wait 2; keyup space` と `close` (9998 フレーム・9997 刻み、§8 の 5)。波を何度も越える | しない (`memcheck: skip`: debug の 50 倍が 5 分を超える) | 180 | 45 / — |
| `play` | `key space` (1)、`repeat 10 key right; wait 28; keyup right; key left; wait 28; keyup left` (2〜601、1 回り 60 フレーム)、`close` (602)。`summary: frames 603, …`。`end:` は再生の app の `play-twin` と同じ (波 1 と波 2 の遊び) | しない (`memcheck: skip`: 6 つの枠の外。同じ経路は `longrun-short` が valgrind で通す) | 120 | 4 / — |
| `framelimit` | 環境 `CIRKA_GAME_FRAMES=5`、`empty`・`wait 20`: `end: steps 4, …`・`summary: frames 5, audio 3200 samples, audio hash …` | しない (`memcheck: skip`: 6 つの枠の外。ほかのゲームの `framelimit` が valgrind で通す) | 120 | 0.6 / — |
| `badscript` | `empty`・`wait 1`・`wave 2`: `script line 3: wave must come before the first command`、終了コード 2 | 窓を開かない | 既定 | 0.0 / 3 |
| `badkey` | `key ctrl`: `script line 1: unknown key ctrl`、終了コード 2 | 窓を開かない | 既定 | 0.0 / 3 |
| `badframes` | 環境 `CIRKA_GAME_FRAMES=0`: §12.1.1 と同じ文と終了コード 2 | 窓を開かない | 既定 | 0.0 / 3 |
| `reference` | `reference /dev/null`: `wrote /dev/null: 256 x 320, wave 1, steps 0` | 窓を開かない (CPU) | 120 | 0.6 / 14 |
| `reference-steps` | `reference /dev/null 4 300`: `wrote /dev/null: 256 x 320, wave 4, steps 300` (大太鼓の波を 300 刻み進める経路) | 窓を開かない (CPU) | 120 | 0.6 / 16 |
| `reference-usage` | 引数 `reference`: 使い方の 1 行と終了コード 2 | 窓を開かない | 既定 | 0.0 / 3 |

- `play` の台本は、`hold RF 30` を「右と発射を押してから 29 フレーム待って右を離す」の形で書き、刻みごとの押下が再生の `play` と同じになるよう、U5b がフレームを数えて決める (押す・離すはどれも 1 フレームに 1 つ。刻み `F − 1` の押下はフレーム `F` の終わりの押下)。決めた台本と数え方を `.stdin` の注釈に書く。
- valgrind の窓のケースは約 690 秒、窓を開かないケースは約 42 秒、debug は全部で約 55 秒。

**`apps` の組と時間** (`GUI_SHARDS`)

- 弾幕の GUI は、U5b では **`apps-gui-2`** に入れた (`GUI_SHARDS` に `("bullet-hell", 2)`)。U5-s で **`apps-gui-3`** に移した (下の「3 つ目の組」)。U5b の見積もり: 見積もりは (valgrind 約 732 秒 + debug 約 55 秒) ÷ 同時の約 2.8 = 約 281 秒に、プロジェクトの段 (fmt・lint・test・build、3 つ) の約 30 秒で、約 311 秒。レビュー (2026-12-29) の決定でローグライクは `apps-gui-1` に移るので、`apps-gui-2` はシューティングとソリティアの約 600 秒に弾幕を足して約 **911 秒**、`apps-gui-1` はチェスとローグライクで約 750 秒 (どちらも目安の 1000 秒以下)。
- 3 つ目の組は、測った時間が約 900 秒を超えたら足す。U5b の最初の CI の実行で判断する (実行 52449117851 の判断は下の「測った時間」、その後の全体の実行 52456662609 の判断は「3 つ目の組」)。
- 測った時間 (U5a と U5b を合わせた実行 52449117851、2026-12-29): `apps-gui-2` は 710.97 秒 (弾幕の前の全体の実行 52438529372 では 440.30 秒。両方にあるケースの行の時間の和の比は 1.05)、`apps-gui-1` は 580.91 秒 (この実行の枝にはまだローグライクの窓の app がない。52438529372 では 603.49 秒)。弾幕の画面なしのケース 15 本の時間の和は debug 46.3 秒・valgrind 549.8 秒 (12 本)、再生の app のケース 34 本は debug 0.2 秒・valgrind 108.9 秒。`apps-gui-2` は約 900 秒より小さいので、3 つ目の組は足さない。(この判断は、遅い実行機の実行 52456662609 で `apps-gui-2` が 930.93 秒になって変わった。下の「3 つ目の組」)
- **3 つ目の組 `apps-gui-3`** (U5-s、レビューの決定、2026-12-29): 全体の実行 52456662609 で `apps-gui-2` は 930.93 秒になり、約 900 秒の線を超えた (その実行機は、実行 52449117851 の実行機の 1.35〜1.43 倍遅かった)。そこで `GUI_SHARDS` を `chess` 1・`dungeon` 1・`shooter` 2・`solitaire` 2・`bullet-hell` 3 にし、テストの関数 `apps_gui_3` とシャード `apps-gui-3` を足した (`tests/apps.rs` の関数は 8、CI のテストのジョブは 11 から 12。同時に動く枠は変えない: リポジトリ全体で 6、レーンで 3)。弾幕を 3 つ目に移す理由は、弾幕を足す前の `apps-gui-2` (シューティングとソリティア) は 440.30 秒 (実行 52438529372) で、弾幕を除けば 2 つの組は線の中に収まること、`apps-gui-1` (チェスとローグライク) と `apps-gui-2` の中身を変えずに済むこと、弾幕の組が一番軽く、あとのゲームの GUI を受ける余裕が一番大きいこと。実行 52449117851 の速さで、3 つの組のケースの行の時間の和は約 1605 秒・1057 秒・596 秒 (番号の順)。横スクロールのアクション (U6) は 3 つ目に入れる予定で、麻雀の GUI (U7) は最初の CI の実行で組を決める。3 つ目に足すゲームも目安は 1 組 1000 秒以下で、超えたら表を直す (表にないゲームは試験が失敗する)。`REQUIRED_GUI` の 15 個は 3 つの組が合わせて要求する。
- `bullet-hell/gui` のディレクトリを作るコミットで `GUI_SHARDS` の行を足し、`REQUIRED_GUI` に、プロジェクトができる単位ごとに `gui`・`gui/headless`・`gui/sdl` を足す。U5b の最初の CI の実行で `apps-gui-2` が約 900 秒を超えたら、3 つ目の組を足す (上。足した)。`gui/sdl` は U5c で足した (`link: no` なので、ケースがなく、プロジェクトの段 (fmt・lint・test・build) だけが増える)。
- 再生の app (`bullet-hell/cui`) とコア (`bullet-hell`) は GUI でないので `apps` の組に入る (約 45 秒増える)。

**Windows (§10 の 1〜3)**

1. 規則と状態: 再生の app のケースは、U1b-4 の `build-win-tests.sh` と `win-cui-manifest.sh` で、新しいコードなしに `bullet-hell_cui-<ケース>` と `bullet-hell_cui-debug-<ケース>` になる (`.environ`・`requires:` のケースがないので `# skipped` は 0)。U5a が `check-cross-artifacts.py` の `CUI_GAMES` に `bullet-hell` を足し、`tests/cross_build.rs` の `CUI_GAMES` の写し (`for game in [...]`) も足す。`long` は Windows の 60 秒の上限に十分収まる (Linux の debug で 0.3 秒の見込み)。整数だけなのでハッシュまで同じ。
2. `bullet-hell-sdl` を `tests-win/gui/bullet_hell_sdl.exe` に作る (U5c が `build-win-tests.sh` の対の並びに `bullet_hell_sdl:apps/games-core/bullet-hell/gui/sdl` を、`check-cross-artifacts.py` の `GUI_GAMES` と `GUI_REQUIRED_DLLS` に `bullet_hell_sdl` を足し、`tests/cross_build.rs` の一覧の試験も足す)。確かめること (§12.2.1 の U3c の形): 取り込む DLL は `KERNEL32.dll`・`SDL3.dll`・`vulkan-1.dll` の 3 つで、C ランタイムの DLL はない。`vulkan-1.dll` から取り込む関数は、どれも核の関数か `VULKAN_LOADER_KHR` の 10 個。§9.3 の 3 つの静的な試験は `apps/**/gui/sdl` と `apps/**/gui/headless` をすべて見るので、規則に足すものはなく、弾幕の app が見つかることだけを足す。作った形 (U5c): 3 つの試験 (`the_windowed_game_apps_never_ask_for_the_validation_layer`・`the_game_apps_run_through_the_environment`・`the_headless_game_apps_have_the_reference_mode`) の見つけるゲームの一覧に `bullet-hell` を足した。取り込みの表の行には `vulkan-1.dll` の関数の数が出る (数は決めない)。
3. 同じ `bullet-hell-gui` のコードを、Linux の画面なし (lavapipe) と Mac の実機で動かす。Windows の窓・入力・音・フレームの時間は未確認と報告する。

**引数は 8 個以下 (§9.1)**: 描くもの 1 つごとに呼ぶ関数は、敵の弾 (刻み・弾、2 個)、敵 (刻み・敵、2 個)、自機の弾 (刻み・弾、2 個)、爆発 (爆発、1 個)、自機と当たりの点 (`World`、1 個)、`Game.Font.text` (4 個)。弾 1 つごとの更新の関数は、位置 (刻み・弾、2 個)、縁の判定 (x・y、2 個)、自機との判定 (刻み・自機の箱・弾、3 個)、弾を作る (出る点の x・y・刻み・角度・速さ・大きさ、6 個)、斉射の弾の角度 (模様・`j`・`i`・`base`、4 個)、上限つきで足す (弾の列とその数・捨てた数・新しい弾を記録で、3 個)。当たりの `overlap` (箱 2 つ)。記録の構成子 (`MkBullet` 6 欄・`MkPath` 8 欄) は呼び出しではない。`fixedFrame` は 7 個、`runFixedWith` は 8 個 (フレームに 1 回)。

**単位**: U5-0 (`Game.Test.layered`)・U5a (コアと再生の app)・U5b (GUI のライブラリと画面なしの app)・U5c (窓の app・クロスの一覧・Mac の名前・`bench/bullet-hell`・文書)。各単位の閉じる作業内容と受け入れ条件は FEAT-0342 のメモに書く。どの単位も、期待の出力を、この節の文から書いた Python のモデル (git の外) で求め、コードから写さない。

#### 12.2.3 横スクロールのアクション (FEAT-0343、ADR-415)

§12.2.2 と同じ形で作る。ここに書いていない点は §12.2.2 (と、それが従う §12.2.1・§12.1.1) に従う。新しいコアなので、コアと再生の app もこの節で決める。U6 の単位の分け方は FEAT-0343 のメモに書く。技術の狙いは 4 つで、これを先にする: タイルとの当たり、重力と跳躍、自機を追いかける画面、ソースの中の自作の面のデータ。この節の数はすべて、この節の文から書いた Python のモデル (scratchpad、git の外) で求め、手でも導いた (下の「導き」)。

**プロジェクト** (`apps/games-core/platformer/`。パッケージの名前は `cirka.toml` の規則に合い、名前空間は `namespace_of` で `Platformer`・`PlatformerGui` になる。どちらも既存の名前空間と重ならない)

| パス | パッケージ | 中身 |
|---|---|---|
| `platformer/` | ライブラリ `platformer` | 名前空間は `Platformer`。`Platformer.Units` (副画素・箱・重なり・物理の定数)・`Platformer.Levels` (面の文字の行・凡例・データの確かめ)・`Platformer.Tiles` (タイルの格子・軸ごとの解き方・接地の判定)・`Platformer.World` (状態・初めの状態・面の作り直し・画面の追いかけ)・`Platformer.Rules` (1 刻みの規則と敵)・`Platformer.Setup` (設定の行の読み。2 つの app が共有する)・`Platformer.Digest` (要約の行・事象の行・ハッシュ)。コアの `test` のブロックもここ |
| `platformer/cui/` | app `platformer-cui` (`platformer` に依存) | 再生の app。モジュールは `Main`・`Replay.Script`・`Replay.Report`。引数は取らない |
| `platformer/gui/` | ライブラリ `platformer-gui` (`platformer` に依存) | 名前空間は `PlatformerGui`。`PlatformerGui.Art`・`PlatformerGui.Look`・`PlatformerGui.Sound`・`PlatformerGui.Play`・`PlatformerGui.Args` (窓の app と `reference` が共有する引数の読み) |
| `platformer/gui/headless/` | app `platformer-headless` (`platformer`・`platformer-gui` に依存) | `Gui.Headless` の `main`。モジュールは `Main`・`Headless.Script`・`Headless.Pixels`・`Headless.Reference`。検証の層を要求する (`Vulkan.options`) |
| `platformer/gui/sdl/` | app `platformer-sdl` (`platformer`・`platformer-gui` に依存) | `Gui.Sdl` の `main`。検証の層を要求しない。Linux ではリンクしない (`tests/build.opts` の `link: no`) |

- **コアと再生の app が取り込むもの**: Prelude と `Data.String` のほかは、`Data.Array` (箱入りの配列。タイルの格子に使う、下) と `Game.Hash`、再生の app の `Std.IO`・`Std.Process` だけ。乱数は使わない (面と敵の動きはデータと規則で決まる)。`Data.Array.Unboxed` は使わない (そのソースは `Float` の場合を持つので、整数だけの取り込みの表に入れない)。コアの音は事象 (`Note`) で返す。
- 題名は付けず、ジャンルの言葉で呼ぶ (窓の題名は `Platformer`)。自機は土鈴の子 (以下「自機」)、敵は苔玉 (壁で向きを変える) と石虫 (壁と足場の端で向きを変える)、拾うものは光る種、危ないものは茨、行き先は灯の石。どれも自作で、既存の作品の姿・配色・面の構成・物理の定数・敵をまねない。
- `lib/cirkalang` は変えない (下の「共通の層」)。

**画面** (論理の画素。原点は左上)

- 論理の解像度は **320 × 240**。窓の app は **960 × 720** (倍率 3)。
- **状態の行**: `y = 0`〜15 (帯の絵と文字、下)。
- **遊び場**: `y = 16`〜239 (224 画素 = 14 行のタイル)。面の高さは 14 行で遊び場と同じなので、画面は横にだけ動く。
- **タイル**: 16 × 16 画素。面の座標 (画素) の `(wx, wy)` は画面の `(wx − cam, wy + 16)` に描く (`cam` は下の「画面の追いかけ」)。

**単位** (§9.2)

- 1 画素 = **256 副画素**、タイル 1 つ = **4096 副画素** (`Platformer.Units.unit`・`tile`)。位置と速さはすべて副画素の `Int`。
- 位置は箱の **左上** の副画素で持つ。画素は `p >> 8`、タイルの番号 (列・行) は `p >> 12` (どちらも算術の右シフト。負は切り捨て)。`/` と `%` は 0 へ切るので、位置とタイルの計算には使わない。
- 箱 `[x, x + w) × [y, y + h)` は左と上を含み、右と下を含まない。`overlap` は §12.2.1 と同じ式 (辺が接するだけは当たらない)。箱が覆うタイルの列は `x >> 12` から `(x + w − 1) >> 12` まで (行も同じ)。

**物理の定数** (`Platformer.Units`。副画素 / 刻み、刻みは 60 回 / 秒)

| 名前 | 値 | 画素 / 刻み | 意味 |
|---|---|---|---|
| `run` | 384 | 1.5 | 横の速さの上限 |
| `accel` | 32 | 0.125 | 左右を押している刻みの速さの変化 |
| `friction` | 48 | 0.1875 | 左右を押していない刻みの減速 |
| `jumpSpeed` | 1408 | 5.5 | 跳んだ刻みの上向きの速さ |
| `cutSpeed` | 512 | 2 | 跳ぶボタンを離したときの上向きの速さの上限 |
| `gravity` | 64 | 0.25 | 毎刻みの下向きの加速 |
| `fallMax` | 1536 | 6 | 下向きの速さの上限 |
| `bounce` | 768 | 3 | 敵を踏んだときの上向きの速さ |
| `mossSpeed`・`beetleSpeed` | 128・256 | 0.5・1 | 苔玉と石虫の横の速さ |

- **横の速さ** (規則の 3): `dx` = (右を押していれば 1) − (左を押していれば 1)。`dx ≠ 0` なら、目標 `tv = 384 dx` に向けて `vx < tv` なら `vx = min(vx + 32, tv)`、ほかは `vx = max(vx − 32, tv)`。`dx = 0` (両押しも) なら、`vx > 0` は `max(0, vx − 48)`、`vx < 0` は `min(0, vx + 48)`。空中でも同じ。止まった所から 12 刻みで 384 に届き (動いた量 `16 k (k + 1)`、12 刻みで 2496)、384 から 8 刻みで止まる (動く量 1344)。向き `facing` は `dx ≠ 0` の刻みに `dx` にする (初めは 1)。
- **跳躍** (規則の 4〜6、この順): (4) 跳ぶボタンを押した (`pressed`) 刻みで、前の刻みの終わりに接地していれば `vy = −1408`、接地をなくす (`Jumped`)。(5) 跳ぶボタンを押していない (`held` にない) 刻みで `vy < −512` なら `vy = −512` (早く離すと跳躍が低くなる)。(6) `vy = min(1536, vy + 64)`。押す猶予 (着地の数刻み前の押下) と、足場を出た後の猶予はない (押下は、その刻みに接地していなければ消える)。押し続けても、着地の後にもう一度跳ぶには押し直す。敵を踏んだ弾み (`vy = −768`) も、次の刻みに跳ぶボタンを押していなければ (5) で −512 に切られる (押していれば高く弾む)。
- **跳躍の導き** (平らな床で、跳んだ刻みを `k = 1` と数える): `k` 番目の刻みの `vy` は `−1408 + 64 k` で、`k = 1`〜21 に上へ動く。上がる量は `Σ (1408 − 64 k) = 21 × 1408 − 64 × 231 = 14784` 副画素 (57.75 画素、3 タイルと 9.75 画素)。`k = 22` は `vy = 0` で動かない (頂点)。`k = 23`〜43 に `64 j` (`j` = 1〜21) ずつ下がり、合計 `32 × 21 × 22 = 14784` でちょうど床に接して着地する。跳んだ刻みを `s` とすると、頂点は刻み `s + 20` と `s + 21` の後、着地は刻み `s + 42` (`land`)。宙にいる刻みは 43、押し続けたときの高さは 3 タイルの壁を越え、4 タイルは越えない。全速 (384) で走りながら跳ぶと、43 刻みで 16512 副画素 (64.5 画素、約 4 タイル) 進む。
- **早く離す導き**: 刻み `s` に跳び、刻み `s + 1` から離すと、`s` で 1344 上がり、`s + 1` で `−1344` が `−512` に切られて重力の後 `−448`、`s + 1`〜`s + 7` の 7 刻みで 448・384・…・64 の合計 1792 上がる (合計 3136 副画素、12.25 画素)。`s + 8` で 0、`s + 9` から `64 j` ずつ下がり、`32 n (n + 1) ≥ 3136` の `n = 10` で床に着く: 着地は刻み `s + 18`。

**面のデータ** (`Platformer.Levels`。ソースの文字の行。1 字が 1 タイル。行 0 が一番上)

| 字 | タイル | 当たり |
|---|---|---|
| `.` | 空 | なし |
| `#` | 土 | 固い |
| `=` | 石組み | 固い (絵だけが違う) |
| `^` | 茨 | 固くない。タイルの下半分 `[c·4096, (c + 1)·4096) × [r·4096 + 2048, (r + 1)·4096)` に触れると死ぬ |
| `G` | 灯の石 | 固くない。タイル全体に触れると面を越える |
| `S` | 空 (自機の始め) | 自機の箱を `(c·4096 + 512, (r + 1)·4096 − 3584)` に置く (タイルの底に足を着ける) |
| `o` | 空 (光る種) | 種の箱 `(c·4096 + 1024, r·4096 + 1024)` から 2048 × 2048 |
| `m`・`b` | 空 (苔玉・石虫) | 敵の箱を `(c·4096 + 256, (r + 1)·4096 − 3072)` に置く。向きは左 (−1) |

- 面は 4 つ: 試しの面 0 (32 × 14。設定の行 `level 0` だけで始まる。境目のケースのための場所を並べた) と、遊びの面 1〜3 (48・64・80 × 14)。面の番号 `n ≥ 1` の設計の面は `(n − 1) mod 3 + 1`、`n = 0` は面 0。番号は 999 で止まる (面 999 を越えると面 999 を繰り返す)。周回で何も変えない。
- 格子: 面を作り直すたびに (下の「面の作り直し」)、文字の行から `Data.Array` の `Array Int` を `fromList` で 1 つ作り、`!` で引く (`tileAt` が範囲を確かめてから引くので、範囲の外で止まることはない)。値は 0 空・1 土・2 石組み・3 茨・4 灯の石 (`S`・`o`・`m`・`b` は 0)。`(c, r)` は `r × 幅 + c`。
- `tileAt c r` (`Platformer.Tiles`): `c < 0` か `c ≥ 幅` なら 1 (面の左右の外は、どの行も固い壁)。それ以外で `r < 0` か `r ≥ 14` なら 0 (面の上と下は空)。ほかは格子の値。`solid` は 1 か 2。
- **データの確かめ** (`Platformer.Levels` の試験が 4 つの面のすべてで): 行が 14、どの行も同じ幅、幅が 20〜200 (画面の幅 320 画素 = 20 タイル以上)、凡例の字だけ、`S` がちょうど 1 つ、`G` が 1 つ以上、`S`・`m`・`b` の真下 (行 `r + 1`、14 未満) が固い、敵が 16 以下、種が 64 以下。自機と敵の始めの箱はそのタイルの中に収まる (自機は `c·4096 + 512`〜`+ 3584`、敵は `+ 256`〜`+ 3840`) ので、固いタイルと重ならない。
- 面 (U6a はこれをそのままソースの文字の行に写す。行 0 が上):

  - 面 0 (32 × 14):

```
................................
................................
................................
................................
................................
................................
................................
...........===..................
...............................G
........=.......b..............G
........=......====.............
..S.o...=..............^.=.m.=..
####################..##########
####################..##########
```

  - 面 1 (48 × 14):

```
................................................
................................................
................................................
................................................
................................................
................................................
................................................
...................o.o..........................
..................=====.................b.......
..........o..o........................=====.....
...............................................G
..S............m............^^.m............##.G
#######################..#########..############
#######################..#########..############
```

  - 面 2 (64 × 14):

```
................................................................
................................................................
................................................................
................................................................
................................................................
................................................................
................................................................
........................o.b.o...................................
............oo..........=====...................b...............
............##...###.................o...==...=====.............
..........####...###................====.................##...G.
..S.....######...###.m........^^.m..................m..^.##...G.
##############...#######################....####################
##############...#######################....####################
```

  - 面 3 (80 × 14):

```
................................................................................
................................................................................
................................................................................
................................................................................
................................................................................
................................................................................
.....................o.o........................................................
....................=====.........................b.....................ooo.....
......ooo......................b.........oo......====.....o.............===.....
.....=====...................=====.......##..............===....................
..............###......................####....................##.............G.
..S.....m.....###..b..^.......m...m..######.^......m..^^.......##..m..b.......G.
###########..############...#################...############...#################
###########..############...#################...############...#################
```

- 面 0 の場所 (タイルの列と行): 始め `S` (2, 11)、種 (4, 11)、3 タイルの壁 (8, 9〜11)、天井 (11〜13, 7)、石虫の足場 (15〜18, 10) と石虫 (16, 9)、穴 (列 20〜21、行 12〜13 が空)、茨 (23, 11)、苔玉の囲い (石組み (25, 11)・(29, 11) の間に苔玉 (27, 11))、灯の石 (31, 8〜9。跳ばないと触れない)。床は行 12〜13。

**タイルとの当たり** (`Platformer.Tiles`)

| もの | 箱 (画素。左上が位置) | 副画素 |
|---|---|---|
| 自機 | 12 × 14 | 3072 × 3584 |
| 苔玉・石虫 | 14 × 12 | 3584 × 3072 |
| 種 | 8 × 8 (タイルの `(4, 4)` から) | 2048 × 2048 |
| 茨 | 16 × 8 (タイルの下半分) | 4096 × 2048 |
| 灯の石 | 16 × 16 (タイル全体) | 4096 × 4096 |

- **軸の順**: 横を先に、縦を後に解く。横を解いた後の x で縦を解く。
- **横** (`moveX`): `v = 0` なら何もしない。`x' = x + v`。`v > 0` なら列 `c = (x' + w − 1) >> 12` の、箱の覆う行 (`y >> 12`〜`(y + h − 1) >> 12`) のどれかが固ければ、`x' = c·4096 − w` (右の辺を壁の左の辺にちょうど接する所へ) にし、当たったことを返す。`v < 0` なら列 `c = x' >> 12` で、固ければ `x' = (c + 1)·4096` (左の辺を壁の右の辺に接する所へ)。
- **縦** (`moveY`): 同じ形で、`v > 0` は行 `r = (y' + h − 1) >> 12` の、箱の覆う列のどれかが固ければ `y' = r·4096 − h` (足を床に接する所へ)、`v < 0` は行 `r = y' >> 12` で `y' = (r + 1)·4096` (頭を天井に接する所へ)。
- 見るのは動く向きの先頭の 1 列 (1 行) だけでよい: 動く前の箱は固いタイルと重ならず (不変条件。始めの位置と `at` の確かめで保つ)、1 刻みの動きはどの軸も 1536 以下で、タイル (4096) より短いので、新しく重なりうるのは先頭の列 (行) だけである。当たったら自機は `vx = 0` (横) か `vy = 0` (縦) にする。上へ動いて当たったら `Bonked`。
- **接地** (`grounded`): 縦を解いた後、行 `r = (y + h) >> 12` の、箱の覆う列のどれかが固ければ接地。足が床にちょうど接しているとき (`y + h` が 4096 の倍数) だけ、その行は足の下の行になる。宙にいるとき (`y + h` が倍数でない) は、その行は箱の中の行で、固くない (不変条件) ので、接地にならない。接地なら `vy = 0`。前の刻みの終わりに接地しておらず、この刻みで接地したら `Landed`。
- **角**: 横を先に解くので、角に斜めに向かう箱は、その刻みの初めの y で横に重なれば横で止まり、重ならなければ横に進んでから縦で床か天井に止まる。どちらかに必ず決まる。
- **すり抜けない**: 1 刻みの動きは、自機が横 384・縦 1408 (上)・1536 (下)、敵が横 256・縦 1536 で、どれもタイルの長さ 4096 と、どの箱の短い辺 (3072) より短い。区間を掃く判定はしない。この条件で、上の「先頭の 1 列」の解き方が正しく、厚さ 1 タイルの足場も天井も通り抜けない。
- **単体の試験** (`Platformer.Tiles`・`Rules` の `test`。値は下のケースと同じで、手で導いた):
  - 壁にちょうど接する: 面 0 で `x = 29696` (`x + 3072 = 32768` が壁の列 8 の左の辺) から右を 1 刻み押すと、`vx = 32` で重なり、`x = 29696` に戻り `vx = 0`。1 副画素離れた `x = 29695` からは、1 副画素動いて 29696 で止まる。
  - 角を落ちる: 壁の上 (行 9 の上の辺 36864) へ `y = 24576` から落ちる。`x = 29697` (箱の右の辺が壁の列に 1 副画素かかる) は刻み 15 に壁の上 `y = 36864 − 3584 = 33280` に着く。`x = 29696` (ちょうど接する) は壁の横を落ち、刻み 25 に床 (`y = 45568`) に着く。
  - 足場の端の最後の副画素: 床は列 19 まで (穴は 20〜21)。`x = 81919` (箱の左の辺が列 19 の最後の副画素) は接地のまま、`x = 81920` は落ちる。
  - 天井: 面 0 の天井 (行 7、下の辺 32768) の下で跳ぶ: `x = 46080`・`y = 45568` から、上がる量の和 `1408 k − 32 k (k + 1)` が 12800 を超えるのは `k = 14` (12992)。刻み 13 で `y = 32768` に止まり `Bonked`、`vy = 0`。そこから `32 n (n + 1) ≥ 12800` の `n = 20` で、刻み 33 に床に着く。
  - 頂点での着地 (状態を手で作る): 面 0 で自機を `y + 3584 = 40960` (石虫の足場の上の辺)・`x = 61440 − 3072 − 100`・`vx = 384`・`vy = −64`・接地なしに置き、右を押して 1 刻み。重力で `vy = 0`、横は箱の行が 9 だけなので足場に当たらず 384 進み、縦は動かず、接地の行 10 の列 15 が固いので接地 (`Landed`)。整数の跳躍の上がる量 14784 は 4096 の倍数でないので、タイルの上の床から跳んで頂点がちょうどタイルの上になることはなく、この場合は状態を作って試す。
  - 速い落下 (仮の規則): 面 0 の天井 (行 7、列 11〜13) の上の `x = 46080`・`y = 25087` (`y + 3584 = 28671`、行 7 の上の辺の 1 副画素上) に置き、`vy` を 8192 にして上限も 8192 にした仮の規則で 1 刻み動かすと、`y = 33279` で箱の行は 8 だけになり、行 7 を通り抜ける (掃かない解き方が、この上限では誤ること)。本物の上限 1536 では `y = 25088` (足が行 7 の上の辺) に止まり接地する。
  - 外の列は固く、上と下の行は空: `tileAt (−1) 5 = 1`・`tileAt 32 5 = 1` (面 0)・`tileAt 3 (−1) = 0`・`tileAt 3 14 = 0`。

**状態** (`Platformer.World`。すべて `Int` と、その記録と列)

- `data Hero { MkHero Int Int Int Int Bool Int; }`: 箱の左上の x・y、`vx`・`vy`、接地、向き (1 か −1)。
- `data Kind { Moss; Beetle; }`、`data Enemy { MkEnemy Kind Int Int Int Int Bool; }`: 種類・x・y・向き・`vy`・接地。列は面の文字の行の順 (行ごとに左から)。
- 種は残っているもののタイルの `(c, r)` の列 (面の行の順)。
- `data Puff { MkPuff Int Int Int; }`: 踏んだ敵の煙。描く左上 (面の画素) と残り (16 から)。
- `data Phase { Playing; Dying; Cleared; Over; }` と `timer` (`Dying` と `Cleared` は残り、`Over` は経った刻み (120 で止まる))。
- `data World`: 段階・`timer`・刻みの数・面の番号・点数・残機・自機・敵・種・煙・格子と面の幅・設定 `calm`。
- `data Start { MkStart Int Int Int (Maybe (Int, Int)) Bool; }`: 面・残機・点数・`at`・`calm` (`Platformer.Setup` が作る。既定は 1・3・0・`Nothing`・`False`)。
- 作ったもの (U6a): `World` は `MkWorld Status Hero (List Enemy) (List (Int, Int)) (List Puff) Grid Bool` で、`data Status { MkStatus Phase Int Int Int Int Int; }` が段階・`timer`・刻みの数・面・点数・残機をまとめる。格子は `Platformer.Tiles` の `data Grid { MkGrid (Array Int) Int; }` (タイルの値と幅。`Data.Array` は `import Data.Array (Array, fromList, (!));` で名前を取り込む)。`Died` の原因は `Platformer.Rules` の `data Cause { Hurt Kind; Thorns; Fall; }` (行では `moss`・`beetle`・`spikes`・`fall`)。面のデータの確かめは `Platformer.Levels.levelProblems` (誤りの文の列。よい面は空)。
- **面の作り直し** (`resetLevel`、始めと、死んだ後と、面を越えた後と、始め直し): その面の格子を作り、自機を `S` の位置・`vx = vy = 0`・接地・向き 1、種を面のすべての `o`、敵を面のすべての `m`・`b` (`calm` ならなし。`calm` は始め直しの後も続く)、煙をなしにする。点数と残機は変えない。
- `start : Start -> World`: `Playing`・`timer` 0・刻み 0、その面を作り直し (事象なし)。`at (X, Y)` があれば自機の位置だけを `(X, Y)` にし、接地は上の「接地」の判定で決める。`at` は始めだけで、死んだ後の作り直しは `S` の位置に戻す。

**入力**: `data Pad { MkPad Int Int; }`: 押している動作と、この刻みで押した動作のビットの集合。左 (1)・右 (2)・跳ぶ (4)。焦点を失った取り消しは、離したのと同じ。

**1 刻みの規則** (`Platformer.Rules.step : Pad -> World -> (World, List Note)`。この刻みの初めの段階で分け、この順に行う。事象は起きた順)

1. **入力**: `held` と `pressed`。
2. **煙** (どの段階でも): 残りから 1 を引き、0 なら消す。この刻みで足す煙は 16 で始まり、この刻みでは減らない。
3. **`Playing` の刻み**: 初めの自機の `y0` と接地 `g0`、各敵の初めの `ey0` を覚え、次の (a)〜(m) を行う。死んだ (`die`) か面を越えたら、その刻みの残りの (a)〜(m) は行わない。
   - (a) 横の速さと向き (上の「物理の定数」)。
   - (b) 跳ぶ (押した刻みで `g0` が真なら `vy = −1408`、接地を偽、`Jumped`)。(c) 離した切り (`held` に跳ぶがなく `vy < −512` なら −512)。(d) 重力 (`vy = min(1536, vy + 64)`)。
   - (e) 横に動かして解く (当たれば `vx = 0`)。(f) 縦に動かして解く (当たれば `vy = 0`、上向きなら `Bonked`)。(g) 接地を決め、接地なら `vy = 0`、`g0` が偽なら `Landed`。`dy = y − y0`。
   - (h) 敵 (列の順に、下の「敵」の規則で動かす)。`y ≥ 57344` になった敵を消す (事象なし)。
   - (i) 敵との接触: 列の順に、自機の箱と重なる敵を見る。`dy > 0` かつ `y0 + 3584 ≤ ey0` (この刻みの初めに、自機の足が敵の頭より上か同じ高さにいた) なら踏む。ほかの重なる敵は「当たる敵」。踏んだ敵をすべて、列の順に、消して点を足し (`min(999999, 点数 + 点)`)、煙を `((ex >> 8) − 1, (ey >> 8) − 4)` に 16 で足す (`Stomped 種類 点`)。1 つでも踏んだら `vy = −768`、接地を偽。続けて、当たる敵があれば、その最初の敵の種類で `die` (踏んだ点は残る)。
   - (j) 種: 自機の箱と重なる種を、列の順にすべて消し、1 つにつき点数を `min(999999, 点数 + 10)` にする (`Picked c r`)。
   - (k) 茨: 自機の箱の覆うタイルのうち茨で、その下半分の箱と重なるものがあれば `die` (茨)。
   - (l) 落ちる: `y ≥ 57344` (箱の上の辺が面の下の外) なら `die` (落下)。
   - (m) 灯の石: 自機の箱の覆うタイルに灯の石があれば `Cleared`・`timer` 90 (`LevelClear 面`)。
   - `die 原因`: 残機を `max(0, 残機 − 1)`、`Dying`・`timer` 60 (`Died 原因 残機`)。自機の位置と速さはそのまま残す (その後は使わない)。
4. **`Dying` の刻み**: `timer` から 1 を引く。0 になったら、残機が 1 以上なら面を作り直して `Playing` (`LevelStart 面`)、0 なら `Over`・`timer` 0 (`GameOver`)。自機と敵は動かない。
5. **`Cleared` の刻み**: `timer` から 1 を引く。0 になったら面を `min(999, 面 + 1)` にし、作り直して `Playing` (`LevelStart 面`)。自機と敵は動かない。
6. **`Over` の刻み**: `timer ≥ 120` で跳ぶを押した (`pressed`) なら始め直す: 点数 0・残機 3・面 1、作り直して `Playing`・`timer` 0 (`Restarted`、`LevelStart 1`。面 0 から始めても面 1)。ほかは `timer = min(120, timer + 1)`。自機と敵は動かない。
7. 刻みの数に 1 を足す。

- 段階を変えた刻みでは、新しい段階の `timer` は動かない (次の刻みから): 刻み `s` に死ぬと、`Dying` の 60 は刻み `s + 1`〜`s + 60` で 0 になり、刻み `s + 60` で作り直す (`LevelStart`)。面を越えた刻み `s` の 90 は刻み `s + 90` で次の面を始める。`Over` になった刻み `s` の 0 は、刻み `s + n` の後に `n`。

**敵** (`Platformer.Rules`。規則の 3 (h)。どちらも同じ重力とタイルの解き方を使い、敵どうしは当たらない。茨・種・灯の石は見ない)

1. `vy = min(1536, vy + 64)`。
2. 横: `v = 向き × 速さ` (苔玉 128、石虫 256)、`x' = x + v`。
   - 石虫だけ: 前の刻みの終わりに接地していれば、動いた先の箱の前の端の副画素 `f` (右向きは `x' + 3584 − 1`、左向きは `x'`) の真下のタイル `(f >> 12, (y + 3072) >> 12)` が固くなければ、向きを逆にし、この刻みは横に動かない (足場の端から出ない。前の端は足場の最後の副画素までしか行かない)。
   - そうでなければ `moveX` で動かし、当たったら向きを逆にする (位置は壁に接する所)。
3. 縦: `moveY`、当たれば `vy = 0`。接地を決め、接地なら `vy = 0`。
- 苔玉は足場の端で止まらないので、穴に落ちる。`y ≥ 57344` で消える (事象なし)。
- 導き (面 0、自機は動かない `patrol` のケース): 石虫は `x = 65792` から左へ 256 ずつ、刻み 16 の後 61440 (前の端が足場の列 15 の最初の副画素)。刻み 17 は先の 61184 の真下 (列 14、行 10) が空なので、向きを右に替えて動かない。刻み 19 の後は 61952。苔玉は `x = 110848` から左へ 128 ずつ、刻み 33 の後 106496 (囲いの石組みの右の辺にちょうど接する、当たらない)。刻み 34 に 106368 で重なり、106496 に戻って右向き。刻み 39 の後 107136。

**事象** `data Note` と、再生の app の行 (`Platformer.Digest.noteText`) と合図

| 事象 | 行 | 合図 |
|---|---|---|
| `Jumped` | `jump` | 0 |
| `Landed` | `land` | なし |
| `Bonked` | `bonk` | 1 |
| `Picked c r` | `seed at C,R` | 2 |
| `Stomped k p` | `stomp KIND for P` (`KIND` は `moss`・`beetle`) | 3 |
| `Died cause n` | `died (CAUSE), lives N` (`CAUSE` は `moss`・`beetle`・`spikes`・`fall`) | 4 |
| `LevelClear n` | `level N clear` | 5 |
| `LevelStart n` | `level N start` | 6 |
| `GameOver` | `game over` | 7 |
| `Restarted` | `restart` | なし |

**点数・残機・面・終わり** (どの数にも上限がある)

- 点: 種 10・苔玉 100・石虫 200。点数は 999999 で止まる (6 桁)。残機は 3 から (設定で 1〜9)。増えない。面は 999 で止まる。
- 1 回当たると (敵の横・茨・落下) 残機を 1 引き、面を初めから (種と敵も元に戻して) やり直す。途中の印 (チェックポイント) はない。
- 終わり: 残機が 0 で `Dying` が終わる (`GameOver`)。`Over` は 120 刻みの後、跳ぶを押すと面 1 から始め直す。

**あふれ** (`Int` は 64 ビットで、`+`・`−`・`×` はラップする。ラップには頼らず、どの値も `2^62` より十分小さく保つ)

- 点数 ≤ 999999、面 ≤ 999、残機 ≤ 9、`timer` ≤ 120、敵 ≤ 16、種 ≤ 64、煙 ≤ 16 (面の敵の数まで。作り直しで消える)。
- 位置: x は面の中 (左右の外は固い) で `0 ≤ x < 200 × 4096 < 2^20`。y は、行 0 の上に立って跳び、踏んで弾んでも `−3584 − 14784 − 4224 > −2^15` より大きく、落ちた刻み (`y ≥ 57344` で `die`、敵は消える) の後は動かないので `< 57344 + 1536`。速さは `|vx| ≤ 384`・`|vy| ≤ 1536`。
- 掛け算はタイルの位置 (`c·4096`、`r × 幅 + c`) とハッシュだけ。刻みの数は 1 刻みに 1。ハッシュは §12.2.1 と同じ (`h < 2^32`、積は `2^57` 未満)。

**画面の追いかけ** (`Platformer.World.camera`。自機の位置の純粋な関数で、状態に持たない)

- `camera w = clamp(0, 16 × 幅 − 320, (x >> 8) + 6 − 160)` (画素。`(x >> 8) + 6` は自機の箱の中心、画面の中央 160 に置く)。縦は動かない。不感帯はない (自機は面の端の近くのほかは、いつも画面の同じ位置にいる)。
- 例: 面 0 (幅 32、右の端 192) の始め `x = 8704` は `34 + 6 − 160 < 0` で 0。`x = 46080` は `180 + 6 − 160 = 26`。`x = 81919` は 165、`x = 128000` (右の壁に接する) は `500 + 6 − 160 = 346` を 192 に切る。
- 描くもの (下の「場面」) は面の画素から `cam` を引いて置く。タイルは、列 `cam >> 4` から `min(幅 − 1, (cam + 319) >> 4)` まで (20 か 21 列) の、空でないものだけを描く。種・敵・煙は、描く絵の矩形が画面の横の範囲に少しでもかかるもの (`sx + 絵の幅 > 0` かつ `sx < 320`) だけを描く。

**共通の層**: §12.2.1 のモジュール (`Game.Hash`・`Game.Step`・`Game.Synth`・`Game.Input` のキーとパッド・`Game.Script` のキーとパッドの命令・`Game.Run` の `runFixed`・`runFixedWith`・`Game.Test` の 3 通りの試験の道具) をそのまま使う。新しいものはどれもこのゲームだけが使うのでコアと GUI に置き、**`lib/cirkalang` は変えない**。IR の門は変わらない (U6a〜U6c は新しい app を足すだけで、apps は IRHASH の組にない)。

**再生の app** (`platformer-cui`。Vulkan なし・`Float` なし・時刻なし・乱数なし)

- 台本 (標準入力。行・空白・注釈・数の語 (18 字まで) と 1000 万刻みの上限は §12.2.1 と同じ):
  - **設定の行** (最初の命令より前だけ。同じ語が 2 度あれば後のもの。`Platformer.Setup` が読み、画面なしの app も同じものを使う): `level N` (0〜999、既定 1)、`lives N` (1〜9、既定 3)、`score N` (0〜999999、既定 0)、`at X Y` (自機の箱の左上の副画素。既定はなく、面の `S`)、`calm` (敵を置かない)。再生の app だけの設定 `every N` (0〜10000000、既定 0)。
  - `at` の範囲は、台本を全部読んだ後に、そのときの `level` の面で確かめる: `0 ≤ X ≤ 幅 × 4096 − 3072`・`0 ≤ Y ≤ 57344 − 3584 = 53760` で、箱が固いタイルと重ならないこと。誤りは最後の `at` の行の番号で出す。
  - **命令**:

| 命令 | 刻み | 中身 |
|---|---|---|
| `hold ACTIONS [N]` | N (既定 1) | `ACTIONS` は `L`・`R`・`J` (左・右・跳ぶ) の 1 字以上の並び (順は問わず、重なりも可) か `-`。押したまま `N` 刻み (0 以上) |
| `repeat N C1; C2; …` | N × (各命令の刻み) | §12.2.1 と同じ規則 |
| `show` | 0 | 要約の行 |
| `enemies` | 0 | `enemies at S: N` の行と、敵ごとに `enemy I: KIND X,Y (XS,YS), dir D, ground yes\|no` (`I` は列の順に 0 から、`X,Y` は箱の左上の画素) |

  - 刻みの入力: 刻み `i` の `held` はその刻みの動作、`pressed` は `held` のうち刻み `i − 1` で押していなかった動作 (最初の刻みは何も押していない)。
  - 台本を全部読んで誤りがないことを確かめてから、刻みを進める。
- **出力** (標準出力):
  - 事象: `step S: <事象の行>` (`S` はその刻みの前の刻みの数、0 から)。
  - 要約 (`show` と `every`): `at S: level N, phase P, score C, lives L, hero X,Y (XS,YS), speed VX,VY, ground yes|no, camera CX, enemies E, seeds K` (`P` は `playing`・`dying`・`cleared`・`over`、`X,Y` は自機の箱の左上の画素 (`>> 8`)、`CX` は画面の追いかけ)。`every N` (`N ≥ 1`) の行は、刻みの数が `N` の倍数になった刻みの事象の行の後。
  - 最後に `end: steps S, level N, score C, lives L, phase P, hash H`。
- **ハッシュ** (`Platformer.Digest.hash`): `Game.Hash.fnvInts` に、次の値をこの順に渡す。
  1. 刻みの数、段階 (0 `playing`・1 `dying`・2 `cleared`・3 `over`)、`timer`、面、点数、残機。
  2. 自機の x・y・`vx`・`vy`・接地 (0/1)・向き。
  3. 敵の数と、各々の種類 (0 苔玉・1 石虫)・x・y・向き・`vy`・接地 (0/1)。
  4. 種の数と、各々の `c`・`r`。
  5. 煙の数と、各々の x・y・残り。
  - 格子と幅 (面の番号で決まる) と `calm` と前の刻みの押下は入れない。Python のモデルは同じ値の列を作り、`n mod 2^64` のバイトにかける。
- **誤り** (`script line N: <理由>` を標準出力に 1 行、終了コード 2、何も動かさない):
  - `unknown command X`、`X must come before the first command`
  - `usage: level N (0 to 999)`・`usage: lives N (1 to 9)`・`usage: score N (0 to 999999)`・`usage: at X Y (the hero's box inside the level and clear of solid tiles)` (語の数・数の形・範囲・重なりのどれの誤りも)・`usage: calm`・`usage: every N (0 to 10000000)`
  - `usage: hold ACTIONS [N] (ACTIONS of L, R and J, or -)`・`usage: repeat N C1; C2; ...` (中の空の命令と設定の語も)・`usage: show`・`usage: enemies`
  - `the script has more than 10000000 steps`
  - 引数があれば `usage: platformer-cui < SCRIPT` と終了コード 2 (`argCount`。`Std.Env` は取り込まない)。
- **Windows と arm64 でも同じ出力になる理由**: §12.2.1 と同じ (整数だけ、`ashr`、0 での割り算なし: 割るのは面の番号の `(n − 1) mod 3` だけで、`n ≥ 1`。乱数・時刻・環境変数を読まない。`Data.Array` の引きは範囲の中だけ)。
  - **静的な確かめ** (U6a): `tests/cross_build.rs` の `the_platformer_replay_uses_integers_only` が、`apps/games-core/platformer/src/**`・`platformer/cui/src/**` と `lib/cirkalang/game/Game/Hash.cirka`・`lib/cirkalang/core/Data/Array.cirka`・`lib/cirkalang/core/Data/Borrow.cirka` (`Data.Array` が取り込む。U6a のレビューで足した) が注釈の外に `Float`・`toFloat`・`floor`・`Std.Random`・`Std.Time`・`Std.Env`・`Cap Clock`・`Gui`・`Vulkan`・`Game.Random` を持たず、`import` が許した表 (`Data.String`・`Data.Array`・`Data.Borrow` (`Data.Array` が取り込む)・`Game.Hash`・`Platformer.*`・`Replay.*`、再生の app の `Std.IO`・`Std.Process`) の中だけであることを確かめる (`Data.Array.Unboxed` は表にないので取り込めない)。弾幕の作った形 (ゲームごとの許す表を取る確かめの関数) に表を 1 つ足す (作ったもの: `PLATFORMER_RULES`。悪い例 (`Data.Array.Unboxed`・弾幕のモジュール・`Float`・`Game.Random`・`Vulkan`・`Cap Clock`・`Std.Env`) で落ちることを先に試し、コアの 7 つのモジュールと app の 3 つが見つからなければ失敗する。注釈の外の語は文字列の中も数えるので、試験の文言にも `floor` を書かない)。`tests/targets.rs` の `the_platformer_replay_has_no_floating_point_on_aarch64` (U6c) は、`replay_float_check` にゲームの名前 `platformer` を渡す。
- **x86-64 と arm64 の一致の確かめ方**: §12.2.1 と同じ。Linux x86-64 は apps のハーネス、Windows は U1b-4 の仕組み (U6a が `check-cross-artifacts.py` の `CUI_GAMES` に `platformer` を足す。実行ファイルは `bin/platformer_cui.exe`・`bin/platformer_cui-debug.exe`、マニフェストの行は `platformer_cui-<ケース>`)、macOS arm64 は `scripts/mac-gui-smoke.sh` の名前 `platformer_replay` (U6c。名指ししたときだけ、`bullet_hell_replay` と同じ手順で `cui/tests/cases/` を比べる)。

**GUI** (`platformer-gui`)

- `PlatformerGui.Play`:
  - 状態は `Platformer.World` と、最後の刻みの事象。`update` は割り当てから `Pad` (`held = heldMask`、`pressed = pressedMask`) を作り、`Platformer.Rules.step` を 1 回。合図は事象の順に `PlaySound` (上の表の番号。合図のない事象は飛ばす)。`view` は `PlatformerGui.Look.scene`。
  - `platformer : Start -> Def Play`: 解像度 320 × 240。`init` の引数 (シード) は使わない。`stepConfig` は `Step.defaultConfig`。
  - `bindings : List Binding` (1 つの元は 1 つの動作だけに結ぶ。スティックの不感帯 250・閾値 500):

| 動作 (番号) | キー (スキャンコード) | パッドのボタン | 軸 |
|---|---|---|---|
| 左 (0) | `scanLeft` (80)・`scanA` (4) | `padDpadLeft` (13) | `AxisLow axisLeftX` |
| 右 (1) | `scanRight` (79)・`scanD` (7) | `padDpadRight` (14) | `AxisHigh axisLeftX` |
| 跳ぶ (2) | `scanSpace` (44)・`scanUp` (82)・`scanW` (26) | `padSouth` (0) | なし |

  - どのキーも `Game.Script` の名前 (`left`・`a`・`right`・`d`・`space`・`up`・`w`) で押せる。上と下の軸は使わない (下は何もしない)。
- `PlatformerGui.Sound`: `bank` (合図の番号の順)。どれも自作の短い音 (U6b のレビューで、聞き覚えのある旋律でないことを確かめる)。

| 合図 | 音 |
|---|---|
| 0 跳ぶ | `Plays (MkEffect 0 (Square 2) 67 79 24 3600 64)` |
| 1 頭を打った | `Plays (MkEffect 1 Noise 60 48 24 2400 96)` |
| 2 種を拾った | `Plays (MkEffect 2 (Square 4) 88 96 24 2400 56)` |
| 3 踏んだ | `Plays (MkEffect 1 Noise 84 60 24 4800 112)` |
| 4 死んだ | `Plays (MkEffect 0 Triangle 72 36 48 19200 128)` |
| 5 面を越えた | `Tune` 72/2・76/2・79/2・84/2・79/2・84/6 (高さ/刻み) |
| 6 面の始め | `Tune` 67/2・72/2・76/4 |
| 7 終わり | `Tune` 64/4・60/4・55/8 |

- 1 つだけ鳴らしたときの長さとハッシュ (`Synth` のモデル、末尾の 0 を除く): 0 は 3624 標本・201871695、1 は 2424・3694117759、2 は 2424・3764652049、3 は 4824・2800774619、4 は 19248・3109748247、5 は 48000・871637973、6 は 24000・2282002183、7 は 48000・2196917099。U6b は同じモデルで確かめる。

**絵の集まり** (`PlatformerGui.Art`。`packAtlas 320` でこの順に詰める。絵はすべて不透明か完全に透明で、色のアルファは 255。描くものの色もいつも白 (アルファ 255)。混ぜる画素はないので、画素の比較は `agreement` で全体を許し 0)

| 番号 | 絵 | 大きさ | 絵の集まりの中 (Python で §4.5 の詰め方を写して求めた) |
|---|---|---|---|
| 0〜94 | 字形 (`Game.Font`、空白が 0) | 8 × 8 | 1 棚に 35 字。94 は (216, 18) |
| 95 | 自機 (立ち) | 16 × 16 | (225, 18) |
| 96・97 | 自機 (走り 1・2) | 16 × 16 | (242, 18)・(259, 18) |
| 98 | 自機 (宙) | 16 × 16 | (276, 18) |
| 99 | 自機 (死んだ) | 16 × 16 | (293, 18) |
| 100・101 | 苔玉 (1・2) | 16 × 16 | (0, 35)・(17, 35) |
| 102・103 | 石虫 (1・2) | 16 × 16 | (34, 35)・(51, 35) |
| 104 | 煙 | 16 × 16 | (68, 35) |
| 105 | 光る種 | 8 × 8 | (85, 35) |
| 106 | 土 | 16 × 16 | (94, 35) |
| 107 | 石組み | 16 × 16 | (111, 35) |
| 108 | 茨 | 16 × 16 | (128, 35) |
| 109 | 灯の石 | 16 × 16 | (145, 35) |
| 110 | 帯 (縁 2 画素 `(200, 160, 72)`、中 `(24, 20, 48)`) | 160 × 24 | (0, 52) |
| 111 | 状態の行 (行 0〜13 `(20, 16, 36)`、行 14〜15 `(200, 160, 72)`) | 320 × 16 | (0, 77) |
| 112 | 空 `(40, 36, 80)` | 320 × 240 | (0, 94) |

- 絵の集まりは 320 × 334。
- 自機の絵は右を、苔玉と石虫の絵は左を向く (`FlipX` で反対を向く)。自機の 5 つの絵は体 (行 0〜12) が同じで、足 (行 13〜15) と目だけが違う。
- 色 (字ごと。`.` は透明):
  - 自機 (95〜99): `k (54, 34, 28)`・`c (196, 112, 64)`・`l (236, 176, 112)`・`e (24, 20, 28)`・`s (110, 58, 36)`・`f (90, 60, 44)`
  - 苔玉 (100・101): `k (30, 50, 30)`・`g (70, 140, 60)`・`l (140, 200, 90)`・`e (240, 240, 210)`・`p (20, 20, 20)`
  - 石虫 (102・103): `k (40, 40, 48)`・`s (120, 124, 140)`・`l (176, 180, 196)`・`e (220, 60, 60)`・`f (60, 60, 70)`
  - 煙 (104): `w (240, 236, 220)`・`y (250, 220, 120)`。種 (105): `y (250, 210, 80)`・`o (200, 140, 40)`・`w (255, 250, 220)`
  - 土 (106): `g (80, 160, 70)`・`d (50, 110, 50)`・`b (120, 80, 50)`・`m (90, 58, 38)`・`s (150, 130, 110)`。石組み (107): `k (60, 60, 76)`・`a (150, 150, 170)`・`b (110, 110, 130)`
  - 茨 (108): `k (30, 60, 30)`・`t (60, 120, 60)`・`p (220, 220, 200)`。灯の石 (109): `k (50, 46, 60)`・`s (150, 146, 160)`・`y (255, 230, 140)`・`w (255, 255, 230)`
- 絵 (U6b はこれをそのまま `PlatformerGui.Art` の文字の行に写す):

```
95 (自機 立ち)
......kkkk......
......kkkk......
....kkcccckk....
...klllccccck...
..kclllcccccck..
..kclllccceeck..
.kcccccccceecck.
.kcccccccccccck.
.kcccccccccccck.
..kcccccccccck..
..kccsssssscck..
...kcccccccck...
....kkcccckk....
....ff....ff....
...fff....fff...
................

96 (自機 走り 1)
......kkkk......
......kkkk......
....kkcccckk....
...klllccccck...
..kclllcccccck..
..kclllccceeck..
.kcccccccceecck.
.kcccccccccccck.
.kcccccccccccck.
..kcccccccccck..
..kccsssssscck..
...kcccccccck...
....kkcccckk....
...ff......ff...
..fff.......fff.
................

97 (自機 走り 2)
......kkkk......
......kkkk......
....kkcccckk....
...klllccccck...
..kclllcccccck..
..kclllccceeck..
.kcccccccceecck.
.kcccccccccccck.
.kcccccccccccck.
..kcccccccccck..
..kccsssssscck..
...kcccccccck...
....kkcccckk....
.....ff..ff.....
.....ff..ff.....
................

98 (自機 宙)
......kkkk......
......kkkk......
....kkcccckk....
...klllccccck...
..kclllcccccck..
..kclllccceeck..
.kcccccccceecck.
.kcccccccccccck.
.kcccccccccccck.
..kcccccccccck..
..kccsssssscck..
...kcccccccck...
....kkcccckk....
.....ff..ff.....
................
................

99 (自機 死んだ)
......kkkk......
......kkkk......
....kkcccckk....
...klllccccck...
..kclllcccccck..
..kclllccececk..
.kcccccccceccck.
.kcccccccececck.
.kcccccccccccck.
..kcccccccccck..
..kccsssssscck..
...kcccccccck...
....kkcccckk....
...ff......ff...
................
................

100 (苔玉 1)
.......l........
.....l.l.l......
.....l.l.l......
.....kkkkkk.....
....kkggggkk....
...klllgggggk...
..kglllggggggk..
..kglllggggggk..
..keeggeeggggk..
.kgepggepgggggk.
..kggggggggggk..
..kggggggggggk..
..kggggggggggk..
...kggggggggk...
....kkggggkk....
.....kkkkkk.....

101 (苔玉 2)
........l.......
....l..l..l.....
.....l.l.l......
.....kkkkkk.....
....kkggggkk....
...klllgggggk...
..kglllggggggk..
..kglllggggggk..
..keeggeeggggk..
.kgepggepgggggk.
..kggggggggggk..
..kggggggggggk..
..kggggggggggk..
...kggggggggk...
....kkggggkk....
.....kkkkkk.....

102 (石虫 1)
................
................
................
................
................
.....kkkkkk.....
...kkkkkkkkkk...
...klllsssssk...
..kslllssssssk..
.ekkkkkkkkkkkk..
.essssssssssssk.
.kssssssssssssk.
.kkkkkkkkkkkkkk.
..f...f...f..f..
.f...f...f..f...
................

103 (石虫 2)
................
................
................
................
................
.....kkkkkk.....
...kkkkkkkkkk...
...klllsssssk...
..kslllssssssk..
.ekkkkkkkkkkkk..
.essssssssssssk.
.kssssssssssssk.
.kkkkkkkkkkkkkk.
...f...f...f..f.
..f...f...f..f..
................

104 (煙)
................
.......w.w......
....w.w.w.w.....
...w.w.....w....
..w.........w...
...w..yyyy...w..
..w..yy..yy...w.
.w...y....y..w..
..w..y....y...w.
.w...yy..yy..w..
..w...yyyy..w...
...w.........w..
....w.....w.w...
.....w.w.w.w....
......w.w.......
................

105 (光る種)
...ww...
..wyyo..
.wyyyyo.
.yyyyyo.
.yyyyoo.
.oyyooo.
..oooo..
...oo...

106 (土)
gggggggggggggggg
gdgggdggggdgggdg
ddgdddgdddgdddgd
bdbbbdbbbdbbbdbb
bbbbbbbbbbbbbbbb
bbbmbbbbbbbbmbbb
bbbbbbbsbbbbbbbb
bmbbbbbbbbbbbbmb
bbbbbbbbbbmbbbbb
bbbbsbbbbbbbbbbb
bbbbbbbbbbbbbsbb
bbmbbbbbmbbbbbbb
bbbbbbbbbbbbbbbb
bbbbbbsbbbbbmbbb
bmbbbbbbbbbbbbbb
bbbbbbbbbbbbbbbb

107 (石組み)
kkkkkkkkkkkkkkkk
kaaaaaakaaaaaaak
kabbbbbkabbbbbbk
kabbbbbkabbbbbbk
kabbbbbkabbbbbbk
kabbbbbkabbbbbbk
kbbbbbbkbbbbbbbk
kkkkkkkkkkkkkkkk
kaaakaaaaaaakaak
kabbkabbbbbbkabk
kabbkabbbbbbkabk
kabbkabbbbbbkabk
kabbkabbbbbbkabk
kabbkabbbbbbkabk
kbbbkbbbbbbbkbbk
kkkkkkkkkkkkkkkk

108 (茨)
................
................
................
................
................
................
................
................
..p.....p.....p.
..p.....p.....p.
.ktk...ktk...ktk
.ktk...ktk...ktk
kttk..kttk..kttk
ttttkkttttkktttt
tttttttttttttttt
kkkkkkkkkkkkkkkk

109 (灯の石)
......kkkk......
.....kssssk.....
....kkkkkkkk....
....kywwwwyk....
....kwwyywwk....
....kwyyyywk....
....kwwyywwk....
....kywwwwyk....
....kkkkkkkk....
.....kssssk.....
......kssk......
......kssk......
......kssk......
.....kssssk.....
....kssssssk....
...kkkkkkkkkk...
```

**場面** (`PlatformerGui.Look.scene`。どれも層 0、列の順に描く。`cam` は画面の追いかけ、`s` は状態の刻みの数。位置は画素)

1. 空 (112) を (0, 0)。
2. タイル (行ごとに上から、行の中は左から): 列 `cam >> 4` から `min(幅 − 1, (cam + 319) >> 4)` の空でないタイルを `(16c − cam, 16r + 16)` に。土 (106)・石組み (107)・茨 (108)・灯の石 (109)。
3. 種 (105) (列の順): `(16c + 4 − cam, 16r + 20)`。
4. 敵 (列の順): `((x >> 8) − 1 − cam, (y >> 8) − 4 + 16)`。苔玉は `100 + ((s >> 3) and 1)`、石虫は `102 + ((s >> 2) and 1)`。右向き (向き 1) なら `FlipX`。
5. 煙 (104) (列の順): `(x − cam, y + 16)`。
6. 自機 (`Over` のほか): `((x >> 8) − 2 − cam, (y >> 8) − 2 + 16)`。絵は、`Dying` なら 99、接地していなければ 98、`vx ≠ 0` なら `96 + ((s >> 2) and 1)`、ほかは 95。向きが −1 で `Dying` でなければ `FlipX`。
7. 状態の行 (111) を (0, 0)。
8. 文 (白、`Game.Font.text`): `SCORE` と点数の 6 桁 (0 で埋める) を (8, 4)、`LEVEL N` を (128, 4)、`LIVES N` を (256, 4)。
9. 段階の表示 (白): `Cleared` なら帯 (110) を (80, 100) と `LEVEL N CLEAR` を `(160 − 4 · 字数, 108)` に。`Over` なら帯を (80, 100)、`GAME OVER` を (124, 103)、`timer = 120` なら `PRESS JUMP` を (120, 113) に。

- 描く範囲の外の種・敵・煙は描かない (上の「画面の追いかけ」)。自機は画面の追いかけでいつも画面の中にいる。
- **描くものの数**: 4 つの面で、初めの状態の種と敵を置いたまま `cam` を 0 から右の端まで動かすと、タイル・種・敵の和が一番多いのは面 2 の `cam = 133` (タイル 62・種 4・敵 2) で、描くものは 99 (空 1・タイル 62・種 4・敵 2・自機 1・状態の行 1・文 28)。上限は、タイルの多い画面 62 (面 2) と、一番多い面の種 11・敵 9・煙 9 (面 3) に、空・自機・状態の行・文 28・`Over` の表示 20 (帯 1・`GAME OVER` 9・`PRESS JUMP` 10) を足して **142**。

**画面なしの `main`** (`platformer-headless`。窓は 320 × 240 で倍率 1・左上 (0, 0)。§12.2.1 と同じ `Sink` の後端と `runFixedWith`)

- 台本: 設定の行 (`Platformer.Setup` の `level`・`lives`・`score`・`at`・`calm`。`every`・`show`・`enemies` は再生の app だけ) の後に `Game.Script` の命令。誤りは窓を開かずに `script line N: …` と終了コード 2。
- 出力: §12.2.1 と同じ形。刻みを実行したフレームだけ `frame F: step S: <事象の行>`、フレームの刻みの数がフレーム 0 で 0・ほかで 1 でなければ `pacing: frame F ran N steps`、最後に再生の app と同じ `end: …` と `summary: frames F, audio N samples, audio hash A`。
- 期待の出力は台本とコアの規則から書く。`end:` の行は、同じ刻みの入力を持つ再生の app のケース (双子) と同じ文字列。音のハッシュは、事象から合図の始まりの標本 (`2400 + 800 S`) を決め、`Synth` の Python のモデルで求める。
- 作った形 (U6b): `at` が面に合うか (`Platformer.Setup.placeFits`) は台本をすべて読んでから確かめ、合わなければ再生の app と同じく最後の `at` の行の誤り (`script line N: usage: at X Y (…)`、終了コード 2) にする。事象はどれも行を持つ (着地と始め直しも) ので、刻みを実行したフレームの事象はすべて出る。

**参照の絵** (`reference PATH [LEVEL [STEPS]]`、`Headless.Reference`。§9.3 の 3): 面 `LEVEL` (0〜999、既定 1) の初めの状態 (ほかの設定は既定) から、何も押さずに `STEPS` 刻み (0〜1000000、既定 0) 進めた状態の場面を、`Game.Test.render` で倍率 1・窓が論理の大きさ (320 × 240、帯なし) として描き、PNG で書く。GPU は使わない。

- 出力: `wrote PATH: 320 x 240, level N, steps K`。終了コード: 0、1 (`cannot write PATH: …` か絵の集まりの誤り)、2 (`usage: platformer-headless reference PATH [LEVEL [STEPS]]`)。どれも標準出力に 1 行。
- 何も押さない実行は決定的なので、同じ面と刻みの数なら窓の app と同じ状態になる (敵は動き、自機に当たれば死ぬ。面 3 の 300 刻みは、刻み 166 に苔玉に当たり、刻み 226 に始め直した状態)。この設計のモデルの絵のハッシュ (§8 の FNV-1a、RGBA のバイト) は、面 1・0 刻みが 3097436319、面 0・0 刻みが 4241910612、面 3・300 刻みが 1394683494。

**窓の app** (`platformer-sdl`。§9.3 の 1・2)

- 引数 `[LEVEL]` (`PlatformerGui.Args`。1〜999、既定 1。面 0 は試しの面なので窓の app では選べない)。ほかは `usage: platformer-sdl [LEVEL] (LEVEL is 1 to 999)` と終了コード 2。
- 窓は 960 × 720 (倍率 3)、題名 `Platformer`。`Vulkan.MkOptions "platformer" False`。`Game.Run.withEnvironment` を通す (`CIRKA_GAME_FRAMES` の誤りは終了コード 2、最後の絵が書けなければ 1)。後端は `Gui.Sdl.backend` (音も SDL3)。
- 終わりに `platformer-sdl: level N, steps K, score C` (`N` は始めの面、`K` は最後の状態の刻みの数)。実行の誤りは `Game.Run.errorText` と終了コード 1。
- Mac の無人の確認 (U6c が `mac-gui-smoke.sh` に足す。名指ししたときだけ。§12.2.2 の `bullet_hell_sdl` と同じ形): `platformer_sdl` を `CIRKA_GAME_FRAMES=180`・`CIRKA_GAME_PNG` で動かし (上限 120 秒、終了コード 0 と PNG で合格)、`steps K` を読んで `platformer_reference` (`reference PATH 1 K`) を動かす。比較はスクリプトでしない。確かめること・確かめないことは §10 と同じ。
- 作り方は弾幕の窓の app と同じ: `Main.cirka` は `PlatformerGui.Args` の `levelOf` と `windowUsage` を使い、`Platformer.World.MkStart level 3 0 Nothing False` (`reference` と同じ始め) から `Game.Run.runFixed` を動かす。パッケージは `platformer` と `platformer-gui` だけに依存する。`tests/build.opts` は `link: no`。
- **作った形** (U6c): `Main.cirka` は弾幕のものの形を写した。使い方の行は標準エラーで終了コード 2、`Game.Run.runFixed su a (platformer st) stepConfig bank 0` (種は使わない。`platformer`・`stepConfig` は `PlatformerGui.Play`、`bank` は `PlatformerGui.Sound`、絵の集まりは `PlatformerGui.Art.platformerAtlas`)。終わりの行は標準出力、実行の誤りと絵の集まりの誤りは標準エラーで終了コード 1 (`R.withEnvironment` の誤りは終了コード 2)。`link: no` なのでケースはなく、apps のハーネスではプロジェクトの段 (fmt・lint・test・build) だけが増える。`REQUIRED_GUI` は 18 個になった。§9.3 の 3 つの静的な試験 (`tests/cross_build.rs`) は、このゲームの `gui/sdl` と `gui/headless` が見つかることも確かめる。

**画素の比較** (引数 `pixels`): 小さな場面 3 つを `Game.Test.gpuRender` で描き、`agreement`・`bars`・手で選んだ画素・参照の絵のハッシュを出す。どれも倍率 1 で、上下左右に 2 画素の帯がある。混ぜる画素はないので、比較は全体で許し 0 (`0 blended`)。出力の形は §12.2.2 と同じ。

| 場面 | 論理 / 窓 | 中身 | この設計のモデルのハッシュ |
|---|---|---|---|
| 姿 | 96 × 40 / 100 × 44 | 自機 95 を (2, 2)、96 を `FlipX` で (20, 2)、97 を (38, 2)、98 を (56, 2)、99 を (74, 2)。苔玉 100 を (2, 22)、101 を `FlipX` で (20, 22)、石虫 102 を (38, 22)、103 を `FlipX` で (56, 22)、煙 104 を (74, 22)、種 105 を (90, 26) (右へ 2 列はみ出して切れる) | 120238109 |
| タイル | 80 × 40 / 84 × 44 | 土 106 を (−8, 8) (左へはみ出す)・(0, 24)・(16, 24)、石組み 107 を (32, 24)、茨 108 を (48, 24)、灯の石 109 を (64, 8) と (64, 24)、石組み 107 を (72, 4) (灯の石に重なり、右へ 8 列はみ出す) | 4255857177 |
| 状態の行 | 160 × 40 / 164 × 44 | 状態の行 111 を (−80, 0) (左右にはみ出す)、`SCORE 000100` を (8, 4)、帯 110 を (40, 16) (右へはみ出す)、`LEVEL 1 CLEAR` を (36, 24) | 4041668917 |

- 手で選んだ画素 (窓の座標。論理に帯の 2 を足す): 姿の (14, 9) は自機の目 `(24, 20, 28)`、(27, 9) は `FlipX` の走り 1 の目 (反転しないと (32, 9)・(33, 9) にある) `(24, 20, 28)`、(7, 32) は苔玉の目 `(240, 240, 210)`、(34, 32) は `FlipX` の苔玉の目、(41, 33) は石虫の目 `(220, 60, 60)`、(72, 33) は `FlipX` の石虫の目、(97, 30) は種 `(250, 210, 80)`。タイルの (2, 10) は左へはみ出した土の行 0 `(80, 160, 70)`、(57, 34) は茨の透明な画素 (下の黒 `(0, 0, 0)`)、(81, 6) は重なった石組みの縁 `(60, 60, 76)`。状態の行の (2, 17) は行 15 の縁 `(200, 160, 72)`、(161, 18) は帯の縁、(1, 20) は帯の外の黒、(11, 7) は `S` のインク `(255, 255, 255)`。理由は `Headless/Pixels.cirka` の注釈に書く。ハッシュは §8 の規則の Python のモデル (絵の行は `PlatformerGui.Art` のソースから読む) で求め、実行から写さない。上の値はこの設計のモデルの値で、U6b のモデルと合うことを確かめる。
- 作った形 (U6b): 場面の見出しの行は `the figures, 100x44: scale 1`・`the tiles, 84x44: scale 1`・`the status bar, 164x44: scale 1`、帯の画素は 560・496・816 個 (`bars not black: 0 of N`)。手で選んだ画素は上の 14 個 (`figureProbes` 7・`tileProbes` 3・`barProbes` 4)。U6b は新しいモデルを書かず、この設計のモデルの絵と画素で期待の出力を書いた。

**3 通りの試験** (`PlatformerGui.Play` の `test`、§5.4)

- 刻みごとの入力: `level 1` の初めから 600 刻み、`repeat 20 hold R 2; hold RJ 28` と同じ動作の列 (再生の app の `play` と同じ。跳ぶ・踏む・種・頭を打つ・落ちる・始め直しを含む)。`Game.Input.holding bindings prev now` で刻みごとの `Input` にする。
- (a) `oneByOne`、(b) `randomSplit defaultConfig 20261228 600`、(c) `allAtOnce` (`config 60 600 (その経過)`) で `Game.Test.runPaced` を動かし、3 つの最後の状態の `Platformer.Digest.hash` と合図の列 (全体の刻みの番号つき) が同じこと。(a) の合図の刻みの番号と、再生の app の `play` の事象の行の刻みの番号が合うこと (合図のある事象だけ)。

**場面の単体の試験** (`PlatformerGui.Look` の `test`。描くものの位置・絵の番号・反転・順を、上の規則から手で書く。状態は `start` と `step` で作る。数は描くものの数)

1. 初め (`level 1`、刻み 0、敵あり): 75 (空 1・タイル 42 (石組み 2・土 40)・種 3・苔玉 1・自機 1・状態の行 1・文 26 (`SCORE 000000` 12・`LEVEL 1` 7・`LIVES 3` 7))。最初のタイルは石組み 107 を (288, 144) (行 8・列 18)、土の最初は (0, 208)。種は (308, 132)・(164, 164)・(212, 164) の順 (列 21 の種は `340 ≥ 320` で描かない)。苔玉 100 を (240, 192)、反転なし。自機 95 を (32, 192)。
2. 右の端 (`level 0`・`calm`・`at 128000 45568`、刻み 0): 76。`cam` は 192、最初のタイルは石組み 107 を (0, 128) (行 7・列 12)。自機 95 を (306, 192)。
3. 左へ走る (`level 0`・`calm`・`at 40960 45568`・`hold L 5`): x は `40960 − 480 = 40480`、`cam = 158 + 6 − 160 = 4`。種 105 を (64, 196)、自機は走り 2 の 97 (`(5 >> 2) and 1 = 1`) を `FlipX` で (152, 192)。
4. 頂点 (`level 0`・`calm`・`hold J 21`): 宙の 98 を (32, 134) (`30784 >> 8 = 120`)。
5. 茨で死んだ (`level 0`・`calm`・`at 91136 45568`・`hold - 2`・`hold R`): 死んだ 99 を (162, 192)、反転なし (向きは 1)。
6. 面を越えた (`level 0`・`calm`・`at 128000 45568`・`hold J 4`): 90。宙の 98 を (306, 172)、帯 110 を (80, 100)、`LEVEL 0 CLEAR` (13 字) を (108, 108)。帯は状態の行と文の後。
7. `Over` (`level 0`・`calm`・`lives 1`・`at 81920 45568`・`hold - 199`、`timer` 120): 96。自機なし、`cam` 166、帯を (80, 100)、`GAME OVER` を (124, 103)、`PRESS JUMP` を (120, 113)。`hold - 198` では `PRESS JUMP` がない (`timer` 119)。
8. 踏んだ煙と右向きの石虫 (`level 0`・`at 108672 30720`・`hold - 19`): 石虫 102 (`(19 >> 2) and 1 = 0`) を `FlipX` で (48, 160)、煙 104 を (230, 192)、宙の 98 を (230, 181)。順は 石虫・煙・自機。
9. 範囲の外の敵 (`level 0`・`hold - 20`): 石虫 103 を `FlipX` で (241, 160)。苔玉 (x 108288、画面の x は 422) は描かない。

**一番重い場面とフレームの時間** (§8 の 9)

- 描くものは多くて 142 (上の「描くものの数」) で、弾幕の一番重い場面の 1034 の約 14 % である。弾幕の `bench/bullet-hell` は 1034 の場面を CI で測っている (§12.2.2) ので、このゲームの 1 フレームはそれより十分短い。刻みの規則も、敵 ≤ 16 と自機について、箱の覆うタイル (多くて 2 × 2) を引くだけである。**ベンチは作らない**。

**ケース**

期待の出力は規則から手で書く。事象の行と要約の行は下の導きで、`end:` のハッシュと長いケース (`play`・`long`・`longrun` など) の行は、コアの Python のモデル (この節の規則を写したもの。実行から写さない) で求める。U6a は新しいモデルを書かず、U6-d のモデルを使った (レビューがこの節の文だけから書いた 2 つ目のモデルと、ケースの行・`end:` のハッシュ・音・画素の場面・場面の試験がすべて合った)。下の値は、この設計を書くときに同じ規則の Python のモデル (scratchpad の U6-d のモデル) でも確かめた。

見積もりは測っていない。実行 52449117851 の弾幕のケースの行の時間から推した: 再生の app のケースは valgrind で 1 本約 3.2 秒 (34 本で 108.9 秒)・debug で 0.0 秒。画面なしの窓のケースは、valgrind の起動 (窓と GPU) が約 71 秒、1 フレームが約 0.285 秒 (`pad` 13 フレームで 75.0 秒、`longrun-short` 99 フレームで 99.5 秒)。このゲームのフレームの描くもの (約 80〜100) は弾幕の弾の少ないフレームと同じくらいなので、1 フレームを valgrind で 0.3 秒・debug で 3.7 ミリ秒 (弾幕の `longrun` 9999 フレームで 36.8 秒) と見た。

**再生の app のケース** (`cui/tests/cases/`。どれも `.args` は空 (`badargs` のほか)、`.stdin` に台本。`requires:` も `.environ` もないので、すべて Windows の一覧に入る。見積もりはどれも debug 0.0 秒 / valgrind 3 秒、`long` だけ 0.1 秒 / 4 秒)

| ケース | 台本 (`level 0`・`calm` は略さず書く) | 確かめること (要約の値は導き) |
|---|---|---|
| `walk` | `level 0`・`calm`・`hold R 12`・`show`・`hold - 8`・`show`・`hold R 60`・`show`・`hold L 90`・`show`・`hold R 12`・`hold LR 4`・`show` | 加速 (`at 12: … hero 43,178 (11200,45568), speed 384,0`)・摩擦 (`at 20: … (12544,45568), speed 0,0`)・種 (`step 30: seed at 4,11`)・壁で止まる (`at 80: … score 10, … (29696,45568), speed 0,0, …, seeds 0`)・左の外の壁 (`at 170: … hero 0,178 (0,45568)`)・両押しは摩擦 (`at 186: … (3552,45568), speed 192,0`) |
| `jump` | `level 0`・`calm`・`hold J`・`hold J 20`・`show`・`hold J`・`show`・`hold J 21`・`show` | `step 0: jump`、`at 21: … hero 34,120 (8704,30784), speed 0,-64, ground no`、`at 22: … speed 0,0, ground no`、`step 42: land`、`at 43: … (8704,45568), …, ground yes` |
| `cut` | `level 0`・`calm`・`hold J`・`hold - 30`・`show` | `step 0: jump`・`step 18: land` |
| `run-jump` | `level 1`・`calm`・`hold R 12`・`hold RJ 43`・`show` | `step 12: jump`・`step 54: land`、`at 55: … hero 108,178 (27712,45568), speed 384,0` (`11200 + 43 × 384`) |
| `ceiling` | `level 0`・`calm`・`at 46080 45568`・`hold J 40`・`show` | `step 0: jump`・`step 13: bonk`・`step 33: land`、`camera 26` |
| `wall-touch` | `level 0`・`calm`・`at 29696 45568`・`show`・`hold R`・`show` | 2 つの要約がどちらも `(29696,45568), speed 0,0` |
| `wall-near` | `level 0`・`calm`・`at 29695 45568`・`show`・`hold R`・`show` | `at 0: … hero 115,178 (29695,45568)`、`at 1: … hero 116,178 (29696,45568), speed 0,0`。`end:` は `wall-touch` と同じ |
| `edge-land` | `level 0`・`calm`・`at 29697 24576`・`hold - 30`・`show` | `step 15: land`、`(29697,33280)` (壁の上) |
| `edge-pass` | `level 0`・`calm`・`at 29696 24576`・`hold - 30`・`show` | `step 25: land`、`(29696,45568)` (床) |
| `ledge-stay` | `level 0`・`calm`・`at 81919 45568`・`hold - 10`・`show` | 事象なし、`(81919,45568), …, ground yes, camera 165` |
| `ledge-fall` | `level 0`・`calm`・`at 81920 45568`・`hold - 20`・`show` | `step 18: died (fall), lives 2`、`at 20: … phase dying, …, hero 320,225 (81920,57728), speed 0,1216, ground no` (死んだ後は動かない) |
| `spikes` | `level 0`・`calm`・`at 91136 45568`・`hold - 2`・`show`・`hold R`・`show`・`hold - 60`・`show` | 茨の隣で生きている、右へ 32 動いて `step 2: died (spikes), lives 2` (`at 3: … (91168,45568), speed 32,0`)、`step 62: level 0 start`、`at 63: … lives 2, hero 34,178 (8704,45568)` |
| `stomp` | `level 0`・`at 108672 30720`・`hold - 25`・`show`・`enemies` | `step 18: stomp moss for 100`、`at 25: … score 100, …, enemies 1`、`enemy 0: beetle 247,148 (63232,37888), dir 1, ground yes` |
| `stomp-edge` | `level 0`・`at 107392 42112`・`hold - 6`・`show` | `step 3: stomp moss for 100`、`at 6: … (107392,41920), speed 0,-384` |
| `stomp-late` | `level 0`・`at 107392 42113`・`hold - 6`・`show` | `step 3: died (moss), lives 2` |
| `side` | `level 0`・`at 106496 45568`・`hold - 12`・`show` | `step 10: died (moss), lives 2`、`enemies 2` (当たった敵は残る) |
| `patrol` | `level 0`・`hold - 20`・`enemies`・`hold - 20`・`enemies` | 上の「敵」の導き: `enemy 0: beetle 242,148 (61952,37888), dir 1, ground yes`・`enemy 1: moss 423,180 (108288,46080), dir -1, ground yes`、`enemy 0: beetle 262,148 (67072,37888), dir 1, …`・`enemy 1: moss 418,180 (107136,46080), dir 1, …` |
| `goal` | `level 0`・`calm`・`at 128000 45568`・`show`・`hold R 3`・`show`・`hold J 10`・`hold - 90`・`show` | 右の外の壁で動かない (`at 3: … (128000,45568), speed 0,0, …, camera 192`)、`step 3: jump`・`step 6: level 0 clear`・`step 96: level 1 start`、`at 103: level 1, …, hero 34,178 (8704,45568), …, camera 0, enemies 0, seeds 4` |
| `camera` | `level 1`・`calm`・`show`・`hold R 100`・`show` | `at 0: … camera 0`、`at 100: … hero 175,178 (44992,45568), speed 384,0, …, camera 21` |
| `over` | `level 0`・`calm`・`lives 1`・`at 81920 45568`・`hold - 80`・`hold J`・`hold - 120`・`hold J`・`show` | `step 18: died (fall), lives 0`・`step 78: game over`。刻み 80 の押下は `timer` 1 で効かない。`step 201: restart`・`step 201: level 1 start`、`at 202: level 1, phase playing, score 0, lives 3, …` |
| `loop` | `level 4`・`calm`・`show` | 面 4 は面 1 の設計: `at 0: level 4, …, hero 34,178 (8704,45568), …, seeds 4` |
| `play` | `level 1`・`every 100`・`repeat 20 hold R 2; hold RJ 28` | 600 刻みの遊び (3 通りの試験と同じ入力)。最初の行は `step 2: jump`・`step 44: land`・`step 62: jump`・`step 94: seed at 10,9`、ほかに `step 102: stomp moss for 100`・`step 219: bonk`・`step 274: died (fall), lives 2`・`step 334: level 1 start`。`end: steps 600, level 1, score 140, lives 2, phase playing, hash 3016076838` |
| `long` | `level 1`・`every 1000`・`repeat 333 hold R 2; hold RJ 28`・`hold R 10` | 1 万刻み。`end: steps 10000, level 1, score 60, lives 1, phase playing, hash 1241217385` |
| `keys-twin` | `level 0`・`calm`・`hold R 15`・`hold -`・`hold J 5`・`hold - 32` | `step 16: jump`・`step 44: land`。`end:` は画面なしの `keys` と同じ |
| `pad-twin` | `level 0`・`calm`・`hold -`・`hold R 4`・`hold -`・`hold J`・`hold - 32` | `step 6: jump`・`step 24: land` |
| `focus-twin` | `level 0`・`calm`・`hold R`・`hold RJ 4`・`hold - 4`・`hold R`・`hold - 32` | `step 1: jump`・`step 27: land` |
| `goal-twin` | `level 0`・`calm`・`at 128000 45568`・`hold J 111`・`hold - 2` | `step 0: jump`・`step 3: level 0 clear`・`step 93: level 1 start` (押し続けても面 1 では跳ばない) |
| `play-twin` | `repeat 20 hold R 2; hold RJ 28`・`hold R 2` (602 刻み、設定なし) | `play` と同じ事象の行。`end:` は画面なしの `play` と同じ |
| `clear1` | `level 1` と、`hold` の 11 行 (`R`・`RJ`・`L` の区間、483 刻み) と `show`。台本は U6a がモデルの探索で見つけた (下の「クリアのケース」) | 面 1 を始めから敵ありで、死なずに越える: `step 482: level 1 clear`、`end: steps 483, level 1, score 100, lives 3, phase cleared, hash 3808990964` |
| `clear2` | `level 2` と、`hold` の 23 行 (649 刻み) と `show` | 面 2 を同じく越える: `step 648: level 2 clear`、`end: steps 649, level 2, score 410, lives 3, phase cleared, hash 2311391729` |
| `clear3` | `level 3` と、`hold` の 20 行 (825 刻み) と `show` | 面 3 を同じく越える: `step 824: level 3 clear`、`end: steps 825, level 3, score 270, lives 3, phase cleared, hash 2853821759` |
| `badcommand` | `level 0`・`jump 3` | `script line 2: unknown command jump` |
| `badactions` | `hold LX 3` | `script line 1: usage: hold ACTIONS [N] (ACTIONS of L, R and J, or -)` |
| `latesetup` | `calm`・`hold -`・`level 2` | `script line 3: level must come before the first command` |
| `badlevel` | `level 1000` | `script line 1: usage: level N (0 to 999)` |
| `badat` | `level 0`・`at 32768 45568` | 壁 (列 8) に重なる: `script line 2: usage: at X Y (the hero's box inside the level and clear of solid tiles)` |
| `toolong` | `hold - 10000001` | `script line 1: the script has more than 10000000 steps` |
| `badargs` | 引数 `x`、空の台本 | `usage: platformer-cui < SCRIPT`、終了コード 2 |

- 誤りのケースは終了コード 2 (`.exitcode`)。ケースは 38 本 (U6-d の 35 本と、レビューで足したクリアのケース 3 本)。
- **クリアのケース** (`clear1`〜`clear3`、U6-d のレビューの決定): 遊びの面 1〜3 のそれぞれを、始めから `calm` なし (敵あり) で、死なずに (残機 3 のまま) 越える。面を守る試験で、後で定数や面を変えて越えられなくなれば落ちる。台本は、U6-d のモデルの上の探索 (`clears.py`、git の外) で見つけた: 6 刻みの区間 (`R`・`RJ`・`-`・`L`・`LJ`) を並べるビーム探索 (幅 60、自機の x が大きい順、同じ状態はまとめる、死ぬ区間は捨てる) で、面を越えた刻みで止め、続く同じ区間を 1 行の `hold` にまとめた。`RJ` の間の `hold L 6` は、跳ぶを離して押し直すための区間。長さは 483・649・825 刻み (レビューの探索は 477・637・807 刻み。最短でなくてよい)。見積もりは表のほかのケースと同じ (debug 0.0 秒 / valgrind 3 秒)。
- この設計のモデルの `end:` のハッシュ: `walk` 1485636463・`jump` 2272098579・`cut` 3640651143・`run-jump` 1826155312・`ceiling` 3748846762・`wall-touch` と `wall-near` 51526975・`edge-land` 1519229969・`edge-pass` 1047459316・`ledge-stay` 302577759・`ledge-fall` 1364220440・`spikes` 2065589638・`stomp` 3549222341・`stomp-edge` 3765608912・`stomp-late` 1146334174・`side` 3066324065・`patrol` 3256232043・`goal` 2108425301・`camera` 2712404642・`over` 3982758264・`loop` 226203927・`keys-twin` 2756788・`pad-twin` 882259048・`focus-twin` 3145034984・`goal-twin` 2294123939・`play-twin` 1930584534。U6a のモデルと合うことを確かめる (U6a: このモデルで期待の出力を書き、ハッシュはどれも同じだった。クリアのケースは `clear1` 3808990964・`clear2` 2311391729・`clear3` 2853821759)。

**導き** (刻みは 0 から数える。`k` 番目の刻みは刻み `k − 1`)

- `walk`: 12 刻みで `Σ 32 k = 2496` (`8704 + 2496 = 11200`)。摩擦の 8 刻みで `336 + 288 + … + 0 = 1344` (12544)。種 (4, 11) の箱は x `[17408, 19456)` で、自機の右の辺 `x + 3072` が 17408 を超える刻み 30 に拾う。壁 (列 8) は `x + 3072 ≤ 32768`、`x = 29696`。左の外の壁は `x ≥ 0`。最後の 4 刻みは両押しで `dx = 0` なので摩擦 (`384 → 192`、動く量 `336 + 288 + 240 + 192 = 1056`、`2496 + 1056 = 3552`)。
- `jump`・`cut`・`ceiling`・`run-jump`: 上の「跳躍の導き」「早く離す導き」と単体の試験の「天井」。`run-jump` は全速の 384 で跳び、宙の 43 刻みで 16512 進む。
- `edge-land`・`edge-pass`: 単体の試験の「角を落ちる」。`32 n (n + 1)` が落ちる距離 8704 (壁の上まで) に届くのは `n = 16` (ちょうど 8704、刻み 15)、20992 (床まで) に届くのは `n = 26` (刻み 25)。
- `ledge-fall`: 床の上 (`y = 45568`) から `y ≥ 57344` (11776 下) までは `32 n (n + 1) ≥ 11776` の `n = 19` で刻み 18。そのとき `vy = 64 × 19 = 1216`、`y = 45568 + 12160 = 57728`。
- `spikes`: `x = 91136` の箱の右の辺は `94207` で列 22 の中、茨 (列 23、x 92160〜) に届かない。右を押した刻みに `vx = 32` で列 23 に入り、茨の下半分 (y 47104〜49152) と自機の箱 (y 45568〜49151) が重なる。60 刻みの後 (刻み 62) に作り直し、残機 2。
- `stomp`: 苔玉は刻み `k` の後 `110848 − 128 k`。自機 (x 108672、右の辺 111744) は `y = 30720` から落ち、`y + 3584 ≥ 46080` (苔玉の上の辺) を越えるのは `32 n (n + 1) > 11776` の `n = 19` (刻み 18)。刻み 18 の初めの足は `30720 + 32 × 18 × 19 + 3584 = 45248 ≤ 46080` なので踏む。
- `stomp-edge`・`stomp-late`: 苔玉の箱の左の辺が自機の右の辺 110464 より左に来るのは `110848 − 128 k < 110464` の `k = 4` (刻み 3)。刻み 3 の初めの自機の足は `42112 + 64 + 128 + 192 + 3584 = 46080` で、苔玉の上の辺 46080 と同じなので踏む (`stomp-edge`)。1 副画素下 (`42113`) から始めると 46081 で、横から当たる (`stomp-late`)。踏んだ後の `vy = −768` は、跳ぶを押していないので刻み 4 で −512 に切られ、重力で −448 (`at 6` の `vy` は −384、y は `42752 − 448 − 384 = 41920`)。
- `side`: 苔玉の左の辺が自機の右の辺 109568 より左に来るのは `110848 − 128 k < 109568` の `k = 11` (刻み 10)。自機は床に立っていて `dy = 0` なので踏まない。
- `goal`: 灯の石 (列 31、行 8〜9) に箱が重なるのは `y < 40960`。跳んで上がる量が 4608 を超えるのは `k = 4` (`1344 + 1280 + 1216 + 1152 = 4992`、跳んだ刻み 3 から 3 刻み後の刻み 6)。90 刻みの後の刻み 96 に面 1。
- `over`: 残機 0 で死ぬと 60 刻みの後 (刻み 78) に `Over`。`timer` は刻み `78 + n` の後に `n` で、刻み 198 の後に 120。刻み 201 の押下 (刻み 200 は押していない) で始め直す。
- 双子の入力は、画面なしのケースのフレームから刻みへの写し (刻み `F − 1` の入力はフレーム `F` の終わりの押し方) で決まる。`keys`: 右はフレーム 1〜15、跳ぶはフレーム 17〜21。跳んで 5 刻み押すと上がる量は `1344 + 1280 + 1216 + 1152 + 1088 + 448 + 384 + … + 64 = 7872`、`32 n (n + 1) ≥ 7872` の `n = 16` で、`vy = 0` の刻み 28 から 16 刻み後の刻み 44 に着地。`focus`: 4 刻み押して 6784、`n = 15` で刻み 27。`pad`: 1 刻みだけ押すので `cut` と同じ 18 刻み後 (刻み 24)。

**画面なしのケース** (`gui/headless/tests/cases/`。窓を開くケースは `requires: vulkan`。§12.1.3 のレビューの決定と同じく、valgrind で動かす窓のケースは 6 つで、ほかの窓のケースは debug のリーク検査だけ (`.opts` に `memcheck: skip` と理由)。窓を開かないケースは valgrind でも動かす)

| ケース | 台本と確かめること | valgrind | `timeout` | 見積もり (debug / valgrind) |
|---|---|---|---|---|
| `keys` | `level 0`・`calm`。`key right` (1)・`wait 14` (2〜15)・`keyup right` (16)・`key space` (17)・`wait 4` (18〜21)・`keyup space` (22)・`wait 30` (23〜52)・`close` (53)。`frame 17: step 16: jump`・`frame 45: step 44: land`、`end:` は `keys-twin` と同じ、`summary: frames 54, audio 42400 samples, audio hash 789509519` | する | 120 | 0.6 秒 / 87 秒 |
| `pad` | `level 0`・`calm`。`axis leftx 400` (1、閾値より小さく変化なし)・`axis leftx 600` (2、右)・`wait 3` (3〜5)・`axis leftx 200` (6、離す)・`pad south` (7、跳ぶ)・`padup south` (8)・`wait 30` (9〜38)・`close` (39)。`frame 7: step 6: jump`・`frame 25: step 24: land`、`end:` は `pad-twin` と同じ、`frames 40, audio 31200 samples, audio hash 787384207` | する | 120 | 0.6 / 83 |
| `focus` | `level 0`・`calm`。`key right` (1)・`key space` (2)・`wait 3` (3〜5)・`unfocus` (6、右と跳ぶを取り消す)・`keyup right` (7、変化なし)・`keyrepeat right` (8、押下でない)・`focus` (9)・`key right` (10)・`keyup right` (11)・`wait 30` (12〜41)・`close` (42)。`frame 2: step 1: jump`・`frame 28: step 27: land`、`end:` は `focus-twin` と同じ、`frames 43, audio 33600 samples, audio hash 425977487` | する | 120 | 0.6 / 84 |
| `goal` | `level 0`・`calm`・`at 128000 45568`。`key space` (1)・`wait 110` (2〜111)・`keyup space` (112)・`close` (113)。`frame 1: step 0: jump`・`frame 4: step 3: level 0 clear`・`frame 94: step 93: level 1 start`、`end:` は `goal-twin` と同じ、`frames 114, audio 90400 samples, audio hash 3371322504` (面を越えた曲と面の始めの曲) | する | 120 | 0.8 / 105 |
| `pixels` | 上の画素の比較 | する | 120 | 0.5 / 82 |
| `longrun-short` | `key right` (1)・`repeat 24 key space; wait 2; keyup space` (2〜97)・`close` (98)。面 1 の遊び (99 フレーム)。`end: steps 98, level 1, score 0, lives 3, phase playing, hash 2668657424`、`summary: frames 99, audio 78400 samples, audio hash 419657517` | する | 120 | 0.7 / 101 |
| `longrun` | `key right`・`repeat 2499 key space; wait 2; keyup space`・`close` (9999 フレーム・9998 刻み、§8 の 5)。死ぬ・終わる・跳ぶの押下で始め直す、を繰り返す (最初の死は刻み 250 の落下)。`end: steps 9998, level 1, score 0, lives 1, phase dying, hash 3962802076`、`summary: frames 9999, audio 1048576 samples, audio hash 1928046537` (音は上限の 1048576 標本で切る) | しない (`memcheck: skip`: debug の 50 倍が 5 分を超える) | 180 | 37 / — |
| `play` | `key right` (1)・`repeat 20 wait 1; key space; wait 27; keyup space` (2〜601、1 回り 30 フレーム)・`close` (602)。`end:` は `play-twin` と同じ (`steps 602, level 1, score 140, lives 2, phase playing, hash 1930584534`)、`summary: frames 603, audio 481600 samples, audio hash 98825299` | しない (`memcheck: skip`: 6 つの枠の外。同じ経路は `longrun-short` が valgrind で通す) | 120 | 3 / — |
| `framelimit` | 環境 `CIRKA_GAME_FRAMES=5`、`calm`・`wait 20`: `end: steps 4, level 1, score 0, lives 3, phase playing, hash 3638812534`・`summary: frames 5, audio 3200 samples, audio hash 4108235205` | しない (`memcheck: skip`: 6 つの枠の外。ほかのゲームの `framelimit` が valgrind で通す) | 120 | 0.5 / — |
| `badscript` | `calm`・`wait 1`・`level 2`: `script line 3: level must come before the first command`、終了コード 2 | 窓を開かない | 既定 | 0.0 / 3 |
| `badkey` | `key ctrl`: `script line 1: unknown key ctrl`、終了コード 2 | 窓を開かない | 既定 | 0.0 / 3 |
| `badframes` | 環境 `CIRKA_GAME_FRAMES=0`: §12.1.1 と同じ文と終了コード 2 | 窓を開かない | 既定 | 0.0 / 3 |
| `reference` | `reference /dev/null`: `wrote /dev/null: 320 x 240, level 1, steps 0` | 窓を開かない (CPU) | 120 | 0.6 / 13 |
| `reference-steps` | `reference /dev/null 3 300`: `wrote /dev/null: 320 x 240, level 3, steps 300` (敵が動き、自機が死んで始め直した状態を描く経路) | 窓を開かない (CPU) | 120 | 0.6 / 14 |
| `reference-usage` | 引数 `reference`: 使い方の 1 行と終了コード 2 | 窓を開かない | 既定 | 0.0 / 3 |

- `play` の台本は、刻みごとの押下が `play-twin` と同じになるように数えた (右はフレーム 1 から押したまま。各回りは、1 フレーム待ち、跳ぶを押し、27 フレーム待ち、跳ぶを離す)。数え方を `.stdin` の注釈に書く。
- 音の数は `800 × (フレーム − 1)`。合図の始まりの標本は `2400 + 800 S` (`S` は事象の刻み)。
- valgrind の窓のケースは約 542 秒、窓を開かないケースは約 39 秒、debug は全部で約 46 秒。

**`apps` の組と時間** (`GUI_SHARDS`)

- 横スクロールの GUI は **`apps-gui-3`** に入れる (`GUI_SHARDS` に `("platformer", 3)`)。`platformer/gui` のディレクトリを作るコミットで足し、`REQUIRED_GUI` に、プロジェクトができる単位ごとに `gui`・`gui/headless` (U6b)・`gui/sdl` (U6c) を足す (15 から 18。U6c で 18 になった)。
- 見積もり (実行 52449117851 の速さ): このゲームの GUI のケースの行の和は約 627 秒 (valgrind 約 581 秒・debug 約 46 秒) で、約 900 秒の線より小さい。`apps-gui-3` のケースの行の和は、弾幕の約 596 秒と合わせて約 1223 秒になり、一番重い `apps-gui-1` の約 1605 秒 (`apps-gui-2` は約 1057 秒) より小さい。遅い実行機 (a34 の確かめのログは 52449117851 の約 1.36 倍) でも、このゲームの行の和は約 853 秒で、組の中の順は変わらない。4 つ目の組は足さない。
- 再生の app (`platformer/cui`) とコア (`platformer`) は GUI でないので `apps` の組に入る (valgrind のケースの行で約 122 秒増える。38 本 × 約 3.2 秒)。

**Windows (§10 の 1〜3)**

1. 規則と状態: 再生の app のケースは、U1b-4 の `build-win-tests.sh` と `win-cui-manifest.sh` で、新しいコードなしに `platformer_cui-<ケース>` と `platformer_cui-debug-<ケース>` になる (`.environ`・`requires:` のケースがないので `# skipped` は 0。38 ケースが 2 つのランタイムで 76 行)。U6a が `check-cross-artifacts.py` の `CUI_GAMES` に `platformer` を足し、`tests/cross_build.rs` の `CUI_GAMES` の写し (検査の試験の見本の実行ファイルを作る `write_cui_exes` の一覧) も足す。`build-win-tests.sh` はプロジェクトを名前を書かずに探すので、変えたのは注釈の一覧だけ。`long` は Windows の 60 秒の上限に十分収まる (Linux の debug で 0.1 秒の見込み)。整数だけなのでハッシュまで同じ。
2. `platformer-sdl` を `tests-win/gui/platformer_sdl.exe` に作る (U6c が `build-win-tests.sh` の対の並びに `platformer_sdl:apps/games-core/platformer/gui/sdl` を、`check-cross-artifacts.py` の `GUI_GAMES` と `GUI_REQUIRED_DLLS` に `platformer_sdl` を足し (自己の試験の行も)、`tests/cross_build.rs` の一覧の試験 (無ければ失敗、`vulkan-1.dll` がなければ失敗) も足した)。確かめること (§12.2.1 の U3c の形): 取り込む DLL は `KERNEL32.dll`・`SDL3.dll`・`vulkan-1.dll` の 3 つで、C ランタイムの DLL はない。`vulkan-1.dll` から取り込む関数は、どれも核の関数か `VULKAN_LOADER_KHR` の 10 個。§9.3 の 3 つの静的な試験は `apps/**/gui/sdl` と `apps/**/gui/headless` をすべて見るので、規則に足すものはなく、このゲームの app が見つかることだけを足す。
3. 同じ `platformer-gui` のコードを、Linux の画面なし (lavapipe) と Mac の実機で動かす。Windows の窓・入力・音・フレームの時間は未確認と報告する。

**引数は 8 個以下 (§9.1)**: 描くもの 1 つごとに呼ぶ関数は、タイル (`cam`・列・行・タイルの値、4 個)、種 (`cam`・種、2 個)、敵 (刻みの数・`cam`・敵、3 個)、煙 (`cam`・煙、2 個)、自機 (`World`、1 個)、`Game.Font.text` (4 個)。刻みの中の関数は、`tileAt` (面・列・行、3 個。面は格子と幅の記録)、`moveX`・`moveY` (面・x・y・幅・高さ・速さ、6 個)、`grounded` (面・x・y・幅・高さ、5 個)、敵の 1 刻み (面・敵、2 個)、踏むかの判定 (`y0`・`dy`・自機の箱・敵・`ey0`、5 個)、`overlap` (箱 2 つ)。記録の構成子 (`MkHero` 6 欄・`MkEnemy` 6 欄) は呼び出しではない。`fixedFrame` は 7 個、`runFixedWith` は 8 個 (フレームに 1 回)。

**単位**: U6-0 はない (共通の層を変えない)。U6a (コア・面のデータ・再生の app)・U6b (GUI のライブラリと画面なしの app)・U6c (窓の app・クロスの一覧・Mac の名前・文書)。各単位の閉じる作業内容と受け入れ条件は FEAT-0343 のメモに書く。どの単位も、期待の出力を、この節の文から書いた Python のモデル (git の外) で求め、コードから写さない。

## 13. 未決のこと

- 弾幕の目標の値: **8 ミリ秒に決めた** (U5c、2026-12-29)。Mac の実機で、一番重い場面の 1 フレームの CPU の時間 (`total`) の p99 が 8 ミリ秒以下。実機では回によって超える: GPU の道の 5 回の p99 は 7933・13284・12079・10026・10945 (最後が `3000` の回) で、8000 以下は 1 回だけ (BUG-0337、次の項目)。CI の値 (`ci-bench` 52467197289、lavapipe) は p99 508 で、門にしない (§8 の 6)。値と決め方は §12.2.2 の「Mac の値と目標」と「目標の値の決め方」。
- 弾幕の `setSprites` の跳ね (Mac、BUG-0337): 超えた部分は `setSprites` だけで、超えたフレームはフレームの数とともに増える (続くフレームの揺れ)。原因が弾の数か GPU の複写の待ちかを BUG-0337 で調べてから、直し方と上限をレビューで決める。直したら、Mac で `600` を 3 回以上と `3000` を 1 回測り直す。
- 麻雀を 2 つの単位に割るか (U7 の前に決める)。
- 並列の数 (U0 と U1 の消費を測ってから決める)。
- 外の素材を使うか (使う場合は §7.1 の条件で、そのときのレビューで決める)。
- 5B 以降の分け方 ([11-roadmap.md](11-roadmap.md) §5.1)。
