# FEAT-0343: 横スクロールのアクション (新しいコア・再生の app・GUI) (Phase 5A U6)

- 状態: todo
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0340, FEAT-0338
- 設計: [22-games-2d.md](../../design/22-games-2d.md) (ADR-390〜395)

## 概要

新しいコア `apps/games-core/platformer/` (タイルとの当たり、重力と跳躍、画面の追いかけ、自作の面のデータ)、再生の app、GUI を作る。

## 作業内容

- [ ] コア (整数の副画素) と `test` のブロック (面の端と落下、タイルとの当たり、跳躍)
- [ ] 自作の面のデータ (ソースの中の文字の行)
- [ ] 再生の app と GUI

## 受け入れ条件

- [ ] `Game.Step` の性質 1 (どの経過も `maxElapsedUs` 以下、刻みも `maxSteps` 以下なら、経過の分け方によらず、刻みの数・持ち越し・状態が同じ) を試す単体の試験 (多数の分割・決まったシード)
- [ ] `Game.Step` の性質 2 (`maxSteps` を超えた刻みは捨て、持ち越さない。捨てた刻みを `Game.Stats` に数える) と性質 3 (`maxElapsedUs` を超えた経過は切り、刻みにしない。切った時間を `Game.Stats` に別に数える) を試す単体の試験。経過が 0 以下の場合と、巨大な経過 (最小化の後) の場合を含む
- [ ] 同じ刻みごとの入力の台本を、1 フレーム 1 刻み・ランダムな分割・両方の上限を試験の設定で外したまとめて、の 3 通りで動かし、最後の状態のハッシュが同じになる試験
- [ ] 再生の app (`<genre>/cui/`) が、台本の入力から状態の要約とハッシュを出す (Vulkan なし。memcheck と Windows で動く)
- [ ] 位置と速さが整数の副画素で、再生のハッシュが x86-64 と arm64 (と Windows) で同じ (22 §9.2)
- [ ] タイルとの当たりの境目 (触れる・触れない・すり抜けない)、面の端と落下の単体の試験
- [ ] 場面の単体の試験: 代表の場面で、`view` が作る描くものの列 (位置・絵の番号・描く順) を、ゲームの規則から手で書いた期待と比べる (画素の比較は同じ場面を使うので、場面の誤りを見つけられない。22 §8)
- [ ] リーク 0 (すべてのケース。長い回しのケースを含む)
- [ ] 名前・登場するもの・絵・曲・面・見た目が独自で、既存の作品の名前をどこにも書いていない。外の素材を使わない (使う場合は CC0・OFL・MIT、ライセンスの文と出どころを記録してレビューで決める)
- [ ] Windows (22 §10 の 1〜3): コアと再生の app の出力が Linux と同じ (該当するもの)、GUI の実行ファイルが Windows 向けに作れて PE の取り込みの表が想定どおり、同じ GUI のコードが Linux の画面なしで動く。窓は未確認と報告する
- [ ] スプライトや描くもの 1 個ごとに呼ぶ関数の引数が 8 個以下 (22 §9.1)
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

- 2026-12-29 U6-d (設計、`docs/p5-u6d`): 22 §12.2.3 と ADR-415 を書いた。値はすべて、22 §12.2.3 の文から書いた Python のモデル (U6-d の scratchpad のモデル、git の外) で求め、跳躍・天井・壁・角・足場の端・踏む境目は手でも導いた。決めたこと:
  - 位置と速さは副画素 (1 画素 = 256、タイル = 4096) の `Int`。押し続けた跳躍は 14784 副画素 (57.75 画素) 上がり、頂点は跳んだ刻み `s` から `s + 20` と `s + 21` の後、着地は `s + 42` (宙に 43 刻み)。すぐ離すと 3136 上がり `s + 18` に着地。
  - タイルとの当たりは軸ごと (横が先) に先頭の 1 列 (1 行) だけを見る。1 刻みの動き (多くて 1536) がタイルと箱の短い辺より短いので、掃く判定はしない (作業内容の 1 の「すり抜けない」)。
  - 面は 4 つ (試しの面 0 と遊びの面 1〜3) をソースの文字の行で持ち、箱入りの `Data.Array` の格子で引く (`Data.Array.Unboxed` は整数だけの確かめに通らない)。
  - 敵は苔玉と石虫。刻みの初めに自機の足が敵の頭より上か同じ高さなら踏み、ほかは当たる。途中の印・押す猶予・足場を出た後の猶予はない。
  - `lib/cirkalang` は変えない (U6-0 なし、IR の門は変わらない)。描くものは多くて 142 で、弾幕の 1034 より十分少ないので、ベンチは作らない。
  - GUI は `apps-gui-3` (このゲームの GUI のケースの行は、実行 52449117851 の速さで約 627 秒。弾幕と合わせて約 1223 秒で、`apps-gui-1` の約 1605 秒より小さい)。
- 単位 (どれも約 100 ターン。期待の出力は、22 §12.2.3 の文から書いた Python のモデル (git の外) で求め、コードと実行から写さない。受け入れ条件の番号は上の一覧の順で、1 が `Game.Step` の性質 1、12 が `scripts/ci.sh`。12 は各単位で満たし、U6c で閉じる):

| 単位 | 中身 | 閉じる作業内容 | 閉じる受け入れ条件 |
|---|---|---|---|
| U6a | コア `platformer` (7 つのモジュールと `test`: 物理・タイルの単体の試験の境目、面のデータの確かめ)、4 つの面の文字の行、再生の app `platformer-cui` (38 のケース: 22 §12.2.3 の表の 35 と、レビューで足したクリアの 3)。モデルは U6-d のもの (規則・要約・ハッシュ。レビューが 22 §12.2.3 の文だけから書いた 2 つ目のモデルと、すべての値が合った) を使い、U6a はモデルを書かない。`check-cross-artifacts.py` と `tests/cross_build.rs` の `CUI_GAMES` に `platformer`、`the_platformer_replay_uses_integers_only` | 1、2、3 の再生の app | 1・2 (FEAT-0340 の `game_step` が試す。このゲームは同じ `Game.Step` を使うので、その試験を名指しして閉じる)、4、5 の x86-64 と Windows、6 |
| U6b | GUI のライブラリ `platformer-gui` と画面なしの app `platformer-headless` (15 のケース、画素の比較、参照の絵)、3 通りの試験、場面の単体の試験 9 つ。`GUI_SHARDS` に `("platformer", 3)`、`REQUIRED_GUI` に `gui`・`gui/headless`。絵の集まりの位置・画素のハッシュ・音のハッシュを Python のモデルで求める。音と絵が独自であることをレビューで確かめる | 3 の GUI のうち画面なし | 3、7、8、9 の画面なしの部分 |
| U6c | 窓の app `platformer-sdl` (`REQUIRED_GUI` に `gui/sdl`)、Windows の GUI の一覧 (`build-win-tests.sh`・`GUI_GAMES`・`GUI_REQUIRED_DLLS`・`tests/cross_build.rs`)、`the_platformer_replay_has_no_floating_point_on_aarch64`、`mac-gui-smoke.sh` の名前 (`platformer_sdl`・`platformer_reference`・`platformer_replay`)。22 §12.2 と §11 の行の文書 | 3 の残り | 5 の arm64、9、10、11、12 |

- 2026-12-29 U6a (`feat/p5-u6a`、ローカルのビルドなし): コア `platformer` (7 つのモジュールと `test`)、4 つの面の文字の行、再生の app `platformer-cui` と 38 のケース、`the_platformer_replay_uses_integers_only` (`Data/Borrow.cirka` も読む)、`CUI_GAMES` (`check-cross-artifacts.py` と `tests/cross_build.rs` の写し) に `platformer`。期待の出力はすべて U6-d のモデルで書き、22 §12.2.3 の `end:` のハッシュはどれも同じだった。レビューの追加のクリアのケース `clear1`〜`clear3` (面 1〜3 を始めから敵ありで、死なずに越える) の台本は、モデルの上のビーム探索 (6 刻みの `hold` の区間、幅 60、`clears.py`) で見つけ、長さは 483・649・825 刻み (`hold` の行は 11・23・20)。未決: どれも CI で初めてコンパイルする (`cirka fmt --check`・`cirka lint` の形も読んで合わせただけ)。見積もりの時間 (再生の app のケースは debug 0.0 秒 / valgrind 3 秒、`long` は 0.1 秒 / 4 秒) は最初の CI の実行で直す。
- 2026-12-29 U6b (`feat/p5-u6b`、ローカルのビルドなし): GUI のライブラリ `platformer-gui` (`Art`・`Look`・`Sound`・`Play`・`Args`。絵の行と色は 22 §12.2.3 のものを写し、`Look` の場面の単体の試験 9 つ、`Play` の 3 通りの試験と入力の試験、`Sound` の 8 つの音のハッシュ) と画面なしの app `platformer-headless` (台本と設定の行、`reference PATH [LEVEL [STEPS]]`、`pixels` の 3 つの場面) と 15 のケース。`GUI_SHARDS` に `("platformer", 3)`、`REQUIRED_GUI` に `gui`・`gui/headless` (17 個)。期待の出力・絵の集まりの位置・画素と音のハッシュはすべて U6-d のモデルで求め (新しいモデルは書かない)、22 §12.2.3 の値と同じだった。双子の 5 つ (`keys`・`pad`・`focus`・`goal`・`play`) の `end:` は U6a の再生の app の双子のケースと同じ文字列。ケースの見積もり (測っていない) の和は約 627 秒 (valgrind の窓のケース 6 つで 542 秒・窓を開かないケース 6 つで 39 秒・debug で約 46 秒)。未決: どれも CI で初めてコンパイルする。`apps-gui-3` の時間は最初の CI の実行で測って見積もりを直す。音と絵が独自であることはレビューで確かめる。
- 2026-12-29 U6c (`feat/p5-u6c`、ローカルのビルドなし): 窓の app `platformer-sdl` (`gui/sdl`。`[LEVEL]` は `PlatformerGui.Args`、960 × 720、題名 `Platformer`、`MkOptions "platformer" False`、`withEnvironment`、`Sdl.backend` と `runFixed`、始めは `MkStart level 3 0 Nothing False`、終わりに `platformer-sdl: level N, steps K, score C`。`tests/build.opts` は `link: no`)、`REQUIRED_GUI` は 18 個 (分割の自己の試験と 10-testing.md §6 も)、Windows の一覧 (`build-win-tests.sh` の対・`GUI_GAMES`・`GUI_REQUIRED_DLLS` と自己の試験の行・`tests/cross_build.rs` の一覧の試験、§9.3 の 3 つの静的な試験に `platformer`)、`tests/targets.rs` の `the_platformer_replay_has_no_floating_point_on_aarch64` (`replay_float_check` を共有)、`mac-gui-smoke.sh` の名前 `platformer_sdl`・`platformer_reference`・`platformer_replay` (ベンチの名前はない) と `tests/cross_build.rs` の試験 2 つ、22 §10・§11・§12.2・§12.2.3 の文書。どれもビルドせずに書いた (最初の CI が初めて通す)。要る CI: `ci-shards: lint,unit,misc,apps,apps-gui-1,apps-gui-2,apps-gui-3` に `ci-cross: windows-tests,macos-runtime`、続けて全体の実行。開いた点: Mac の `platformer_sdl`・`platformer_reference`・`platformer_replay` の実行と結果 (22 §10 の結果の行) は、main に入れた後に親がする。`platformer_sdl.exe` の取り込みの表 (DLL 3 つ、`vulkan-1.dll` の関数の数) は CI の windows-tests で確かめる。
- 未決: 遊びの手触り (猶予がないこと、物理の定数) は Mac の実機で遊んで確かめていない (変えるなら U6c の後に別の票で、定数と導きとケースを一緒に直す)。見積もりの時間は、U6a・U6b の最初の CI の実行で直す。設計のモデルの `end:` と画素と音のハッシュは 22 §12.2.3 に書いたので、U6a・U6b のモデルと突き合わせる。
