# FEAT-0340: 固定画面のシューティング (新しいコア・再生の app・GUI) (Phase 5A U3)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0338
- 設計: [22-games-2d.md](../../design/22-games-2d.md) §12.2.1 (ADR-390〜395、ADR-411)

## 概要

新しいコア `apps/games-core/shooter/` (状態・1 刻みの更新・当たりの判定・敵と弾の動き・面のデータ)、再生の app `shooter/cui/`、GUI `shooter/gui/` を作る。共通の層に `Game.Step`・`Game.Synth`・`Game.Random`・キーとパッドの割り当てを足す。

## 作業内容

- [x] `Game.Step` (22 §5)・`Game.Synth`・`Game.Random`・キーとパッドの割り当てを共通の層に足す
  - U3-0a (`Game.Hash`・`Game.Random`・`Game.Step`、`Game.Input` のキーとパッド、`Game.Script` のキーとパッドの命令、`Game.Test` の 3 通りの走らせ方) と U3-0b (`Game.Synth`、`Game.Run` の `Fixed`)。試験 `game_step`・`game_keys`・`game_paced`・`game_synth`・`game_fixed`・`game_fixed_run` は、a16 の cirkalang-run (237 件、失敗 0) で通った。
- [x] コア (整数の副画素) と `test` のブロック (台本の入力からの状態の列、当たりの境目、面の端)
  - U3a: コア `shooter` の `test` 20 個は、a16 の apps (`apps/games-core/shooter` の `cirka test`、20 件、失敗 0) で通った。
- [x] 再生の app と GUI (画面なしと SDL の `main`)
  - 再生の app `shooter/cui` (U3a、ケース 27 本)、画面の library `shooter-gui` と画面なしの app `shooter-headless` (U3b、ケース 13 本)、窓の app `shooter-sdl` (U3c)。
- [x] 音の合成 (効果音と短い曲。聞き覚えのある旋律でないことをレビューで確かめる)
  - 合成器は `Game.Synth` (U3-0b)、効果音と曲は `ShooterGui.Sound` (U3b)。曲は U3b のレビュー (2026-12-28) で確かめた: 「5 音の音階を上がって跳び、下りる短い音型と、短調の和音を下る 4 音。知る限りの既存の旋律に当たるものはない」。

## 受け入れ条件

- [x] `Game.Step` の性質 1 (どの経過も `maxElapsedUs` 以下、刻みも `maxSteps` 以下なら、経過の分け方によらず、刻みの数・持ち越し・状態が同じ) を試す単体の試験 (多数の分割・決まったシード)
  - `tests/cirkalang/run/v010/game_step.cirka` の「property 1」: 決まったシードの 300 回の試し (持ち越しと、1〜8 個の経過を乱数で選ぶ) で、経過を 1 つずつ渡した場合とまとめて 1 回で渡した場合の、刻みの数と持ち越しが同じ。期待は規則と Python のモデルから求めた。状態まで同じことは、`game_paced` (U3-0a) とシューティングの 3 通りの試験 (この一覧の 3) が示す。a16 の cirkalang-run で通った。
- [x] `Game.Step` の性質 2 (`maxSteps` を超えた刻みは捨て、持ち越さない。捨てた刻みを `Game.Stats` に数える) と性質 3 (`maxElapsedUs` を超えた経過は切り、刻みにしない。切った時間を `Game.Stats` に別に数える) を試す単体の試験。経過が 0 以下の場合と、巨大な経過 (最小化の後) の場合を含む
  - `game_step` の本体 (規則から手で): 性質 2 は 100000 マイクロ秒 = 6 刻みのうち 5 刻みが走り 1 を捨てる。性質 3 は 20 秒を 10 秒に切り (切った時間 10000000)、600 刻みのうち 5 が走り 595 を捨てる。巨大な経過は 9 × 10^18 − 10^7 を切り、持ち越し 123 は残す。経過が 0 以下なら何もしない。`Game.Stats` の数は、捨てた刻み 1 + 595 と切った時間 0 + 10000000 (`Game.Stats.withTally` も同じ試験)。
- [x] 同じ刻みごとの入力の台本を、1 フレーム 1 刻み・ランダムな分割・両方の上限を試験の設定で外したまとめて、の 3 通りで動かし、最後の状態のハッシュが同じになる試験
  - `ShooterGui.Play` の `test` (U3b): 1 フレーム 1 刻み・乱数の分割・全部を 1 フレームで上限なし、の 3 通りが、`seeded` の終わりのハッシュ 2402898013 で一致する。共通の層では `game_paced` (U3-0a) が同じ 3 通りを試す。a16 の apps-gui (`apps/games-core/shooter/gui` の `cirka test`、40 件、失敗 0) と cirkalang-run で通った。
- [x] 音の合図の決まり (22 §4.3) の試験: 1 フレームに複数の刻みが進むと、各刻みの合図が順に 1 回ずつ渡る。刻みのないフレームでは何も渡らない。3 通りの動かし方で、合図の列が同じ
  - `game_fixed` (U3-0b、規則から手で): 1 フレームに複数の刻みが進むと、各刻みの合図が順に 1 回ずつ渡り、刻みのないフレームでは何も渡らない。`game_fixed_run`: 刻み 0 と 2 の合図が標本 2400 と 4000 から始まる (`Sink` のハッシュ 1349827182)。3 通りの合図の列は、`ShooterGui.Play` の `test` で 68 個が同じ (この一覧の 3 と同じ試験)。
- [x] `Fixed` を足しても `PerFrame` の経路は変わらない: ソリティアの画面なしのケースの期待の出力が、この単位の前後で同じ (22 §4.4)
  - ソリティアとチェスの期待の出力は、U3 の前 (c68ad8e3) と後 (4b2e9baf) で 1 バイトも違わない (`git diff` が空)。a16 の apps-gui で、ソリティアの画面なしのケースが通った (`solitaire/gui/headless`、49 件)。IR の門 (下の CI の記録): `Game.Input` を変えた U3-0a で変わったのは、`Game.Input` を取り込む 5 つのプログラムだけ。U3-0b から U3a までで変わったプログラムはない (`Game.Run` を取り込み `Fixed` を使わない `game_run`・`game_run_limit`・`game_test`・`game_pixels`・`game_paced` も同じ)。U3b と U3c は門の対象 (`lib/cirkalang`・`tests/cirkalang/run`・`bench`・`crates`) を変えていない。`bench/sprites` の IR は U2 から同じで、U3-0a の bench の比は 0.999。
- [x] 再生の app (`shooter/cui/`) が、台本の入力から状態の要約とハッシュを出す (Vulkan なし。memcheck と Windows で動く)
  - `shooter/cui` のケース 27 本 (§12.2.1 の表) が、a16 の apps (568 件、失敗 0) の debug と valgrind (1 本 2.9〜3.9 秒) で通り、Windows (a16 の成果物、27 本 × 2 つのランタイム) でも通った。Vulkan は使わない。
- [x] 位置と速さが整数の副画素で、再生のハッシュが x86-64 と arm64 (と Windows) で同じ (22 §9.2)
  - 静的な確かめ 2 つ: `the_shooter_replay_uses_integers_only` (U3a、`tests/cross_build.rs`) と `the_shooter_replay_has_no_floating_point_on_aarch64` (U3c、`tests/targets.rs`。aarch64-apple-darwin の -O2 の IR に定義された関数 104 個に、浮動小数点の型・変換・`@llvm.` の呼び出しがない)。Linux と Windows の一致: a12 と a16 の成果物で、再生の 27 本が Windows でも期待の出力と同じ。arm64 で動かした一致: 2026-12-28 21:52 UTC、a16 の成果物で、Mac の `shooter_replay` の 27 本がすべて期待の出力と同じ。
- [x] 当たりの判定の境目 (触れる・触れない・すり抜けない) の単体の試験
  - コア `Shooter.*` の `test` (U3a): 4 辺の接する・1 副画素重なる、1 副画素離す、速い弾がすり抜けない、1 発の当たりの刻み 18。a16 の apps (`apps/games-core/shooter` の `cirka test`、20 件、失敗 0) で通った。
- [x] 場面の単体の試験: 代表の場面で、`view` が作る描くものの列 (位置・絵の番号・描く順) を、ゲームの規則から手で書いた期待と比べる (画素の比較は同じ場面を使うので、場面の誤りを見つけられない。22 §8)
  - `ShooterGui.Look` の場面 7 本 (U3b)。位置・絵の番号・描く順を、ゲームの規則から手で書いた。a16 の apps-gui (`apps/games-core/shooter/gui` の `cirka test`) で通った。
- [x] リーク 0 (すべてのケース。長い回しのケースを含む)
  - すべてのケース (再生の 27 本、画面なしの 13 本) を、debug のランタイムとリーク検査 (`CIRKA_LEAK_CHECK=1`) で動かし、リークの行で失敗させる (`tests/apps.rs`)。`longrun` (9998 フレーム・9997 刻み、a16 の debug で 26.1 秒) も、この検査で確かめた。valgrind は再生の 27 本と画面なしの 12 本 (`longrun` は `memcheck: skip`。同じ入力を短くした `longrun-short` の 98 フレームを、valgrind で 87.8 秒)。
- [x] 名前・登場するもの・絵・曲・面・見た目が独自で、既存の作品の名前をどこにも書いていない。外の素材を使わない (使う場合は CC0・OFL・MIT、ライセンスの文と出どころを記録してレビューで決める)
  - 絵は文字の行で描いた (`ShooterGui.Art`)。音と曲は `Game.Synth` で実行のときに合成する (`ShooterGui.Sound`。曲は上の作業内容の 4)。字は `Game.Font` (自作)。題名は付けず、窓は `Fixed Shooter`。外の素材は使っていない。既存の作品の名前は書いていない (各単位の差分で確かめた)。
- [x] Windows (22 §10 の 1〜3): コアと再生の app の出力が Linux と同じ (該当するもの)、GUI の実行ファイルが Windows 向けに作れて PE の取り込みの表が想定どおり、同じ GUI のコードが Linux の画面なしで動く。窓は未確認と報告する
  - 2026-12-28 21:52〜21:54 UTC、a16 (実行 52380660983) の cross-windows-tests (同期した木は 4b2e9baf): 235 件が通過し、失敗 0、skip 0。U2 の 181 件と同じ名前に、再生の 54 行 (27 本 × 2 つのランタイム) を足した数で、a12 の成果物での 19:14 UTC の実行 (235 件、失敗 0) と名前も同じ。12 の誤りのケースの標準エラーは、両方のランタイムで `.stderr` と同じ (24 件)。
  - GUI: `shooter_sdl.exe` は PE x86-64 の console で、取り込みは vulkan-1・SDL3・KERNEL32 の 3 つ (C のランタイムの DLL なし、vulkan-1 の関数 91。a16 の `check-windows.log`)。同じ GUI のコードは Linux の画面なしで動く (apps-gui の `shooter-headless`、13 本)。**Windows の窓・キー・パッド・音は未確認。**
- [x] スプライトや描くもの 1 個ごとに呼ぶ関数の引数が 8 個以下 (22 §9.1)
  - シューティングの 19 のソースの関数 376 個は、どれも引数が 6 個以下 (一番多いのは `Shooter.Stages.looped` と `Shooter.Rules.award`)。共通の層の `Game.*` の 9 つのモジュール (Hash・Random・Step・Synth・Run・Input・Script・Test・Stats) の 303 個で 7 個以上なのは、`Game.Run` の `shell` (9 個、FEAT-0338、1 回の実行に 1 回)・`runFixedWith` (8 個)・`fixedFrame` (7 個、1 フレームに 1 回) だけで、どれもスプライトや描くもの 1 個ごとには呼ばない。
- [x] テストを追加し `scripts/ci.sh` が通る (GitHub CI)
  - a16 (実行 52380660983、4b2e9baf、全体の実行と `ci-cross: windows-tests,macos-runtime`): すべてのジョブが成功した。a12 (実行 52355099353、4f7791c9) との差は 3 つだけ: `apps-gui` の +26 (U3b の 22 と、U3c の `gui/sdl` の 4 段 `#fmt`・`#lint`・`#cases`・`#build`)、cirkalang-rest の失敗 1 が通過に (書式の直し 57278a69)、misc の +3 (U3c の試験 3 つ)。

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
- 2026-12-28 CI の記録 (U3):
  - U3-0a: a08 (実行 52338177199、c8c7d097) の IR の門は、U2 の 967 行に対して、変わったのが `Game.Input` を取り込む 5 つのプログラム (`game_input`・`game_run`・`game_run_limit`・`game_script`・`game_test`) の release と `#debug` の 10 行、足されたのが `game_keys`・`game_paced`・`game_step` の 6 行 (973 行)。bench の比較 (実行 52343938670、b1651ab6 に対して) で、`sprites` の比は 0.999 (0.998〜1.003)。
  - U3-0b の小さな CI (a09、実行 52345832137) と U3a の小さな CI (a10、実行 52346930982) は、どちらも `Game/Run.cirka` の 761 行の E0303 (線形の `res` を何度も使う引数に取り込む) で落ちた。音の回しで、ゲームの結果を `Ur` に包んで渡すように直した (9108fdd7)。
  - a12 (実行 52355099353、4f7791c9 = U3-0a〜U3a と 9108fdd7) は、cirkalang-rest の `cirkalang_library_is_formatted` だけが落ちた (`Game/Input.cirka` の `joined` の、式が 1 つの腕の `{ }`)。正規の形は CI の bless (実行 52361996746) で受け取り、57278a69 で直した。lint と cirkalang-rest (a14、実行 52366313258) が成功した。
  - a13 (実行 52365189322、57278a69) の IR の門は、a08 に対して変わった行が 0、足されたのが `game_fixed`・`game_fixed_run`・`game_synth` の 6 行 (979 行)。`bench/sprites/main.cirka` の IR は U2 から同じ。
  - a15 (実行 52372117204、72f4c54a = U3b): `lint`・`unit`・`apps`・`apps-gui` が最初のコンパイルで成功した。apps-gui は 59 件から 81 件、1108.24 秒になり、上限 1300 秒に近いので、組を 2 つに分けることにした (FEAT-0341 の U4-s)。
  - a16 (上の受け入れ条件の 14): apps-gui は 85 件で 795.25 秒、apps は 568 件。
  - Mac: 2026-12-28 21:52 UTC、a16 の成果物で `sh scripts/mac-gui-smoke.sh WORK ARTIFACT shooter_sdl shooter_replay` を動かし、`shooter_sdl`・`shooter_replay` (27 本)・`shooter_reference` が通った (作ったのは 3 つ中 3 つ、3 つとも終了コード 0、76 秒。Vulkan は成果物の MoltenVK 1.4.2 を直接リンク、検証の層なし)。窓の絵 (1024 × 960) と参照 (256 × 240) は倍率 4 で画素まで同じで、違いは 0 (余白は 0 なので、余白が黒いことは確かめていない)。
- 2026-12-28 未確認のこと:
  - 窓が画面に見えたか、キーとパッドで遊べるか、音が聞こえるか (Mac も Windows も)。人が遊ぶ名前 (`shooter_play`) は足していない。
  - Windows の窓・キー・パッド・音。
- 設計で決めきれなかったこと: なし。レビュー (2026-12-28) で、`Fixed` を入口の関数で選ぶこと、キーとパッドを `Input`・`Devices` の欄に足すこと (IR の門の 3 つの条件で)、題名を付けないこと (窓は `Fixed Shooter`)、点を 50・30・10 にすることを決めた。

