# FEAT-0339: チェスの GUI (Phase 5A U2)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0338, FEAT-0322
- 設計: [22-games-2d.md](../../design/22-games-2d.md) §12.1.2 (ADR-390〜395、ADR-410)

## 概要

チェスのコア (`apps/games-core/chess`) を変えずに、GUI 版 (`chess/gui/`) を作る。駒の自作の絵、マウスでの指し手、成りの選択。エンジンの探索がフレームを止めない (スレッドを使わず、根の手を 1 フレームに 1 つずつ探す、ADR-410)。

## 作業内容

- [x] 設計: 22 §12.1.2 と ADR-410 (U2-d)
- [x] 共通の台本 `Game.Script` (ソリティアの台本の命令を共通にする。U2-0)
- [x] `apps/games-core/chess/gui/` のライブラリ `chess-gui` (駒と盤の自作の絵、マウスでの指し手と成り、合法手の表示) と画面なしの app `gui/headless/` (U2a)
- [x] 探索がフレームを止めない作り: `ChessGui.Think` で根の手を 1 フレームに 1 つずつ探す (スレッドを使わない、22 §12.1.2)。フレームに分けた手が `bestMove` と同じことの試験と、`bench/chess-step/` (U2a)
- [x] 画面なしの試験と画素の比較 (U2a)
- [x] `gui/sdl/`、クロスビルドの一覧と Windows の PE の取り込みの表、`scripts/mac-gui-smoke.sh` (U2b)
  - u2-full3 (実行 52328220121) の cross (windows) と cross (macos) が成功した。`chess_sdl.exe` の取り込みは vulkan-1・SDL3・KERNEL32 の 3 つ (C のランタイムの DLL なし、vulkan-1 の関数 91)。`scripts/mac-gui-smoke.sh` の `chess_sdl` は、main に入った後の 2026-12-28 19:35 UTC に Mac で動かした (下のメモの「未確認のこと」の結果)。
- [x] `bench/chess-step/` の CI の値で既定の深さを決め、値をこのメモに書く (U2a の後の CI の実行。U2b で閉じる)
  - 既定の深さは 3 (9y = 実行 52299499670 の値、下のメモ)。根拠は CI の x86-64 の値と、main に入った後に Mac (arm64) で 1 回測った値 (深さ 3 の最悪の刻み 3130 マイクロ秒、下のメモ)。

## 受け入れ条件

- [x] マウスの台本で、指し手と成りが規則どおりに動く
  - 画面なしのケース `castling`・`enpassant`・`promotion`・`mate`・`refusals`・`newgame`・`computer-mate`・`defaultdepth` (期待の出力は手で書いた) が、u2-full3 の `apps-gui` (59 件、失敗 0) で通った。
- [x] 場面の単体の試験: 代表の場面で、`view` が作る描くものの列 (位置・絵の番号・描く順) を、ゲームの規則から手で書いた期待と比べる (画素の比較は同じ場面を使うので、場面の誤りを見つけられない。22 §8)
  - `ChessGui.Play` の `#test` (始めの局面の 131 の描くもの、選んだ駒と点、ドラッグ中の駒、黒が下の向き、成りの選び方、詰みの場面、探索中の状態の行) と、`ChessGui.Layout` の `#test` (マスの角と中心、盤の外、ラベル、ボタン、成りの選び方の開く位置)。
- [x] リーク 0 (すべてのケース。長い回しのケースを含む)
  - すべてのケースを、debug のランタイムとリーク検査 (`CIRKA_LEAK_CHECK=1`) で動かし、リークの行で失敗させる (`tests/apps.rs`)。`longrun` (10022 フレーム、debug で 42.1 秒) も、この debug の実行のリーク検査で確かめた。valgrind は `longrun-short` (124 フレーム。`longrun` は 50 倍の約 35 分になるので `memcheck: skip`)。
- [x] 名前・登場するもの・絵・曲・面・見た目が独自で、既存の作品の名前をどこにも書いていない。外の素材を使わない (使う場合は CC0・OFL・MIT、ライセンスの文と出どころを記録してレビューで決める)
  - 駒・マス・成りの選び方・帯・ボタンの絵は、このために文字の行か画素の関数で描いた (`ChessGui.Art`)。字は `Game.Font` (自作)。外の素材は使っていない。
- [x] Windows (22 §10 の 1〜3): コアと再生の app の出力が Linux と同じ (該当するもの)、GUI の実行ファイルが Windows 向けに作れて PE の取り込みの表が想定どおり、同じ GUI のコードが Linux の画面なしで動く。窓は未確認と報告する
  - 2026-12-28 16:51〜16:54 UTC、u2-full3 (実行 52328220121) の cross-windows-tests (同期した木は 89cd4d89): 181 件が通過し、失敗 0、skip 0。ゲームの CUI の 120 行 (チェス 26・dungeon 40・mahjong 38・ソリティア 16) と、ほかの 61 行は、U1b-4 の実行と同じ名前。12 の誤りのケースの標準エラーは、両方のランタイムで `.stderr` と同じ (24 個。`cirka-stats:` の行と CR を除く)。
  - GUI: `chess_sdl.exe` は PE x86-64 の console で、取り込みは vulkan-1・SDL3・KERNEL32 の 3 つ (C のランタイムの DLL なし。u2-full3 の `check-windows.log`)。同じ GUI のコードは Linux の画面なしで動く (apps の `chess-headless`)。**Windows の窓とマウスは未確認。**
- [x] スプライトや描くもの 1 個ごとに呼ぶ関数の引数が 8 個以下 (22 §9.1)
  - ソースの関数 294 個 (チェスの GUI の 3 つのプロジェクトと `Game.Script`) に、引数が 9 個以上のものはない (一番多いのは `ChessGui.Play` の `hold` と `dragTo` の 5 個)。
- [x] スレッドを使うとき、終わる前に合流し、リークの検査が飛ばされない (「leak check skipped: N threads」にならない) — **該当なし**: スレッドを使わない (探索はフレームごとの刻み、22 §12.1.2、ADR-410)。スレッドがないので、リークの検査はどのケースでも飛ばされない
- [x] 探索の間もフレームが進むことを試験で確かめる
  - 画面なしのケース `thinking` (77 フレーム、深さ 2 で 66 の刻み) と、`ChessGui.Play` の `#test` の「7. the search steps a root move a frame, and the status line counts」。
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)
  - u2-full3 (実行 52328220121、7eb327de、`ci-cross: windows-tests,macos-runtime`): misc の 1 件 (下のメモ) のほかの全ジョブが成功した。その直し 89cd4d89 (1 行) の lint と misc (実行 52340350912) が成功した。9z (52302833033) との差は harness の項目の +38 だけ (apps +34 (`apps` 533 + `apps-gui` 59 = 592)、cirkalang-run +1、cirkalang-fmt-v2 の 2 つの組が +1 ずつ、targets-sweep +1)。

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
- **既定の深さは 3** (レビューの決定、9y = 実行 52299499670 の `ci-bench` の値): 最悪の刻みは深さ 2 で 761 / 738 マイクロ秒、深さ 3 で 3397 / 3346 マイクロ秒 (48 手の中盤、根の手 45 番目)。4 ミリ秒を満たす一番深い深さが 3。余裕は約 15 %。CI の x86-64 の実時間での値で、このときは Mac の実機は測っていない (後に Mac で測った値は、下の「未確認のこと」の結果)。`defaultDepth` を 3 にし、計算機が指す台本の `depth` を明示するよう `computer-mate` に `depth 2` を足した。既定を使う台本は `defaultdepth` の 1 つで、深さ 2 では別の手 (2 手詰めを見つけない) になる局面を使う (手で導き、Python のモデルでも確かめた)。
- 作業内容の「`gui/sdl/` とクロスビルド」と「既定の深さ」は U2b のコードで足したが、チェックを入れるのは CI の実行が通った後 (親が行う)。
- 2026-12-28 U2-s (`apps` のシャードを 2 つに分ける): CI の実行 52318771023 で `tests/apps.rs` の `apps` が 1438.79 秒かかり、取り決めた 1300 秒を超えた。valgrind の時間の合計は 3988 秒 (ハーネスは約 2.8 件を同時に動かす)。うちゲームの GUI (`apps/games-core/<ゲーム>/gui/` の下) が 2097 秒 (52.6 %: チェス 1447 秒、ソリティア 650 秒)、それ以外が 1891 秒 (47.4 %: エディタ 406、電卓 333、シェル 306、ゲームの `cui` 約 240、`selfhost` とハーネス約 600)。規則は `tests/apps.rs` の `is_game_gui` の 1 つ: パスが `apps/games-core/<ゲーム>/gui` かその下なら `apps_gui` (シャード `apps-gui`、まとめの行は `[apps-gui]`)、そうでなければ `apps` (その否定。新しい GUI でないプロジェクトは必ずここに入る)。どちらも見つけるべきプロジェクトを確かめ (`apps_gui` はソリティアとチェスの `gui`・`gui/headless`・`gui/sdl`、`apps` は `apps/calc` と `selfhost`)、空の集合では通らない。`scripts/ci-plan.py` は `apps` を `test apps -- --exact --skip apps_gui` と `test selfhost`、`apps-gui` を `test apps -- --exact apps_gui` にする (`tests/apps.rs` の 6 関数のうち、`apps` が 5、`apps-gui` が 1)。`.cirka` を変える単位の小さな CI は `ci-shards: lint,unit,apps,apps-gui` になる。期待する時間は 2 つのジョブで valgrind の時間が 2097 秒と 1891 秒。ほぼ半分ずつなので、それぞれ 1 関数あたり 700 秒前後と見る (CI の実行で確かめる)。画面なしのケースの実測 (debug と valgrind の時間) は `.opts` のコメントと 22 §12.1.1・§12.1.2 に書いた。
- 2026-12-28 CI の記録 (U2):
  - a02 (実行 52309771220、d496120f): cross (windows) が `ChessGui.Args` の `data Pick deriving (Eq, Show) { Pick Side Int; Usage; }` で E1103 (型とその構成子は同じ名前の空間にある) になり、apps の 28 件も同じ原因で落ちた。構成子を `MkPick` にした (b1651ab6、12 か所)。これ以後、`.cirka` を変える単位は、全体の実行の前に小さな CI (`lint`・`unit`・`apps`・`apps-gui`、窓の app を変えたら `ci-cross: windows-tests` も) を通す。
  - a04 (実行 52318771023、b1651ab6、小さな CI): 全ジョブが成功した。`apps` が 1438.79 秒で 1300 秒を超えたので、U2-s で組を分けた (上)。
  - IR の門 (a03 = 実行 52313192498、d496120f。a07 = 実行 52332758888、7eb327de): 前の 965 行がすべて同じで、足されたのは `game_script.cirka` の release と `#debug` の 2 行 (967 行)。`bench/chess-step` はプロジェクトのディレクトリなので、門の対象 (`bench/*/{main,direct,server}.cirka`) に入らない。
  - u2-full3 (a06、実行 52328220121、7eb327de): misc の `ci_cross_asks_for_the_job_and_gives_up_one_test_job` だけが落ちた。シャードの数の `9` が別の行にあり、組を分けた後の 10 に直し損ねていた。直し 89cd4d89 は 1 行で、lint と misc だけを流した (実行 52340350912)。ほかのシャードとクロスは u2-full3 の結果を使った (7eb327de との差は `tests/cross_build.rs` の 1 行だけ)。
  - 組の時間 (u2-full3): `apps` は `apps.rs` が 521.43 秒、`selfhost` が 87.62 秒。`apps-gui` は 811.13 秒。valgrind の時間の合計は 1396 秒と 2136 秒 (a04 では全体で 3988 秒)。同じ組の時間は実行機によって約 350 秒揺れる (`apps` は a04 で 1438.79 秒、同じ件の a05 = 実行 52326546994 で 1091.90 秒)。
- 2026-12-28 未確認のこと:
  - **Mac のチェスは未確認** (2026-12-28 16:58 UTC に接続できなかった)。窓の開き方、絵の一致、マウス、`bench/chess-step` の arm64 の値は、どれも確かめていない。届いたら u2-full3 の成果物で確かめ、結論をここに足す。絵に違いが出たら、バグとして起票する。
    - **結果** (2026-12-28 19:34 UTC、30 分ごとの 6 回目の試みで接続できた): u2-full3 (実行 52328220121) の成果物で `scripts/mac-gui-smoke.sh chess_sdl` を動かし、`chess_sdl` と `chess_reference` が通った (作ったのは 3 つ中 3 つ、動かした 2 つがどちらも終了コード 0、63 秒。Vulkan は成果物の MoltenVK 1.4.2 を直接リンク、検証の層なし)。窓の絵 (1280 × 960) と参照 (320 × 240) は倍率 4 で画素まで同じで、違いは 0 (余白は 0 なので、余白が黒いことは確かめていない)。参照の絵は初期配置の盤・`New` のボタン・`White to move.` を描いている。窓の開き方と絵の一致は確かめた。バグの起票はない。
    - `bench/chess-step` の Mac (arm64) の値 (2026-12-28 19:49 UTC、1 回の実行。u2-full3 の成果物の `cirka` で CI の bench-compare と同じく `-O2`・release の実行時で作り、引数 5、標準出力は `expect` と同じ): 深さ 2 の最悪の刻みは 1090 マイクロ秒 (48 手の中盤、根の手 1 番目)、深さ 3 は 3130 マイクロ秒 (46 手の中盤、根の手 30 番目。48 手の中盤は 3023、根の手 45 番目)。深さ 3 は 4 ミリ秒を満たし、余裕は約 22 %。CI の x86-64 (9y) の 3397 / 3346 より約 7 % 短い。深さ 2 は CI (761 / 738) より長いが、最初の根の手で、4 ミリ秒から遠い。5 回の中央値を 1 回だけ測ったもので、Mac の上でのばらつきは測っていない。
    - まだ確かめていないこと: マウス (`chess_play` は人が窓を閉じるまで遊ぶ実行で、無人ではできない)。
  - **Windows の窓とマウスも未確認。**
  - 既定の深さ 3 の根拠は、CI の x86-64 の値 (9y) と、Mac (arm64) での 1 回の実行 (上)。
