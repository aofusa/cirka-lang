# FEAT-0341: ローグライクの GUI (Phase 5A U4)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0338, FEAT-0340, FEAT-0325
- 設計: [22-games-2d.md](../../design/22-games-2d.md) (ADR-390〜395)

## 概要

ローグライクのコア (`apps/games-core/dungeon`) を変えずに、GUI 版 (`dungeon/gui/`) を作る。タイルの地図、視界、ログの文字、キーの割り当て (FEAT-0340 の割り当てを使う)。

## 作業内容

- [x] **最初の単位**: `apps-gui` の組を分ける (下のメモ。U4 の GUI の前に行う)
- [x] `apps/games-core/dungeon/gui/` (タイルの絵、視界、ログの文字 = 自作の ASCII のフォント)
- [x] キーの割り当て
- [x] 画面なしの試験と画素の比較
- [x] U4 の後の Mac の確認 (22 §11)

## 受け入れ条件

- [x] キーの台本で、移動・戦い・階段が規則どおりに動く
- [x] 場面の単体の試験: 代表の場面で、`view` が作る描くものの列 (位置・絵の番号・描く順) を、ゲームの規則から手で書いた期待と比べる (画素の比較は同じ場面を使うので、場面の誤りを見つけられない。22 §8)
- [x] リーク 0 (すべてのケース。長い回しのケースを含む)
- [x] 名前・登場するもの・絵・曲・面・見た目が独自で、既存の作品の名前をどこにも書いていない。外の素材を使わない (使う場合は CC0・OFL・MIT、ライセンスの文と出どころを記録してレビューで決める)
- [x] Windows (22 §10 の 1〜3): コアと再生の app の出力が Linux と同じ (該当するもの)、GUI の実行ファイルが Windows 向けに作れて PE の取り込みの表が想定どおり、同じ GUI のコードが Linux の画面なしで動く。窓は未確認と報告する
- [x] スプライトや描くもの 1 個ごとに呼ぶ関数の引数が 8 個以下 (22 §9.1)
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

- 2026-12-28 `apps-gui` の組を分ける (レビューの決定、FEAT-0340 の U3b の後): シューティングの GUI を足した `apps-gui` は、普通の速さの実行機で 1108.24 秒 (実行 52372117204。上限 1300 秒、前からある 31 件の valgrind の時間は a06 = 実行 52328220121 の 0.998 倍)。次の GUI のゲームを足すと超えるので、U4 の最初の単位で分ける。新しいチケットは作らない。
  - 分け方: ゲームの名前から組を決める表を 1 つだけ `tests/apps.rs` に置き、組は 2 つから始める。
  - 漏れを防ぐ: 表にないゲームの GUI のプロジェクト (`apps/games-core/<ゲーム>/gui` とその下) が見つかったら、試験を失敗にする (黙ってどちらかの組に入れると、時間の偏りに気づけない)。
  - 確かめ: 分ける前と後で、件の名前の集合が同じで、重なりが 0 (FEAT-0339 の U2-s と同じ)。組の名前と数を書いているところを `git grep -n -E 'apps-gui|apps_gui'` で探して全部直す (U2-s では 1 か所残った)。2026-12-28 の時点では、`scripts/ci-plan.py` の表・`NO_VALGRIND`・説明、`tests/cross_build.rs` の計画の試験 (memcheck の計画、`apps_gui_is_a_shard_of_its_own_and_apps_skips_only_it`、組の一覧)、`tests/apps.rs`、`.github/workflows/ci.yml` の注記、10-testing.md §6 の表、18-apps.md、22 の「`apps` の時間と分割」。
  - 目安: 普通の速さの実行機で、1 つの組は 1000 秒以下。超えそうになったら 3 つに増やす。
- 2026-12-28 ゲームごとの時間 (レビューの決定。設計の単位 U4-d で決める): 画面なしの 1 ケースは valgrind の起動だけで約 100 秒かかる。U4 から、valgrind で動かす Vulkan のケースは 1 つのゲームで 6 つまでを目安にする。残りのケースは debug のリーク検査だけにし、`memcheck: skip` の理由を `.opts` に書く。まとめられる確かめは 1 つのケースにまとめる。シューティングの今のケースは変えない。

### 単位の分け方 (2026-12-28、設計の単位 U4-d)

設計は 22 §12.1.3 (ADR-412)。U4 は 4 つの単位に分け、この順に 1 つずつ行う (どれも約 100 ターン。ビルドの道は 1 本)。どの単位も `lib/cirkalang` の `.cirka` を変えないので、`cirkalang-rest` と IR の門の比べは要らない (レビューで `Game.Script` にキーの名前を足すと決めたら、その単位が `cirkalang-rest` と IR の門を通す)。

| 単位 | 中身 | 閉じる作業内容 | 閉じる受け入れ条件 | CI |
|---|---|---|---|---|
| U4-s | `apps-gui` の組を 2 つに分ける (上の 2026-12-28 のメモ、レビューの決定のとおり): `tests/apps.rs` の `GUI_SHARDS`、`apps_gui_1`・`apps_gui_2`、`scripts/ci-plan.py` の `apps-gui-1`・`apps-gui-2`、組の名前を書いているところすべて | 1 | なし | `ci-shards: lint,unit,misc,apps,apps-gui-1,apps-gui-2` |
| U4a | ライブラリ `dungeon-gui`: `DungeonGui.Art` (20 の絵の文字の行と帯、480 × 58 の絵の集まり)・`Look` (地図・視界・欄・ログの折り返し・持ち物・帯と、場面の単体の試験 7 つ)・`Controls` (割り当て・命令・斜めの切り替え・繰り返し・枠と、その試験)・`Play` (状態・記録・`Game.Def`・新しいゲームと、その試験)・`Args`。`dungeon/gui` は `tests/apps.rs` の GUI のプロジェクトなので、それを作るコミットで `GUI_SHARDS` に `("dungeon", 2)` と `REQUIRED_GUI` に `gui` を足す (表にないゲームの GUI は試験を失敗にする。U4-s)。レビュー用に、20 の絵を拡大した PNG 1 枚 (タイルは見えている色と覚えているタイルの色 `(160, 160, 176)` を並べる) を、文字の行から小さな Python のスクリプトで scratchpad の `p5/` に作る。絵が既存の作品に似ていないことのレビュー | 2 (ライブラリの部分)、3 | 2、4 (絵)、6 | `ci-shards: lint,unit,apps,apps-gui-1,apps-gui-2` |
| U4b | 画面なしの app `dungeon-headless` (`Headless.Script`・`Report`・`Pixels`・`Reference`・`Main`)、ケース 15 本と `.opts` (valgrind の窓のケースは 6 つ)、`REQUIRED_GUI` に `gui/headless`。scratchpad のコアと GUI の Python のモデル (CUI の 20 のケースの出力を 1 バイトも違わずに再現することを先に確かめる) と `pixels.py` で期待を求める。ローグライクを組 1 に移す (`GUI_SHARDS` に `("dungeon", 1)`、レビューの決定 2026-12-29)。組の時間を測る (3 つ目の組は U5 の実測の後に決める) | 2 (残り)、4 | 1、3 | `ci-shards: lint,unit,misc,apps,apps-gui-1,apps-gui-2` (`misc` は §9.3 の静的な試験が新しい画面なしの app を見るため) |
| U4c | 窓の app `dungeon-sdl`、`REQUIRED_GUI` に `gui/sdl`、Windows の一覧 (`build-win-tests.sh` の対 `dungeon_sdl:apps/games-core/dungeon/gui/sdl`、`GUI_GAMES`・`GUI_REQUIRED_DLLS`)、`tests/cross_build.rs` がローグライクの app を見つけること、`mac-gui-smoke.sh` の `dungeon_sdl`・`dungeon_reference` (名指ししたときだけ)、22 §12.1.3 を作ったとおりに直し、チケットを閉じる。最後に全体の実行を 1 回 | なし (5 は U4c の後) | 5、7 | `ci-shards: lint,unit,misc,apps,apps-gui-1,apps-gui-2` と `ci-cross: windows-tests,macos-runtime`、最後に全体の実行 |

- 作業内容と受け入れ条件の番号は、上の一覧の順 (受け入れ条件の 1 がキーの台本、7 が `scripts/ci.sh`)。7 (CI が通る) は各単位で満たし、U4c で閉じる。4 (独自の名前と絵) は U4a で絵を、U4c で名前と全体を確かめる。
- 作業内容の 5 (U4 の後の Mac の確認、22 §11) は、U4c が main に入った後に `dungeon_sdl`・`dungeon_reference` で行い (任意、AGENTS.md §4)、結論をこのメモに書く。窓の絵と参照の比較は Mac の外で行う。
- 設計で決めきれなかったこと: なし。レビュー (2026-12-28) で、22 §12.1.3 の 13 点を決めた (「レビューの決定」): 画面・斜めの切り替え・音なし・新しいゲームのシード `+ 1`・ログ・1 タイルに 1 つ・窓の題名・Python のモデルは書いたとおり。`Game.Script` にキーの名前を足さない (単体の試験で足りる。`cirkalang-rest` と IR の門は要らないまま)。キーの繰り返しは `PerFrame` のまま 30 フレームの後 6 フレームごと (240 Hz で最初が 125 ミリ秒の限り)。`View` から写す空腹の語は境の値 101・100・31・30・1・0 で試し、試験の注釈に元の関数の名前を書く。valgrind の 6 つは窓を開く Vulkan のケースだけを数える。`view` はまず毎フレーム描き、測ってから決める。覚えているタイルの色は `(160, 160, 176)`。`controls` はパッドの `east` も押す。組は `apps-gui-2` で約 925 秒の見積もりを受け入れ (直した見積もりは約 932 秒)、3 つ目の組は U4b の測った時間の後、U5 か U6 の前に決める。コアに足りない関数はなく、コアは変えない。
- 2026-12-28 U4-s (`feat/p5-u4s`、docs/p5-u4d の 8637b72b から。U4-d のレビューの直し 985903d0 を合流): `tests/apps.rs` に表 `GUI_SHARDS` (`chess` が 1、`shooter` と `solitaire` が 2) と関数 `apps_gui_1`・`apps_gui_2` (組 `apps-gui-1`・`apps-gui-2`)。表にないゲームの GUI のプロジェクトは、どちらの関数も、プロジェクトと表の名前を出して失敗にする (自己テストで確かめる)。`REQUIRED_GUI` は 1 つのままで、各関数はそのゲームの分を要求する。`scripts/ci-plan.py` の組 (試験のジョブは 10 から 11)。古い名前 `apps-gui` は知らない組として計画が失敗する (`tests/cross_build.rs` で確かめる)。`.github/workflows/ci.yml` の注記、10-testing.md §6 (組の表と、小さな CI の `ci-shards: lint,unit,apps,apps-gui-1,apps-gui-2`)、18-apps.md、22 の「`apps` の時間と分割」も直した。CI は U3 が main に入った後に `ci-shards: lint,unit,misc,apps,apps-gui-1,apps-gui-2` で流す。分ける前 (U3 の全体の実行の `apps-gui`) と後で、件の名前の集合が同じで重なりが 0 であることと、`apps` が変わらないことを親が確かめる。
- 2026-12-28 U4a (`feat/p5-u4a`、`feat/p5-u4s` の 0725e15e から): ライブラリ `dungeon-gui` (`apps/games-core/dungeon/gui`)。`DungeonGui.Art` (20 枚の絵を文字の行で、480 × 58 のアトラス)、`DungeonGui.Look` (場面。22 §12.1.3 の 7 つの場面の試験と、飢えの言葉の境目 101・100・31・30・1・0 の試験。言葉は `Dungeon.View.hungerWord` から写した)、`DungeonGui.Controls` (割り当て・斜めの切り替え・押下の読み取り・キーの繰り返し。40 フレーム押し続けて 30 と 36 で繰り返す試験)、`DungeonGui.Play` (状態・`Game.Def`・終わった後の Return で種 + 1 の新しいゲーム。フレームの台本で試す)、`DungeonGui.Args`。`tests/apps.rs` の `GUI_SHARDS` に `("dungeon", 2)`、`REQUIRED_GUI` に `apps/games-core/dungeon/gui` (10 個)、10-testing.md §6 と 22 の文も直した。絵の確認用の PNG はセッションの作業場所 (`p5/u4a-art/art.png`、git 管理外) に作った。手元ではコンパイルしていないので、最初のコンパイルは CI (`ci-shards: lint,unit,apps,apps-gui-1,apps-gui-2`)。読み方を選んだ点: 「押下のないフレーム」は切り替え以外の割り当てられた押下がないフレーム (切り替えや割り当てのない押下は繰り返しを止めない)、59 文字を超える単語は切る。
- 2026-12-28 U4a のレビュー: 絵 2 つの文字の行を直した (パレットと色の値は同じ)。亡霊 (105) は、よく知られた幽霊の絵の輪郭に近く見えたので、尾が細く流れる形に。槌 (109) は、きのこか木に見えたので、両端が広がった頭と 2 画素の柄に。22 には形の文がないので直していない。U4b の `pixels` の手で選ぶ画素は、新しい行から選ぶ。art.png も作り直した。ほかの絵とコードは、そのまま合格。
- 2026-12-29 U4b (`feat/p5-u4b`、main の 7abf3083 から): 画面なしの app `dungeon-headless` (`apps/games-core/dungeon/gui/headless`。`Headless.Script`・`Report`・`Pixels`・`Reference`・`Main`) と、ケース 15 本 (valgrind の窓のケースは `arena`・`seed3`・`controls`・`heart`・`ambush`・`pixels` の 6 つ、`starve`・`longrun`・`framelimit` は `memcheck: skip` と理由、窓を開かない 6 つ)。`REQUIRED_GUI` に `gui/headless` (11 個)、10-testing.md §6 の文も直した。期待の出力は、セッションの作業場所 (`p5/u4b-model/`、git 管理外) の Python のモデルから: コアは `dungeon_model.py` (CUI の 20 のケースを 1 バイトも違わずに再現)、GUI の規則 (割り当て・斜めの切り替え・30 と 6 の繰り返し・枠・記録・新しいゲーム・台本・`end:` の行とハッシュ) は 22 §12.1.3 の文から書いた `gui_cases.py` (U4a のコードは写していない)、画素は `pixels.py` (絵の行は `DungeonGui/Art.cirka` から、色は 22 から。手で選んだ画素はどれも手の計算と一致)、ケースのファイルは `make_cases.py` が書く。双子 (`arena`・`seed3`・`ambush`・`starve`) の `end:` の数は CUI の最後の状態の行と同じ。§12.1.3 の手の数 (勝ちのフレーム 7 と手番 3、倒れる手番 5、待ち 1218・438・198、`longrun` の 10002 フレーム、絵の集まりの位置) とモデルは一致した。フレームの数は台本から数えて `arena` 72・`seed3` 91・`controls` 151・`heart` 22・`ambush` 14・`starve` 1902 (22 の見積もりは約 72・92・125・22・14・1900)。手元ではコンパイルしていないので、最初のコンパイルは CI。`.opts` の時間は、最初の CI (実行 52416313500) の測った値に直した (窓のケースの valgrind は 97.9〜128.6 秒、debug は `longrun` 38.8 秒・`starve` 5.5 秒)。その実行は全部の組が緑で、`apps-gui-2` (ローグライクが組 2 のとき、75 件) は 871.48 秒、`apps-gui-1` (チェスだけ、34 件) は 519.08 秒 (同じ 34 件が実行 52403248391 では 302.22 秒で、実行機の速さで大きく揺れる)。
- 2026-12-29 U4b のレビュー (合格、直し 2 点): (1) `arena` の最初の東を、最初の版の 4 回から 22 のとおり 3 回に直した。CUI の台本 `l`・`l`・`l,l,…,l` は `l` が 16 個・`,` が 13 個で、3 + 13 回。4 回だと最後に壁の文が 1 つ多く (6 回。CUI は 5 回)、最後の状態とハッシュ 2263013314 は同じなので、双子の比べでは見つからなかった。なめくじはフレーム 9 (最初の「拾う」の次の東) で倒れ、72 フレーム。(2) ローグライクを組 1 に移した (`GUI_SHARDS` に `("dungeon", 1)`): 組 2 は U4a の後の実行 52409208248 で 648.52 秒で、このケースの見積もり約 330 秒を足すと 1000 秒に近く、組 1 (チェス、302〜423 秒) なら約 750 秒と約 640 秒。3 つ目の組は U5 の実測の後に決める。`controls` の 151 フレーム (22 の見積もりは約 125) はそのまま。
- 2026-12-29 U4c (`feat/p5-u4c`、main の b6bd7dd3 から): 窓の app `dungeon-sdl` (`apps/games-core/dungeon/gui/sdl`。依存は `dungeon-gui` だけ、`tests/build.opts` は `link: no`。画面なしの app と同じ `dungeon` の `Def` と `dungeonAtlas` を `Game.Run.run` で回す)、`REQUIRED_GUI` に `gui/sdl` (12 個) と 10-testing.md §6 の文。Windows の一覧 (`build-win-tests.sh` の対 `dungeon_sdl:apps/games-core/dungeon/gui/sdl`、`check-cross-artifacts.py` の `GUI_GAMES`・`GUI_REQUIRED_DLLS` と自己テスト) と `tests/cross_build.rs` の試験 (足りない exe と `vulkan-1.dll` のない exe の失敗、§9.3 の 3 つの静的な試験がローグライクの `gui/sdl`・`gui/headless` を見つけること)。`mac-gui-smoke.sh` に `dungeon_sdl`・`dungeon_reference` (名指ししたときだけ。`dungeon_sdl` を名指しすると参照も後に動く) とその試験。22 §10 の Mac の段落と §12.1.3 を作ったとおりに直した。手元ではコンパイルしていないので、最初のコンパイルは CI: `ci-shards: lint,unit,misc,apps,apps-gui-1,apps-gui-2` と `ci-cross: windows-tests,macos-runtime`、その後に全体の実行。試験のジョブの数 (11) は変わらない。残ること: CI の結果、Mac での `dungeon_sdl`・`dungeon_reference` の確認 (任意、main に入った後) と、窓の絵と参照の比較 (Mac の外)。Windows の窓・入力は未確認。
- 2026-12-29 U4c の CI と Mac: a24 (実行 52428213258) は Windows のイメージ作りが apt.llvm.org に届かなかった網の失敗だけで、a27 (52435169696) で Windows を流し直して緑 (`dungeon_sdl.exe` は DLL 3 つ・C ランタイムなし・`vulkan-1.dll` の関数 91)。main の 83a72c27 と efc4e4e8 (U5-0) を合流した 67edcf2d の全体の実行 a28 (52438529372) が緑 (apps 568、apps-gui-1 62 件で 603.49 秒、apps-gui-2 51 件で 440.30 秒)、main 67edcf2d。Mac: a28 の成果物で `dungeon_sdl`・`dungeon_reference` が通り、窓の絵 (1920 × 1080) と参照 (480 × 270) は倍率 4 で画素まで同じ (余白 0)。PNG は git の外の `docs/artifacts/remote/mac/u4c-png/`。未確認のまま閉じるもの: Mac の窓の見た目、キーとパッドの手での操作、Windows の窓と入力。
