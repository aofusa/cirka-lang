# FEAT-0342: 弾幕シューティング (新しいコア・再生の app・GUI) (Phase 5A U5)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0340, FEAT-0338
- 設計: [22-games-2d.md](../../design/22-games-2d.md) (ADR-390〜395、ADR-413。作りは §12.2.2)

## 概要

新しいコア `apps/games-core/bullet-hell/` (縦の画面)、再生の app、GUI を作る。弾の模様を時刻の純粋な関数にし、多数のスプライトと当たりの判定の速さを扱う。弾の数の上限は、FEAT-0338 U1b のスプライトの数のベンチの値で決める。

## 作業内容

- [ ] コア (整数の副画素、弾の模様 = 時刻 t の位置の関数) と `test` のブロック
- [ ] 再生の app と GUI
- [ ] 当たりの判定を速くする (格子などで、弾の数に比べて遅くならない)
- [ ] 一番重い場面の CPU の時間の測定 (目標の案: Mac の実機で p99 が 8 ミリ秒以下。最終の値はこのチケットで決める)

## 受け入れ条件

- [ ] `Game.Step` の性質 1 (どの経過も `maxElapsedUs` 以下、刻みも `maxSteps` 以下なら、経過の分け方によらず、刻みの数・持ち越し・状態が同じ) を試す単体の試験 (多数の分割・決まったシード)
- [ ] `Game.Step` の性質 2 (`maxSteps` を超えた刻みは捨て、持ち越さない。捨てた刻みを `Game.Stats` に数える) と性質 3 (`maxElapsedUs` を超えた経過は切り、刻みにしない。切った時間を `Game.Stats` に別に数える) を試す単体の試験。経過が 0 以下の場合と、巨大な経過 (最小化の後) の場合を含む
- [ ] 同じ刻みごとの入力の台本を、1 フレーム 1 刻み・ランダムな分割・両方の上限を試験の設定で外したまとめて、の 3 通りで動かし、最後の状態のハッシュが同じになる試験
- [ ] 再生の app (`<genre>/cui/`) が、台本の入力から状態の要約とハッシュを出す (Vulkan なし。memcheck と Windows で動く)
- [ ] 位置と速さが整数の副画素で、再生のハッシュが x86-64 と arm64 (と Windows) で同じ (22 §9.2)
- [ ] 弾の模様 (時刻 t の位置) の単体の試験、当たりの判定の境目の試験
- [ ] 一番重い場面 (弾の数の上限) のフレームの時間が記録されている
- [ ] 場面の単体の試験: 代表の場面で、`view` が作る描くものの列 (位置・絵の番号・描く順) を、ゲームの規則から手で書いた期待と比べる (画素の比較は同じ場面を使うので、場面の誤りを見つけられない。22 §8)
- [ ] リーク 0 (すべてのケース。長い回しのケースを含む)
- [ ] 名前・登場するもの・絵・曲・面・見た目が独自で、既存の作品の名前をどこにも書いていない。外の素材を使わない (使う場合は CC0・OFL・MIT、ライセンスの文と出どころを記録してレビューで決める)
- [ ] Windows (22 §10 の 1〜3): コアと再生の app の出力が Linux と同じ (該当するもの)、GUI の実行ファイルが Windows 向けに作れて PE の取り込みの表が想定どおり、同じ GUI のコードが Linux の画面なしで動く。窓は未確認と報告する
- [ ] スプライトや描くもの 1 個ごとに呼ぶ関数の引数が 8 個以下 (22 §9.1)
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

- 2026-12-28: U1b のスプライトの数のベンチ (ci-bench 52268170302、22 §8 の 9)。CI の機械の lavapipe の値で、実機の GPU ではない。5000 個で、場面からスプライトまで (`sceneAt`・整列・`spriteOf`) と `setSprites` の合計は、中央値 3.6 ミリ秒・最大 5.1 ミリ秒で、1 フレーム (16.7 ミリ秒) の約 22 % と 31 %。描画は含まない。U5 では、この上に更新と描画が加わる。
- 2026-12-29 U5-d (設計、`docs/p5-u5d`): 22 §12.2.2 と ADR-413 を書いた。決めたこと:
  - 22 §8 の 4 の「半透明が重なる画素」: CPU の参照 (`Game.Test.blend`) は変えず、画素ごとの許しを、一番上の不透明な描くものより上の半透明の描くものの数 `k` にする (`Game.Test.layered`)。既存の期待の出力と IR の門のプログラムの IR は変わらない。弾幕の絵は不透明か透明だけなので、弾幕の画素の比較は今の `agreement` (`0 blended`)。
  - 作業内容の 3 (当たりの判定を速く): 格子は作らない。敵の弾が当たりうるのは自機の箱 1 つだけなので、判定は敵の弾の数に比べて線形 (自機の弾 ≤ 20 と敵 ≤ 32 の組は定数)。この理由で作業内容の 3 を閉じる (22 §12.2.2 の「当たり」)。
  - 敵の弾の上限は 1024 (U1b のベンチの、描くもの 1 つ最大約 1.0 マイクロ秒から、CI の 1 フレームの見積もりが 2 ミリ秒以下になる最大の 2 の冪)。超える弾は捨てて数える。
  - 一番重い場面は `wave 0`・`ghost` の刻み 200 から。`bench/bullet-hell` で部分ごとに測り、CI で記録し、Mac の実機の `total` の p99 が 8 ミリ秒以下なら目標を 8 ミリ秒に決める (22 §12.2.2 の「目標の値の決め方」)。
  - GUI は `apps-gui-2` (見積もり約 911 秒。レビューの決定でローグライクは `apps-gui-1` に移る。約 900 秒を超えたら 3 つ目の組を足し、U5b の最初の CI で判断する)。
- 単位 (どれも約 100 ターン。期待の出力は、22 §12.2.2 の文から書いた Python のモデル (git の外) で求め、コードと実行から写さない。受け入れ条件の番号は上の一覧の順で、1 が `Game.Step` の性質 1、13 が `scripts/ci.sh`。13 は各単位で満たし、U5c で閉じる):

| 単位 | 中身 | 閉じる作業内容 | 閉じる受け入れ条件 |
|---|---|---|---|
| U5-0 | 共通の層: `Game.Test` の末尾に `Layered`・`layered` と `tests { }`、新しい試験 `tests/cirkalang/run/v010/game_layers.cirka` (`requires: vulkan`)。期待は重なりの規則の Python のモデル。IR の門は `game_layers` の 2 行が増えるだけで、ほかのプログラムの IR が変わらないことを確かめる。U5a〜U5c はこれに依らないので、並べて進めてよい (作る単位は 1 つずつ) | (22 §8 の 4 の決まり) | — |
| U5a | コア `bullet-hell` (8 つのモジュールと `test`) と再生の app `bullet-hell-cui` (34 のケース)。コアの Python のモデル (規則・要約・ハッシュ) を 22 §12.2.2 から書き、§12.2.2 の導きの値と同じになることを先に確かめる。`check-cross-artifacts.py` と `tests/cross_build.rs` の `CUI_GAMES` に `bullet-hell`、`the_bullet_hell_replay_uses_integers_only` | 1、2 の再生の app、3 | 1・2 (FEAT-0340 の `game_step` が試す。このゲームは同じ `Game.Step` を使うので、その試験を名指しして閉じる)、4、5 の x86-64 と Windows、6 |
| U5b | GUI のライブラリ `bullet-hell-gui` と画面なしの app `bullet-hell-headless` (15 のケース、画素の比較、参照の絵)、3 通りの試験、場面の単体の試験 9 つ。`GUI_SHARDS` に `("bullet-hell", 2)`、`REQUIRED_GUI` に `gui`・`gui/headless`。絵の集まりの位置・画素のハッシュ (`pixels.py`)・音のハッシュ (`Synth` のモデル) を Python のモデルで求める。音と絵が独自であることをレビューで確かめる | 2 の GUI のうち画面なし | 3、8、9 の画面なしの部分、10、12 |
| U5c | 窓の app `bullet-hell-sdl` (`REQUIRED_GUI` に `gui/sdl`)、Windows の GUI の一覧 (`build-win-tests.sh`・`GUI_GAMES`・`GUI_REQUIRED_DLLS`・`tests/cross_build.rs`)、`the_bullet_hell_replay_has_no_floating_point_on_aarch64`、`mac-gui-smoke.sh` の名前 (`bullet_hell_sdl`・`bullet_hell_reference`・`bullet_hell_replay`・`bullet_hell_bench`)、`bench/bullet-hell` (`expect` はコアのモデル)。ci-bench の値をここと 22 §13 に書き、Mac に届けば目標を決める (届かなければ CI で仮に決め、Mac の値は U8)。22 §12.2 と §11 の行の文書 | 2 の残り、4 | 5 の arm64、7、9、11、13 |

- 未決: Mac の `Gui.Headless` (`bench/bullet-hell` の GPU の部分) が動くかは確かめていない (動かなければ `cpu` で測り、バグを起票する)。画素のハッシュ・音のハッシュ・`end:` のハッシュと長いケースの行は、U5a・U5b の Python のモデルで求める。見積もりの時間は、U5a・U5b の最初の CI の実行で直す。
- 2026-12-29 U5-0 (`feat/p5-u50`): `Game.Test` の末尾に `Layered`・`layered` (と非公開の `layeredWith`・`layeredStep`・`layeredCount`・`rgbaDiff`・`depthAt`・`deeper`) と `tests { }` (3 つ: 深さ 0〜3 と帯・不透明で 0 に戻る/透明で変わらない/層の順・許しちょうどと超えた画素と大きさの違い) を足した。`blend`・`render`・`agreement` は変えていない。試験 `tests/cirkalang/run/v010/game_layers.cirka` (`requires: vulkan`、22 §12.2.2 の「試験」の場面) の期待は、22 §4.5・§8 の 4・§12.2.2 の文から書いた Python のモデル (git の外の `layers_model.py`) で求めた: `96 deep, deepest 2, 0 over`、参照のハッシュ 4110590533、深さ 0・1・2 の画素の参照の値 `0 255 0 255`・`0 155 100 255`・`64 0 128 255` (3 つとも手でも計算した)。開いた点: 4 つ目の数 (差の最大) は GPU で変わるので、出力には「一番深い `k` 以下か」だけを書く (`within: True`)。同じく手で選んだ画素の GPU の値は書かず、許しの中かだけを書く。CI と IR の門 (`game_layers` の 2 行だけ増える) はまだ。
- 2026-12-29 U5-0 の CI: a23 (実行 52425335620、01ec944b) で lint・unit・apps・apps-gui-1・apps-gui-2・cirkalang-run・cirkalang-rest がすべて成功した (cirkalang-run は 238 件で `game_layers` の 1 件が増えた。`Game.Test` の `tests { }` の 3 つは、取り込む 6 つの GUI のプロジェクトの `cirka test` で走る)。main 83a72c27 を合流した efc4e4e8 の IR の門 a26 (実行 52434139930) は、979 行の基準 (実行 52365189322) に対して、変わった行 0・消えた行 0・増えた行 2 (`game_layers` とその `#debug`) で、981 行になった。main efc4e4e8。
- 2026-12-29 U5a (`feat/p5-u5a`): 核のライブラリ `bullet-hell` (`BulletHell.Angle`・`Units`・`Patterns`・`Waves`・`World`・`Rules`・`Setup`・`Digest` と、単体の試験・データの正しさの `tests { }`)、再生の app `bullet-hell-cui` (`Main`・`Replay.Script`・`Replay.Report`) と表の 34 のケース、`tests/cross_build.rs` の `the_bullet_hell_replay_uses_integers_only` (整数だけの検査をゲームごとの表を受け取る形に広げた。射撃のものの振る舞いは同じ)、`CUI_GAMES` への `bullet-hell` を足した。ケースの期待はすべて、22 §12.2.2 の文から書いた Python のモデル (git の外の `u5a-model/`: `python3 -I core.py [--trace] < SCRIPT` で 1 本を再生し、`--trace` は各段の値とハッシュを出す。`python3 -I cases.py OUTDIR` でケースを書き、`python3 -I check.py` で設計が手で求めた値 140 個と照らす) で求め、設計が手で求めた行 (縁・弾の位置・双子の一致・誤りの行) とは一致を確かめた。二通りに読める所は、ループの速さの上げを撃つときに全部の弾 (強制の弾も) に掛ける、遊んでいないときの強制は捨てる、規則 7 は規則 6 の後の局面を見る、再開の自機は低速でなく timer 0、押した = 今持つ & 前に持たない、扇は規則 2 の後の自機を狙う、砲は規則 4 の後の敵の中心から撃つ、行・強制の順で足してから 32 で切る、と読んだ。開いた点 (設計の食い違い、設計は変えていない): `leave` の `volley 49152 ...` は volley の X の範囲 0〜49151 の外なので、ケースは `volley 49144 40960 0 line 0 257 1 0 big` にした (8 段目にちょうど 51200 で出る。行は同じ)。砲のハッシュの数は「7 つ」とあるが並べた値は 8 つで、8 つにした。表のケースは 34 で、本文とこの票の「38」と合わない。CI はまだ。
- 2026-12-29 U5a の設計の食い違い 3 つを、作った形に合わせて 22 §12.2.2 で直した: `leave` の右へ撃つ volley を `49144 … 257` に (volley の X の範囲 0〜49151 の中から始め、8 刻み目にちょうど 51200 で消える。消える刻みは同じ)、銃のハッシュの値は 8 つ (模様の番号・4 つの数・大きさ・`start`・`period`)、再生の app のケースは 34 (表の行の数。この票の単位の表も)。
- 2026-12-29 U5a のモデル (`u5a-model/`) を設計のモデル (`u5d-model/`) と刻みごとに突き合わせた (git の外の `u5a-compare/compare.py`。誤りのケース 8 つを除く 26 ケース・13579 刻み、段階・点数・残機・自機・無敵・敵と弾と自機の弾の数・捨てた数・幽霊の当たり・事象)。設計のモデルの波 2〜4 の表は省略していたので、22 の表で補うと全部一致した。違いは 1 つで、始め直しの `timer` (規則 8 に書いていなかった) は、U5a の読み (R9) のとおり `start` と同じ 0 と決め、規則 8 に書いた (低速の印も `start` と同じくなし)。
- 2026-12-29 U5b (`feat/p5-u5b`): GUI のライブラリ `bullet-hell-gui` (`BulletHellGui.Art`・`Look`・`Sound`・`Play`・`Args`。絵の集まりは 256 × 701 で 22 の表の位置と一致、場面の単体の試験 9 つ、音の 7 つのハッシュ、3 通りの試験、Z と Shift の事象の試験) と画面なしの app `bullet-hell-headless` (`Main`・`Headless.Script`・`Headless.Pixels`・`Headless.Reference`) と 15 のケース (`keys`・`pad`・`focus`・`cap`・`pixels`・`longrun-short`・`longrun`・`play`・`framelimit`・`badscript`・`badkey`・`badframes`・`reference`・`reference-steps`・`reference-usage`)、`BulletHell.Rules` の試験 1 つ (波 5 の強制の `line` は 1 刻み 288)、`tests/apps.rs` の `GUI_SHARDS` に `("bullet-hell", 2)` と `REQUIRED_GUI` に `gui`・`gui/headless` を足した。期待はすべて 22 §12.2.2 の文から書いた Python のモデル (git の外の `u5b-model/`。U5a の `core.py`・U3b の `gui_model.py`・U3-0b の `synth.py` を取り込む。`python3 -I -B cases.py REPO OUTDIR` で 15 のケースを書き、双子 3 つと `play` の `end:` が再生の app の `keys-twin`・`pad-twin`・`focus-twin`・`play-twin` と同じことを確かめる。二通りに読める所と限りは `gui.py` の先頭) で求めた。参照の絵のハッシュは波 1・刻み 0 が 2123440993、波 4・刻み 300 が 2340673569 (U5c の実機の確かめ用)。見積もり (測っていない) は設計のまま約 311 秒 (valgrind 約 732 秒 + debug 約 55 秒、÷ 2.8、+ 30 秒)。画素の場面 3 の欄は、(88, −10) では粒に重ならなかったので、(43, −10) に移して最後の列の粒の右の 2 列 (x = 43・44) を隠すようにした (22 も直した)。CI はまだ (最初の CI で名前・型・時間を直す)。
- 2026-12-29 U5a と U5b の CI: a29 (実行 52442747460、U5a) と a30 (52447179905、U5b) は、`BulletHell.Rules` の試験が束縛の名前に予約語 `many` を使った解析の誤り (E1002) で落ちた (3c533a3c で `grains` に)。直しを合わせた a31 (52449117851、f8701584) は、lint・unit と Windows の組み立て (`bullet-hell_cui` の 34 本 × ランタイム 2 つの 68 項目が一覧に入った) が緑。`apps` は 610 件すべて合格 (コアの試験 30、再生のケース 34 本の debug と valgrind)、`apps-gui-1` は 58 件 (580.91 秒)、`apps-gui-2` は 75 件のうち 1 件だけ失敗 (710.97 秒): 画面なしの `Headless.Script` の試験が `place small 0 0` に `unknown command place` を期待したが、`Game.Script` は設定・`repeat`・キーとパッドの命令でない語の引数が数かを語より先に確かめるので、`place: the arguments are numbers` が正しい (22 の `Game.Script` の誤りの文の規則。`every 5` は引数が数なので `unknown command`)。期待の文を直した (4b6c3ab5)。画面なしの 15 本の行は debug 15・valgrind 12 (`longrun`・`play`・`framelimit` は `memcheck: skip`)。`.opts` の見積もりは a31 の測った時間に直した (d84b637c。`long` は debug 0.2 秒・valgrind 9.1 秒、画面なしの窓のケースは valgrind で 75.0〜99.5 秒、`longrun` は debug 36.8 秒)。3 つ目の組は足さない (22 の「`apps` の組と時間」に測った時間)。残ること: main との合流 (BUG-0336 と U4c) と、合流後の `misc` を含む実行。Windows の実機での再生のケースの実行。
- 2026-12-29 U5c (`feat/p5-u5c`): 窓の app `bullet-hell-sdl` (`gui/sdl`、`tests/build.opts` は `link: no`、`REQUIRED_GUI` は 15 個)、Windows の一覧 (`build-win-tests.sh` の対・`GUI_GAMES`・`GUI_REQUIRED_DLLS`・`tests/cross_build.rs` の一覧の試験と §9.3 の 3 つの静的な試験に `bullet-hell`)、`tests/targets.rs` の `the_bullet_hell_replay_has_no_floating_point_on_aarch64` (シューティングの検査と共有)、`mac-gui-smoke.sh` の名前 `bullet_hell_sdl`・`bullet_hell_reference`・`bullet_hell_replay` (`run_replay` を名前とディレクトリを取る形に)・`bullet_hell_bench` (`-O2`・`600`・失敗なら `600 cpu`・`results/bullet_hell_bench.txt`) と `tests/cross_build.rs` の試験 3 つ、`bench/bullet-hell` (`expect` は U5a のモデルの `start(wave=0, ghost=True)` を 200 刻み進めた `heaviest: wave 0, step 200, bullets 981, draws 1034, dropped 4798, ghost hits 18, hash 2463502453`)、22 §10・§11・§12.2・§12.2.2 と 10-testing.md の文書。どれもビルドせずに書いた (最初の CI が初めて通す)。要る CI: `ci-shards: lint,unit,misc,apps,apps-gui-1,apps-gui-2` に `ci-cross: windows-tests,macos-runtime`、続けて `ci-bench` (部分ごとの中央値・p99・最大と、`ir/` の IR で測る計算が時計の読みの間にあること)、最後に全体の実行。開いた点: ci-bench の値 (ここと 22 §13)・Mac の目標 (`bullet_hell_bench`、届かなければ CI の `total` の p99 で仮に決める)・Mac の `bullet_hell_sdl`・`bullet_hell_reference`・`bullet_hell_replay` の結果は、親が書く。
- 2026-12-29 U5-s (`feat/p5-u5s`): 全体の実行 52456662609 で `apps-gui-2` が 930.93 秒 (約 900 秒の線の上。その実行機は 52449117851 の 1.35〜1.43 倍遅い) になったので、GUI の組を 3 つにした: `tests/apps.rs` の `GUI_SHARDS` は `chess` 1・`dungeon` 1・`shooter` 2・`solitaire` 2・`bullet-hell` **3**、`GUI_SHARD_COUNT` 3、関数 `apps_gui_3` (テストの関数は 8)。`scripts/ci-plan.py` にシャード `apps-gui-3` (`apps` は `--skip apps_gui_3` も付ける、`NO_VALGRIND` にも入れる。テストのジョブは 11 から 12)、`.github/workflows/ci.yml` の注釈と、`tests/cross_build.rs` の計画の試験 (ジョブの数 12、`apps_gui_3`)、10-testing.md §6 の表・18-apps.md §1.2・22 §12.2.2 の「`apps` の組と時間」・ADR-413 を直した。実行 52449117851 の速さで、3 つの組のケースの行の時間の和は約 1605 秒・1057 秒・596 秒で、3 つ目には横スクロールのアクション (U6) を入れる予定 (麻雀の GUI (U7) は最初の CI の実行で組を決める)。同時に動くジョブの枠は変えていない。ビルドせずに書いたので、U5c の全体の実行が両方を確かめる。
- 2026-12-29 U5a と U5b の main 入りと Windows の実機: main の e554b284 (BUG-0336 と U4c) を合流した fdf621da (衝突は tests/apps.rs の `REQUIRED_GUI` を 14 個に、10-testing.md §6、tasks.md) の実行 a33 (52456662609) が緑。`apps` は 610 件 (`apps` の関数は 570.08 秒)、`apps-gui-1` は 62 件 (857.29 秒)、`apps-gui-2` は 75 件 (930.93 秒。画面なしの試験 65 件が合格)、絞りなしの misc (`the_bullet_hell_replay_uses_integers_only`・`doc_table_rows_fit_their_headers` が ok)、Windows の組み立て (`bullet-hell_cui` の 34 本 × ランタイム 2 つの 68 項目)。この実行の機械は a31 より約 1.35〜1.43 倍遅かった (両方にあるケースの行の時間の和の比が `apps-gui-2` で 1.35、`apps-gui-1` で 1.43)。main は fdf621da (U5a と U5b が入った)。`apps-gui-2` が約 900 秒の線を超えたので、レビューで 3 つ目の組を足すと決めた (U5-s、上の行)。Windows の実機 (a31 = 実行 52449117851 の成果物 `cross-windows-tests`、`scripts/remote.sh` で、記録は git の外の `docs/artifacts/remote/win/u5abw2/`): 303 件すべて合格。弾幕は再生の app の 34 本 × リリースとデバッグのランタイムの 68 件 (終了コード 0 が 52、2 が 16) で、標準出力と終了コードが Linux の期待と同じ。弾幕に標準エラーの期待を持つケースはない (ほかのゲームの 12 本 × 2 は同じだった)。確かめたのは再生の app だけで、窓・入力と GUI の実行ファイルの取り込みの表 (U5c が CI で確かめる) は確かめていない。
