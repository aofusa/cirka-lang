# FEAT-0340: 固定画面のシューティング (新しいコア・再生の app・GUI) (Phase 5A U3)

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0338
- 設計: [22-games-2d.md](../../design/22-games-2d.md) §12.2.1 (ADR-390〜395、ADR-411)

## 概要

新しいコア `apps/games-core/shooter/` (状態・1 刻みの更新・当たりの判定・敵と弾の動き・面のデータ)、再生の app `shooter/cui/`、GUI `shooter/gui/` を作る。共通の層に `Game.Step`・`Game.Synth`・`Game.Random`・キーとパッドの割り当てを足す。

## 作業内容

- [ ] `Game.Step` (22 §5)・`Game.Synth`・`Game.Random`・キーとパッドの割り当てを共通の層に足す
- [ ] コア (整数の副画素) と `test` のブロック (台本の入力からの状態の列、当たりの境目、面の端)
- [ ] 再生の app と GUI (画面なしと SDL の `main`)
- [ ] 音の合成 (効果音と短い曲。聞き覚えのある旋律でないことをレビューで確かめる)

## 受け入れ条件

- [ ] `Game.Step` の性質 1 (どの経過も `maxElapsedUs` 以下、刻みも `maxSteps` 以下なら、経過の分け方によらず、刻みの数・持ち越し・状態が同じ) を試す単体の試験 (多数の分割・決まったシード)
- [ ] `Game.Step` の性質 2 (`maxSteps` を超えた刻みは捨て、持ち越さない。捨てた刻みを `Game.Stats` に数える) と性質 3 (`maxElapsedUs` を超えた経過は切り、刻みにしない。切った時間を `Game.Stats` に別に数える) を試す単体の試験。経過が 0 以下の場合と、巨大な経過 (最小化の後) の場合を含む
- [ ] 同じ刻みごとの入力の台本を、1 フレーム 1 刻み・ランダムな分割・両方の上限を試験の設定で外したまとめて、の 3 通りで動かし、最後の状態のハッシュが同じになる試験
- [ ] 音の合図の決まり (22 §4.3) の試験: 1 フレームに複数の刻みが進むと、各刻みの合図が順に 1 回ずつ渡る。刻みのないフレームでは何も渡らない。3 通りの動かし方で、合図の列が同じ
- [ ] `Fixed` を足しても `PerFrame` の経路は変わらない: ソリティアの画面なしのケースの期待の出力が、この単位の前後で同じ (22 §4.4)
- [ ] 再生の app (`shooter/cui/`) が、台本の入力から状態の要約とハッシュを出す (Vulkan なし。memcheck と Windows で動く)
- [ ] 位置と速さが整数の副画素で、再生のハッシュが x86-64 と arm64 (と Windows) で同じ (22 §9.2)
- [ ] 当たりの判定の境目 (触れる・触れない・すり抜けない) の単体の試験
- [ ] 場面の単体の試験: 代表の場面で、`view` が作る描くものの列 (位置・絵の番号・描く順) を、ゲームの規則から手で書いた期待と比べる (画素の比較は同じ場面を使うので、場面の誤りを見つけられない。22 §8)
- [ ] リーク 0 (すべてのケース。長い回しのケースを含む)
- [ ] 名前・登場するもの・絵・曲・面・見た目が独自で、既存の作品の名前をどこにも書いていない。外の素材を使わない (使う場合は CC0・OFL・MIT、ライセンスの文と出どころを記録してレビューで決める)
- [ ] Windows (22 §10 の 1〜3): コアと再生の app の出力が Linux と同じ (該当するもの)、GUI の実行ファイルが Windows 向けに作れて PE の取り込みの表が想定どおり、同じ GUI のコードが Linux の画面なしで動く。窓は未確認と報告する
- [ ] スプライトや描くもの 1 個ごとに呼ぶ関数の引数が 8 個以下 (22 §9.1)
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ

### 単位の分け方 (2026-12-28、設計の単位 U3-d)

設計は 22 §12.2.1 (ADR-411)。U3 は 5 つの単位に分け、この順に 1 つずつ行う (どれも約 100 ターン。ビルドの道は 1 本)。U3-0a は U2 (チェスの GUI と `Game.Script`) が main に入った後に始める。

| 単位 | 中身 | 閉じる作業内容 | 閉じる受け入れ条件 |
|---|---|---|---|
| U3-0a | 共通の層の 1: `Game.Hash`・`Game.Random`・`Game.Step` (試験 `game_step`)、`Game.Input` のキーとパッド (試験 `game_keys`)、`Game.Script` のキーとパッドの命令、`Game.Stats.withTally`、`Game.Test` の `runPaced`・`oneByOne`・`randomSplit`・`allAtOnce`、`Game.Input.holding`。IR の門 (`Input` の変更を 1 コミットにし、変わったプログラムをこのメモに書く)。実装は U2 の CI を待つ間に始めた。main に入れるのは U2 の後 | 1 の一部 (`Game.Step`・`Game.Random`・割り当て) | 1、2 |
| U3-0b | 共通の層の 2: `Game.Synth` (試験 `game_synth`、Python のモデル)、`Game.Run` の `Fixed` (`fixedFrame`・`fixedSteps`・`runFixed`・`runFixedWith`・音の押し込み。試験 `game_fixed`・`game_fixed_run`)。22 §4.2・§4.5 の `Pacing` の記述を入口の関数の形に書き直す (`runFixed` は `defPacing` を見ない)。IR の門の 3 つの条件 (22 §12.2.1: ソリティアとチェスの期待の出力が 1 バイトも変わらない、変わるのは `Game.Input` を取り込むものだけ、`bench/sprites` に遅れがない) は U3-0a と U3-0b の両方で確かめる | 1 (残り: `Game.Synth`) | 4 の §4.3 の部分、5 |
| U3a | コア `shooter` (`Shooter.*` と `test`、当たりの境目、面のデータの不等式の試験)、再生の app `shooter/cui` とそのケース (22 §12.2.1 の表)、scratchpad の Python のモデル (ハッシュと乱数を引くケースの期待)、`the_shooter_replay_uses_integers_only` (`tests/cross_build.rs`)、`check-cross-artifacts.py` の `CUI_GAMES` に `shooter` | 2、3 の再生の app | 6、8、10 の CUI の部分、12 の 1 |
| U3b | GUI `shooter-gui` (`ShooterGui.*`、絵・場面・音の表と曲・割り当て)、画面なしの app とそのケース、画素の比較 (Python のモデルのハッシュ)、参照の絵、3 通りの試験、場面の単体の試験。曲と絵が既存の作品に似ていないことのレビュー | 3 の画面なしの app、4 | 3、4 の 3 通りの部分、9、10、13 |
| U3c | 窓の app `shooter/gui/sdl`、`build-win-tests.sh` の GUI のブロックと `check-cross-artifacts.py` の `GUI_GAMES`、`tests/targets.rs` の aarch64 の IR の浮動小数点の試験、`mac-gui-smoke.sh` の `shooter_sdl`・`shooter_reference`・`shooter_replay` (名指ししたときだけ)、Mac の任意の確認 (できれば)、文書とチケットを閉じる | 3 (残り: SDL) | 7、11、12 の 2・3、14 |

- 受け入れ条件の番号は、上の一覧の順 (1 が `Game.Step` の性質 1、14 が `scripts/ci.sh`)。14 (CI が通る) は各単位で満たし、U3c で閉じる。
- 7 (x86-64 と arm64 と Windows で同じハッシュ) は、Linux と Windows の一致 (U3a の CI の実行) と、静的な確かめ 2 つ (U3a・U3c) で閉じる。arm64 で動かした一致は Mac の任意の確認 (`shooter_replay`) だけが示し、行えなかったときは「arm64 の実行は未確認」と書く。
- 2026-12-28 U3-0a (`feat/p5-u30a`、U2 の b1651ab6 から): `Game.Hash`・`Game.Random`・`Game.Step` (試験 `game_step`。`Game.Stats.withTally` の試験も、`game_stats` の IR を変えないようここに置いた)、`Game.Input` のキーとパッド・割り当て・`axisLevel`・`settled`・`joined`・`holding` (試験 `game_keys`。`Input`・`Devices` の変更はコミット eeb0ddfa だけ)、`Game.Script` のキーとパッドの命令 (`game_script` に足した)、`Game.Stats.withTally`、`Game.Run.fixedSteps` (`Fixed` のうちこの純粋な関数だけ)、`Game.Test` の `PacedRun`・`runPaced`・`oneByOne`・`randomSplit`・`allAtOnce` (新しい試験 `game_paced`) を足した。期待は規則から手で書き、長い計算 (乱数の最初の値・3 万回の数・性質 1 の 300 回・3 通りの状態と合図) は scratchpad の Python のモデルで求めた (実行から写していない)。未決: どれも CI で初めてコンパイルする。IR の門の結果 (変わったプログラムと関数) と `bench/sprites` の比較は CI の後にここに書く。`pad`・`padup` の語の数の誤りは `usage: pad BUTTON`・`usage: padup BUTTON` とした (§12.2.1 は「`usage: key NAME` と同じ形で自分の名前」)。
- 2026-12-28 U3-0b (`feat/p5-u30b`、U3-0a の c8c7d097 から): `Game.Synth` (試験 `game_synth`。§12.2.1 の例 0・159・319・…・ハッシュ 1254731641 は scratchpad の Python のモデルと一致し、最初の値は手でも確かめた。1 フレーム 2 刻みで 2 番目の合図が 800 標本後に始まる試験も入れた)、`Game.Run` の末尾に `Pace`・`pace`・`Fixed` とその欄・`fixedFrame`・`Paced`・`runFixed`・`runFixedWith`・音の押し込み (試験 `game_fixed` は規則から手で、`game_fixed_run` は 7 フレームで刻み 0 と 2 が合図を出し、始まりは標本 2400 と 4000、`Sink` の 4800 標本のハッシュ 1349827182 は Python のモデルで求め、レビューのモデルとも一致した。音の装置のない後端でも同じ回と状態になることも確かめる (音なしの道)。`g` 番目の刻みの合図が標本 `2400 + 800 g` から始まることは、モデルで `g` = 0〜3 も確かめた)、22 §4.2・§4.5 の `Pacing` の記述を入口の関数の形に書き直した。`run`・`runWith`・`frame` と既存の関数は変えていない (`Game.Run` は `Game.Step`・`Game.Synth` を取り込むようになった)。未決: どれも CI で初めてコンパイルする。レビューで決めた: 別名 `Sp`・`Sy`、待ち行列の目標は `rate` によらず 2400、範囲の切り方 (22 §12.2.1 に書いた)。§12.2.1 の「`F` フレームで `800 F` 標本」は `800 (F − 1)` に直した。音の流れを開けなかった後端では `Synth` を進めない。IR の門 (`Game.Run` を取り込み `Fixed` を使わないプログラムが変わらないこと) と `bench/sprites` の比較は CI の後にここに書く。
- 2026-12-28 U3a (`feat/p5-u3a`、U3-0b の fb28b5b1 から): コア `apps/games-core/shooter` (`Shooter.Units`・`Stages`・`World`・`Rules`・`Setup`・`Digest` と `test`: 当たりの 4 辺の接する・1 副画素重なる、1 副画素離す、速い弾のすり抜け、面 1〜999 の不等式、1 発の当たりの刻み 18、倒れたときの急降下の敵)、再生の app `shooter/cui` とケース 26 本 (§12.2.1 の表の全行)、`the_shooter_replay_uses_integers_only`、`CUI_GAMES` に `shooter`。期待は規則から手で導き、同じ規則を設計の文から写した Python のモデル (scratchpad の `p5/u3a-model/shooter_model.py`、`--trace` で刻みごとのハッシュの値) で確かめた (ハッシュと `seeded`・`long` はモデルから)。`build-win-tests.sh` は新しいコードなしで `shooter_cui` を作る。読みを選んだ所 (モデルの先頭の `READINGS`): `keep` の重なりは 1 つに、規則 4 の「倒れていない」は規則 2 の後の値、強いる動きは `Playing` で倒れていないときだけ (ほかは黙って消す)、急降下の後に発射の条件を見る、`ExtraShip` は 9 でも出す、敵の弾が当たれば急降下の敵は見ない、`Over` からの始め直しの自機は x = 120 × 256、`every` は刻みの数が N の倍数になった刻みの後、`repeat` の中の空の命令と設定の語は `usage: repeat …`、数は 18 字まで。開いた点: `Data.List` は存在しない (取り込みの表には残した)。引数は `Std.Env` を使わず Prelude の `argCount` で数える。最初の CI の実行がまだ (`cirka fmt`・`lint`・`test` と各ケース)。
- 2026-12-28 U3b (`feat/p5-u3b`、57278a69 から): 画面の library `shooter-gui` (`ShooterGui.Art`・`Look`・`Sound`・`Play`・`Args`。試験: Look の場面 7 本 (受け入れ 9)、Play の 3 通りの走らせ方 (1 フレーム 1 刻み・乱数の分割・全部を 1 フレームで制限なし) が `seeded` の終わりのハッシュ 2402898013 と合図 68 個に一致すること (受け入れ 3・4)、音ごとのハッシュ) と headless の app `shooter-headless` (`Main`・`Headless.Script`・`Pixels`・`Reference`) とケース 13 本 (keys・pad・focus・longrun・longrun-short・framelimit・pixels・reference・reference-steps・reference-usage・badscript・badkey・badframes)。期待は設計の文から書いた Python のモデル (scratchpad の `p5/u3b-model/gui_model.py`。`python3 -I gui_model.py REPO headless [--trace] < SCRIPT`、`frames N`・`pixels`・`reference SEED STEPS`・`atlas`。U3a のモデルと U3-0b の合成器のモデルを取り込む) から求め (場面・画素・音・ケースの出力)、誤りの 4 本と reference の 3 本は手で書いた。keys・pad・focus の終わりの行は再生の `*-twin` と一致する。読みを選んだ所 (モデルの `READINGS`): G1 帯は `Cleared` でも `Over` でも (48, 100) で字だけが動く (場面の試験 5 の「帯と GAME OVER を (92, 103)」は字の位置と読んだ)、G3 `audio N` は sink に残った標本の数 (longrun は上限の 1048576)、G4 音の行は刻みが走ったフレームだけで、`F` は描いたフレームの数、G5 自機の爆発は 106、G6 倒れた自機の絵は 96 + ((down div 8) and 1)、G7 字は白、G8 星と状態の行はどの相でも出す。時間の見積もり (実測ではない): valgrind で窓を開く 8 本の和が約 775 s、窓を開かない 4 本を足して約 800 s、同時に約 2.8 本で約 285 s。longrun は memcheck を飛ばし debug で約 50 s。apps-gui の shard は 811 s から約 1100 s になる見込みで、上限 1300 s に近い。未決: どれも CI で初めてコンパイルする (`cirka fmt`・`lint`・`test` と各ケース)。窓の app (`gui/sdl/`) と Windows・Mac の検証は U3c。
- 2026-12-28 U3b のレビュー: `longrun.stdout` の 749 行目に、モデルが標準エラーに書く `exit 0` が混ざっていた (750 行目が空の行)。モデルの出力を直接ファイルに書いて作り直した (976 行。レビューが設計の文から書いたモデルの出力と 1 バイトも違わない)。`tests/apps.rs` の `REQUIRED_GUI` に、シューティングの `gui`・`gui/headless` を足した (8 個。`gui/sdl` は U3c で足す)。読み方 G1〜G8 はレビューが認め、22 §12.2.1 の帯の位置 (G1: `Over` でも `(48, 100)`)・画面なしの事象の行を出すフレームと `summary` の `F` (G4)・場面の試験 5 の文を、それに合わせて直した。
- 2026-12-28 U3c (`feat/p5-u3c`、U3b の 0591fd1f から): 窓の app `shooter-sdl` (`gui/sdl/`。`[SEED]`、512 × 480、`MkOptions "shooter" False`、`withEnvironment`、`runFixed` と `Sdl.backend`、終わりに `shooter-sdl: seed S, steps K, score C`。パッケージは直接の依存しか取り込めないので `shooter` にも依存する)、`REQUIRED_GUI` を 9 個に、§9.3 の 3 つの静的な試験がシューティングの app を見つけること、Windows の一覧 (`build-win-tests.sh` の `shooter_sdl`、`GUI_GAMES`・`GUI_REQUIRED_DLLS`)、`tests/targets.rs` の `the_shooter_replay_has_no_floating_point_on_aarch64` (cui をパッケージとして `cirka::frontend` で -O2 にし、`fpext`・`fptrunc` と `f32`・`f64` の `@llvm.` の呼び出しも禁じる。植えた違反 2 つで自分を試す)、`mac-gui-smoke.sh` の `shooter_sdl`・`shooter_reference`・`shooter_replay` (Mac では未実行)。22 §12.2.1 の Windows の 2 は、レビューの決めた 2 点 (`KERNEL32.dll` を含む 3 つの DLL、`vulkan-1.dll` の関数は核か `VULKAN_LOADER_KHR` の 10 個で数は出すだけ) に直した。CI で動かす組: `lint`・`apps-gui` (新しい app の `fmt`・`lint`・ビルド)・`apps` (`REQUIRED_GUI` の自己の試験)・`misc` (`targets.rs` と `cross_build.rs`) と `ci-cross: windows-tests,macos-runtime` (`lib/cirkalang` の `.cirka` は変えていないので `cirkalang-rest` は要らない)。未決: どれも CI で初めてコンパイルする。`shooter-sdl` の `Main.cirka` が `cirka fmt` の正規の形か (チェスの形を写した)、aarch64 の IR に app の使わない関数 (Prelude など) の浮動小数点が残らないか、`shooter_sdl.exe` の取り込みの表 (3 つの DLL の見込み) は CI で確かめる。
- 設計で決めきれなかったこと: なし。レビュー (2026-12-28) で、`Fixed` を入口の関数で選ぶこと、キーとパッドを `Input`・`Devices` の欄に足すこと (IR の門の 3 つの条件で)、題名を付けないこと (窓は `Fixed Shooter`)、点を 50・30・10 にすることを決めた。

