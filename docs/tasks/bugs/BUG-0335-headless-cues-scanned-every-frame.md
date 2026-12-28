# BUG-0335: 画面なしの窓 (`Gui.Headless`) が、フレームごとに台本の残りの事象をすべてたどる

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0338 の U1a のレビュー (`apps/games-core/solitaire/gui/headless` のケース `longdrag`、10002 フレーム)、`lib/cirkalang/gui/Gui/Headless.cirka` (533cc830、FEAT-0335 から変わっていない)
- 関連: FEAT-0335, FEAT-0338, FEAT-0339

## 現象

`events` のたびに、窓の残りの事象の列 (`cues`) の全体をたどる。

- `deliver` が、`filter (\c => not (due n c)) cues` と `filter (due n) cues` で、列の全体を 2 回たどる。
- `takeFault` の `pickFault` が、故障を探すたびに列の全体を作り直す。

台本が F フレームで事象が C 個なら、費用は F × C に比例する。`longdrag` は F も C もおよそ 1 万である。ケースごとの時間をハーネスが出さないので、まだ測っていない。debug の実行は、timeout の 180 秒より短い。CI の apps の試験の全体は、ソリティアの GUI の 19 項目が入って、509 秒 (run 91) から 681 秒 (run 52243696232) になった。

## 再現手順

```sh
# GitHub CI の apps の組 (ci-shards: apps)。ケース longdrag (10002 フレーム) を含む
cargo test --test apps
```

## 期待される動作

1 フレームの費用は、そのフレームに届く事象の数と故障の数に比例する。届く順は今と同じで、期限の来た事象を台本の順で渡す。

## 原因

`deliver` と `pickFault` が、期限の来ていない事象も含めて、毎フレーム列の全体をたどる。

## 修正

- [x] 回帰テストを追加
- [x] 修正

## メモ

- **直す案** (レビューで合意):
  - 窓を作るときに、`At` の事象を鍵 max(k, 0) で安定に並べる。`FaultAt` は、台本の順のまま別の列に分ける。
  - `deliver` は、期限の来た頭の部分だけを取る (`span`)。`takeFault` は、故障の列だけを見る。
- **守ること** (レビュー):
  1. **届く順:** 今は、期限の来た事象を台本の順で渡す。
     - フレームの番号は、`events` ごとに 1 つずつ進む (`advance` の `n + 1`)。`advanceAudio` が進めるのは音の装置だけで、窓のフレームは進めない。そのため、鍵で安定に並べても順は同じになるはずである。
     - 直すときに、番号が飛ばないことをコードで確かめる。そうでなければ、飛んでも台本の順になるようにする。
     - 台本の順と鍵の順が違う場合の試験を 1 つ足す。例: 後のフレームの事象が先に書かれている台本、0 以下のフレームの事象が複数ある台本。
     - `TextInput` は、前の事象と `setTextInput` の切り替えで届くかどうかが変わるので、順が大事である。
  2. **IR の門:** IR が変わるプログラムが `Gui.Headless` を使うものだけであることを、IR の門で示す。
- **時間の行:** 前と後を比べるため、apps のハーネスにケースごとの時間の行を足す。時間は環境で変わるので、合否には使わない。
- **優先度:** U2 (FEAT-0339、チェス) の前。U1b のスプライトのベンチは、台本を終わりだけにして、この費用を測定に入れない。
- **直したこと** (fix/p5-bug0335):
  - `lib/cirkalang/gui/Gui/Headless.cirka`: 窓の状態 `State` が、`At` の列 (`timedCues`: 鍵 max(k, 0) の安定なマージソート) と `FaultAt` の列 (`faultCues`: 台本の順) を別に持つ。`deliver` は並べた列の頭から期限の来た分だけをたどり (`dueEvents`・`dropDue`)、`takeFault` (`pickFault`) は故障の列だけを見る。並べるのは窓を作るときの 1 回だけ (C log C)。
  - 21-gui-input-audio.md §3.3 に実装を書いた。§3.3 にあった「`events` を呼ばずに過ぎたフレームの分は、次の `events` が台本の順に渡す」は、下の確認のとおりそういうフレームがないので、「0 より前のフレームの `At` はフレーム 0 が渡す」と「過ぎるフレームはない」に書き換えた。
- **フレームの番号の確認** (コードで確かめた):
  - 窓の `State` のフレームの番号を変えるのは `advance` (`deliver (n + 1)`) だけで、`advance` を呼ぶのは `poll` → `pollTicking` (窓の `events`) だけである。`textTo`・`applyOne`・`firstFault` は番号をそのまま写す。`advanceAudio` と `onTick` が進めるのは音の装置 (`Device`) だけで、窓の `State` に触れない。最初の `events` が -1 から 0 にする。
  - `Gui.loop` (`loopFrom`) は 1 回りに `events` を 1 回呼び、`idle` の待ち (`waitOf`) はヘッドレスでは何もしない。窓を作り直す経路はなく、窓ごとに台本の全体から始める。
  - よって番号は飛ばず、フレーム n に届くのは鍵がちょうど n の `At` (前のフレームはすべて訪れたので、鍵が n 未満のものは残っていない) で、安定に並べた順は今の `filter` の順 (台本の順) と同じである。飛ぶ経路がないので、飛んだときのための別の処理は足していない。
  - `TextInput` を届けるかどうかは `State` の印だけで決まり、印を変えるのは `setTextInput` (`textTo`) だけ (`applyOne` は変えない) なので、フレームの中の順は印に効かない。フレームの間の切り替えは回帰の試験で確かめる。
- **回帰の試験:** `tests/cirkalang/run/v010/gui_headless_order.cirka` (`requires: vulkan`、期待出力は手書き)。台本はフレーム 4 の事象で始まり、フレーム 0 の事象が 4 つ (フレーム 0・-3・-1・0) 離れてあり、フレーム 2 と 4 の事象が 2 つずつ間を置いてあり、期限の来ない故障 (`FaultAt 100`) が間にある。`setTextInput` をフレーム 0 の後で入れ、2 の後で切り、3 の後でまた入れる。フレームごとに届いた事象を印字する: フレーム 0 の `TextInput "zero"` と 3 の `TextInput "c"` は届かない。期待出力は、規則 (各フレームで鍵の等しい事象を台本の順に、`TextInput` は印が立っているときだけ) から手で書いた。直す前のコードでも同じ出力になるはずである (順を守ることの試験)。
- **時間の行:** `tests/apps.rs` が、ケースの実行ごとに `[apps-time] <プロジェクト>/<ケース> <debug|valgrind>: <秒> s` を標準エラーに出す (18-apps.md §1.2)。合否には使わない。`scripts/test-counts.py` の要約の正規表現 (`skipped` で終わる)・memcheck の行・スキップの行 (語の `skipped`) のどれにも合わない (名前の中の `skipped` は `skipped_` と書く)。ハーネスの単体の試験 `apps_harness_units` が確かめる。数は変わらない。
- **IR が変わるはずのプログラム** (`Gui.Headless` を取り込むものだけ。`lib/cirkalang/` のモジュールで `Gui.Headless` を取り込むものはなく、`Game.Test`・`Game.Run` などを通した間接の取り込みもない):
  - 実行の試験 `tests/cirkalang/run/v010/`: `game_pixels`・`game_run`・`gui_headless_audio`・`gui_headless_errors`・`gui_headless_frames`・`gui_headless_input`・`gui_headless_long_loop`・`gui_headless_stats`・`gui_net_together`・`gui_window_audio` (と新しい `gui_headless_order`)
  - 診断の試験 `tests/cirkalang/fail/vulkan/gui_sound_escape` (型の誤りで止まるなら IR はない)
  - アプリ `apps/games-core/solitaire/gui/headless` (`solitaire-headless`。`Main`・`Headless.Pixels`・`Headless.Script` が取り込む)
- **時間** (確認の実行 52262888056。CI の機械の値で、時間は環境で変わるので合否には使わない):
  - `longdrag` (10002 フレーム) は debug で 18.3 秒。`longdrag-short` (100 回の移動) は debug で 0.8 秒、valgrind で 142.2 秒。
  - apps の組の全体は 854.76 秒 (libtest の 4 項目。ほかの 8 項目は 119.19 秒)。U1a の第 2 部 (b) の確認 (52243696232) は 681 秒、U1a の全体の実行 (52250922219) は 675.53 秒、この直しを含まない U1b の第 1 部の確認 (52255175452) は 855.21 秒だった。組の時間は valgrind のケース (`won` 164.0 秒・`longdrag-short` 142.2 秒・`refusals` 120.5 秒・`pixels` 106.3 秒) で決まり、debug の `longdrag` はそれと並んで走るので、直しは組の時間には表れない。
- **`longdrag` の `memcheck: skip` は残す:** debug の 18.3 秒の 50 倍は 915 秒で、5 分を超える。ソリティアのほかのケースは、valgrind では debug の 126〜213 倍の時間がかかるので、`longdrag` は 38〜65 分ほどかかる見込みである。valgrind で動かすのは `longdrag-short` だけで、1 万の事象を並べるマージソートと、並べた列の頭から長く取り続ける場合は、debug の実行だけで確かめる。2 つのケースの `.opts` の注釈を、測った値に直した。
- **IR の門の結果** (52264554313): 実行の試験で `Gui.Headless` を取り込むのは 10 個で、IR が変わったのは画面なしの窓を開く 8 個 (`game_run`・`gui_headless_errors`・`gui_headless_frames`・`gui_headless_input`・`gui_headless_long_loop`・`gui_headless_stats`・`gui_net_together`・`gui_window_audio`。release と `#debug` の 16 行)。`game_pixels` と `gui_headless_audio` は窓を開かないので変わらない。足したのは `gui_headless_order` の 2 行で、ほかの 950 行は同じ。
- 2026-12-28: U1b と一緒に main に入れた (80ab5e0a。全体の実行 52280359725、IR の門 52274400280)。
