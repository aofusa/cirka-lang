# FEAT-0307: v0.1.0 構文: 健全性の修正・ライブラリとテストの v2 への移行・v0.1.0 への版上げ (Phase 1-4)

- 状態: done
- トラック: 第二段階
- マイルストーン: P2 第二段階 (CirkaLang v0.1.0 以降)
- 優先度: P1
- 依存: FEAT-0303, FEAT-0306
- 設計: [12-cirkalang.md](../../design/12-cirkalang.md) §9.1, [13-verification.md](../../design/13-verification.md), ADR-151

## 概要

v0.1.0 の AI-First 構文 (FEAT-0303) の 4 段目で、最後の段。既定の構文を v2 にして CirkaLang を v0.1.0 に上げる。その前に、
Phase 1-3 で見つけた洗練型の健全性の穴を塞ぎ、§9.1 の残りの未決事項を確定する。標準ライブラリ・ベンチ・主なテストを v2 の構文に
書き換え、legacy の構文のテストは互換の確認として残す。

Phase 1-3 のレビュー (Antigravity) の Phase 1-4 の指示に従う。

## 作業内容

- [x] 項目 1: 洗練型の健全性の穴を塞ぐ
      (根拠: 上の 6 つの項目の根拠。メモ「項目 1・2: 未決事項 28・30 と BUG-0114」「項目 1・2: 未決事項 25・29」)
  - [x] BUG-0080: データ型と `IO` の型の引数の中の洗練型を、変位に沿って比べる (共変の位置で洗練を忘れるのは通し、足すのは
        E1200 にして要素ごとの検査を案内する。反変と不変の位置は厳密に比べる)。関数の結果の洗練から解いたメタ変数も含める
        (根拠: BUG-0080 のチケット「修正」と 677ccba・62d8731・da34a86。ADR-170。回帰テストは `fail/refine/data_argument_refinements{,_v2}`・`verify/*/data_argument_results{,_v2}` など)
  - [x] BUG-0081: トレイトで多相な関数を洗練型で具体化したとき、結果を洗練された値と見なさない (§9.1 の未決事項 28・30)
        (根拠: BUG-0081 のチケット「修正」と 87f9888・2de5b5c・459c65f。ADR-172。メモ「未決事項 28・30」。限界は `fail/refine/base_only_invariant{,_v2}`)
  - [x] BUG-0082: 洗練の探索 (検査・仮定・強制子・厳密な単一化) のすべてで型の別名を展開する (未決事項 31)
        (根拠: BUG-0082 のチケット「修正」と 680a418。ADR-171。回帰テストは `fail/refine/refinement_aliases{,_v2}`・`verify/pass/refinement_aliases{,_v2}`)
  - [x] BUG-0072: 未決事項 19 の確定とあわせて直す
        (根拠: 0c88ea5・96598aa。ADR-177。メモ「未決事項 19・8」)
  - [x] BUG-0073・BUG-0075: 局所的に直せるなら直す。大きければ v0.1.X に送り、`spec-v0.1.0.md` の対象外とこのメモに書く
        (根拠: BUG-0073 は 9966512・4040829・b64495f、BUG-0075 は aefc9d3・e79d2b6 で直した。BUG-0073 (d) は未決事項 26 と合わせて v0.1.X に送り、spec-v0.1.0.md §11 に書いた。ADR-176。メモ「未決事項 25・29」)
  - [x] 証明済みのコードと `--contracts=off` のコードの MIR と LLVM IR に実行時のコストが増えないことを回帰テストで確かめる
        (根拠: `cirkalang_refined_values_cost_nothing` に `erased_args` などを加え、`cirkalang_preconditions_cost_nothing`・`cirkalang_proofs_remove_checks` も拡張した。メモ「BUG-0075」)
- [x] 項目 2: §9.1 の未決事項 8・9・10・12・19・22・23・25・27〜32・34・35 と FEAT-0300 のメモ (BUG-0050 の終了コード) を確定し、
      ADR の表と §9.1 に記録する。18・26・33 は v0.1.X に送り、`spec-v0.1.0.md` の対象外に書く
      (根拠: ADR-151〜ADR-179 (00-overview.md)、12-cirkalang.md §9.1 の設計判断 34〜45、spec-v0.1.0.md §10・§11)
- [x] 項目 3: v2 への移行と既定の切替
  - [x] 標準ライブラリ (28 ファイル) を v2 に書き換える。`vulkan/Vulkan/Sys.cirka` は `cirka bindgen --syntax=v2` で作り直し、
        legacy の版と宣言と型が一致することを確かめる。残りは `cirka fmt --to-v2` で変換する。`LIBRARY_SYNTAX` を v2 にする
        (根拠: 625295b。メモ「項目 3: ライブラリの v2 移行」。`Vulkan/Sys.cirka` は 30,826 行、宣言と型の一致は `bindgen_system_headers`)
  - [x] 既定の構文 (`Syntax::DEFAULT`) を v2 にする。`cirka.toml` の `edition = "0.1.0"` と `syntax = "legacy"` を確かめる (根拠: c7ded8c (M3)、0a92550 (V1、`edition = "0.1.0"` の検査と案内)。下の「既定の構文の切り替え (M3)」)
  - [x] ベンチ (13 題材) を v2 に書き換え、出力の一致と `main` との `-O2` の LLVM IR を比べる
        (根拠: 7e20677 の 13 題材のゲート (bench-report.md「CirkaLang v0.1.0」)で、時間を測った行は出力が `main` と一致し、`-O2` の LLVM IR の差分が 0 行。http-server は要求/s だけを比べた)
  - [x] legacy のテストは legacy の構文の明示で残し、主なテストとパッケージのテストを v2 に移す (根拠: 下の「テストの変換 (M4)」)
- [x] 項目 4: 版を 0.1.0 に上げる。`spec-v0.1.0.md`、`tests/workspace.rs`、`CHANGELOG.md`、`bench-report.md`、チケットの同期
- [x] 項目 5: 性能
  - [x] BUG-0111・BUG-0112・BUG-0113 を評価し、安全で効果の大きいものは直して前後を計測する
        (根拠: BUG-0111 は e9c36de で直し、前後を計測した (メモ「BUG-0111」)。BUG-0112・BUG-0113 は直さず v0.1.X に送った (メモ「項目 5: BUG-0112・BUG-0113 の評価」))
  - [x] 13 題材の `-O2` のベンチ (Docker のリリースビルドで `main` と交互に 3 回以上)。対 `main` の時間の比 ≤ 1.05
        (超えた題材は LLVM IR の差分 0 行か callgrind の命令数の比 ≤ 1.02 で示す)、G3 の維持、出力の一致とリーク 0
        (根拠: 7e20677 の 13 題材のゲート (bench-report.md「CirkaLang v0.1.0」)。6 回の交互で、時間の比の最大は 1.322 (string-split) で、1.05 を超えた 4 題材は IR の差分 0 行・callgrind の比 1.0000〜1.0002 で通った。G3 は 13 題材すべてで満たした (届かなかった 4 行は 12 回の再計測で満たした)。出力は一致、リークは 0。計測中、ほかの VM が動いていた (時間の比にはばらつきが乗る)。最後のコミット bb451a2 との差は推敲器だけで、671 件の比較で生成物は同じ)
  - [x] v2 で作り直した `Vulkan/Sys.cirka` (約 2 万行) の `cirka check` (none / use) を `main` と比べる (≤ 1.10)。
        `cirka fmt --check` の時間とピーク RSS を記録する (未決事項 32 の根拠)
        (根拠: bb451a2 で none 1.070・use 1.025 (限度 1.10)、use の callgrind 1.026。最初の計測 (7e20677) は use 1.177 で落ち、BUG-0126 で直した。`cirka fmt --check` は 1.359 秒、ピーク RSS 79 MB。bench-report.md「`Vulkan/Sys.cirka` のゲート」)

## 受け入れ条件

- [x] BUG-0080・0081・0082 の回帰テスト (legacy と v2、`verify` と `check`) で誤りが拒否され、正しい共変の忘却が通る
      (根拠: 3 つのチケットの「回帰テストを追加」。legacy と v2 の両方、`verify` と `check`)
- [x] 標準ライブラリ・ベンチ・主なテストが v2 で書かれて `cirka fmt --check` を通り、既定の構文が v2 になっている
      (根拠: `cirkalang_library_is_formatted`・`cirkalang_fmt_v2_bench_sources`・`cirkalang_fmt_v2_sources` が CI の run 51035248357 (7e20677、試験の 9 ジョブを含む全 13 ジョブが成功。cargo のテスト 1007・ハーネス 2466 件、失敗 0) で通る。既定は c7ded8c (M3))
- [x] legacy の構文のテストが、legacy の明示で変わらず通る
      (根拠: M4 で残した legacy のソース 152 が `-- syntax: legacy` の印で CI の run 51035248357 (7e20677、試験の 9 ジョブを含む全 13 ジョブが成功。cargo のテスト 1007・ハーネス 2466 件、失敗 0) で通る)
- [x] `cirka --version` が `CirkaLang v0.1.0` を表示し、`spec-v0.1.0.md` が `tests/workspace.rs` の検査を通る
      (根拠: `tests/workspace.rs` の `versions` (`starts_with("CirkaLang v0.1.")`) と仕様の検査が CI の run 51035248357 (7e20677、試験の 9 ジョブを含む全 13 ジョブが成功。cargo のテスト 1007・ハーネス 2466 件、失敗 0) で通る。版上げは 0a92550 (V1))
- [x] 13 題材のベンチのゲートと `Vulkan/Sys.cirka` のゲートを通る
      (根拠: 13 題材はすべて通った (時間の比の最大 1.322 は IR の差分 0 行で通過)。Vulkan は none 1.070・use 1.025 で ≤ 1.10。bench-report.md「CirkaLang v0.1.0」)
- [x] テストを追加し `scripts/ci.sh` が通る
      (根拠 (最終): GitHub CI の run 51152652665 (bb451a2、全ジョブが成功。ハーネス 2466 件が成功・失敗 0・スキップ 15、cargo のテスト 1016 件が成功・失敗 0・無視 4)。7e20677 は下のとおり。`scripts/ci.sh` の段階を分けた GitHub CI (FEAT-1036。ローカルの Docker と件数が一致することを確かめて切り替えた) の CI の run 51035248357 (7e20677、試験の 9 ジョブを含む全 13 ジョブが成功。cargo のテスト 1007・ハーネス 2466 件、失敗 0)。fmt・clippy、TSan・Vulkan・OpenBLAS・Z3 の試験が走った)

## メモ

### 項目 1・2: 未決事項 28・30 と BUG-0114 (Lane S)

Unit S2 で BUG-0081 (未決事項 28・30) と BUG-0114 を直した。規則・診断・テストの詳細は各チケットの「修正」。

- **未決事項 28 (BUG-0081)**: トレイトの制約の型にある未解決のメタ変数は、関数を適用する所で「基の型だけを取る」
  (`Metas::base_only`)。洗練型では解かず (別名も展開して探す)、期待する側では共変に忘れてよい洗練を落として解き、不変・反変な
  位置で洗練型と比べると不一致。解の中のメタ変数にも伝わる。`Send` を除くすべてのトレイトの制約に当てはまり、`maximum`・
  `sort` のような制約のある関数の結果は洗練を持たない (洗練が要る所で義務になる)。整数リテラルの型の `Num` の目標が
  メタ変数のために保留になるとき (`check_int`) も同じ印を付ける (決定にない追加。同じ理由で、目標の型は基の型)。
  - **決定からの逸脱 (Unit S2 のレビュー)**: `Send` には印を付けない。`Send` はインスタンスで選ばず型の構造から決まり
    (spec-v0.0.5.md §1.1)、メソッドもないので、洗練を検査しない値を作らない。印を付けると `newMVar`・`newChan`・`newMutex`・
    `spawn` を洗練型で使えなかった (`MVar` などは不変なので E1200)。`Unbox` は印を付けたまま (`zeros` がどの要素型の配列も
    作るので、外すと健全でない)。
  - 洗練を落とせない所 (不変な型の引数、値の型を洗練のある型と比べる所) では E1200 になる (`Cell nz`・`UArray nz`・
    `Either nz Int` の `do`・`Eff (State nz :: es)`)。v0.1.0 の既知の限界として `fail/refine/base_only_invariant{,_v2}`
    に固定した (BUG-0081 の限界)。
- **未決事項 30**: 基の型の既定のまま。関数の値の洗練だけが解く型の変数が base-only なら、既定は洗練をすべて落とした型
  (`trait_goal_on` を置き換えた)。`both (divNZ 10) (\d => d * 2) 5` (`a` は既定で `Int`) と `sumBoth (divNZ 10) (\d => d * 2)
  5` (`a` はラムダの結果 `d * 2 : Int` から `Int`) は `verify` で E0501、`check` で実行時の検査、束縛子に注釈すれば通る。
- **BUG-0114**: 洗練はインスタンスの解決に関わらない。インスタンスを選ぶ型 (`impl` の頭と制約、型に書いた制約 (`Has` も)、
  スーパートレイト) の洗練は E1263 (「a refined type cannot choose an instance」)。小文字の名前の型の別名は関数の本体と一緒に
  推敲されるので、宣言の所の検査は推敲の最後に行う。使う所では、明示の引数で渡した型と、制約より前の明示の引数で解けた
  メタ変数と、整数リテラルの型が目標に洗練を残しうるので、探索が基の型の実装を見つけた所で同じ E1263 にする (実装の
  ない目標は今までどおり E1253 や型の不一致。適用した大域の型に書いた制約の洗練は宣言の所で報告済みなので繰り返さない)。
  洗練は、引数として渡した型の関数の本体の中も探す (`Wrap nzOf`。Unit S2 のレビューで見つかった、0 で除算する穴)。
  `search`・`head_key`・`impl_key`・`match_val`・`effect_rel`・`overlaps` は変えていない (どこにも洗練が残らない)。洗練の層で照合すること (受け取るだけのトレイトでは洗練を保つ) は v0.1.X に送る
  (`spec-v0.1.0.md` の対象外)。型の別名は `impl` の頭とスーパートレイトにもともと書けない (E1121)。
- **spec-v0.1.0.md への反映 (主セッション)**: §4.8 の「トレイトの制約と洗練」に、保留になる整数リテラルの `Num` の目標にも
  付けることと E1263 の規則 (上の位置と、使う所の検査) を足す。診断コードの表に E1263 を足す。対象外に「洗練の層での
  インスタンスの照合 (v0.1.X)」を足す。
- 作業中に BUG-0115 (引数より先に推敲するラムダの仮引数が基の型になる。S2 の変更の前から) を起票した。
- Unit S2 のレビューの修正中に BUG-0116 (引数が育つ型の計算の無限ループが E1220 にならず止まらない。推定では、評価器が
  展開のたびに引数を深く写すので、燃料を使い切るまでの仕事が燃料の二乗になる。その写しは S2 の変更の前からある) を起票した。
- **Lane D との合流 (Unit S2 のレビュー)**: Lane D で `Elab::show` が `show(at, cx, v)` に、`tt::print_term` が `Notation`
  を取るように変わった。S2 の新しいコードのうち、`refined_instances.rs` の `self.show(cx, …)` (6 か所。どれも位置 `at`・
  `span` が手元にある) と、単体テストの `implicit_arg_of` の `print_term` を合流の時に直す。E1200 の注記
  (`coerce.rs` の `base_only_note`) はレビューの修正で型を表示しなくなった (トレイトと適用した大域の名前だけ) ので、
  位置も記法も要らない。合流の後、S2 の v2 の期待出力 (`fail/refine/*_v2.stderr` の洗練の表示 `{d : Int | d /= 0}`) を
  v2 の記法で bless し直す (未決事項 34)。

### 項目 1・2: 未決事項 25・29 (Lane S)

Unit S3 で未決事項 25・29 を確定して実装し、BUG-0075・BUG-0073・BUG-0121 を直した。診断とテストの詳細は各チケットの「修正」。

- **未決事項 29 (採用)**: 局所的な関数の変数 (引数で受けた関数) を頭とする適用の結果は、大域の関数と同じく、具体化した結果の
  型の洗練を持つと仮定する (`g : Int -> {r : Int | r > 0}` の `divNZ 100 (g x)`・`let y = g x`・`g x + 1` が通る。
  `Tr::stand_in` が変数の型 (`Facts::var_types`) から結果の洗練を作る)。関数を渡す所では、ADR-157 の強制子の義務が結果の
  洗練を課す (`apply neg 5` は「cannot prove the refinement of the result of `Main.neg`」)。テストは
  `verify/pass/function_results{,_v2}` と `verify/fail/function_results{,_v2}`。
  - **決定からの逸脱**: 仮定するのは、値が実行時に計算される所の呼び出し (実行されるコードの印で、適用の前で検査する消去
    される引数・型・述語・測度の中でない値の、消去されない引数の位置。`Tr::run_time_calls`) だけ。計算されない呼び出しは、
    関数が止まらないかもしれないので仮定しない (大域の関数は消去される値の中では全域でなければならない (BUG-0033) が、
    変数はそう分からない。実行時の関数の変数を消去される位置で適用すること自体は、もともと E0507)。
  - **決定からの逸脱 (頭の範囲)**: 決定は「局所的な変数、または型が分かる頭」だったが、実装は頭が変数 (`Head::Var`) の適用だけ
    (`Tr::stand_in`)。射影や `case` の結果を関数として適用したものは、洗練を仮定しない (仮定しないだけで、健全さには響かない)。
    型が分かる頭への拡張は v0.1.X。
  - **健全さの前提 (ADR にする)**: 仮定が健全なのは、関数の値がどれも作られた所で検査されるから。その所は、ラムダの結果の印、
    ADR-157 の強制子 (`apply neg 5`)、ADR-158 の厳密な比較 (BUG-0080・0081・0082 の修正で、データ型・`IO` の引数や別名を
    通した洗練の追加は E1200)、`impl` の変数の種の洗練の E1263 (関数の型の種も `refined_anywhere` の Pi の場合で拒否する)、
    単一化で解いた暗黙の引数の洗練の検査 (BUG-0117) である。このうち一つでも欠けると、関数の変数の結果が洗練を持たない
    ことがありうる。`--contracts=check` の実行時の検査が走らない所は、強制子の検査が走る所なので、`check` でも成り立つ
    (`contracts/function_results_check{,_v2}` が、`apply neg 5` で `neg` の結果の検査が実行時に失敗して終了コード 1 になる
    ことを、インタプリタとネイティブで固定する)。
- **未決事項 25 (採用、Unit S3 のレビューで狭めた)**: `decreasing` と、測度を探す `Int`・`Nat` の仮引数の検査は、まず
  今までどおり (経路の条件だけで) 調べ、それで示せなければ、関数の仮引数の洗練 (前提条件を含む。`Facts::param_types` の
  部分集合型の層) を仮定してもう一度調べる。仮定するのは、すべての再帰呼び出しの引数が同じ仮定と経路の条件の下でその洗練を
  持つことも示せたときだけ (`measure::meets`)。そうすれば、最初の呼び出し (示すか、実行時に関数が走る前に検査する。検査が
  走らない所では BUG-0075 の修正で E0501) から帰納的に、どの呼び出しの仮引数も洗練を持つ。示せなければ、仮定しないときの
  失敗をそのまま報告する。
  - **理由 (Unit S3 のレビューの指摘 A2)**: Unit S3 は自己呼び出しの所で束縛子が教えること (`Walker::assumed`) をすべて仮定
    したが、それを満たすとは限らない再帰呼び出しが二つあった。(a) 暗黙の仮引数の洗練は、単一化で解いた引数で検査されなかった
    (BUG-0117。`spin : {0 n : {x : Int | x >= 0}} -> Is n -> (k : {y : Int | y == n}) -> Void` の `spin (is (k - 1)) (k - 1)`)。
    (b) `--contracts=check` では再帰呼び出しの引数の印が W0507 (実行時の検査) で済むが、証明として使う関数 (結果が `Void` や
    等式、E0506) や消去される所で使う関数は実行されないので、その検査は走らない (`boom n = boom (n - 1)` が `n >= 0` の下で
    全域になり、`absurd (boom 5)` が偽の証明になった)。どちらも Unit S3 より前は E0506 だった。W0503 (決められない義務) も
    (b) と同じ。再帰呼び出しで洗練を示すことを測度の検査に含めたので、契約の様式にも BUG-0117 にもよらず健全になる。
    局所的な束縛子 (`let`・パターンの変数) の洗練は仮定しない (`check` では本体の中の W0507 の検査も走らないことがある)。
  - **未決事項 29 への影響**: 同じ穴は、仮定が実行時に計算される呼び出しに限られる未決事項 29 には当たらない (呼び出しが
    実行されるなら、関数の値を作った所の強制子の検査も走る)。単一化で解く関数の型の暗黙の仮引数は本体で名前を使えず、種の
    内側の洗練は BUG-0117 で E1264 になった。
  - テストは `verify/pass/measure_preconditions{,_v2}`、`verify/fail/measure_preconditions{,_v2}` と
    `verify/fail/measure_recursive_calls{,_v2}` (`fall` が E0502、`boom`・`spin` が E0506。`check` でも同じこと、
    `cirkalang_measures_need_recursive_calls_to_meet_refinements`)。
  - 調べたが穴でなかったこと: `--contracts=check` で結果の洗練を W0507 で検査するだけの関数 (`lem : (x : Int) -> {u : () |
    x > 0}`、`lem x = ()`) を消去される `let 0 p = lem x` で使っても、呼び出し側はその洗練を仮定しない (`divNZ 100 x` は
    W0507 の検査になり、`x = 0` で止まる)。
  - **注意点 (ADR・§9.1・CHANGELOG に書く)**: 健全さの議論は「呼び出しはどれも前提条件を示すか実行時に検査する」ことに頼る。
    次の二つはその外にある。(1) `--contracts=off` は契約を使わない選択なので、測度が前提条件の下でだけ減る `total` な関数は、
    前提条件を破る入力で止まらないことがある。つまり `total` の意味は「前提条件を満たす入力で停止する」になる。(2) 型の中や
    消去される所で、そのような関数の呼び出しをコンパイル時に正規化するとき、止まるのは燃料だけ (E1220)。引数が育つ呼び出しは
    燃料を使い切るまで遅いことがある (BUG-0116)。
  - **CHANGELOG (v0.1.0) に書くこと**: 前提条件 (`requires`) や仮引数の部分集合型があれば成り立つ測度で停止を示す `total` な
    関数を、legacy の構文でも受け付けるようになった (以前は E0502)。受け付けるプログラムが増えるだけで、以前に通った
    プログラムの意味は変わらない。
    加えて、`total` は「前提条件を満たす入力で停止する」の意味になったことを書く。
  - 反例の SMT の変数名: 同じ名前の変数がいくつかあるとき、最初の (いちばん低いレベルの、仮引数の) 変数は名前をそのまま
    使う (`smt_names`。以前はすべてに `$レベル` を付けた。legacy の `requires n >= 0` では再帰呼び出しの印の述語が `n` を
    束縛するので、測度の反例が `n$0 = 0` になった)。
- **BUG-0075**: 印 (`RefineSite`) の「決して走らない」(`erased`) と「適用の消去される引数そのもの」(新しい `hoist`) を分けた。
  `--contracts=check` と決められない義務 (W0503) では、示せない `hoist` の印を適用の前の正格な `let` で検査し、その述語と値は
  消去される変数を使えない (E0501)。走らない印は W0507 ではなく E0501「… cannot be checked at run time: the value is
  erased」(案内付き)。証明済みのコードと `--contracts=off` の MIR と LLVM IR は洗練のない版と同じ
  (`cirkalang_refined_values_cost_nothing` に `erased_args` を加えた)。
- **BUG-0073**: (a) トレイトのメソッドの `ensures` の E1121 の後の E1200 をなくした (`infer_lam` が、誤りの出た本体の結果の
  メタ変数を誤りの値に解く)。(b) legacy の `effect` の操作の `requires` は v2 と同じ E1008。(c) primitive だけのメソッドの
  洗練は関数の契約と同じく働く (呼び出しの義務・実装の仮定・結果の義務) ことを run/v010 と verify のテストで固定した。
  (d) 関数やトレイトのメソッドを使うメソッドの洗練は E1121 のまま、未決事項 26 と合わせて v0.1.X に送る (`spec-v0.1.0.md`
  の対象外)。
- **BUG-0121**: `impl` の変数の種の洗練は E1263 (ラベル「a refinement in the type of a variable of an `impl`」)。型の別名と
  型の関数は、もともと変数の種に書けない (E1121)。使う所で種の洗練を証明すること (前提条件と同じ扱い) は v0.1.X。
- **Unit S3 のレビューの修正 (健全性)**:
  - BUG-0075 の残り (指摘 A1): 頭が強制子を付けた関数の値の適用でも、消去される引数の検査を適用の前に出す (BUG-0075 の「修正」)。
  - BUG-0117 (指摘 A3 = B1) を起票して直した: 単一化で解いた暗黙の引数の種の洗練を、明示的な引数と同じく印で証明・検査
    する。種の内側の洗練は E1264「a refinement inside the type of an implicit parameter is not checked」。
  - SMT の名前 (指摘 A5): 不透明な値と代わりの変数の名前を `~t3`・`~v90000` にした (`INTERNAL`)。以前の `t$3` は、レベル 3 で
    束縛し直した変数 `t` の名前と同じ SMT の定数になり、`t /= 0` から `g 3 /= 0` が示せた (`verify/fail/shadowed_opaques{,_v2}`。
    以前は通って 0 で除算した)。
  - E1263 と洗練のあるデータ型の仮引数 (指摘 A4): 直さない。`data Pos (n : {x : Int | x > 0})` の上の `impl` は今は書けない
    (`impl {n : {x : Int | x > 0}} -> …` は E1263、`impl {n : Int} -> …` は頭の印が示せず E0501)。`impl` の変数の値は
    インスタンスを選ぶ型から照合で決まり、使う所で種の洗練を示す仕組みがない (BUG-0121 の決定。v0.1.X で、使う所の証明か
    洗練の層での照合と一緒に)。今のコーパスに洗練のあるデータ型の仮引数はない。
  - E1264 を診断コードの表に足す (主セッション、spec-v0.1.0.md)。
- **Lane D との合流 (Unit S3)**: (1) `docs/tasks/bugs/BUG-0121-*.md` は Lane D (da78756、状態 `todo`) と S3 (状態 `done`、
  「修正」あり) の両方にある (add/add の衝突)。S3 の版を取り、Lane D の起票の記述 (「発見」の経緯) のうち足りないものを
  足す。(2) `Elab::show` が `show(at, cx, v)` になるので、S3 の新しいコードの `self.show(cx, …)` を直す。(3) `impl` の変数の
  種の洗練を表示する E1263 (`refined_impl_vars_v2.stderr`) と、`verify/fail/function_results_v2.stderr` (v2 のファイルだが、
  強制子の注記が型を legacy の記法 `Int -> {r : Int | r > 0}` で表示する) の洗練の表示を、v2 の記法で bless し直す
  (S2 の `fail/refine/*_v2.stderr` と同じ、未決事項 34)。`fail/refine/*_v2.stderr` の glob に入らないのは後者だけ。
- **spec-v0.1.0.md への反映 (主セッション)**: 未決事項 25・29 の規則 (上の範囲で)、消去される引数の洗練の検査の位置と
  E0501 の新しい文言 (§4.3 の `--contracts=check`)、E1263 の位置に `impl` の変数の種を加えること、legacy の `effect` の
  操作の `requires` の E1008、対象外に「関数やトレイトのメソッドを使うトレイトのメソッドの洗練 (未決事項 26)」と「`impl` の
  変数の種の洗練の証明」を足す。

### 項目 2: 未決事項 19・8 (Lane D)

ADR の行と §9.1 の設計判断の番号は後の文書の作業で付ける。下はその元になる決定と実装。

**未決事項 19 (確定、BUG-0072 を含む)**

- (ii) B1: v2 の `impl` の角括弧の `implicit` は、関数の `implicit` と同じく多重度 0 (種によらない)。メソッドが実行時に使う
  変数は `many n : K` と宣言する。`impl` の中では `implicit` と `erased` は同じ意味になる (`cirka fmt` は書いたとおりに残す)。
  §9.1 の設計判断 5 (「`impl` の `implicit` の多重度は legacy と同じく種による」) と設計判断 21 (`impl` の角括弧は
  `erased x : _` と書く。`implicit` と同じ意味になったので、どちらでもよい) は文書の作業で改める。
  - 実装: 名前解決 (`cirkalang-resolve` の `impl_head_v2`) が v2 のモジュールの `impl` の変数に多重度を与える
    (`rast::ImplVar::mult`、`implicit` は `Some(Zero)`)。AST の `ast::ImplVar::mult` は `implicit` では `None` のままなので、
    `cirka fmt` は `implicit` を書き戻す。推敲器 (`impl_sig`) は宣言した多重度をそのまま使う。`deriving` が宣言する変数 (種が
    ない) は両方の構文で `None` のままで、推敲器が 0 にする (従来どおり)。
  - legacy は種による規則 (spec-v0.0.6.md §1.2) のまま。種を書いた変数 (`impl {n : K} ->`) は、頭を検査した後に解けた種で
    決める: 種 (`Type`・`LType`・それで終わる関数の種)・前の変数・まだ解けないメタ変数なら 0、値の型なら ω。頭が束縛する
    変数は 0。BUG-0072 (種 `_` の変数が型でも ω になった) はこれで直した。
  - 案内: メソッドが消去された `impl` の変数を実行時に使う E0304 (「erased variable `n` is used at runtime」・「cannot match on
    the erased variable `n`」) は、変数の種が値の型なら、`impl` の構文の言葉で渡し方を案内する。v2: 「declare it
    `many n : Int` in the `impl` to pass it at run time」。legacy (頭が束縛した変数): 「declare it in the `impl` to pass it at
    run time: `impl {n : Int} -> …`」。種はソースに書いたとおり (書いていなければ推論した種を表示)。種が型の変数とほかの変数は
    従来の「give the binder multiplicity ω (the default) or 1」のまま。インスタンスを使う所が消去された変数を渡す E0304
    (「erased variable `n` is used at runtime by the instance for …」) の案内は、v2 のファイルでは「bind `n` with `many`
    (`many n : …`)」にした (legacy は従来の「bind `n` with multiplicity ω (`{ω n : ...}` for an implicit argument)」)。
  - `cirka fmt --to-v2`: legacy の `impl` が種を書いて宣言した変数は、推敲した辞書の型の多重度で書く。ω なら `many`
    (`impl {n : Int} ->` は `impl[many n : Int, …]`。`lib/cirkalang/core/Foreign.cirka` の `Eq (CArray n a)` と
    `Storable (CArray n a)` も)、0 なら `implicit` のまま。頭が束縛した変数は `erased x : _` のまま (未決事項 20)。推敲しない
    とき (`--no-sorts`、推敲の誤り) は書いた種で決める: `Type`・`LType`・それで終わる関数の種と `_` は `implicit`、ほかは
    `many`。その場合、種が型の別名の変数や値の型に解く `_` は誤って変換されるが、v2 のコンパイラが E1240・E0304 で知らせる。
  - 理由: `implicit` が関数と `impl` で違う意味になると読み違える。`impl` の変数を実行時に渡すのは稀 (ライブラリでは
    `Foreign` の 2 つだけ) なので、明示する方が読みやすい。v2 では種 `_` の変数の多重度を頭の検査まで待つ必要もない。
- (i) S0: 型変数の宣言の略記は入れない。`[implicit a]` (`erased`・`lin`・`many` も) は E1002「expected `:`, found `]`」
  (`,` が続けば「found `,`」) で、案内は書いた語で「write `implicit a : Type`, or `implicit a : _` to infer the sort」。
  提案 (suggestions) は付けない (`Type` と `_` を機械では選べない)。束縛子は種 `_` として読み続ける。理由: 略記は種の推論に
  頼るので誤りが離れた所に出る。`: _` と書けば同じことができ、書き方が 1 つになる。
- テスト: `cirkalang-elab` の `impl_variables_take_their_declared_multiplicities`・`impl_variables_of_types_are_erased`・
  `impl_variables_of_variable_sorts_are_erased`・`instances_do_not_take_types_at_run_time` (B1 に合わせて書き換えた) と
  `legacy_impl_variables_take_their_multiplicities_from_their_sorts`・`erased_impl_variables_used_at_run_time_suggest_many`
  (新規)、`cirkalang-resolve` の `v2_impls_declare_their_variables`、`cirkalang-syntax` の
  `implicit_parameters_write_their_sorts`、`cirkalang-fmt` の `passes_the_values_of_impls_at_run_time`、
  `run/v010/impl_wildcard_sort{,_v2}`、`fail/type/impl_erased_value{,_legacy}`・`impl_value_erased_v2`、
  `fail/syntax-v2/implicit_shorthand`、`fmt-to-v2/impl_vars`、`cirkalang_fmt_to_v2_passes_impl_values`。
  `cirkalang_fmt_to_v2_conversions` は `Foreign` を変換したライブラリに加え、`run/v006/impl_value`・`run/v006/storable`・
  `run/v010/impl_wildcard_sort` を変換して実行する。

**未決事項 8 (確定)**

- v2 の制約の書き方は角括弧だけ: 型の中の `[C a] -> T`、関数の `fn f[implicit a : Type, C a](x : a)`、`impl[…, C a]`、トレイトの
  親の `trait Ord[Eq a](a : Type)` (そのまま)。
- 型の中の `C a => T` は、`=>` の左が制約の形 (大文字で始まる名前 (修飾してもよい) を引数に適用したもの、またはその組) なら
  E1002「constraints are written in brackets in the v2 syntax」(ラベル「a constraint before `=>`」)。案内は書き換えた型:
  「write it in brackets: `[Show a] -> a -> String`」(組は「write them in brackets: `[Eq a, Show a] -> a -> String`」。60 字を
  超えるか複数行なら「write it in brackets: `[C a] -> T`」)。提案は `C a =>` (組と括弧を含む) を `[C a] ->` に置き換える
  正確な編集で、当てると同じ AST になる。エラーの後も instance 引数として読み続ける (`parser_v2.rs` の `arrow_expr` と
  `constraint_arrow`)。
- 小文字の `x => e`・`(x, y) => e` は従来どおり (名前解決が `\` のないラムダとして案内する)。適用していない大文字の名前
  (`A => e`) も制約とは見なさない。`impl C a => C (T a)` は従来どおり (頭の後の「expected `{`」と角括弧の案内)。
- 理由: 制約の書き方を角括弧の 1 つにする (同じことを 1 通りに書く)。v2 の `=>` はラムダと `match` の選択肢の記号なので、
  型の制約にも使うと読み違える。エラーと案内は設計判断 17 (ほかの言語や legacy の書き方への案内) と同じ形にした。§9.1 の
  設計判断 5 の「型の中でも `[implicit a : Type, Show a] -> B` と書ける」に、`C a => T` は E1002 と加える。
- `Has` を実装する E1259 の案内は `Has E es =>` を勧めていたので、v2 のファイルでは角括弧で書く: 「install a handler with
  `handle`, or add `Has E es` to the brackets of the signature (…)」。括弧の中は署名の例で、`fn f[…, Has E es]` に引数の
  `(…)` が続く (全文は `fail/effect/impl_has_v2.stderr`)。legacy は従来どおり。
- テスト: `cirkalang-syntax` の `constraints_are_written_in_brackets`、`fail/syntax-v2/constraint_arrows`
  (`cirkalang_suggestions_fix_the_errors` が提案を当てて確かめる)、`fail/effect/impl_has_v2`。

**レビューの修正 (未決事項 19・8、Unit D1)**

- BUG-0120 (新規、done): 実行時に渡す暗黙引数 (v2 の `[many k : Int]`、legacy の `{ω k : Int}`) を消去された変数から推論すると、
  TT Lint の内部エラーになっていた。B1 で `impl` の `implicit` が 0 になり、メソッドの中でも起きやすくなった。名前で使ったのと
  同じ E0304 にした (案内はインスタンスの E0304 と共通の `bind_many_help`)。型の中の `if`・`match` から推論した値
  (`W (if (b) { 1 } else { 2 }) Int`) も、分岐が 2 つ以上なら `match` する値を実行時に使うとして調べる。
- 種を `_` と書いた legacy の `impl {n : _} ->` で、種がリテラルの既定でしか解けないとき (`Val (n = 3)` の `3` の `Int`)、
  頭を検査した時点ではまだメタ変数なので多重度が 0 になり、メソッドが `n` を使うと E0304 で、案内は書いたとおりの
  `impl {n : _} -> …` を勧めていた。多重度は定義のメタ変数を解き終えた後 (`solve_pending(true)`) に決める (ω になる)。
  E0304 の案内の種は、`_` と書いたなら解けた種を示す (v2 の `impl[implicit n : _]` は「declare it `many n : Int` in the
  `impl` …」)。BUG-0072 の修正の項にも追記した。
- `--contracts=check` で、メソッドの実行時の検査が `impl` の消去された値の変数を使う E0501 の案内は、一般の「compute what it
  uses at run time」だったので、`impl` での宣言の仕方を書く: v2 は「prove it (with a condition `if` or `requires`), or pass `n`
  at run time: declare it `many n : Int` in the `impl`」、legacy は「… declare it in the `impl` (`impl {n : Int} -> …`)」。
  推敲器が `tt::Program::impl_var_decls` (メソッドごとに、先頭のラムダの位置で変数の宣言の仕方) を残し、`cirkalang-check` の
  `Walker::erased_at_runtime` が使う。
- S0 の案内: 実行時に渡す語 (`many`・`lin`) に「write `many k : Type`」を勧めると、従うと E1240 (型は実行時に渡せない)
  になるので、「write `many k : A` with the type of `k`, or `many k : _` to infer it」にした。`implicit`・`erased` は従来どおり。
- 未決事項 8 のラベル: 組の制約は「constraints before `=>`」(1 つなら従来どおり「a constraint before `=>`」)。
- `cirka fmt` の使い方の `--no-sorts` に、`impl` が種を書いて宣言した変数を書いた種で決める (種か `_` なら `implicit`
  (消去)、ほかは `many`) ことを加えた。
- Phase 1-4 で加えたテストに `-- syntax:` の見出しを付けた: `run/v010/impl_wildcard_sort` と
  `fail/type/impl_erased_value_legacy` (legacy)、`fail/syntax-v2/implicit_shorthand` と `constraint_arrows` (v2)。
  `fmt-to-v2/impl_vars` は変換の入力 (ほかの `fmt-to-v2/` と同じく見出しなし) なので付けない。
- BUG-0121 (新規、todo): `impl` の変数の種の精緻化 (`many n : refined(x : Int | x > 0)`) を、インスタンスを使う所で証明も
  検査もしない健全性の穴。未決事項 19 の前からあり、この項目の範囲外なので起票だけした。
- 回帰テスト: `cirkalang-elab` の `implicit_arguments_inferred_from_erased_variables` (新規)、
  `legacy_impl_variables_take_their_multiplicities_from_their_sorts` と `erased_impl_variables_used_at_run_time_suggest_many`
  (追加)、`cirkalang-syntax` の `implicit_parameters_write_their_sorts` と `constraints_are_written_in_brackets` (追加)、
  `fail/type/implicit_value_erased{,_legacy}`・`impl_value_inferred{,_legacy}`・`impl_wildcard_sort_help` (新規)、
  `run/v010/impl_wildcard_sort` (リテラルで解ける種)、`cirkalang-check` の
  `checks_on_erased_impl_variables_tell_how_to_pass_them` (新規)、`contracts/impl_erased{,_v2}` と
  `cirkalang_checks_tell_how_to_pass_impl_variables` (新規。v2 は `requires` の前提条件、legacy は `requires` が付ける
  引数の精緻化)。
- 中間のコミット (レビューの指摘 12): 履歴は書き換えない (rebase・reset をしない) ので、組み立てていなかった中間の
  コミットをそれぞれ Docker で組み立てて確かめた。0c88ea5 は fmt・clippy・単体テスト・`cirkalang` の統合テスト全体
  (38 passed)。624f18d は fmt・clippy・単体テスト (`cirkalang-syntax`・`cirkalang-resolve`・`cirkalang-elab`・
  `cirkalang-fmt`・`cirka`)・統合テストの `cirkalang_fmt*` と `cirkalang_type_errors` (10 passed)。f495134 は fmt・
  clippy・単体テスト (`cirkalang-syntax`・`cirkalang-resolve`・`cirkalang-fmt`・`cirka`)・統合テストの
  `cirkalang_parse*`・`cirkalang_syntax*`・`cirkalang_fmt*`・`cirkalang_suggestions_fix_the_errors`・
  `cirkalang_type_errors`・`cirkalang_json_diagnostics`・`cirkalang_packages_in_two_syntaxes` (17 passed)。e2f859f は
  コードが f014c05 と同じ (違いは文書だけ) で、f014c05 の全体の実行 (39 passed) が確かめている。0c88ea5 と 624f18d の
  間では、v2 の `impl` の `implicit` は 0 なのに、`--to-v2` が legacy の `impl {n : Int} ->` (ω) をまだ
  `implicit n : Int` (消去) と書くので、変換が意味を変える (メソッドが `n` を実行時に使えば E0304)。bisect でこの間に
  当たったら、変換の結果ではなくこの順序のためと読む。

**文書の作業で改める所 (未決事項 19・8 の確定による。上の設計判断 5・21 のほか)**

- 12-cirkalang.md の EBNF の `arrow` (`[ "->" expr | "=>" expr ]`、注「=> の左は制約 (組で複数)」): 型の中の `C a => T` は
  E1002 になる (読み続けるために instance 引数として読む) ことを注に書く。
- 同じく legacy との対応表の `impl[implicit a : K, C a] H { … }` ↔ `impl {a : K} -> C a => H where …` の行: legacy の
  `{a : K}` は種が値の型なら ω なので、v2 では `many a : K` (`implicit` は種によらず 0)。
  `impl[implicit a : Type, erased n : Nat, Show a] Show (V a n)` の行の注も B1 に合わせる。
- 設計判断 23 (「ほかの所の `x => e` は制約の矢印のままで」) と 24(e) (「ほかの所の `x => e` は制約の矢印として読まれ」):
  小文字の `x => e` は名前解決が `\` のないラムダとして案内し、型の制約の矢印 `C a => T` は E1002 になる、と改める。
- `cirka fmt --to-v2` の型変数の項 (「`impl` は `erased x : _` として宣言する」): legacy の `impl` が種を書いて宣言した変数は、
  推敲した多重度で `many` か `implicit` にする (推敲しないときは書いた種で決める) ことを加える。

### 項目 2: 未決事項 34・32 (Lane D)

ADR の行と §9.1 の設計判断の番号は後の文書の作業で付ける。下はその元になる決定と実装 (Unit D2)。

**未決事項 34 (確定): 項は構文の記法で表示する**

- 推敲した項 (TT) の表示 `tt::print_term` (再帰する表示の全体) に記法の引数 `tt::Notation` (`Legacy`・`V2`) を加えた。
  legacy の記法の表示はバイト単位で従来と同じ。v2 の記法は、v2 の構文に書き方がある形をその書き方で表示する
  (左が legacy、右が v2):
  - 洗練型 (`subsetOf A (\x => p)`): `{x : A | p}` → `refined(x : A | p)`。
  - 多重度 0・1 の明示の束縛子: `(0 x : A) -> B` → `(erased x : A) -> B`、`(1 x : A) -> B` → `(lin x : A) -> B`
    (ω は従来どおり書かない)。
  - 暗黙の束縛子は、続くものを 1 つの角括弧にまとめる: `{a : Type} -> {ω _ : Show a} -> {ω k : Int} -> {1 u : Int} -> B`
    → `[implicit a : Type, Show a, many k : Int, lin u : Int] -> B`。多重度 0 は `implicit` (v2 の `implicit` は 0)、
    1 は `lin`、ω は `many`。instance 引数 (多重度 ω で、型がトレイトの適用で、後ろが参照しない束縛子) は制約 `Show a`
    と書く。前提条件の束縛子で角括弧を閉じる。
  - 命題の等しさ: `Equal x y` → `x === y`。演算子より弱く結合するので、適用の引数・矢印の左・演算子の被演算子では括弧を
    付ける (`(x : Int) -> (y : Int) -> (x === y) -> y === x`)。
  - `let`: `let x = v in let y = w in e` → ブロック `{ let x = v; let y = w; e }` (続く `let` をまとめる)。
  - 場合分け: `case e of { P => a; … }` → `match e { P => a; … }`。v2 ではブロックと `match` は被演算子なので、括弧は
    適用の引数の位置だけ (`printInt (match b { True => 1 })`)。`match` の対象は適用と同じ優先度で表示する (演算子の
    式とラムダは括弧に入れる)。
  - 検査器の洗練の表示 (`cirkalang-check` の `refine.rs`) の真偽値の場合分け: `if c then t else f` →
    `if (c) { t } else { f }`。
  - `let` の多重度: `let 0 x = v in e` → `{ let erased x = v; e }`、多重度 1 は `let lin x = v;` (ω は書かない。v2 の
    `let x = v;` は ω か、値が線形なら 1 になるので、書いた多重度を落とすと意味が変わる)。legacy の記法は従来どおり多重度を
    書かない。
  - 演算子: 2 つの被演算子に適用していない演算子は値なので括弧に入れる: `- 10` → `(-) 10`、`+` → `(+)` (v2 では `(- 10)`
    は負の数、`(/ 1)` は右の切断と読まれる)。2 つの被演算子への適用は従来どおり中置 (`1 + 2`)。
  - パターンのフィールド: v2 のパターンの書き方で束縛する。消去されたフィールドもほかと同じ `S k` (多重度は対象と構築子から
    決まる。legacy の記法は従来どおり `S {k}` と印を付ける)。演算子の構築子の 2 つのフィールドは中置 `y :: ys` (legacy は
    従来どおり `:: y ys`)。
  - どちらの構文も型や式に書けない表示専用の形は、v2 の記法でも legacy と同じ: 型の中の前提条件 `{requires p} -> B`
    (v2 では `requires` は関数の宣言にだけ書く。暗黙の束縛子の角括弧には混ぜない) と暗黙のラムダ `\{x} => e`。v2 の記法
    では、どちらのパターンも書かない暗黙のフィールド (`Refl {x}`) も括弧に入れる (表示専用。暗黙のラムダと同じ印)。
  - 多重度の名前は `Mult::name_in(Notation)` (`0`・`1`・`ω`、v2 は `erased`・`lin`・`many`)。
- どの記法で表示するか (ADR-162 の案内の言葉と同じ規則):
  - 診断は、主ラベルのファイルの構文の記法 (`tt::Program::notation_of(file)`。`v2_files` による)。v2 のプログラムが
    import する legacy のモジュールの中の誤りは legacy の記法。主ラベルの位置がない (dummy の) 所はプログラムの記法
    (`notation_of` が決めるので、推敲器と検査器で同じ)。
  - プログラムの記法は、ルートのモジュール (`rp.modules` の最後。import されるモジュールはそれより前) の構文
    (`tt::Program::root_file`・`notation()`)。`--dump=tt` (`tt::print_program`) と
    TT Lint の内部エラーはプログラムの記法なので、v2 のプログラムの `--dump=tt` では Prelude などの legacy のモジュールの
    定義も v2 の記法になる。
  - 推敲器 (`cirkalang-elab`): `show`・`show_val`・`show_unfolded` が診断の主ラベルの位置を受け取り、項を表示する診断の
    すべて (型の不一致 E1200 の expected・found とその unfolded、穴 E1211 の goal と文脈、インスタンス・制約・`Send`・
    RAII・強制子・実行時の型・`main` の型・extern の型・`rewrite`・`with`・measure など) がその位置を渡す。依存パターンの
    単一化が詰まった理由 (`match_unify`)、前提条件の違い (`precondition_differs`)、`Send` でない理由 (`send_check`) も
    位置を受け取る。
  - 検査器: 洗練の義務の表示 (`show`・`pretty`・`bool_case`) は、検査する所 (`RefineSite::span`) のファイルの記法
    (`refine.rs` の `Subject::notation`)。`--contracts=check` で実行時の検査が失敗したときの文も同じ表示を使う (下の
    「実行時の文」)。反例から展開された定義の値を省く判定も記法ごと: legacy は従来どおり文字列 `case ` を含む値 (legacy の
    反例は変わらない)、v2 はキーワードの `match` を語として含む値 (`rematch n` のような名前は省かない。`refine::unfolded`)。
- 理由: 診断が示す型や項、`--dump=tt` の定義を、v2 のソースにそのまま写せる (v2 で書く人は v2 の書き方だけを読めばよい)。
  legacy の記法の多くの形は v2 では構文の誤り: 多重度の `ω` は E1001、洗練型 `{x : A | p}` と暗黙の束縛子 `{a : K} ->` は
  E1002 (「`{x : A …}` is not part of the v2 syntax」)。どの記法かは、ADR-162 の案内の言葉 (書く人の構文に従う) と同じく
  主ラベルのファイルで決める。
- 退けた案: (1) 両方の構文で 1 つの記法 (legacy のまま、または v2 だけ): どちらかの構文で書く人に、そのファイルに書けない
  形を見せる。(2) どちらの構文でもない表示専用の記法: どちらのソースにも写せず、読む形が 3 つになる。表示専用の形は、
  どちらの構文にも書き方がないもの (`{requires p} ->`・`\{x} =>`・暗黙のフィールドの `{x}`) だけにした。
- 実行時の文: `--contracts=check` で実行時の検査が失敗したときの文 (「contract violated in `Main.use`: …」) も、検査する
  所のファイルの記法で洗練を表示する。`Subject::violated` が `Subject::shown` を文にし、その文がプログラムに入る。v2 は
  「… if (s) { a /= 0 } else { True }」・「… match k { Z => True; S s01 => a > 5 }」、legacy は従来どおり
  「… if s then a /= 0 else True」・「… case k of { Z => True; S s01 => a > 5 }」。理由: コンパイル時の警告 (W0507
  「checked at run time」の「the refinement `…`」) と実行時の文が同じ形になり、失敗から警告をたどれる。結果として、
  FEAT-0306 の双子 (`tests/driver.rs` の `twin_agrees`。v2 の `test/v2/` の報告が legacy の双子と同じ `.stdout` と
  `.exitcode`) は、述語に `if`・`match`・`let` がある検査の失敗を報告に出せない。今の双子にはない。規則を `twin_agrees`
  の注に書いた (それが要るテストは `-- v2-only:` で理由を書く)。
- 変わった診断 (v2 のファイルだけ。legacy は変わらない):
  - 穴 E1211 の goal と文脈: v2 は
    `goal: (lin t : Int) -> refined(m : Int | m < n) -> [implicit a : Type, Eq a] -> (x : a) -> (y : a) -> (x === y) -> Int`・
    `many n : Int`・`erased k : Int`、legacy は従来どおり
    `goal: (1 t : Int) -> {m : Int | m < n} -> {a : Type} -> {ω _ : Eq a} -> (x : a) -> (y : a) -> Equal x y -> Int`・
    `ω n : Int`・`0 k : Int` (全文は `fail/type/printed_notation_v2.stderr` と `printed_notation_legacy.stderr`)。
  - 型の不一致 E1200: v2「found `refined(m : Int | m < 10) -> (erased k : Int) -> Int`」、legacy
    「found `{m : Int | m < 10} -> (0 k : Int) -> Int`」。
  - ラムダの束縛子の多重度の不一致 E1200: v2「multiplicity mismatch: the binder has `many` but the type expects `lin`」
    (語を引用する)、legacy は従来どおり「multiplicity mismatch: the binder has ω but the type expects 1」。
  - `--contracts=check` の E0501: v2「the refinement `if (s) { a /= 0 } else { True }` cannot be checked at run time: it
    uses the erased `s`」・「the refinement `match k { Z => True; S s01 => a > 5 }` cannot be checked at run time: it
    uses the erased `k`」、legacy は従来どおり「the refinement `if s then a /= 0 else True` …」・「the refinement
    `case k of { Z => True; S {s01} => a > 5 }` …」。
- 実装 (0d4c9ff) では既存の期待出力は 1 つも変わらなかった (bless の差分は新しい 2 件だけ。レビューの修正による変化は
  下の「レビューの修正」の項)。v2 のソースの期待出力が表示していた項は、どちらの記法でも同じ形 (`Int`・`Pair Int Int`・
  `Int -> Int`・`(d : Int) -> {requires d /= 0} -> Int` など) だけだった。legacy の期待出力はバイト単位で同じ。
- テスト: `cirkalang-elab` の `terms_print_in_both_notations` (上の形を両方の記法で表示する単体テスト)、
  `diagnostics_print_terms_in_the_notation_of_their_files` (v2 のファイルの E1200・E1211、v2 のプログラムが import する
  legacy のモジュールの E1200 は legacy の記法、両方の構文の `print_program`)、
  `multiplicity_mismatches_are_named_in_the_notation_of_their_files`。`fail/type/printed_notation_v2`・
  `printed_notation_legacy` (新規。同じプログラムを 2 つの構文で)。`contracts/refine_erased_v2` (新規。`refine_erased`
  の v2 版) を `cirkalang_checks_cannot_use_erased_variables` に加えた。`cirkalang_dump_tt_follows_the_syntax` (新規):
  同じプログラムの `--dump=tt` が、v2 では `Main.small : refined(n : Int | n < 10) -> (erased k : Int) -> Int`・
  `Main.same : [implicit a : Type, Eq a] -> a -> a -> Int`・`Main.eqOne : (x : Int) -> (erased p : x === 1) -> Int`・
  `Main.pick = \b => \x => { let y = x + 1; match b { False => x; True => y } }`、legacy では従来の形
  (`{n : Int | n < 10} -> (0 k : Int) -> Int`・`{a : Type} -> {ω _ : Eq a} -> a -> a -> Int`・
  `(x : Int) -> (0 p : Equal x 1) -> Int`・`let y = x + 1 in case b of { False => x; True => y }`)。
- 範囲外として残したもの: 項の表示ではない、診断の文と案内に書き込んだ legacy の書き方 (E0301 の「bound with
  multiplicity ω」と「`(1 x : A)`」、「`{a : LType}`」、能力の「`(0 c : Cap FileSystem) ->`」など) は、v2 のファイルでも
  legacy のまま。BUG-0122 に起票した。

**未決事項 32 (確定): `cirka bindgen --syntax=v2` は `cirka fmt` の正規形で書く**

- `cirka-bindgen` (共通基盤) は CirkaLang の整形器に依存しない (原則 6)。CLI に整形の関数を受け取る口
  `cli::main_with_format(tool, args, lang, default, format_v2: Option<FormatV2>)`
  (`FormatV2 = fn(&str) -> Result<String, String>`) を加え、`cirka` の `main` が `cirka::format_bindgen_v2` を渡す。
  `main_with_default` と `achc bindgen` は渡さない (従来どおり)。
- 整形するのは CirkaLang の v2 の出力だけ (`-o` のファイルにも標準出力にも)。legacy と Haskell は従来どおり表示した
  ままで、`lib/cirkalang/vulkan/Vulkan/Sys.cirka` は作り直していない (`bindgen_system_headers` が legacy の出力と比べ
  続ける)。
- `cirka::format_bindgen_v2` は `cirka fmt` と同じく、コンパイラのスタック (`cirka_driver::cli::STACK_SIZE`、512 MiB) の
  スレッドで `cirkalang_fmt::format_v2` を呼ぶ。整形できない理由は最初のエラーの文と位置
  (「… (line L, column C)」)、整形器のパニックは「the formatter panicked」。
- 整形できないとき (bindgen か整形器の不具合) は、表示したままの文を書いて警告を出す。終了コードは 0 (宣言は揃っていて、
  違うのは配置だけなので):

  ```text
  warning: the declarations are written unformatted
    = note: the formatter of the v2 syntax (`cirka fmt`) cannot format them: <理由>
    = help: the declarations are complete, only their layout differs; please report it with the header
  ```

  `--error-format=json` では同じ診断を JSON で書く。
- 理由: 生成したファイルがそのまま `cirka fmt --check` を通る (整形を CI で確かめるパッケージにそのまま置ける。
  標準ライブラリの `Vulkan/Sys.cirka` を v2 で作り直す項目 3 もこの出力を使う)。整形器は正規形を 1 つに決めているので、
  bindgen が別に正規形を持つと二重になる。
- 計測: Docker のリリースビルドで、`vulkan_core.h` (VK_HEADER_VERSION 275) から
  `cirka bindgen --syntax=v2 --module=Vulkan.Sys --link=vulkan` で、整形する `cirka` と整形しない `cirka` (`main.rs` で
  フックを渡さないだけの版) を交互に 3 回ずつ (`/usr/bin/time -f '%e s %M KB'`。4 コア、ほかの処理で負荷平均 7.7〜8.9
  の中で測った):
  - 整形する: 4.35 s・2.30 s・1.95 s (中央値 2.30 s。1 回目は外れ値)、ピーク RSS 151716・151416・151852 KB。
  - 整形しない: 1.10 s・1.12 s・1.01 s (中央値 1.10 s)、ピーク RSS 87616・87072・87752 KB。
  - 整形で約 1.2 s (約 2.1 倍) と約 64 MB (RSS 約 1.7 倍) が増える。一度だけ実行する生成のコマンドなので受け入れる
    (この出力を import するプログラムの `cirka check` は約 8 s・446 MB)。
  - 出力: 整形した 30826 行 (1028489 バイト、100 桁を超える行 194)、整形しない 21649 行 (988905 バイト、100 桁を超える行
    2502)。`diff` で違う行は 17723。どちらも 3 回とも同じ。整形は長い関数の頭を引数ごとの行に、長い型の別名を 2 行に分ける。
    残る 194 行は整形器が分けられない項目: `const` 131 行と `type` 31 行 (名前と型と値だけで 100 桁を超える)、ビット
    フィールドの行末の注釈 19 行 (`bitfield0 : CUInt; -- …`、最長 1444 桁)、名前の長い列挙の定数。
  - `cirka fmt --check --syntax=v2`: 整形した出力は終了コード 0 (0.82 s・81052 KB)、整形しない出力は 1 (0.83 s・
    73164 KB)。
  - その出力を `Bindings` として import する v2 のプログラムの `cirka check` (3 回ずつ交互): 整形した 7.96・8.06・8.24 s、
    整形しない 7.51・7.78・8.26 s (中央値の比 1.04、ばらつきの中)、ピーク RSS はどちらも約 446 MB。
  - ゲートへの入力 (レビューの指摘 12): 上の時間は 4 コア (1197 MHz)・負荷平均 7.7〜8.9 の中の 3 回ずつで、ばらつきが大きい
    (整形する bindgen は 1.95〜4.35 s なので、「約 1.2 s」は粗い値)。ピーク RSS と行数とバイト数は安定している。項目 3 は
    `Vulkan/Sys.cirka` をこの整形した形 (バイト数 +4%、行数 +42%) で作り直し、項目 5 の `Vulkan/Sys.cirka` のゲート
    (v2/`main` ≤ 1.10) はその形で測る。整形した出力を import する `cirka check` は中央値で +3.6% だったので、ゲートの予算の
    4% 近くを整形が使うかもしれない。項目 5 のゲートの実行で、静かな機械で測り直すか、callgrind の命令数で整形した出力と
    整形しない出力を比べる。
  - `<math.h>` (統合テストの `bindgen_system_headers`) の v2 の出力は、整形しても文字列が変わらない (既に正規形。484 行)。
    レビューの指摘 8 の c: 前は行数が同じことしか示していなかった。今は `bindgen_system_headers` が整形の前と後の文字列を
    比べて「formatting changed nothing」(`vulkan_core.h` は「changed the text」) と書く。
- テスト: `cirka-bindgen` の `v2_output_falls_back_to_the_printed_text` (渡した関数で整形する。失敗すると表示したままの
  文と上の警告。JSON でも)、`cirka` の `bindgen_v2_output_is_formatted_by_fmt` (整形する、整形済みの文は変わらない、
  整形できない文は行と列を言う)。統合テストの `bindgen_v2_output_passes_fmt_check` (新規): `tests/bindgen/gen` の v2 の
  ゴールデンがある 5 件 (`extern`・`features`・`keywords`・`names`・`wide`) で、`cirka bindgen --syntax=v2 -o` が警告なしで
  (標準エラーが空) 書いたファイルが `.v2.cirka` のゴールデンと同じで、`cirka fmt --check --syntax=v2` を通る。`wide`
  (`tests/bindgen/gen/wide.h`、レビューの修正で加えた) は bindgen の表示が 100 桁を超える入力で、表示したままの文は
  ゴールデンと違う (テストが確かめる) ので、コマンドが整形しなければ落ちる。`bindgen_cli_syntax` も標準エラーが空である
  ことを確かめる。`bindgen_golden` は v2 の出力を整形してから `.v2.cirka` と
  比べる。`bindgen_system_headers` はシステムのヘッダの v2 の出力を整形し、もう一度整形しても変わらないこと、legacy の
  出力と宣言が同じこと、整形した Vulkan の v2 の出力を使うプログラムの検査を確かめる。
- `.v2.cirka` のゴールデンは変わらなかった: これらの入力では bindgen の v2 の表示が既に正規形だった
  (`bindgen_v2_output_is_formatted` が確かめていたとおり)。新しい `wide.v2.cirka` は整形した形 (関数の型の別名を 2 行に、
  `extern` の関数を引数ごとの行に分ける)、`wide.cirka` (legacy) と `wide.hs` は表示したまま。
- 項目 3 で `Vulkan/Sys.cirka` を v2 で作り直すときは、`bindgen_system_headers` の比較 (今は legacy の出力
  `sys_opts` の表示) を、整形した v2 の出力に替える。

**レビューの修正 (未決事項 34・32、Unit D2)**

- 反例の値を省く判定 (指摘 1・7): 実装は両方の記法で `case ` か `match ` を含む値を省いていたので、legacy の反例が
  `rematch n` のような名前の値を落とすようになっていた。判定を記法ごとにした (`refine::unfolded`、上の「検査器」の項)。
  legacy の反例は前と同じ。回帰テスト: `cirkalang-check` の `counterexamples_leave_out_unfolded_definitions_by_notation`
  (新規)、`verify/fail/counterexample_names` (legacy、「counterexample: rematch n = 0」) と `_v2` (`rematch n` と
  `lowercase n` の値を示す)。
- 実行時の文 (指摘 2・8 の b): 実行時の検査の文も、検査する所のファイルの記法で表示すると決めた (上の「実行時の文」の
  項)。テストは `contracts/refined_values_check_notation{,_v2}` (新規。`cirkalang_refined_values_checked_at_run_time` に
  加えた。`if` と `match` の洗練の W0507 の警告と実行時の文を、両方の構文で)。`twin_agrees` の注に双子の規則を書いた。
- v2 の記法の残り (指摘 3・6): 演算子の値 (`(-) 10`・`(+)`)、パターンの中置の構築子 (`y :: ys`)、消去されたフィールド
  (`S s01`)、暗黙のフィールド (`{x}`)、`let` の多重度 (`let erased`・`let lin`) を上の一覧のとおりにした。
- BUG-0122 (指摘 4): E0303 と E0305 の文と案内を一覧に加えた。
- bindgen の CLI のテスト (指摘 5): 上の未決事項 32 のテストの項 (`wide.h`)。
- `cirka-bindgen` の文書 (指摘 9): `lib.rs` の入口の説明と、`main_with_default`・`Args::syntax` の注を
  `main_with_format` に合わせた。
- テストのなかった経路 (指摘 10): `terms_print_in_both_notations` に、演算子の被演算子と矢印の左のブロックと `match`
  (括弧なし)、型が後で使う instance 引数 (`many d : Show a`)、表示専用の `\{x} => e`、パターンのフィールドの形、
  演算子の値、`let` の多重度を加えた。`diagnostics_print_terms_in_the_notation_of_their_files` に dummy の位置の規則。
  `cirkalang_dump_tt_follows_the_syntax` に `len` (中置の構築子)・`ghost` (`let erased`)・`sub` (演算子の値)。verify の
  E0501 は `verify/fail/refinement_notation{,_v2}` (新規。証明できない `if` と `match` の洗練)。
- dummy の位置 (指摘 11): 推敲器は dummy の位置をプログラムの記法に、検査器は legacy にしていた。`Program::notation_of`
  が dummy をプログラムの記法にするので、どの段も同じ規則になる (`Elab::notation` はそれを呼ぶだけ)。
- 計測 (指摘 12): 上の未決事項 32 の「ゲートへの入力」の項。測り直しはしていない。
- 小さな指摘 (指摘 13): `print_program_in` を除いた (呼ぶのは `print_program` だけだった)。`Subject` は `v2: bool` の
  代わりに `Notation` を持つ。`bool_case` の v2 の `if` は条件を 1 回だけ表示する (出力は同じ)。
- 期待出力の変化: `contracts/refine_erased_v2` の E0501 の文 (`tests/cirkalang.rs` の中) が `S {s01}` から `S s01` に
  変わった。ほかの既存の期待出力は変わらない。bless の差分は新しいゴールデンだけ: `counterexample_names{,_v2}.stderr`・
  `refinement_notation{,_v2}.stderr`・`wide.cirka`・`wide.v2.cirka`・`wide.hs`。

**確かめた実行 (Docker、Lane D)**

- e0f5d6c (未決事項 34・32): fmt・clippy・単体テスト (`cirkalang-syntax`・`cirkalang-resolve`・`cirkalang-elab`・
  `cirkalang-check`・`cirkalang-fmt`・`cirkalang-lower`・`cirka-bindgen`・`cirka`)・`scripts/build-runtime.sh`・統合テストの
  `bindgen` (10 passed) と `cirkalang` (41 passed) の全体。
- 中間のコミット 0d4c9ff (未決事項 34 だけ): e0f5d6c の checkout に未決事項 32 の差分を逆に当て、4 つのファイルが
  0d4c9ff と同じことを sha256 で確かめてから、fmt --check・clippy・単体テスト (`cirkalang-elab`・`cirkalang-check`・
  `cirka-bindgen`・`cirka`)・`bindgen` の統合テスト (9 passed)・`cirkalang` の統合テストの 6 件
  (`cirkalang_dump_tt_follows_the_syntax`・`cirkalang_checks_cannot_use_erased_variables`・`cirkalang_type_errors`・
  `cirkalang_json_diagnostics`・`cirkalang_fmt_v2_sources`・`cirkalang_contracts_modes`)。
- レビューの修正 (7f09466・1bc0981・f74d89b・93ec638・4804048・e285bc3): 4804048 に verify の 2 件と文書を加えた木で、
  fmt --check・clippy・上の 8 クレートの単体テスト (`cirkalang-syntax` 68・`cirkalang-resolve` 30・`cirkalang-elab` 78・
  `cirkalang-check` 22・`cirkalang-fmt` 50・`cirkalang-lower` 3・`cirka-bindgen` 19・`cirka` 16 と `fmt_cli` 11)・
  `scripts/build-runtime.sh`、`cirkalang_verify` だけを bless (新しい `refinement_notation{,_v2}.stderr` を書く) した後に
  bless なしで統合テストの `bindgen` (10 passed)・`cirkalang` (41 passed)・`driver` (8 passed)・`workspace` (4 passed)
  の全体。e285bc3 の木は、この木と文書だけが違う。その前の bless の実行で、ほかの期待出力が変わらないことを確かめた
  (差分は `tests.rs` の整形と新しいゴールデンだけ)。
- 中間のコミット: 1bc0981・f74d89b・93ec638・4804048 は、コードが e285bc3 と同じ (違いは `cirka-bindgen` の注だけ) で、
  テストは e285bc3 のテストの一部か、e0f5d6c の `tests/bindgen.rs` (項の表示を使わない) なので、上の実行が確かめている。
  7f09466 (推敲器だけ。検査器は e0f5d6c のまま) は、その checkout で fmt --check・clippy・単体テスト (`cirkalang-elab`・
  `cirkalang-check`・`cirkalang-lower`・`cirka`)・`scripts/build-runtime.sh`・`cirkalang` の統合テストの 9 件
  (`cirkalang_dump_tt_follows_the_syntax`・`cirkalang_checks_cannot_use_erased_variables`・`cirkalang_type_errors`・
  `cirkalang_json_diagnostics`・`cirkalang_fmt_v2_sources`・`cirkalang_contracts_modes`・`cirkalang_verify`・
  `cirkalang_verify_libraries`・`cirkalang_refined_values_checked_at_run_time`)・`driver` の統合テスト。すべて
  通った (`cirkalang-elab` 78・`cirkalang-check` 21・`cirkalang-lower` 3・`cirka` 16 と `fmt_cli` 11、`cirkalang` 9 passed、
  `driver` 8 passed)。

**文書の作業で改める所 (未決事項 34・32 の確定による)**

- 12-cirkalang.md §9.1 の設計判断 27 の「表示」(洗練型は両構文で `{x : A | p}`、v2 の形は後で決める) と未決事項 34:
  項は主ラベルのファイルの構文の記法で表示し (v2 は `refined(x : A | p)` など上の一覧)、`--dump=tt` はルートのモジュールの
  構文の記法。表示専用の形 (`{requires p} ->`・`\{x} =>`) は両方の記法で同じ。パターンの消去されたフィールドの印
  `C {n}` は legacy の記法だけで、v2 の記法は v2 のパターンの形で束縛し (`C n`・`y :: ys`)、どちらのパターンも書かない
  暗黙のフィールドだけを `{x}` と書く。設計判断 25 の型の表示 `(d : Int) -> {requires d /= 0} -> Int` はそのまま。
  理由と退けた案は上の未決事項 34 の項。実行時の検査の文もこの記法 (FEAT-0306 の双子の規則への影響を 10-testing.md にも)。
- 08-ffi.md の bindgen の v2 の出力 (「行を折り返さない (§9.1 の未決事項 32)」)、§9.1 の設計判断 15 と未決事項 32、
  ADR-160 の行: `cirka bindgen` は v2 を `cirka fmt` の正規形で書く (`cirka-bindgen` は整形器に依存せず、`cirka` が
  `cli::main_with_format` に整形の関数を渡す。整形できなければ表示したままの文と警告)。01-architecture.md の
  `cirka-bindgen` の行と 10-testing.md の bindgen の行 (`bindgen_v2_output_passes_fmt_check`) にも加える。

### 項目 3: テストの印付けと既定切替の準備 (Lane D)

項目 3 の準備 (Unit M1)。ハーネスがテストのソースを既定の構文に頼らずに読むようにし (下の規則)、既定の構文に頼って
legacy と読まれていたテストのソースのすべてに印を付けた (残す legacy のテストだけでなく)。既定を v2 にしてもテストは
変わらない。後の単位で v2 に移すファイルは変換するときに印を外し、legacy のまま残すものは印を残す。`Syntax::DEFAULT` と
`LIBRARY_SYNTAX` は legacy のままで、コンパイラの振る舞いは変わらない。

**テストのソースの構文 (ハーネスの規則)**

- 規則の順: (1) ヘッダ `-- syntax: v2|legacy`、(2) 名前、(3) 最も近い `cirka.toml` の `syntax` (キーがなければ既定)、
  (4) 既定 (`Syntax::DEFAULT`)。名前で v2 なのは `.v2.cirka`・`parse-v2/`・`fail/syntax-v2/`。名前で legacy なのは
  ヘッダを書けない 2 種類: bindgen の legacy の正解 (`bindgen/gen/<case>.cirka`。`cirka bindgen --syntax=legacy` の
  出力そのもの) と `cirka fmt --to-v2` の入力 (`fmt-to-v2/`。変換は注釈を写すので、ヘッダを書くと期待出力の `.v2`
  にも入る)。
- `in_v2` (`tests/cirkalang.rs`。v2 のソースの整形と注釈の検査、legacy の変換の集まりが使う): 最後の既定を `false`
  固定から `Syntax::DEFAULT == Syntax::V2` に、`cirka.toml` の判定を `p.syntax.unwrap_or(Syntax::DEFAULT)` にし、
  名前の規則 (legacy の 2 つ) を加えた。
- `compile_cirka_with`: 呼び出し側が `--syntax=` を渡さなければ、ファイルのヘッダを `--syntax=` にして渡す
  (`cirka_integration::syntax_flag`、`tests/lib.rs`)。`compile_case` (run・エラー・verify) はこれを通るだけになり、
  `same-cost-as` の手書きの版・`mir_of`・フラグを固定したテストも、ファイルのヘッダの構文で読む。
- `cirkalang_modules`: `Main.cirka` のヘッダの構文でモジュールを読む (`Options::syntax`。ヘッダがなければ既定)。
- 読み違いの検査 (`read_in_its_syntax`、レビューの修正): 失敗のテスト (`cirkalang_type_errors` の fail/、verify/fail/、
  modules と packages の `.stderr`) の診断が「他方の構文で読んでいる」と言う (E1011、または他方の構文に見える行の注記。
  どちらも「, but it is read in the」を含む) なら、期待出力と比べる前にテストを失敗にする。わざと他方の構文で読む
  `fail/syntax-mode/` と `packages/wrong_syntax` だけは除く。変換の集まり (`cirkalang_fmt_to_v2_legacy_corpus`) の失敗の
  テストの枝も同じ検査を通す。印を残したまま変換したファイルは E1011 になり、bless するとその 1 つが期待出力になって、
  そのテストはほかに何も確かめなくなるため。`cirka fmt --to-v2` に `-- syntax:` の行を書き換えさせる案は採らない
  (ヘッダはテストの約束で、`cirka` はヘッダを読まない)。テスト `cirkalang_failure_tests_are_read_in_their_syntax`
  (新規): 印の残った変換済みのファイルは、E1011 を期待出力に書いても失敗のテストとして落ち、変換の集まりもその E1011 を
  失敗のテストの誤りと見なさない。ヘッダがなければ既定の構文で読む。
- 単体テスト: legacy の文を埋め込む `cirkalang-resolve`・`-elab`・`-check`・`-lower` のテストは `Syntax::Legacy` を
  明示する。`cirkalang-resolve` の `LibLoader` は、テストのライブラリの文が legacy なので `LIBRARY_SYNTAX` でなく
  `Syntax::Legacy` で読む。`cirkalang-lower` は本物の Prelude をライブラリとして (`LIBRARY_SYNTAX`・
  `Chooser::Compiler`) 渡す (`LibPrelude`): `LIBRARY_SYNTAX` を v2 にして Prelude を変換しても、テストのプログラム
  (legacy) と Prelude をそれぞれの構文で読む。
- legacy のまま残るプログラムの文には `--syntax=legacy` を明示した: bindgen の `cirka_accepts`・`VULKAN_MAIN`・
  `bindgen_run` の `Main.cirka` (`cirka bindgen` と `cirka run` の両方)、driver の `ARGS_PROG`、
  `cirkalang_verify_libraries`、`cirkalang_json_diagnostics` の `no_cap` (E1011 で失敗して素通りしないことも確かめる)、
  `cirka` の単体テスト (legacy-nat と `compile_with_library_dirs_counts_them_as_libraries`)、`fmt_cli.rs` の
  `fmt_reports_in_json` (下の切替の確認で見つけた)。driver の `net_recv_empty` の 2 つの `-O2` のビルドはヘッダの構文。
- `bench/run.sh`: CirkaLang の版 (`main.cirka`・`direct.cirka`) を `cirka build -O2` で作れなければ、
  「bench/run.sh: \`cirka build -O2 <src>\` failed, so its row is missing:」とコンパイラのエラーを出し、最後に
  「bench/run.sh: not built: <src> …」で終了コード 1 になる (以前は `2>/dev/null` で行が黙って消えた)。aCHC の行は
  従来どおり。

**印**

- 既定に頼って legacy と読まれていた 299 ファイルの 1 行目に `-- syntax: legacy` を加えた (先頭の注釈の中なので、ほかの
  ヘッダのキーもそのまま読める): run 120・fail 111・verify 21・parse 15・modules 12・contracts 11・test 5・extern 1・
  bindgen/run 3。`--syntax=legacy` を渡すテストのファイル (`contracts/refine_erased`・bindgen/run の 3 つの
  `Main.cirka`) にも付けた: `in_v2` はヘッダ・名前・`cirka.toml` だけを読むので、印がないと既定を v2 にしたとき v2 の
  ソースと見なされる。
- 印を付けないもの: 名前で legacy と決まる bindgen/gen の legacy の正解 5 (extern・features・keywords・names・wide) と
  fmt-to-v2 の入力 11 (`fail/` の 7 を含む)。legacy でないもの: `fmt/` の 5 (v2 の文の整形の入力。既定が v2 になると
  v2 のソースの検査に入り、通る) と `packages/wrong_syntax/shapes` (v2 の文でキーがない。既定の切替で作り直す)。
- パッケージ: キーのない legacy のパッケージ 15 の `cirka.toml` に `syntax = "legacy"` を加えた (`edition` は
  そのまま): abstract/app、cycle/{app,lib-a}、diamond/{app,base-lib,math-tools,util}、mixed_syntax/old-lib、
  outside/{app,util}、undeclared/{app,base-lib,util}、wrong_name/{app,util}。
- `mixed_syntax/old-lib` にキーを付けたので、`cirkalang_packages_in_two_syntaxes` はキーのない依存に `--syntax=` が届かない
  ことを確かめなくなった (レビューの指摘)。`cirkalang_packages_flag_does_not_reach_dependencies` (新規) が補う: キーの
  ない 2 つのパッケージを作業ディレクトリ (`_build/test-work/`) に書き、依存を既定の構文で、プログラムを他方の構文で書く
  (どちらの文も書いていない構文では読めないことも確かめる)。他方の構文の `--syntax=` で `cirka::compile_package` を
  通して作り、動かすと `42`。フラグがなければプログラムの E1011 が 1 つ。tests/ の外なので印の規則に触れず、既定が
  どちらでも成り立つ (既定を v2 にすると、キーのない v2 の依存を持つプログラムを `--syntax=legacy` で作る形になる)。
- 期待出力: 位置を含む 123 ファイル (fail 109・verify/fail 10・modules 4) を作り直した。すべて行のずれだけ (前の版の
  位置・ガターの行番号・`on line N` のうち印を付けたファイルのものを 1 つずらし、字下げを除いて比べた)。
  `fail/syntax-mode/v2_file_in_legacy.cirka` は注釈の「(the default)」を、テストがヘッダから `--syntax=legacy` を渡すと
  いう文に変えた (行数は同じ。コンパイラはヘッダを読まない)。run・parse などの出力 (`.stdout`・`.ast`・`.rn`) は位置を
  含まないので変わらない。

**既定を v2 にしたときの確認 (一時的な変更、コミットしない)**

Docker の中で `Syntax::DEFAULT` を `Syntax::V2` に書き換え (ジョブの最後に戻す)、cirkalang-* (syntax・resolve・elab・
check・lower・fmt)・cirka-bindgen・cirka の単体テストと、cirkalang (パッケージのテストを含む)・bindgen・driver・bench の
統合テストを走らせた。落ちたのは 8 件で、7 件は既定の切替のときに予定している変更、1 件は固定の見落とし:

- `cirka` の単体テスト `parses_the_syntax_flag` (`Syntax::DEFAULT == Syntax::Legacy` の assert) と
  `compiles_a_program_in_the_v2_syntax` (フラグなしの v2 のプログラムに E1011 を期待)。
- `fmt_cli.rs` の `fmt_rejects_legacy_without_to_v2` (「read in the legacy syntax: the default syntax」を期待)。
- bench の `bench_programs` (題材の `main.cirka`・`direct.cirka` が legacy の文で E1011) と `http_server`
  (`bench/http-server/server.cirka`)。driver の `optimized_mir_of_both_frontends_reads_back` (bench の spectral-norm の
  ビルド)。
- cirkalang の `cirkalang_packages` の `wrong_syntax` (shapes が v2 と読まれて動き、E1011 の代わりに `6` を出す)。
- 見落とし: `fmt_cli.rs` の `fmt_reports_in_json` (legacy の文を既定で読んで E1013 を期待)。`--syntax=legacy` を
  渡すようにし、既定を v2 にしても通ることを確かめた。
- ほかはすべて通った (bindgen 10 件、cirkalang 41 件のうち 40 件、driver 8 件のうち 7 件、cirkalang-* と cirka-bindgen の
  単体テスト)。USAGE の文 (`main.rs`・`fmt.rs`) を確かめるテストはない。
- 確認 (既定は legacy のまま、最後の木): fmt・clippy、単体テスト (cirkalang-syntax 68・-resolve 30・-elab 78・-check 22・
  -lower 3・-fmt 50・cirka-bindgen 19・cirka 16 と `fmt_cli` 11)・`scripts/build-runtime.sh`・統合テスト (cirkalang 41・
  bindgen 10・driver 8・bench 2) がすべて通った。

**レビューの修正の後の確認 (m1-05)**

- 修正した木 (既定は legacy): fmt・clippy、上と同じ単体テスト、統合テスト (cirkalang 43・bindgen 10・driver 8・bench 2)
  がすべて通った。
- 上の切替の確認は、落ちたテストの最初の assert から後を V2 で走らせていなかった (レビューの指摘)。予定の変更の所を
  一時的に置き換えてやり直した: `parses_the_syntax_flag` の assert を `Syntax::V2` に、
  `compiles_a_program_in_the_v2_syntax` の E1011 の呼び出しと `fmt_rejects_legacy_without_to_v2` の 1 番目と 3 番目の
  `cirka fmt` に `--syntax=legacy` (期待する文も合わせる)、bench.rs の `compile` と driver の
  `optimized_mir_of_both_frontends_reads_back` で bench の題材に `--syntax=legacy`、`packages/wrong_syntax` を外す。
  単体テストと統合テスト (cirkalang 43・bindgen 10・driver 8・bench 2) がすべて通った。V2 で初めて走った残りは、
  `Syntax::default()` と `cirkalang_resolve::Options::default()` が既定であること、E1011 の文と help、
  `fmt_rejects_legacy_without_to_v2` の残り、`bench_programs` の件数、`http_server` のネイティブのサーバと負荷と Rust の
  サーバ、driver の cli-grep と引用した名前の数、`cirkalang_packages` のライブラリ (diamond/util の Check・Run・Strip)。
  上の 2 つの新しいテストも V2 で通った。予定の変更のほかに落ちるものはない。

**既定の切替と変換で残ること**

- `cirka fmt --to-v2` は注釈を写すので、印を付けたファイルを変換すると出力の先頭に `-- syntax: legacy` が残る。そのまま
  では `in_v2` とハーネスが legacy と見なすので、v2 に移すときに印を外す。外し忘れると、run と verify/pass は E1011 で、
  失敗のテストと変換の集まりは読み違いの検査 (上) で落ちる (bless しても通らない)。parse/ と fail/syntax/ のハーネス
  (`cirkalang_parse_snapshots`・`cirkalang_syntax_errors`) はヘッダを見ずに legacy のパーサを直接呼ぶので、これらを
  v2 に移す単位はハーネスも変える (または parse-v2/・fail/syntax-v2/ に移す)。
- 予定の変更 (bench の変換、`wrong_syntax` の作り直し、`cirka` の単体テスト・`fmt_cli.rs`・USAGE の文、
  `cirkalang_verify_libraries` の v2 への切替) は既定の切替のコミットで行う。

**文書の作業で改める所**

- 10-testing.md のヘッダの説明と表 (run・エラー・verify の「`-- syntax: v2` のものは v2 の構文」): legacy のテストは
  `-- syntax: legacy` を書く。ソースの構文の規則 (ヘッダ・名前・`cirka.toml`・既定) と名前の規則 (`bindgen/gen/`・
  `fmt-to-v2/` は legacy)、`compile_cirka_with` と `cirkalang_modules` がヘッダを読むこと、legacy のパッケージは
  `syntax = "legacy"` を書くこと。失敗のテストは自分の構文で読まれていることを確かめる (`read_in_its_syntax`。わざと
  他方の構文で読むのは `fail/syntax-mode/` と `packages/wrong_syntax` だけ)。
- 10-testing.md §5 (性能の計測): `bench/run.sh` は CirkaLang の版を作れない題材を報告して失敗する。

### 項目 3: ライブラリの v2 移行 (Lane D)

項目 3 の 1 つ目 (Unit M2)。標準ライブラリの 28 ファイルを v2 の構文にし、同じコミットで `LIBRARY_SYNTAX` を v2 にした
(625295b)。ライブラリはプログラムの構文によらず v2 で読む。`Syntax::DEFAULT` は legacy のまま。その後のコミットで
BUG-0111 を直した (下)。

**変換**

- コマンド: 変換の前のコンパイラ (リリースビルド、`LIBRARY_SYNTAX` は legacy) で 1 回だけ、
  `cirka fmt --to-v2 $(find lib/cirkalang -name '*.cirka' ! -path '*/vulkan/Vulkan/Sys.cirka' | sort)`。27 ファイル、
  `--lift-requires` なし (`requires` は最後の明示の引数の `refined(...)` になる)。14.46 秒、ピーク RSS 473,832 KB。
  すべて変換でき、`cirka fmt --check --syntax=v2` を通った (0.41 秒)。
- 行数は 5,573 → 8,186 (core 12 ファイル 2,874 → 4,137、std 13 ファイル 1,803 → 2,259、linalg 250 → 478、
  vulkan/Vulkan.cirka 646 → 1,312)。手の修正の後は 8,187。
- 手の修正は注釈の中の例だけ。変換は注釈をそのまま写すので、legacy の構文の例が残った。
  - Prelude の `Ur` の注釈: `case read u i of (u, MkUr x) => ...` を `match read u i { (u, MkUr x) => ...; }` に、
    「declared `ω`」を「declared `many` (ω)」に。
  - Prelude の洗練型の注釈: `{x : a | p}` を `refined(x : a | p)` に (legacy の書き方を括弧で添えた。1 行増えた)。
  - Data.Array・Data.Array.Unboxed の `borrow arr as a in do { ... }` と Std.Fs の `borrowIO f as h in do { ... }` から
    `in` を除いた (v2 の `in` は領域に名前を付ける)。
  - Data.Borrow の 12〜14 行の注釈は両方の構文を説明しているので、そのままにした。
- `cirka fmt --check --syntax=v2 lib/cirkalang` (28 ファイル) は 1.13〜1.16 秒、ピーク RSS 約 78.6 MB (3 回、手の修正の
  前)。Sys だけでは 0.76〜0.85 秒、約 81 MB。最後の木 (BUG-0111 の後) でも通る。新しいテスト
  `cirkalang_library_is_formatted` が同じ検査をする。

**Vulkan/Sys.cirka**

- `tests/bindgen.rs` の `bindgen_system_headers` が `syntax: V2` で印字し、`cirka::format_bindgen_v2` で整形して
  `check_expect` で比べる (bless で作り直した)。legacy の出力との宣言ごとの比較 (`same_declarations_by`) は残した。
- vulkan_core.h は 4,471 宣言 (関数 623、レコード 991)。Sys は 30,826 行、1,028,473 バイト (legacy は 20,392 行、
  982,060 バイト)。Sys の印字と整形は 894.85 ms。同じテストの、ヘッダ全体の v2 の出力の整形は 933.29 ms (整形前の
  21,648 行のうち 100 桁を超える行が 2,502、整形後の 30,825 行では 194)、二つの構文の出力の比較は 402.39 ms。出力の
  検査は v2 で 6.63 秒 (legacy は 7.64 秒)、`-O2` のコンパイルは 6.79 秒。テスト全体は 28.45 秒。
- CLI の `cirka bindgen --syntax=v2` は 1.74〜1.76 秒、ピーク RSS 約 150 MB (3 回)。出力は 1 行目 (ヘッダのパスの
  注釈) のほかはライブラリの Sys と同じ。

**切替とテスト (625295b)**

- `crates/cirkalang-resolve` の `LIBRARY_SYNTAX` を `Syntax::V2` にした。
- `TO_V2_LIBRARY` (変換の集まり) は、ライブラリの代わりに凍結した legacy の写しを変換する: Data.Nat・Data.Fin・
  Data.Vect・Data.Borrow・Foreign (`tests/cirkalang/fmt-to-v2/lib/`。`.cirka` は移す前のライブラリ、`.v2` は
  625295b のライブラリのモジュールと同じ)。`cirkalang_fmt_to_v2_passes_impl_values` は写しの変換とライブラリの Foreign
  の両方を確かめる。legacy の集まりはライブラリを含まない (件数の下限 250。レビューの修正で、凍結した legacy の
  ライブラリの全体を加えた。下)。
- `cirkalang-syntax` の `legacy_trial_reads_the_libraries` は `legacy_trial_reads_the_legacy_tests` (legacy のテストの
  ソース) に、`cirka` の `compile_with_library_dirs_counts_them_as_libraries` はライブラリの文を v2 にした。
- 期待出力の変化は 1 つ: `fail/type/type_at_runtime.stderr` の E1240 の help のうち、`Prelude.::` (2 か所) と
  `Prelude.const` を呼ぶ所が「pass it to a parameter of multiplicity 0」から「pass it to an `erased` parameter」に
  なった。help は呼ばれる関数の宣言の構文で書く (FEAT-0306 の 15cfeb3、`report_type_at_runtime` の `declared_in_v2`)
  ので、Prelude が v2 になって変わった。プログラムの関数 (`Main.h`) の help は変わらない。レビューの修正で元に戻した
  (下)。

**ゼロ変化の確認 (625295b の前と後)**

- `-O2 --emit=llvm`: bench の CirkaLang の 14 本 (`main.cirka`・`direct.cirka`・`http-server/server.cirka`) と run の
  134 テスト。前と後で 148 ファイルすべて同じ (差 0 行、どちらも 35,341,682 バイト)。前の出力を 8 つ出し直して同じ。
- 単体テスト (cirkalang-syntax 68・-resolve 30・-elab 78・-check 22・-lower 3・-fmt 50・cirka-bindgen 19・cirka 16 と
  `fmt_cli` 11)、統合テスト (bless して cirkalang 44・bindgen 10・driver 8・bench 2・workspace 4・harness_selftest 6)、
  fmt、clippy がすべて通った。bless で変わった既存の期待出力は上の 1 つと Sys だけ (ほかに写しの `.v2` 5 つが加わった)。

**BUG-0111 (項目 5 の 1 つ)**

- Prelude の文字列とリストの `show` を、`Data.String` の連結と同じ 2 パス (バイト数を数え、一度だけ確保して書き込む)
  にした。出力はバイト単位で同じ。計測と一致の確認は BUG-0111 にある。
- 修正の前 → 後 (Docker、`-O2`、最小): 再現手順の 120,000 B は 1,571.6 → 7.3 ms (確保 240,006 → 6)、string_views の
  300 KB は 12,128.5 → 33.4 ms。前は終わらなかった 10.5 MB は 1.1 秒。
- 回帰テスト `run/v010/show_linear` (v2)。確保の上限 89,000 (修正後 87,918、修正前 295,402)。時間の上限は置かない。
  レビューの修正で大きさを 1/10 にした (下)。
- 最後の木 (bless なし): 統合テスト cirkalang 44・driver 8・workspace 4・harness_selftest 6 と cargo fmt が通った。
  同じ Rust のコードで bench 2・bindgen 10・単体テスト (cirkalang-lower・-fmt・cirka)・clippy も通った。
- 確認で見つけた UTF-8 でない文字列の `show` の問題 (修正の前からある) を BUG-0123 に起票した。
- BUG-0112・BUG-0113 は v0.1.X に送る (各チケットのメモ)。

**レビューの修正**

- E1240 の案内 (`report_type_at_runtime`): 仮引数の名前を示して関数の宣言を変えさせる案内 (「make the parameter `a` of
  `f` erased, …」) は、これまでどおり宣言の構文で書く。名前のない仮引数の案内 (「use it in a type, or pass it to …」) は
  呼ぶ所の誤りの案内なので、呼ぶ所のファイルの構文で書くようにした (ADR-162 の「指すファイル」)。ライブラリが v2 に
  なって、legacy のプログラムが `Prelude.const` や `::` に型を渡すと、v2 にしかない語 (`erased`) を案内していた。
  `fail/type/type_at_runtime.stderr` の 3 行は 625295b の前の文 (「a parameter of multiplicity 0」) に戻った。
  テストを加えた: `fail/type/type_at_runtime_library_v2` (v2 のプログラムが同じことをすると「an `erased` parameter」)
  と、単体テスト `type_at_runtime_helps_are_worded_in_the_syntax_of_what_they_change` (v2 のプログラムと legacy の
  ライブラリ、legacy のプログラムと v2 のライブラリの両方の向きで、両方の案内)。
- ライブラリの注釈に残った legacy の記法を v2 にした: Prelude の `Equal` (`x = y` を `x === y` に。legacy の書き方を
  括弧で添えた) と `soTrue` (`b = True`)、Data.Vect の `plusSuccV` (`j + S k = S (j + k)`)、Data.String の
  `negDigits` (`case` を `match` に)。Data.Vect の `.v2` の写し (変換の出力) とライブラリは、この注釈の 1 行だけ違う。
  Data.Borrow の注釈はそのまま (上)。cirkalang-resolve のテストの注釈「The libraries are in the legacy syntax」を、
  そのテストの Prelude (`LibLoader`) のことに書き直した。
- `--to-v2` の legacy の集まり: 625295b で外れたライブラリの残りの 22 モジュール (Prelude・Data.String・Std の 13・
  Linalg・Vulkan など、4,713 行) を、移す前のまま (6c270ee と同じ blob) `tests/cirkalang/fmt-to-v2/lib/` に加えた。
  27 モジュールが同じ根から互いを import する (Vulkan.Sys だけはライブラリのもの)。集まりは 27 をすべて変換する
  (件数 351、うちライブラリ 27)。`.v2` の写しは `TO_V2_LIBRARY` の 5 つだけで、`cirkalang_fmt_to_v2_snapshots` は
  ほかの lib/ を除く。隣に legacy の Prelude が来ても、5 つの変換の出力は変わらなかった (bless の差分なし)。
- `run/v010/show_linear` の費用。Docker のテストのビルドで 1 件だけ動かし (`CIRKA_TEST_FILTER`)、段ごとの時間を一時の
  計測で出した (m2-07):
  - 前の大きさ (1,900 片・2 万要素) では 1 件 66.4 秒。-O0 の MIR のインタプリタが 53.3 秒 (1 億 7,646 万命令)、
    -O2 のインタプリタが 5.0 秒 (1,529 万命令)、ネイティブの 2 つのビルドと実行が 5.5 秒。同じライブラリを使う
    `run/v006/string_views` は 11.7 秒。
  - 同じ大きさで、ハッシュをやめると 34.1 秒、ハッシュの代わりに `Data.String` で作った文字列と `==` で比べると
    35.9 秒。大きさを 1/10 (190 片・2,000 要素・100 要素) にすると 11.5 秒 (-O0 のインタプリタ 4.7 秒)。
  - 確保の数の上限は修正の前後の比 (約 3.4 倍) で回帰を捉え、その比は大きさによらない。そこで `.stdin` を 1/10 にした。
    上限は 9,000 (修正後 8,808、修正前のライブラリでは 29,360。m2-08 で同じプログラムを両方のライブラリで作って数えた。
    出力は両方とも `.stdout` と同じ)。期待出力はホストの Python の模型 (実装者のものを大きさで引数にした) と一致する。

**文書の作業で改める所**

- 12-cirkalang.md §9.1 の 15 (596 行「ライブラリ (`lib/cirkalang`) は … `LIBRARY_SYNTAX` (legacy) で読む」) を v2 に。
  1002 行の未決事項 12 のうち、`LIBRARY_SYNTAX` を変える時期はこれで決まった。FEAT-0304 の 45・49 行も legacy と書く。
- 既定の構文を v2 にするまでは、ライブラリのファイルを直接渡す `cirka fmt` と `cirka check` に `--syntax=v2` が要る
  (プログラムとして既定の legacy で読む)。
- 10-testing.md: `cirkalang_library_is_formatted` と、変換の入力が凍結した legacy のライブラリ (`fmt-to-v2/lib/` の
  27 モジュール。`TO_V2_LIBRARY` の 5 つは `.v2` の写しも持つ) になったこと (下のレビューの修正)。
- 12-cirkalang.md の 962〜968 行 (未決事項 32 の試験): 「変換したライブラリのモジュール」と「ライブラリと tests/ の
  legacy のソース … はすべて変換でき」を、凍結した legacy のライブラリ (`tests/cirkalang/fmt-to-v2/lib/`) と tests/ の
  legacy のソースを変換する形に改める。Sys を `cirka bindgen --syntax=v2` で作り直すことは済んだ。
- 00-overview.md の ADR-160 の理由の「(`Vulkan/Sys.cirka` も同じバイト列)」: ライブラリの Sys は整形した v2 の出力に
  なった。legacy の出力は `bindgen_system_headers` が宣言ごとに Sys と比べる。
- 15-gpu-and-remote.md の 29 行 (`Vulkan.Sys` を作るコマンド): 既定の構文を v2 にするまでは `--syntax=v2` が要る。
  出力は `cirkalang-fmt` で整形される。
- この票の項目 5 (41 行) の「`Vulkan/Sys.cirka` (約 2 万行)」: v2 で作り直した Sys は 30,826 行。
- ADR-162 (12-cirkalang.md §9.1 の設計判断 29): E1240 の案内のうち、仮引数の名前を示して関数の宣言を変えさせるものは
  宣言の構文で、名前のない仮引数の案内 (呼ぶ所の誤り) は呼ぶ所のファイルの構文で書く (下のレビューの修正)。

### Lane D との合流 (Unit MG)

`feat/cl-v010-lane-d` (25bdacc) を Lane S (221193d) に `--no-ff` で合流した (fdd0480)。CI の枝 `feat/cl-v010-ci` はまだ入れていない
(主セッションが後で入れる。FEAT-1036 の行はその時に足す)。

- **衝突と解決**: `tests/cirkalang.rs` と `cirkalang-elab`・`cirkalang-check` の単体テストは両方の名前付きのテストと一覧を残した
  (`cirkalang_refined_values_checked_at_run_time` の表は 11 件、`cirkalang_checks_cannot_use_erased_variables` の表は両方の
  行)。`refine.rs`・`walk.rs`・`tt.rs`・`elab.rs` は両方の欄・引数を残した (`Obligation::erased_use` は Lane D の `ErasedUse`、
  `Subject::notation` と `computed` は両方、`Program` の `variances` と `root_file`、`Elab` の `instance_types`・
  `runtime_implicits`・`impl_var_helps`)。`insert_implicits` は Lane S の `mark_base_only` と Lane D の `runtime_implicits` を
  両方行う。`refined_function_alias.stderr` は Lane S の内容に、Lane D の印の行 1 行ぶんの行番号 (24) を足した。BUG-0121 は
  Lane S の版。FEAT-0307 の覚え書きは両方の節を残した。`tasks.md` は行の和にして (BUG-0114〜0117・0123 を足した)、
  BUG-0073・0075・0080・0081・0082・0111・0121 の状態と進捗の数 (SX 80 / 96、H5 12 / 14、P2 3 / 10) をチケットに合わせた。
  FEAT-1036 の行は、チケットが CI の枝にあるので足していない。
- **記法 (未決事項 34)**: S2・S3 の診断のうち項を表示するもの (`refined_instances.rs` の E1263 の 6 か所と E1264 の 2 か所) を
  `self.show(at, …)` にした。`at` は E1263 の使う所では `span`、書いた所では `at` (E1264 の `at`・E1263 の `refined_instance_error`
  の `at`)。つまり主たるラベルのファイルの記法で表示する。単体テストの `implicit_arg_of` は `p.notation()` を使う。S1 の E1200 の
  注記 (`variance.rs`) は型名と固定の文だけで、型は呼ぶ側の `es` (`show(span, …)`) を使うので変わらない。E1264 の案内
  (`in the parentheses of `fn`` / `(x : …) ->`) と E1263 の案内 (`requires` / 洗練された型の仮引数) は、元から `in_v2(at)` で
  書き分けている。legacy の出力は変わらない (`show(at, …)` は legacy のファイルで従来の記法)。単体テスト
  `refinement_errors_print_in_the_notation_of_their_files` を足した。
- **bless し直す期待出力 (すべて v2 のファイル。洗練の表示 `{d : Int | p}` が `refined(d : Int | p)` になるだけ)**:
  `fail/refine/` の `data_argument_refinements_v2` (7 行)・`lambda_annotations_v2` (1 行)・`refined_function_alias_v2` (1 行)・
  `refined_impl_vars_v2` (3 行)・`refined_implicit_types_v2` (2 行)・`refined_instances_v2` (14 行。ラベルと案内の行を含む)・
  `refined_literal_types_v2` (1 行)・`type_variable_order_v2` (2 行) の `.stderr` と、`verify/fail/function_results_v2.stderr`
  (1 行)。ほかの期待出力は変わらない。
- **印**: Lane S が足した・変えた `tests/` のソースはすべて `-- syntax: legacy` か `-- syntax: v2` の行を持つ (合流後の木の全
  `.cirka` を `in_v2` と同じ規則で調べた。印がなく既定に頼るのは、Lane D の前からある `fmt/` の 5 ファイルと、`wrong_syntax` の
  パッケージだけで、どちらも Lane S は触っていない)。
- **ライブラリ**: ライブラリ (v2) を Lane S の規則に照らして読んだ。洗練を使うのは `Prelude` (`divNZ`・`modNZ`・`unreachable`)・
  `Data.String`・`Data.Array`・`Data.Array.Unboxed`・`Linalg`・`Vulkan` で、どれも明示の仮引数の洗練・`ensures`・関数型の仮引数の
  洗練だけ。データ型の引数の中の洗練、`impl` の頭や変数の種の洗練、洗練を持つ暗黙の仮引数、型の別名の洗練はない。どの規則
  (変数・別名・base-only のメタ・E1263・E1264・BUG-0075・未決事項 25) からも、拒否される箇所は見つからなかった。実行の結果が
  これと違えば、原因を直す (ライブラリは変えない)。

### 項目 3: 既定の構文の切り替え (M3)

`Syntax::DEFAULT` を v2 にした (Unit M3)。`LIBRARY_SYNTAX` は M2 で v2 になっている。bench の変換は親が `cirka fmt --to-v2` で
行い、切り替えのコミットに取り込む。

**変えたもの**

- `crates/cirkalang-syntax/src/lib.rs`: `Syntax::DEFAULT = Syntax::V2`。`--syntax=` もキーもない `cirka`・`cirka bindgen`・
  `cirka fmt`・パッケージの依存・`cirkalang_resolve::Options::default()` が v2 になる。`cirka_bindgen::Options::default()`
  と共有の `cirka_bindgen::cli::main` (aCHC の `achc bindgen` が使う) の既定は legacy のままで、`cirka bindgen` だけが
  `bindgen_syntax()` で DEFAULT に従う。
- USAGE の文: `cirka` (`--syntax=` と `cirka bindgen` の 2 か所)・`cirka fmt` (`--syntax=`)。`cirka-bindgen` の USAGE は既定を
  引数から表示するので変えていない。`fmt.rs` の先頭の文書コメントと `Syntax::DEFAULT` の文書コメントを改めた。
- bench: mandelbrot の仮引数 `fn` を `nf` に改名した (v2 の予約語で E1012)。別のコミット。bench の読み手
  (`tests/bench.rs`・`tests/driver.rs`・`bench/run.sh`・`bench/http-server/run.sh`) は構文のフラグを持たず、既定に従うので
  変えなくてよい。

**変えたテスト**

- `packages/wrong_syntax`: shapes を「キーのない legacy の文」にした (`module Shapes` と署名と等式)。app のキーも外した。
  既定の v2 で読まれて E1011 になり、案内は shapes の `cirka.toml` に `syntax = "legacy"` を書くこと。以前は逆 (v2 の shapes を
  legacy で読む) だった。`wrong_syntax.stderr` は手で書いたので、位置と文を bless で確かめる (1:14、「1 problem」、
  `expected `;`, found `area``)。
- `cirka` の単体テスト: `parses_the_syntax_flag` は `Syntax::DEFAULT == Syntax::V2`。`compiles_a_program_in_the_v2_syntax` は
  フラグなしで通り、`--syntax=legacy` で E1011 になる。新規 `a_legacy_program_without_the_flag_is_one_e1011`: キーのない legacy
  の 1 ファイルをフラグなしで作ると E1011 が 1 つで、案内が `--syntax=legacy` と `cirka fmt --to-v2` を言い、フラグを付けると通る。
- `fmt_cli.rs` の `fmt_rejects_legacy_without_to_v2`: フラグなしの legacy のファイルは E1011 (E1013 でなく。既定が v2 なので
  他方の構文のファイル)。`--syntax=legacy` で E1013 (「`--syntax=legacy`」の理由)。v2 のファイルを `--syntax=legacy` で E1011。
  フラグなしの v2 のファイルは整形される。`Why::Default` の「the default syntax」は legacy では届かなくなったが、整形器の
  コードはそのまま。
- `cirkalang_verify_libraries`: 生成する文を v2 にして (`import … as Lk;`・`fn main() -> IO () { pure () }`)、フラグなしにした。

**文書の作業で改める所**

- 12-cirkalang.md 設計判断 15 (594-603 行) と 1002 行 (項目 12)、01-architecture.md 180-181 行 (「既定 legacy」)、10-testing.md
  の 21-29・64-65 行 (ヘッダの説明。legacy の入力は印を書く)。
- `TO_V2_HINT` (「`syntax = "v2"` を書く (または `--syntax=v2`) と変換したファイルを作れる」) は、既定が v2 でも正しいので
  文を変えていない。キーのないパッケージでは余分な案内になる。BUG-0122 が診断の文を扱うのでそちらに任せる。
- 利用者向けの移行の案内: キーのない legacy のパッケージ・ファイルは E1011 になる。`syntax = "legacy"` か `--syntax=legacy`、
  または `cirka fmt --to-v2` で変換する。

**親が走らせるもの**: bench の変換の後に、切り替え前の bench の -O2 の LLVM IR と切り替え後の IR の比較、全体の試験
(fmt・clippy・単体・統合)。

**bench の変換の結果**: 14 のソース (13 の題目。effects と session は `direct` も) を 1 回の `cirka fmt --to-v2` で変換し、
`cirka fmt --check --syntax=v2` が通る。同じコンパイラで、変換前 (legacy) と変換後 (v2) の -O2 の LLVM IR を bench の
ゲートと同じ方法 (モジュール名とパスを除く) で比べ、14 のすべてで差分は 0 行 (2118〜22168 行)。変換は既定の切り替えと
同じコミットに入れた (どのコミットでも bench が読める)。v2 のソースの試験 (`cirkalang_fmt_v2_sources` など) は、別の
構文で読むと試験が決めているパッケージ (packages/wrong_syntax) を v2 の一覧から外す。

### 項目 3: テストの変換 (M4)

`-- syntax: legacy` の印の付いた 359 のソース (M1) を分類し、207 を v2 に変換して印を外し、152 を legacy のまま残した (印を残す)。

- 残すもの (152): v2 の双子を持つもの 97 (`erased_match` / `erased_match_v2` など)、legacy の構文そのものを試すもの 26 (parse・
  fail/syntax・fail/syntax-mode ほか)、`--to-v2` の試験が legacy として読むもの 15 (`TO_V2_PROGRAMS`)、run/v010 の legacy のファイル 10、
  変換できないもの 4 (run/v002/tests_stripped・modules/shapes。未決事項 38・39)。パッケージは mixed_syntax/old-lib だけが `syntax = "legacy"` を残す。
- 変換 (印のあるソース 207 と、`syntax = "legacy"` を外したパッケージのソース 17。全部で 224 ファイル): `cirka fmt --to-v2` が 199
  (印のあるもの 190 とパッケージ abstract/app・diamond の 9。Docker で 33 回の呼び出し。diamond の 4 つのパッケージは依存の順 (base-lib・
  util・math-tools・app) に 1 つずつ: 変換器は依存するパッケージをそれぞれの `syntax` で読み、その `syntax = "legacy"` は先に外したので)、
  手で 25 (変換器が名前解決や推敲の誤りで止まる fail のテスト 8・modules の 4 例の 9 ファイル・パッケージ cycle・outside・undeclared・
  wrong_name の 8。同じ誤りを同じ所で報告する)。変換したすべてのファイルが `cirka fmt --check` を通る。fail/type/type_bound_at_runtime は v2 の予約語 `erased` の束縛を改名した。
- 期待出力: CI の bless (run 51025246541、全ジョブ成功、ハーネス 2466 件) で `.stderr` 90 ファイルが変わった。`.stdout`・`.exitcode`・`.stdin`
  は変わらない。誤りの番号と主な文は、v2 の記法の 2 つ (`many` (ω)、`String === Int`) のほかは同じで、ほかは位置・引用・v2 の案内。
- 変換器の数を数える試験の下限: legacy のコーパス (`tests/cirkalang.rs`) を 250 から 165、`legacy_trial_reads_the_legacy_tests` を 200 から 165。
- レビュー (R4): v2 のファイル `fail/type/no_main` の E1107 の案内が legacy の形 (`main : IO ()`) だったので、根のモジュールの構文で
  書く (`fn main() -> IO ()`) ようにした。双子として残した legacy のファイルのいくつか (late_values・refined_values・type_at_runtime・
  counterexample_names・refined_impl_vars・call_tuple) は v2 の双子より多くの場合を試す。legacy のファイルが動く間は失われないが、legacy の
  テストをやめる前に、余分な場合を双子に移す。変換器が付けた仮引数の名前 (`x0` など、53 ファイル) はテストでは残す (bench は F1 で改名)。

### 項目 5: BUG-0112・BUG-0113 の評価

項目 5 の「BUG-0111・BUG-0112・BUG-0113 を評価し、安全で効果の大きいものは直す」の評価。BUG-0111 は直した (上の「BUG-0111」)。

**決定: BUG-0112・BUG-0113 は v0.1.0 では直さず、v0.1.X に送る。** 2 つの票の状態は `todo` のまま (メモに同じ決定を書いた)。理由:

- どちらも重大度は minor で、安全に直せるが、効果が小さい。
- BUG-0112 (`let x = e in x` の簡約): D12 (FEAT-0306) が精緻化の印 `primRefine` を呼び出しなしに下ろすので、主な出どころ (印を展開した所に毎回残った形) は
  なくなった。残るのは、利用者のコードが値を恒等関数で包む所と、ほぼ CAF だけ。
- BUG-0113 (`whnf_params` が積の合流 `UTup` の欄を評価済みと見なさない): 費用は、検索 1 回ごとにタグの判定 1 つと分岐 1 つ、関数が 3 つ増えること。その経路は、D12 の前より
  すでに速い (FEAT-0306 のメモ: `string_search_paths` で確保 −24.7%、CPU 時間 −6.8%)。直すときは、評価済みでない欄を評価済みと見なさないよう解析を慎重に変える必要がある。
- どちらも共通基盤の Core の解析・簡約 (`crates/cirka-core`、aCHC も使う) を変える。v2 への移行の最中に入れると、移行の前後の性能と IR の差の出どころが分からなくなる。
- 13 題材の `main` とのゲート (bench-report.md「CirkaLang v0.1.0」) は、2 つを直さなくても `main` から後退していないことを確かめる。結果: 13 題材のゲート (7e20677 で計測) はすべて通り、時間を測った行は出力が `main` と一致し、LLVM IR の差分が 0 行だった (http-server は要求/s だけを比べた)。直さなくても `main` から後退していない。

spec-v0.1.0.md の対象外 (§11 の「Core の簡約」) と既知の制限 (§12) に書いてある。
