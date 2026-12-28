# FEAT-0338: ゲームの共通の層 (`lib/cirkalang/game/`) とソリティアの GUI (Phase 5A U1a・U1b)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0337, FEAT-0335, FEAT-0324
- 設計: [22-games-2d.md](../../design/22-games-2d.md) (ADR-390〜395)

## 概要

共通の層 `Game.*` の最小と、最初のゲームであるソリティアの GUI を作る。素材 → 絵の集まり → 場面 → 描画 → 読み戻しの比較 → Mac の実機 → Windows のビルドの流れを端から端まで通す。U1a (共通の層・ソリティア・画面なしの試験) と U1b (ベンチ・クロスビルド・最初の Mac の確認・BUG-0334) の 2 群に分ける。

## 作業内容

### U1a: 共通の層の最小・ソリティアの GUI・画面なしの試験・apps のハーネス

- [x] `lib/cirkalang/game/` を作り、`lib_roots` に足す (`fmt`・`lint`・LSP も同じ一覧)
- [x] `Game.Def`・`Game.Input` (マウス)・`Game.Scene`・`Game.Art`・`Game.Font` (自作の 8×8 の ASCII)・`Game.Run`・`Game.Test`・`Game.Stats` の最小
- [x] `Game.Run` の刻みの決め方は `PerFrame` だけ (フレームに 1 回の `update`、22 §4.4)。ソリティアの `update` は時刻にも刻みの数にも依らない
- [x] 帯には描かない (22 §6): 絵の外にはみ出した描くものは絵の縁で切る (`spriteOf`)。画素の比較に、描く順の一番上の描くものが帯にはみ出す場面を入れ、GPU の読み戻しと CPU の参照の両方で帯が黒いことを確かめる
- [x] `apps/games-core/solitaire/gui/` (コアは変えない。`Gui.Headless` の `main` と SDL の `main`)
- [x] apps のハーネスで、画面なしの GUI のケースを書けるようにする (`tests/apps.rs`)
- [x] 画素の比較 (CPU の参照 対 GPU の読み戻し、`comparePictures`) と許しの決定 (期待は文字)

### U1b: ベンチ・クロスビルド・最初の Mac の確認・BUG-0334

- [x] スプライトの数のベンチ (画面なし、2000 個と 5000 個、1 フレームあたりの CPU の時間)。結果を 22 と FEAT-0342 に記録する
- [x] クロスビルドの一覧にゲームを足し、Windows の PE の取り込みの表 (`SDL3.dll`・`vulkan-1.dll` と記号) を CI で静的に確かめる
- [x] 最初の Mac の確認: ソリティアを本物の窓で動かす (`scripts/remote.sh`、作業ディレクトリの中だけ)。人のいない形 (180 フレームを描いて、最後の絵を PNG に書いて自分で閉じる。22 §10)
  - 2026-12-28 12:58〜12:59 UTC、U1b-3 の確認 (52285589031) の cross-macos と U1b-3 の木 (2b9aba44): `mac-gui-smoke.sh` は 3 本中 3 本を作り、2 本 (`solitaire_sdl`・`solitaire_reference`) が通った (59 秒)。窓の絵 1280 × 1088 と参照 320 × 272 を倍率 4 で比べ、違う画素 0、チャンネルの差の最大 0。この実行の余白は 0 で、Mac で余白が黒いことは確かめていない (余白は Linux の画面なしの試験 `game_run_limit`・`pixels` で確かめている)。MoltenVK 1.4.2 は成果物から直接つないだ (Vulkan の loader なし、検証の層なし)。2 枚の絵は目でも見て、配りの絵 (山札・空の組札 4 つ・7 列の場札・`Moves: 0`) が描かれていた。
- [x] BUG-0334: `bench/tailcc-xargs/` のプログラム A〜D を、確認を先にしてから測り、結果を記録する (BUG-0334 の「測るもの」)

## 受け入れ条件

### U1a

- [x] ソリティアが画面なしの試験で、台本のマウスの入力から勝ちまで動く
  - `won` (76 手、206 フレーム) が、確認の実行 (run 52243696232) で通った。
- [x] 画面なしの GUI のケースが apps のハーネスで動く
  - 6 つのケース (`won`・`refusals`・`longdrag`・`longdrag-short`・`badscript`・`pixels`)。`requires: vulkan` の 5 つも skip なしで動いた。
- [x] 場面の単体の試験: 代表の場面で、`view` が作る描くものの列 (位置・絵の番号・描く順) を、ゲームの規則から手で書いた期待と比べる (画素の比較は同じ場面を使うので、場面の誤りを見つけられない。22 §8)
  - `SolitaireGui.Table` の `#test` (配り・山札・ドラッグ・勝ちの場面の描くものの列) と、`game_scene` (22 §6 の切り方)。
- [x] リーク 0 (すべてのケース。長い回しのケースを含む)
  - すべてのケースを、debug のランタイムとリーク検査 (`CIRKA_LEAK_CHECK=1`) で動かし、リークの行で失敗させる (`tests/apps.rs`)。`longdrag` (10002 フレーム) も、この debug の実行のリーク検査で確かめた。valgrind は `longdrag-short` (`longdrag` は `memcheck: skip`)。
- [x] 名前・登場するもの・絵・曲・面・見た目が独自で、既存の作品の名前をどこにも書いていない。外の素材を使わない (使う場合は CC0・OFL・MIT、ライセンスの文と出どころを記録してレビューで決める)
  - 字形・カード・帯・卓の絵は、このために文字の行で描いた。外の素材は使っていない。
- [x] スプライトや描くもの 1 個ごとに呼ぶ関数の引数が 8 個以下 (22 §9.1)
  - ソースの関数 338 個 (`lib/cirkalang/game/` とソリティアの GUI) に、引数が 9 個以上のものはない。コンパイルの後のワーカーが記録をほどいて 9 個以上を取るか (`MkSprite` の道) は、U1b の BUG-0334 の試験で見る。
- [x] `lib/cirkalang/game/` を使わない既存のプログラムの IR が変わらない (IR の門)
  - u1a-ir (run 52250474641、頭 5d7ab8f4): 97c (run 52229306732) の 944 行がすべて同じで、増えたのは game_* の 8 つの試験の 16 行 (release と `#debug`) だけ。
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI。U1a を統合する前)
  - u1a-full (run 52250922219、bless なし、`ci-cross: windows-tests`): bench のほかの全ジョブが成功した。94 との差は harness の項目の +53 だけ (cirkalang-run +8、cirkalang-fmt-v2 の 2 つの組が +9 ずつ、targets-sweep +8、apps +19)。

### U1b

- [x] スプライトの数のベンチの値が記録されている (2000・5000 個)
- [x] Windows 向けのビルドと PE の取り込みの表の確認が CI で通る (Windows の窓は未確認)
- [x] Windows (22 §10 の 1〜3): コアと再生の app の出力が Linux と同じ (該当するもの)、GUI の実行ファイルが Windows 向けに作れて PE の取り込みの表が想定どおり、同じ GUI のコードが Linux の画面なしで動く。窓は未確認と報告する
  - 2026-12-28 12:59〜13:01 UTC、U1b-4 の確認 (52294424176) の cross-windows-tests: 181 run、181 通過。ゲームの CUI の 120 行 (60 ケース × 2 つのランタイム) がすべて通り、ほかの 61 行は 12-27 の実行 (52178708894) と同じ名前で、前も今も全部通過。リークの規則の偽の組は、`fake_cui-leak`・`fake_cui-skipped` が失敗し、`fake_cui-clean`・`fake-leak` が通った (使った後に消した)。12 の誤りのケースの標準エラーは、両方のランタイムで `.stderr` と同じ (`cirka-stats:` の行と CR を除く)。
  - GUI: `solitaire_sdl.exe` は PE x86-64 の console で、取り込みは vulkan-1・SDL3・KERNEL32 の 3 つ (C のランタイムの DLL なし。52271405962 の `check-windows.log`)。同じ GUI のコードは Linux の画面なしで動く (apps の `solitaire-headless`)。**Windows の窓は未確認。**
- [x] Mac の実機でソリティアが動き (作れる・窓を開く・180 フレームを描く・読み戻した絵が画面なしの参照と合う)、結論をチケットに書く。窓が画面に見えたか・マウスで遊べるかは確かめない (22 §10)
  - 結論: 作れ、窓を開き、180 フレームを描き、読み戻した絵が参照と画素まで同じ (上の最初の Mac の確認)。**窓が画面に見えたか・マウスで遊べるかは未確認。**
- [x] BUG-0334 が、A・B・D の熱い部分の `@cirka.xargs` の使用の確認つきで測られ、結果が記録されている (閉じるか、直す案を別のチケットにする)
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)
  - 全体の実行 52302833033 (8706dc93、`ci-cross: windows-tests,macos-runtime`): bench のほかのジョブがすべて成功した。

## メモ

- 順番の理由: コアがあり (974 行)、入力はマウスだけで、時間の刻みも音も要らないので、流れを通す最初に向く (22 §11)。
- 実装の担当を 1 体にするか 2 体にするかは、U0 と U1 の消費を測ってから決め直す。
- U1a の第 1 部 (2026-12-28): `lib_roots` に `game` を足した (一覧はここだけで、`fmt`・`lint`・LSP・REPL・試験はこれを使う)。`Game.Scene`・`Game.Input`・`Game.Def`・`Game.Run` を作り、API を 22 §4.5 に書いた (ADR-396)。`Game.Art`・`Game.Font`・`Game.Stats`・`Game.Test` は型だけで、第 2 部で作る。
  - レビューの追記で、フレームのない回の事象を次のフレームに持ち越す規則 (22 §4.4・§5.3) と、焦点を失ったときに押しているボタンを取り消しの印で 1 回だけ離す規則 (§7.3) を足した。
  - 試験: `tests/cirkalang/run/v010/game_scene`・`game_input`・`game_run` (`requires: vulkan`)。期待の出力は規則から手で書いた (bless なし)。
  - `Game.Run` はスプライトの束を 2 つ持ち、見せたフレームの数の偶奇で交互に使う。2 フレームが同時に進むので、1 つの束に毎フレーム `setSprites` すると使用中の束への書き込みになる。
  - レビュー (第 1 部): 絵の外にはみ出した描くものが帯の上に描かれていたので、`spriteOf` が絵の範囲で矩形とテクスチャ座標を切るようにした (`game_scene` に、右・下で切れるもの・全部が外のもの・縁で接するもの・窓より大きい絵のケースを足した)。持ち越しの列は、続いた `MouseMove` を 1 つにまとめる (`Game.Input.carry`、`game_input` に試験)。
- U1a の第 2 部 (a) (2026-12-28): `Game.Art`・`Game.Font`・`Game.Stats`・`Game.Test` を作り、規則を 22 §4.5・§7・§8 の 4 に書いた (ADR-397・398)。
  - `Game.Scene` の末尾に `viewWindow`・`viewResolution` を、`Game.Run` の末尾に `Painter`・`painter`・`paint` を足した (既存の行は変えていない)。`Game.Test.gpuRender` は `paint` で、`run` と同じパイプライン・テクスチャ・サンプラ・束で描く。
  - 字形 95 字は、このライブラリのために文字の行で描いた (既存のフォントを写していない)。
  - ハッシュは 32 ビットの FNV-1a。std にも apps の再生にも共有のハッシュがなかった。64 ビットの `Int` (演算はラップする) でもあふれない形にした。
  - **差の許し**: 半透明の描くものが混ぜた画素だけ 1、ほかは 0。混ぜた画素は場面から決める。理由: GPU は色 × テクスチャと合成を浮動小数で計算し、最後に 1 回だけ丸める。CPU の参照は元の色と元のアルファを先に丸めるので、半透明の画素では 1 だけ違いうる。不透明・透明の画素は、元の値がそのまま残り、`t·x / 255` は半分にならないので、最も近い値への丸めで同じになる。全体を許し 1 にすると、不透明な部分の 1 画素のずれが見えなくなる。
  - 試験: `tests/cirkalang/run/v010/game_art`・`game_font`・`game_stats`・`game_test` (純粋) と `game_pixels` (`requires: vulkan`)。期待の出力は規則から手で書き、ハッシュは 22 の規則から書いた Python のモデル (git の外) で計算した (bless なし)。`game_pixels` の GPU の結果は、確認の実行 (run 52243696232) の lavapipe で確かめた (skip 0)。
- U1a の第 2 部 (b) (2026-12-28): ソリティアの GUI (`apps/games-core/solitaire/gui/`)・`Game.Shaders`・apps のハーネスの追加を作った (ADR-399、22 §4.5・§12.1.1、18 §1.2)。担当はビルドも実行もしていない。CI の bless (run 52240212900) から整形と `Game.Shaders` の語だけを取り (ケースの出力は取らない)、確認の実行 (run 52243696232: lint・unit・cirkalang-run・cirkalang-rest・apps・misc) ですべてが通った。apps は 91 の 533 から 552 になり、増えたのは下の 19 項目。cirkalang-run は 228 で skip 0。
  - ライブラリの名前空間は `SolitaireGui` (`namespace_of`: パッケージ名 `solitaire-gui` の PascalCase)。モジュールは `SolitaireGui.Layout`・`Art`・`Table`。`main` は `gui/headless/` (`Headless.Script`・`Headless.Pixels`) と `gui/sdl/`。
  - `Game.Shaders`: `sprite.vert`・`sprite.frag` の SPIR-V の語の並び。語は、CI の bless (run 52240212900) で `gui_sdl_sample_shaders_match_glslc` が glslc (`--target-env=vulkan1.0 -O`) の出力から書いた。bless でない実行は、毎回 glslc の出力と比べ、違えば失敗する。glslc が動かなければ `skipped:` の行を出し、CI の Counts の段は glslc を名指す skip を禁じるので、CI では必ず比べる。
  - ケース: `won`・`refusals`・`longdrag` (10002 フレーム、`memcheck: skip`。valgrind では 25 分ほどかかるため)・`longdrag-short` (同じ入力を 100 回の移動で、valgrind でも動かす)・`badscript`・`pixels`。期待の出力は台本とコアの規則から Python (`python3 -I`、標準ライブラリだけ、git の外) で書き、実行から写していない。`pixels` のハッシュは、`game_pixels` の 3633761581 を再現する Python のモデルで求めた。
  - ハーネス: `.opts` の `requires: vulkan` (なければ理由つきのスキップ、`VK_DRIVER_FILES`・`VK_ICD_FILENAMES` をハーネスから渡す、検証の層の行で失敗し bless しない)、`tests/build.opts` の `link: no` (`--emit=llvm` と `opt -passes=verify`、ケースを持てない)、見本 `tests/apps-harness/link_only` (どのライブラリにもない C の関数を呼ぶので、リンクすれば失敗する)。
  - 数が変わるもの: apps のスイートの項目 (3 つのプロジェクトの `#fmt`・`#lint`・`#cases`、ライブラリと `headless` の `#test`、2 つの app の `#build`、6 つのケース)、ライブラリのモジュール (`Game.Shaders` で 1 つ増える)。
- 2026-12-28: U1a の第 2 部 (b) のレビュー (Antigravity の代わりのセッション) の合格 (確認の実行 52243696232 が緑なら)。直しは 3 点: `tests/apps.rs` の説明の行の位置、22 §12.1.1 の入れ子の `repeat` の規則、このメモ。IR の門と全体の実行は、main と統合した頭で行い、その後に残りの 2 つの印を付ける。
- 2026-12-28: U1a を main に入れた (5d7ab8f4。全体の実行 52250922219、IR の門 52250474641)。レビューで見つかった画面なしの窓の事象の走査 (フレームの数 × 事象の数) は、BUG-0335 として起票した (U2 の前に直す)。
- 2026-12-28: U1b の第 1 部 (ベンチ・クロスの一覧・`errorText`)。担当はビルドも実行もしていない。チェックボックスは付けない (CI の後に付ける)。
  - **スプライトの数のベンチ** (22 §8 の 9): `bench/sprites/main.cirka` (`ci-bench` で測る。apps のケースにしない理由は 22 §8 の 9)。2000 個の 120 フレームの後に 5000 個の 120 フレームを、`Gui.Headless` の空の台本で回し、場面からスプライトまで・`setSprites`・その合計の中央値・p99・最大 (マイクロ秒) を `Game.Stats` で求めて、標準エラーの `bench: ` の行に出す。標準出力は最後のフレームのスプライトのチェックサムの 2 行 (`bench/sprites/expect`)。値は規則から書いた Python のモデルで求めた (`2000: 507880425`、`5000: 1054909485`)。実行から写していない。
  - `scripts/bench-compare.sh` に 3 つ足した: `bench/<name>/expect` (出力の完全な期待)、標準エラーの `bench: ` の行をログに写す、`bench/<name>/ir.skip` (callgrind を走らせない)。ほかの題材は変わらない。10 §6.4 に書いた。
  - **使い方**: `ci-bench: <この題材を含むコミットの SHA>` と `ci-shards: none`。基準にこの題材がないと「no-base」で時間が出ない。時間はジョブのログ (`bench-compare.log`、成果物 `bench-compare`) の `bench:` の行を読む。値が出たら、22 §8 の 9 と FEAT-0342 に書き写す。
  - **既知の費用 (測りに入れていない)**: 画面なしの後端は、残りの合図の列を毎フレーム走査する。空の台本なので、この測りには入らない。バグとして起票するのは親。(BUG-0335 として起票し、直しは U1b の統合の枝 `feat/p5-u1b` で U1b と一緒に入る。)
  - **クロスの一覧**: `scripts/build-win-tests.sh` が `apps/games-core/solitaire/gui/sdl` を `tests-win/gui/solitaire_sdl.exe` にリンクし、`scripts/check-cross-artifacts.py --tests` が必須にして取り込みの表を静的に確かめる (`SDL3.dll`・`vulkan-1.dll`、`vulkan-1.dll` からはローダが輸出する関数だけ)。**Windows の窓は未確認** (取り込みの表だけ、22 §10)。`tests/cross_build.rs` の試験の固定の入力にも足した。macOS は、CI のクロスのジョブがプログラムをリンクしないので、`scripts/mac-gui-smoke.sh` が `solitaire_sdl` の名前で作り、名前を指したときだけ動かす (最初の Mac の確認で使う)。
  - **`errorText`**: `Game.Run.errorText` に移した。2 つの `main` はこれを使う。期待の出力は変わらない。std の `Gui` には足していない。
- 2026-12-28: U1b の第 3 部 (人のいない Mac の確認)。担当はビルドも実行もしていない。チェックボックスは付けない (CI と Mac の実行の後に付ける)。
  - **理由**: 最初の Mac の確認 (`scripts/mac-gui-smoke.sh WORK ART solitaire_sdl`) は、人が窓を閉じたとき (終了コード 0) だけ合格する形で、Mac の前に誰もいない。7 本のゲームの U8 も同じ。さらに `solitaire-sdl` は `Vulkan.options` で検証の層を要求するので、層のない MoltenVK では起動に失敗した (`Invalid "the validation layer … is not installed"`)。
  - **窓の app は検証を要求しない**: `solitaire-sdl` は `Vk.MkOptions "solitaire" False`。規則は 22 §9.3 (`gui/sdl` の app は要求しない。検証は画面なしの app と試験が受け持つ)。`tests/cross_build.rs` の `the_windowed_game_apps_never_ask_for_the_validation_layer` が、`apps/**/gui/sdl/src/Main.cirka` を静的に確かめる (チェスの GUI と後のゲームも従う)。
  - **`Game.Run`**: `withFrameLimit n` (描いたフレームだけ数える。最小化の回と起動は数えない)、`withLastFrame path` (最後のフレームの後、窓を閉じる前に、飛行中のフレームを待って読み戻し、PNG で書く。書けなければ実行の誤りで終了コード 1)、`withEnvironment` (`CIRKA_GAME_FRAMES` と `CIRKA_GAME_PNG`。ゲームごとに書かない共通の関数。`CIRKA_GAME_FRAMES` の誤りは `Err` で、`main` が印字して終了コード 2。空の値 (長さ 0) は未設定と同じ: `.env.sample` の他の変数の「`VAR=` は使わない」に合わせ、compose が `.env` を渡しても全ゲームが終了コード 2 にならない)。2 つの `main` が使う。`Setup` の欄は 8 つ (22 §9.1 の上限)。
  - **参照の絵**: 画面なしの app の `reference PATH [SEED [DRAW]]` (22 §12.1.1)。`Game.Test.render` の CPU の絵を倍率 1・論理の大きさで PNG にする。シードと引く枚数の読みは `SolitaireGui.Args` に移し、2 つの app が同じ既定 (1 と 1) を持つ。
  - **`scripts/mac-gui-smoke.sh`**: `solitaire_sdl` は `CIRKA_GAME_FRAMES=180` と `CIRKA_GAME_PNG` で動き、終了コード 0 と PNG で合格 (上限 120 秒)。名前を指すと続けて `solitaire_reference` (画面なしの app の参照の絵) を動かし、2 つの PNG を `results/` に写す (比較はしない。親が回収した後に比べる)。人が遊ぶ実行は `solitaire_play` (名前を指したときだけ)。
  - **この確認が示すこと**: ソリティアが本物の Mac で作れ、窓を開き、180 フレームを描き、読み戻した絵が正しい (参照と比べる)。**示さないこと**: 窓が本当に画面に見えていたか (絵は描画の的から読む)、マウスで遊べるか。人が遊ぶのは任意のまま (22 §10) で、完了の条件ではない。U8 の 7 本も同じ形。
  - **試験** (期待の出力は規則から手で書いた): `tests/cirkalang/run/v010/game_run_limit` (上限・最後の PNG・環境の読み。`requires: vulkan`)、apps の `solitaire-headless` のケース `reference`・`reference-unwritable`・`reference-usage`・`reference-baddraw`・`framelimit`・`badframes`、`solitaire-gui` の `#test` (`SolitaireGui.Args`)、`tests/cross_build.rs` の静的な検査と偽の Mac の試験 (`the_macos_smoke_script_runs_the_solitaire_unattended_and_plays_only_when_named`)。
  - **IR の門**: `Game.Run` を取り込む既存のプログラム (`game_run`・`game_test`・`game_pixels`・`bench/sprites`・ソリティアの 2 つの app) の IR は変わりうる。取り込まないものは変わらない。整形 (`cirka fmt`) は手で書いたので、CI の bless の結果を確かめる。
- 2026-12-28: U1b の第 1 部 (ベンチ・クロスの一覧)・第 2 部 (BUG-0334 のプログラム) と BUG-0335 を main に入れた (80ab5e0a。全体の実行 52280359725、IR の門 52274400280)。初めの全体の実行 (52271405962、8ad8864f) は、unit の `lint_sweep` が `bench/sprites/main.cirka` の 1 つの式だけの `do` (W1408) で落ちたので、直して流し直した。スプライトのベンチ (52268170302) の値と IR での確かめは、22 §8 の 9 と FEAT-0342 に書いた。Windows の PE の取り込みの表は、52271405962 の cross (windows) で、`solitaire_sdl.exe` が 3 つの DLL (`vulkan-1.dll`・`SDL3.dll`・`KERNEL32.dll`)、C ランタイムの DLL なし、`vulkan-1.dll` の関数 91 で通った (22 §10 の 2)。
- 2026-12-28: BUG-0334 を Mac の実機で測った。A と B に、揺れを超える遅れは見つからなかった (3 % の遅れがないことを示したのではない)。BUG-0334 を閉じ、16-performance.md §4.3 と 22 §9.1 に書いた。残りは、最初の Mac の確認 (U1b-3、窓のソリティアを人なしで動かす) と、Windows の 22 §10 の 1 (試験の実行ファイルで、コアの app を動かす)。
- 2026-12-28: U1b-4 (ゲームの CUI app を Windows の試験の一覧に入れる。22 §10 の 1)。`build-win-tests.sh` が `apps/games-core/*/cui` を `bin/<ゲーム>_cui.exe` に作り、`win-cui-manifest.sh` が各ケースをマニフェストの 1 行にする。release と debug の 2 回作る (漏れの報告は debug だけ)。担当はビルドも実行もしていない。チェックボックスは付けない (`ci-cross: windows-tests` と Windows の実行の後に付ける)。
- 2026-12-28: U1b-3 (人のいない Mac の確認) と U1b-4 (Windows の CUI の一覧) を main に入れた (8706dc93。全体の実行 52302833033、IR の門 52287541977)。初めの全体の実行 (52299240510、0d1febcd) は、misc の `the_windows_runner_applies_the_leak_rule_to_the_cui_cases_only` が、`win-run-tests.ps1` の注釈の改行 (「standard」と「error」の間) で落ちた。試験が 1 行の文を探していたので、注釈を 1 行に収めて直した (8706dc93。動きは変わらない)。
  - IR の門 (52287541977、2b9aba44) を前の門 (52274400280) と比べた: ハッシュの行 963 → 965、同じ 956、変わった 7、足した 2、消えた 0。skip の 6 行は同じ。変わったのは `Game.Run` を取り込む `bench/sprites`・`game_pixels`・`game_test`・`game_run` (`game_pixels`・`game_test`・`game_run` は release と `#debug`)、足したのは `game_run_limit` (release と `#debug`)。大きさの違い (5 行で +127 バイト、`game_run` の release で −3.9 %) の理由は調べていない。U1b-3・U1b-4 を入れた後の IR の基準は、この 965 行。
  - 受け入れ条件と作業内容がすべてそろったので、FEAT-0338 を閉じた。未確認のまま残るのは、Windows の窓と、Mac の窓が画面に見えたこと・マウスで遊べること (22 §10)。
