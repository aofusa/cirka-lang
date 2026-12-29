# BUG-0337: 弾幕の一番重い場面で、Mac の実機のフレームの時間の p99 が回によって 8 ミリ秒を超える (`setSprites`)

- 状態: in-progress
- 重大度: major
- 発見箇所: FEAT-0342 (U5c の Mac の確認、`bullet_hell_bench`、2026-12-29)
- 関連: FEAT-0342

## 現象

弾幕の目標は「Mac の実機で、一番重い場面 (弾 981・描くもの 1034) の 1 フレームの CPU の時間 (`total` = `step`・`scene`・`setSprites`) の p99 が 8 ミリ秒以下」(22 §12.2.2 の「目標の値の決め方」、FEAT-0342 で決めた)。

a36 (実行 52473826951) の `cross-macos` の `cirka` で作った `bench/bullet-hell` (`-O2`・リリースのランタイム・MoltenVK 1.4.2) を、同じ Mac で順に 6 回動かした (1 回目は `mac-gui-smoke.sh` の中、2〜6 回目は同じ実行ファイルを直接。どの回もリークの確かめと統計はなし)。GPU の道の 5 回のうち 4 回で、`total` の p99 が 8000 マイクロ秒を超えた。どの回も終了コード 0 で、標準出力は `bench/bullet-hell/expect` と同じ。

値は 1 フレームのマイクロ秒で、中央値・p99・最大と、8000 を超えたフレームの数:

| 回 | 引数 | `step` | `scene` | `setSprites` | `total` |
|---|---|---|---|---|---|
| 1 | `600` | 57・285・317・0 | 568・1017・1067・0 | 1209・7006・77423・6 | 1888・7933・78544・6 |
| 2 | `600` | 50・238・350・0 | 457・1050・1080・0 | 1083・12242・239874・9 | 1643・13284・240841・14 |
| 3 | `600` | 68・321・407・0 | 634・1124・1145・0 | 1502・11549・12587・14 | 2271・12079・13846・17 |
| 4 | `600` | 43・238・341・0 | 455・1061・1089・0 | 1119・9782・240135・10 | 1723・10026・240550・11 |
| 5 | `3000` | 73・351・414・0 | 726・1108・1315・0 | 1527・10129・266831・66 | 2358・10945・268152・86 |
| 6 | `600 cpu` | 23・74・101・0 | 215・318・332・0 | (測らない) | 238・353・433・0 (`total (no GPU)`) |

- 超えた部分は `setSprites` だけ。`step` と `scene` は 8000 を超えたフレームが 0 で、p99 の和は約 1.3〜1.5 ミリ秒 (最大でも 414 と 1315)。
- 8000 を超えたフレームの数は、`600` の回で 6・14・17・11 (1.0〜2.8%)、`3000` で 86 (2.9%)。数はフレームの数とともに増えるので、始めのフレームだけではなく、続くフレームの揺れと読む。最大 (2・4・5 回目は 240〜268 ミリ秒) が始めのフレームかは、この出力 (部分ごとの要約だけ) からは分からない。
- GPU の道では、`step` と `scene` の中央値が `cpu` (`Gui` と Vulkan を開かない) の 2〜3 倍になる。`cpu` では 23 と 215 で、CI (lavapipe の機械) の 19 と 175 に近い。

## 再現手順

`cross-macos` の成果物と、同期した作業ディレクトリで (22 §10 の Mac の確認、`scripts/remote.sh` 経由):

```sh
sh scripts/mac-gui-smoke.sh WORK ARTIFACT bullet_hell_bench   # 1 回目 (600)
WORK/bin/bullet_hell_bench 600       # 2〜4 回目
WORK/bin/bullet_hell_bench 3000      # 5 回目
WORK/bin/bullet_hell_bench 600 cpu   # 6 回目
```

## 期待される動作

`600` を 3 回以上と `3000` を 1 回、順に測り、どの回も `total` の p99 が 8000 マイクロ秒以下 (22 §12.2.2 の「目標の値の決め方」)。

## 原因

未判明。`setSprites` は毎回、スプライトから頂点の列を作ってライブラリのステージングに書き (`stagingWith`)、複写を提出してその完了を待つ (`execute` = `submit` と `wait`。a35 の IR では、`setSprites` の区間に `vkCreateFence` と `vkWaitForFences` がある)。上限 (`BulletHell.Rules` の `bulletCap`、1024) はすぐには下げず、次を調べてから、直し方と上限をレビューで決める (22 §12.2.2 の「目標の値の決め方」)。

1. **弾の数が原因か:** 同じ場面で `setSprites` に渡すスプライトの数だけを変えて (例: 256・512・1034)、`setSprites` の時間と 8000 を超えるフレームの数が、数とともに変わるかを測る。
2. **GPU の複写の待ちが原因か:** `setSprites` の中の部分 (頂点の列を作る・ステージングへの書き込み・提出・`vkWaitForFences` の待ち) のどれが長いかを、フレームごとに測る。待ちが長ければ、毎フレームの待ちをやめる形を考える (例: 入れ物 2 つで、前のフレームの複写だけを待つ)。
3. **GPU の道で `step` と `scene` が遅くなる理由:** 同じ機械の `cpu` の回の 2〜3 倍になる。
4. **前のフレームの描画と提示を待っていないか (仮説):** この bench は描くものを返さない (見出しの注釈「No pass is drawn」) が、`G.loop` の中で回り (2 つのバッチを交互に使い、2 フレームが飛んでいる)、`Gui.loop` は手順がなくても毎回 `beginFrame` と `present` をする。休まずに回すので、`setSprites` が複写を提出して待つとき、同じ待ち行列に直前の回のフレームが残っていれば、その終わりまで待つことになる。確かめ方は、1 フレーム 16.7 ミリ秒の間隔で回す場合との比較と、提示をしない回 (`nopresent`、下) との比較。間隔を空けて跳ねが消えるなら、実際のゲーム (60 回/秒) では起きにくく、測り方の側を見直す材料になる。逆に、間隔を空けると CPU が低い周波数に落ちて `step` と `scene` が遅くなることもあるので、部分ごとに見る。確かめるまでは仮説。

## 測り方 (測るだけの単位。2026-12-29 のレビューの決定と、作った形)

`bench/bullet-hell` の引数を `[FRAMES [WORD ...]]` にした (FRAMES は今までどおり最初で、1〜100000)。語は順不同で、どれも 1 回まで。引数なしと FRAMES だけの回は、標準出力 (`expect`) と `bench:` の 4 行の形と順を変えない。`lib` と `crates` は変えない (IR の門は要らない)。語があるときは、標準エラーの最初の行が `bench: bullet-hell cell: <語>` (語は下の表の順で、数を含む。例: `bench: bullet-hell cell: split interval 16667 trace`)。

| 語 | 測るもの | 標準エラーの行 | 項目 |
|---|---|---|---|
| `cpu` | GPU を開かず、`step` と `scene` だけ (今までどおり) | `step`・`scene`・`total (no GPU)` の 3 行 | — |
| `sprites N` (1〜4096) | 場面のスプライトの初めの N 個だけを `setSprites` に渡す (少なければ全部) | 4 行 | 1 |
| `split` | `setSprites` と同じ道を、公開の関数だけで bench の中に写す。4 つの部分をそれぞれ時計の読みの間で測る: 頂点の列 (1 枚に `Vk.spriteVertex` を 4 つ。ライブラリの `spriteQuad` と `spriteVertices` は `private` なので bench に写した。色は `Vulkan.Image.rgbaWord`)・`Vk.write` (ステージングは `Vk.buffer` 1 つ、ホストのメモリ)・`Vk.submit g [Vk.copyToDevice src dst]` (行き先は `Vk.deviceBuffer` 2 つで、フレームの偶奇で交互)・`Vk.wait`。頂点の数は 4136 (1034 枚) に固定し、少ないフレームは 0 の頂点で埋め、多いフレームは 1034 枚に切って数える | 4 行 (`setSprites` は道の全体) と、同じ形の `split vertices`・`split write`・`split submit`・`split wait` の 4 行。切ったフレームがあれば `bench: bullet-hell split: K frames had more than 1034 sprites` | 2 |
| `interval US` (1〜1000000) | 各フレームを、前のフレームが実際に始まった時刻 + US マイクロ秒より前には始めない (最初のフレームは待たない)。待ちは時計を見て回る (spin。CPU を休ませない)。フレームの最初の時計の読みの前なので、どの部分にも `total` にも入らない。遅れたフレームはすぐに始まり、次の目標はその実際の始まり + US。決まった格子 (最初の始まり + k × US) は狙わず、遅れを取り戻すために後の待ちを縮めない | 変わらない | 4 |
| `sleep` (`interval` と) | 待ちのうち、残りの整数のミリ秒 − 1 を `Std.Async.runLoop (Std.Async.after ms (pure ()))` でスレッドを止めて眠り、残りを spin する | 変わらない | 4 |
| `nopresent` | 同じ `G.withWindow` の中で `G.loop` を使わず、bench の自前の繰り返しで `step`・`scene`・`setSprites` (または `split` の道) を回す (2 つの入れ物は交互)。`G.events`・`G.beginFrame`・`G.present` を呼ばない | 4 行 | 4 |
| `bare` | `G.loop` を今までどおり回すが、`setSprites` を呼ばない | `step`・`scene`・`total (no setSprites)` の 3 行 | 3 |
| `trace` | 測り終えて要約の行を出した後に、`total` が 8000 を超えたフレームを、フレームの順 (0 から数える) に出す | `bench: bullet-hell over 8000: frame K: step A, scene B, setSprites C, total D` (`split` では続けて `, vertices E, write F, submit G, wait H`)。多くて 200 行で、超えた分は `bench: bullet-hell over 8000: M more frames`。`cpu` と `bare` の `setSprites` は 0 | — |

- 断る引数 (使い方の行と終了コード 2): 知らない語、二重の語、数がない・範囲の外・数でない、FRAMES より前の語、`cpu` と `sprites`・`split`・`nopresent`・`bare`、`bare` と `sprites`・`split`・`nopresent`、`interval` のない `sleep`。
- 標準エラーの行の順: セルの行、要約の行 (上の表)、`split` の切った数の行、`trace` の行。
- `sleep` は `lib` を変えずに書けた (`Std.Async` の `runLoop` と `after`)。
- 写した道 (`split`) が本物と同じ振る舞いかは、引数なしの回と、`total` の中央値・p99・超えた数を並べて判断し、大きく違えば分割の値は使わず「分からない」と書く。
- 引数の読みは純粋な関数 (`planOf : List String -> Maybe Plan`) で、`Main.cirka` の `test` が 29 個ある (引数なし、FRAMES だけ、Mac の 11 のセルを `trace` 付きで、断る引数、`interval` の次の目標と待ちの長さ、`sleep` の眠るミリ秒)。`tests/bench.rs` の `bench_bullet_hell_argument_tests` が `cirka test` を `bench/bullet-hell` に動かし、29 通って 0 失敗を求める (数は `BULLET_HELL_ARGUMENT_TESTS`。`test` を足し引きしたら直す)。
- 語の実行は `tests/bench.rs` の `bench_bullet_hell_runs_its_words` が CI で確かめる: `bench/bullet-hell` を `-O0 --runtime=debug` と `-O2 --runtime=release` で作り、どちらでも `3 cpu interval 50000 trace`・`3 cpu interval 50000 sleep`・`5 split interval 16667 trace`・`5 nopresent`・`5 split nopresent`・`5 bare`・`5 sprites 256`・`21 cpu interval 50000` を `CIRKA_LEAK_CHECK=1` で動かす。終了コード 0、標準出力が `expect` と同じ、リークと検証層の行がない、標準エラーの行の名前の順 (数は比べない。`over 8000` と `split` の切った数の行は除く)、時間の下限 (`3 cpu interval 50000` の 2 つは 100 ミリ秒、`21 cpu interval 50000` は 1000 ミリ秒) を見る。`interval` の spin (`IO` の `do` の末尾で自分を何十万回も呼ぶ) でスタックが伸びないこと、`split` の使用中の検査、`nopresent` で一度も提示せずに窓を閉じる後始末を、Mac の前に見るため。GPU を開く 5 つは、Vulkan の装置がなければ (`vulkan_missing`) 失敗にする。

Mac でのセルは 11 個: 引数なし・`sprites 256`・`sprites 512`・`split`・`interval 16667`・`split interval 16667`・`nopresent`・`bare`・`cpu`・`cpu interval 16667`・`interval 16667 sleep`。どれにも `trace` を付ける。600 フレームで全部のセルを 1 周し、それを 3 周する (温度や裏の処理の偏りを避ける)。3000 フレームの回は最後にまとめる。どの回も並べて書き、良い回だけを選ばない。

読み方 (測る前に決めた): p99 は 600 フレームでは上から 6 番目ほどの値で揺れるので、8000 を超えたフレームの数を 3 周の合計でも比べる。1 周だけの差は結論にしない。はっきりしない項目は「分からない」と書く。

## 修正

- [ ] 上の 1〜3 を測り、結果をこの票に書く
- [ ] 直し方と上限をレビューで決める
- [ ] 回帰の確かめ: Mac の `bullet_hell_bench` を `600` で 3 回以上、`3000` で 1 回動かし、どの回も `total` の p99 が 8000 以下

## メモ

- 2026-12-29 起票 (FEAT-0342 の U5c)。記録は git の外の `docs/artifacts/remote/mac/u5c-results/bullet_hell_bench.txt` (1 回目) と `docs/artifacts/remote/mac/u5c-logs/rebench-*.txt` (2〜6 回目)。
- 2026-12-29 測るだけの単位を始めた (上の「測り方」。レビューの決定: 分割は `lib` を変えずに bench の中で、`nopresent` のセル、spin の待ち、フレームごとの値)。直し方と上限は、Mac の結果を見てからレビューで決める。
- 2026-12-29 測るだけの単位を作った (上の「測り方」の表のとおり。`sleep` は書けた。引数の `test` は 29 個)。Mac での測りはこれから。
