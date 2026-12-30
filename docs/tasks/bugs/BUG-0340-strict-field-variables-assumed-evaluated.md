# BUG-0340: 変数をすべて評価済みとみなすため、正格なフィールドにサンクでありうる変数を持つ構築子の `let!` が、その変数を評価しなくなる (aCHC の `let !w = W x`。float-in・辞書の `let` の大域化・単純化器の既知の構築子)

- 状態: done
- 重大度: critical
- 発見箇所: BUG-0339 のレビュー (float-in の値の判定を、aCHC の仮引数で確かめた)
- 関連: BUG-0339, FEAT-0065, FEAT-0066, FEAT-0210, BUG-0032

## 現象

正格なフィールドを持つ構築子の `let!` (aCHC の bang の束縛 `let !w = W x`) で、`x` がサンクでありうる変数のとき、`x` が評価されなくなる。GHC は `let !w = W x` で `x` を評価し、`x` が `error "bad"` ならそこで止まる (終了コード 1)。aCHC は止まらずに続く。

- float-in: `w` を使わないと、`let!` を遅延の `let` にして束縛ごと捨てる。
- 辞書の `let` の大域化 (`float_dict_lets`): 辞書に至る `let` の鎖で、遅延に束縛した非値を正格なフィールドに持つ `let!` を大域変数に移す。大域変数は初めて使うときに評価されるので、評価の場所が変わり、使われなければ評価されない。
- 単純化器の既知の構築子 (3 つ目の場所。BUG-0339 のレビューで見つかった。この単位では直さない): `opt.rs` の `remember` は、遅延の `let w = W x` も `known` (既知の構築子) に入れる。その後の `case w of W y -> 3` は `known_scrut` で、`let! y = w` は `let_strict` の `evaluated_var` (2462 行付近) で、`x` を評価せずに消える。aCHC では `` g x = let w = W x in w `seq` 3 `` を `g (error "bad")` で呼ぶと、GHC は止まり、こちらは進む恐れがある (コードを読んだだけで、試験はまだない)。CirkaLang では、遅延の `let` に残るのは値だけなので起きない。

float-in と辞書の `let` は、コードを読んで判断した。直す前の木での赤は、試験を直す前の木に足した実行 (a58) で確かめる。

## 再現手順

- float-in: `tests/achc/diff/strict_bang_constructor_parameter.hs` (acdc188f)。`f` は別の引数で 2 回呼ばれ、インライン化されない大きさなので、`x` は仮引数のまま残る。2 回目の呼び出しが `error "bad"` を渡す。
- 辞書の `let`: core の単体テスト `float_dict_lets_keep_strict_constructors_of_lazy_variables` (4cc08c9c)。

```sh
cargo test --test achc -- --exact achc_diff
cargo test -p cirka-core --lib float_dict_lets_keep_strict_constructors_of_lazy_variables
```

## 期待される動作

GHC と同じく、`let !w = W x` が `W` の正格なフィールドの `x` を評価する。`strict_bang_constructor_parameter` の標準出力は 2 回目の呼び出しの 2 行目 (`two 3`) まで、終了コードは 1。

## 原因

どちらのパスも、`let!` の右辺が値 (構築が何も評価しない) かどうかを、変数をすべて評価済みとみなす判定 (`any_var`) で決めていた。

- CirkaLang では変数はすべて評価済みなので、この判定は正しい。
- aCHC では、仮引数や遅延の `let` の変数がサンクでありうる。`W x` は構築で `x` を評価するのに値とみなされ、遅延にされた (float-in) か、大域変数に移された (辞書の `let`)。

BUG-0339 の直し (23c8e29b) は、正格なフィールドの CAF を値から外したが、変数の扱いは変えなかった。

## 修正

- [x] 回帰テストを追加 (acdc188f の achc diff `strict_bang_constructor_parameter`、4cc08c9c の core `float_dict_lets_keep_strict_constructors_of_lazy_variables`)。直す前の赤 (a58) と、直した後の緑 (BUG-0339 の全体の実行 a59e = 実行 52613032249) を見た
- [x] 修正: float-in は評価済みと分かる変数だけを数える (b52c1ca2: `whnf_params` の仮引数 (FEAT-0066)、`let!`・`case` の束縛子、構築で計算したフィールドと newtype のフィールド、unboxed の束縛子、遅延に束縛した値)。辞書の `let` の大域化は、鎖の束縛のうち `let!` と、値の遅延の `let` だけを評価済みとする (c95684d9)。BUG-0339 の全体の実行 (a59e = 実行 52613032249) と IR の門 (a59d = 実行 52610591212) が通った
- [x] 3 つ目の場所 (単純化器の `known`): aCHC の差分の試験 (`` g x = let w = W x in w `seq` 3 `` を `g (error "bad")` で呼ぶ) と修正。試験は b697230d・bd13aa3d・7bd12d28 (core の単体テスト 12 と achc diff `strict_field_seq_known_constructor`)、修正は 5e1f5fb2 (遅延に束縛された構築子は値のときだけ `known` にする) と 8662904f (その `case`・`let!` を、計算する欄の `let!` で開く)。BUG-0339 が main に入った後の別の単位で、BUG-0338 の後に行う。BUG-0338 と U7a はこれを待たない

## メモ

- 2026-12-29 BUG-0339 のレビューで、aCHC の変数の場合を試験で確かめることになり、見つかった。直しが小さいので、レビューの許しのもとで BUG-0339 の枝で直した (b52c1ca2・acdc188f のコミットの印は [BUG-0339])。
- ほかに変数をすべて評価済みとみなす所 (正格化・先行評価・単純化器の浮上・`known_globals`) は、BUG-0339 の票に、変えない理由を書いた。単純化器の浮上は、外側のフィールドが遅延のとき、内側の構築子が 3 つ目の場所に入る。
- 3 つ目の場所のため、この票は BUG-0339 が main に入った後も `critical` のまま開けておく (2026-12-29 のレビューの決定)。
- CirkaLang の代償: 評価済みと分からない変数を計算するフィールドに持つ構築子の `let!` は、float-in で使う経路へ沈まずに `let!` のまま残る。辞書の `let` の鎖は、CirkaLang では正格に束縛するので変わらない。BUG-0339 の `ci-bench` と IR の門で確かめる。
- 2026-12-29 a58 (実行 52599584542、08151e9a = 直す前の木) で、achc diff の `strict_bang_constructor_parameter` は「-O2: output differs」(`+done two`) で赤、core の `float_dict_lets_keep_strict_constructors_of_lazy_variables` も赤だった。achc-diff は GHC 9.4.7 と 133 本を比べ、`GHC disagrees` は 0 件なので、期待出力は GHC と一致する。回帰テストの印は、BUG-0339 の全体の実行で緑を見たら付ける。
- 2026-12-29 BUG-0339 の全体の実行 (a59e、実行 52613032249) で、achc diff の `strict_bang_constructor_parameter` と core の `float_dict_lets_keep_strict_constructors_of_lazy_variables` は緑だった。achc-diff は GHC 9.4.7 と 133 本を比べ、食い違いは 0。3 つ目の場所の箱が残るので、この票は in-progress のままにする。
- 2026-12-30 3 つ目の場所を直した (枝 `fix/p5-b0340-known-constructors`。赤の試験 b697230d・bd13aa3d、修正 5e1f5fb2)。単純化器は、遅延に束縛した構築子を、値 (`Values::value`) のときだけ知っているもの (`known`) に記録する。赤の実行 (52650514112、木は bd13aa3d) で赤だったのは 4 つで、ほかに失敗はなかった:
  - cirka-core の単体 3 つ (181 通過・3 失敗): `case_of_a_lazy_constructor_keeps_the_force_of_its_strict_fields`・`case_of_a_lazy_constructor_packed_into_any_keeps_the_force_of_its_strict_fields`・`strict_binding_of_a_lazy_constructor_keeps_the_force_of_its_strict_fields`。
  - achc diff の `strict_field_seq_known_constructor` (-O2 だけ)。GHC と期待出力は `3` を出して `bad` で止まる (終了コード 1) が、直す前の aCHC は ``w `seq` 3`` の評価を落とし、`6` を出した。achc-diff は GHC 9.4.7 と 134 本を比べ、食い違いは 0。
  - `…_is_known` の 4 つ (`case_of_a_lazy_constructor_of_a_strict_variable_is_known`・`…_of_an_unboxed_variable_is_known`・`…_of_a_known_value_is_known`・`…_of_a_total_field_is_known`) は直す前から緑で、赤だった試験には数えない。直しで記録しすぎを減らしたとき、知ってよい形まで失わないことを見張る試験である。
- 2026-12-30 確認の実行 b340-check (52653318342、5e1f5fb2、shards は `lint,unit,achc-diff,achc-run,misc`) は緑だった: unit 1335 通過・0 失敗・1 無視、achc diff 134 件で GHC との違い 0、achc-run 64、misc 241 通過・9 無視、ICE 0。cirkalang-run と cirkalang-rest は入っていなかった。
- 2026-12-30 IR の門 b340-ir (52662506338、5e1f5fb2) を a59d (52610591212、a21f89c4。IR に関わるファイルは基点 7434869f と同一) と比べた (IRHASH の行だけを数える): 995 → 997、同じ 803、変わった 192 (CirkaLang の release 102・debug 86、aCHC の release 2・debug 2)、増えた 2 (`strict_field_seq_known_constructor` の release と debug)。変わった 192 の大きさの合計は 499,089,397 → 499,686,441 で、148 が大きくなった (bench/dense/sgemm +5.5%、dot +3.7%、lazy_stream +24.7% など)。サンクの合計は CirkaLang の release で 551 → 416、debug で 544 → 407。
  - 消えたサンク: foldl の複製の 189 個のうち 175 個 (ゲームの 7 本で、それぞれ 27 → 2) と、game_paced の `MkPacedRun` の 8 個。
  - 増えたサンク: 版ごとの合計で数えると、増えた release の版は 23 本 (うち 19 本は 0 から)。関数ごとに数えると (名前が変わっただけのものは同じ関数として数える)、27 本の版で 48 個 (`Data.String.grow$w$c`・`slice$w$c`・`appendRange$w$c`、Std.Net、Vulkan.Image、Linalg など)。
  - 読み (未確認): 直しは値でない遅延の構築子を既知と覚えないので、`let w = K x` と `case w` が残り、`x` が評価済みと分からない所では `w` がサンクになる。foldl の蓄えは `case` で束縛されて評価済みになり、その cons が値になった。
- 2026-12-30 レビューの決定: IR の門の条件 (サンクの増 0) を満たさないので、BUG-0340 は BUG-0339・BUG-0342 の統合から外す。直しは次の形に作り直す。`w = K x…` を評価することは、計算する欄を順に評価して組み立てることだけなので、`case w of K a -> body` は `let! a = x in body` と同じである。値でない遅延の構築子は別の表に覚え、`case w` (と `let! y = w`) で、計算する欄の評価済みと分からない atom を欄の順に `let!` で束縛してから開く。確認には cirkalang-run と cirkalang-rest を入れる。
- 2026-12-30 レビューの決定どおりに作り直した (赤の試験 7bd12d28、修正 8662904f。5e1f5fb2 の `remember` の `strict || self.value(r)` は残す)。値でない遅延の構築子は `known` ではなく新しい表 `unevaluated` に覚え (`Any` への詰め込みと、自分の型への cast も)、`case w`・`case (cast a T)`・`let! y = w`・`let! y = cast a T` で、計算する欄のうち評価済みと分からない atom を欄の順に `let! u = x` で束縛してから開く (`force_fields`・`open_unevaluated`)。`w` を `known` に置くのは選んだ枝 (と `let!` の残り) の中だけ。`w` か欄の変数が線形 (か消去) のときは開かず、5e1f5fb2 と同じく `case` を残す。新しい試験 5 つのうち、線形の試験は直す前から緑の見込み、ほかの 4 つは 891886d1 で赤の見込み (`let w`/`let! w = W t1` と `case` が残り、`let! u = t1` がない)。実行はまだで、確認には cirkalang-run・cirkalang-rest と IR の門を入れる。
- 2026-12-30 新しい試験の赤の実行 b340r-red (52681607307、7bd12d28、`lint,unit`) は予定どおり赤だった。unit は 1336 通過・4 失敗・1 無視 (libtest の要約の行の合計)。落ちたのは新しい試験の 4 つだけで、どれも構築子 (`con W`、2 欄の試験では `con W2`) が Core に残っていないことを見る assert で落ちた (tests.rs の 1180・1200・1219・1236 行。出た Core には、どれも `(con W` が 2 か所あった)。試験 1 は選択肢を `_ -> 3`・`W y -> 3` の順に試し、`_ -> 3` の回で止まったので、`W y -> 3` の回の赤は見えていない (`case w` を開く道は同じなので、流し直さない)。試験 5 (線形の変数で Core Lint を通る) と、前からの単体 7 つは緑だった。前からの achc diff の試験 `strict_field_seq_known_constructor` はこの実行に入っていないので、b340r-check で見る。
- 2026-12-30 確認の実行 b340r-check (52682638900、2485b0ad、`lint,unit,achc-diff,achc-run,cirkalang-run,cirkalang-rest,misc`) は緑だった。unit は 1340 通過・0 失敗・1 無視で、BUG-0340 の単体 12 個 (新しい 5 個と前からの 7 個) はどれも ok だった (libtest の行)。枝の元の木 (7434869f) の全体の実行 b339-full (52613032249) と比べると、unit は 1328 → 1340 (変わったのは cirka_core の 177 → 189 だけ)、achc-diff は 133 → 134 (`strict_field_seq_known_constructor`。GHC との比較も 134) で、ほかの suite の件数は同じだった。panic と ICE の行は 0。
- 2026-12-30 IR の門 b340r-ir (52687414127、2485b0ad) を a59d (52610591212) と比べた (IRHASH・IRTHUNKS・IRTHUNKFN の行で数えた)。
  - 版は 995 → 997 (足したのは `strict_field_seq_known_constructor` の 2 版で、サンクは 12 個ずつ)。同じ版は 857、変わった版は 138 (cirka の release 68・debug 65・tsan 1、aCHC の release 2・debug 2)。変わった 138 版は、どれも最初の直し (5e1f5fb2) でも変わった版である。
  - サンクの増えた版は 0。関数ごとに数えても (名前が変わっただけのものは同じ関数として)、増えた関数は 0。CirkaLang のサンクの合計は release 551 → 361、debug 544 → 354 (最初の直しは 416・407)。release の減り 190 個は、foldl の複製 5 つの関数 (189 → 7) と game_paced の `Main.main$init` (8 → 0) の分である。
  - foldl の複製のサンク (ゲームの 7 本の release で、a59d で 27 個ずつあった関数を同じ名前で数えた) は 189 → 7 (1 本に 1 個ずつ。最初の直しは 14)。ほかの foldl の複製にはサンクがない。
  - 大きさ: 変わった版の合計は 473,339,957 → 472,850,354 で、大きくなったのは 62 版、小さくなったのは 76 版。最初の直しで大きくなった sgemm (+5.52%)・dot (+3.68%) は、hash が a59d と同じに戻った。lazy_stream は release で +13.27% (最初の直しは +24.68%)、debug で +6.00% (同じく +12.08%) で、サンクは 10 のまま (最初の直しは 11)。次は io_after_case の +3.56% で、net_http の 7 本は release で 1 本あたり約 100.56 KB、debug で約 8.01 KB 大きくなった。大きくなった 62 版のうち 60 版は、最初の直しより小さい (例外は vec の release・debug と game_layers の debug)。
  - 大きくなった理由は確認中 (レビューの決定: 統合の全体の実行と並べて、`tests/ir_hashes.rs` の `ir_text` で net_http_transport・lazy_stream・vec の IR を a59d の木 (7434869f) とこの木 (2485b0ad) で取り、`define` ごとの大きさを比べる。main に入れるのは、その結論の後)。
- 2026-12-30 統合の木 b6b0fe22 (main 9f76cffe + この票 16cf94b5 + FEAT-0344 U7a 31a7137e) の全体の実行 52691766529 は緑。木 69d1bd85 は実行の head 2394cbe3 の木と同じ。GHC との比較は 207 件 (各組のログの `compared N with GHC` の和)、ICE らしい行は 0。main の最後の全体の実行 (52673138333) と比べて、unit の `cirka_core` が 177 → 189 (この票の単体テスト 12)、achc-diff が 133 → 134 (`strict_field_seq_known_constructor.hs`)。
- 2026-12-30 統合の木の IR の門 52691869424 を main の IR (52673228472) と比べた (IRHASH・IRTHUNKS・IRTHUNKFN の行): サンクの増えた版は 0、CirkaLang のサンクは release 534 → 352・debug 527 → 345、foldl の複製のサンクは 189 → 7。変わった 120 版のうち、元の版が切り替えで変わっていない 71 版は、この票の門 (52687414127) と同じ hash。main に入れた後の IR の門の基準は 52691869424。
- 2026-12-30 大きくなった理由 (`ir_text` で net_http_transport・lazy_stream・vec の IR を 7434869f と 2485b0ad で取って比べた。復号した文は、どれも門の `IRHASH` の長さと FNV-1a 64 に一致): 強制の追加は 0、複製・インライン展開は 0 バイトで、増えたのは参照数と箱のコードだった。net_http_transport (release +100,573) は、使われない `let!` (強制の命令にならない) のために欄の値 2 つを CPS の奥まで運ぶ。lazy_stream (+25,608) と vec (+7,377) は、worker/wrapper が箱をほどかずに渡す。大きさを戻す仕事は BUG-0344 で行う。
- 2026-12-30 レビューの判定 (合格) の後、main を 9f76cffe → b6b0fe22 に早送りして push した (BUG-0343 の票 be8463cc と一緒に)。
