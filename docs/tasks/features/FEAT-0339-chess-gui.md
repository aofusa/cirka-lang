# FEAT-0339: チェスの GUI (Phase 5A U2)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0338, FEAT-0322
- 設計: [22-games-2d.md](../../design/22-games-2d.md) §12.1.2 (ADR-390〜395、ADR-410)

## 概要

チェスのコア (`apps/games-core/chess`) を変えずに、GUI 版 (`chess/gui/`) を作る。駒の自作の絵、マウスでの指し手、成りの選択。エンジンの探索がフレームを止めない (スレッドを使わず、根の手を 1 フレームに 1 つずつ探す、ADR-410)。

## 作業内容

- [ ] 設計: 22 §12.1.2 と ADR-410 (U2-d)
- [ ] 共通の台本 `Game.Script` (ソリティアの台本の命令を共通にする。U2-0)
- [ ] `apps/games-core/chess/gui/` のライブラリ `chess-gui` (駒と盤の自作の絵、マウスでの指し手と成り、合法手の表示) と画面なしの app `gui/headless/` (U2a)
- [ ] 探索がフレームを止めない作り: `ChessGui.Think` で根の手を 1 フレームに 1 つずつ探す (スレッドを使わない、22 §12.1.2)。フレームに分けた手が `bestMove` と同じことの試験と、`bench/chess-step/` (U2a)
- [ ] 画面なしの試験と画素の比較 (U2a)
- [ ] `gui/sdl/`、クロスビルドの一覧と Windows の PE の取り込みの表、`scripts/mac-gui-smoke.sh` (U2b)
- [ ] `bench/chess-step/` の CI の値で既定の深さを決め、値をこのメモに書く (U2a の後の CI の実行。U2b で閉じる)

## 受け入れ条件

- [ ] マウスの台本で、指し手と成りが規則どおりに動く
- [ ] 場面の単体の試験: 代表の場面で、`view` が作る描くものの列 (位置・絵の番号・描く順) を、ゲームの規則から手で書いた期待と比べる (画素の比較は同じ場面を使うので、場面の誤りを見つけられない。22 §8)
- [ ] リーク 0 (すべてのケース。長い回しのケースを含む)
- [ ] 名前・登場するもの・絵・曲・面・見た目が独自で、既存の作品の名前をどこにも書いていない。外の素材を使わない (使う場合は CC0・OFL・MIT、ライセンスの文と出どころを記録してレビューで決める)
- [ ] Windows (22 §10 の 1〜3): コアと再生の app の出力が Linux と同じ (該当するもの)、GUI の実行ファイルが Windows 向けに作れて PE の取り込みの表が想定どおり、同じ GUI のコードが Linux の画面なしで動く。窓は未確認と報告する
- [ ] スプライトや描くもの 1 個ごとに呼ぶ関数の引数が 8 個以下 (22 §9.1)
- [ ] スレッドを使うとき、終わる前に合流し、リークの検査が飛ばされない (「leak check skipped: N threads」にならない) — **該当なし**: スレッドを使わない (探索はフレームごとの刻み、22 §12.1.2、ADR-410)。スレッドがないので、リークの検査はどのケースでも飛ばされない
- [ ] 探索の間もフレームが進むことを試験で確かめる
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

- 2026-12-28 単位の分け方 (U2):
  - **U2-d** (文書だけ): 22 §12.1.2 (チェスの GUI の配置・絵・描く順・入力・フレームに分けた探索・画面なしの `main`・画素の比較・ケース・場面の単体の試験・Windows・引数)、ADR-410、§8 の 5 と §12.1 のスレッドの前提を改める。閉じるもの: 作業内容の「設計」。
  - **U2-0** (`Game.Script`、U2-d と並べる): ソリティアの台本の命令 (`press`・`release`・`move`・`click`・`drag`・`wait`・`repeat`・`close`) を `lib/cirkalang/game/Game/Script.cirka` に移し、ソリティアの出力をバイトまで変えない。閉じるもの: 作業内容の「共通の台本」。
  - **U2a** (レビューが U2-d を通した後): `chess-gui`・`chess-headless`・ケース (手で書いた期待の出力)・場面の単体の試験・`ChessGui.Think` の試験・`bench/chess-step/` (`scripts/bench-compare.sh` がプロジェクトのベンチを作れるように広げる)。画素のハッシュは scratchpad の Python のモデルで求める。閉じるもの: 作業内容の「ライブラリと画面なしの app」「探索」「画面なしの試験と画素の比較」、受け入れ条件の「マウスの台本」「場面の単体の試験」「リーク 0」「独自」「引数は 8 個以下」「探索の間もフレームが進む」。
  - **U2b**: `chess-sdl`、`scripts/build-win-tests.sh`・`scripts/check-cross-artifacts.py` (`GUI_GAMES`・`GUI_REQUIRED_DLLS`)・`tests/cross_build.rs` (ソリティアの U1b-1 と同じ)、`scripts/mac-gui-smoke.sh` (名指ししたときだけ動かす)、22 とこのメモ。閉じるもの: 作業内容の「`gui/sdl/` とクロスビルド」と「既定の深さ」(U2a の後の `ci-bench` の値)、受け入れ条件の「Windows」と「`scripts/ci.sh` が通る」。
  - 設計で決めたことのうち、実装で問題が見つかったものは、コードに入れずに親に戻す。
- 「探索がフレームを止めない」(受け入れ条件) は、既定の深さまでの約束とする。既定の深さは `bench/chess-step/` の CI での最悪の刻みが 4 ミリ秒未満になる深さで、`chess-sdl` で既定より深くすると、刻み 1 つが 1 フレームより長くなり絵がつかえうる (22 §12.1.2)。
- U2a が `scripts/bench-compare.sh` を `cirka.toml` のあるベンチのディレクトリに広げるときは、ほかのベンチが前と同じく作られ報告されることを示す試験を付ける。
- 2026-12-28 U2-0 (a9dcdf3b、実行 52269852491): `Game.Script` の 5 つの試験が `solitaire-headless` の `cirka test` の中で走ったことを示す行は、ログにない。走ると見る根拠はコードである: 名前の解決は読み込んだモジュールすべての `tests` を展開して `test_decls` に入れ (`crates/cirkalang-resolve/src/lib.rs` の `testing::expand`)、260 行目の `r.tests(&st.order)` がそれらをすべて集める。U2a-2 が `[apps-tests]` の集計の行を足したら、数で確かめる。
- 2026-12-28 U2b: `gui/sdl/` (`chess-sdl`、`Vulkan.MkOptions "chess" False`、`Game.Run.withEnvironment`)、`ChessGui.Args` (2 つの app が共有する引数 `[white|black|both] [深さ]`)、`chess-headless` の `Game.Run.withEnvironment` と `reference PATH [持つ側] [深さ]` (`Headless.Reference`)、そのケース (`reference`・`reference-black`・`reference-unwritable`・`reference-usage`・`reference-baddepth`・`framelimit`・`badframes`)、`build-win-tests.sh` の `chess_sdl.exe` と `GUI_GAMES`・`GUI_REQUIRED_DLLS` と `scripts/mac-gui-smoke.sh` の `chess_sdl`・`chess_reference`・`chess_play`、`tests/cross_build.rs` の試験 (規則 2・3 の静的な試験は、悪い例で落ちることを確かめ、ソリティアとチェスの app が見つかることも確かめる)。コードを書いただけで、CI の実行は親が走らせる (shards: lint・unit・cirkalang-run・cirkalang-rest・apps・misc、`ci-cross: windows-tests,macos-runtime`)。
- **既定の深さは 3** (レビューの決定、9y = 実行 52299499670 の `ci-bench` の値): 最悪の刻みは深さ 2 で 761 / 738 マイクロ秒、深さ 3 で 3397 / 3346 マイクロ秒 (48 手の中盤、根の手 45 番目)。4 ミリ秒を満たす一番深い深さが 3。余裕は約 15 %。CI の x86-64 の実時間での値で、Mac の実機は測っていない。`defaultDepth` を 3 にし、計算機が指す台本の `depth` を明示するよう `computer-mate` に `depth 2` を足した。既定を使う台本は `defaultdepth` の 1 つで、深さ 2 では別の手 (2 手詰めを見つけない) になる局面を使う (手で導き、Python のモデルでも確かめた)。
- 作業内容の「`gui/sdl/` とクロスビルド」と「既定の深さ」は U2b のコードで足したが、チェックを入れるのは CI の実行が通った後 (親が行う)。
- 2026-12-28 U2-s (`apps` のシャードを 2 つに分ける): CI の実行 52318771023 で `tests/apps.rs` の `apps` が 1438.79 秒かかり、取り決めた 1300 秒を超えた。valgrind の時間の合計は 3988 秒 (ハーネスは約 2.8 件を同時に動かす)。うちゲームの GUI (`apps/games-core/<ゲーム>/gui/` の下) が 2097 秒 (52.6 %: チェス 1447 秒、ソリティア 650 秒)、それ以外が 1891 秒 (47.4 %: エディタ 406、電卓 333、シェル 306、ゲームの `cui` 約 240、`selfhost` とハーネス約 600)。規則は `tests/apps.rs` の `is_game_gui` の 1 つ: パスが `apps/games-core/<ゲーム>/gui` かその下なら `apps_gui` (シャード `apps-gui`、まとめの行は `[apps-gui]`)、そうでなければ `apps` (その否定。新しい GUI でないプロジェクトは必ずここに入る)。どちらも見つけるべきプロジェクトを確かめ (`apps_gui` はソリティアとチェスの `gui`・`gui/headless`・`gui/sdl`、`apps` は `apps/calc` と `selfhost`)、空の集合では通らない。`scripts/ci-plan.py` は `apps` を `test apps -- --exact --skip apps_gui` と `test selfhost`、`apps-gui` を `test apps -- --exact apps_gui` にする (`tests/apps.rs` の 6 関数のうち、`apps` が 5、`apps-gui` が 1)。`.cirka` を変える単位の小さな CI は `ci-shards: lint,unit,apps,apps-gui` になる。期待する時間は 2 つのジョブで valgrind の時間が 2097 秒と 1891 秒。ほぼ半分ずつなので、それぞれ 1 関数あたり 700 秒前後と見る (CI の実行で確かめる)。画面なしのケースの実測 (debug と valgrind の時間) は `.opts` のコメントと 22 §12.1.1・§12.1.2 に書いた。
