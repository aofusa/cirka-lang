# BUG-0339: CirkaLang の `foldl` の特化の写し (FEAT-0061) が、積み上げ値を 1 要素ごとにサンクにする (評価でリストの長さの深さの再帰になる)

- 状態: done
- 重大度: critical
- 発見箇所: BUG-0338 の a47 (実行 52542517792、`tests/cirkalang/run/v010/vulkan_image_png_stack.cirka` のネイティブの debug の実行)
- 関連: BUG-0338, FEAT-0061, FEAT-0112

## 現象

BUG-0338 の修正 (6ec23649) の後も、`vulkan_image_png_stack` (`CIRKA_STACK_SIZE=4M`) のネイティブの debug の実行が、1 行目を出す前に止まる (a47。時間切れではない)。同じ修正で `vulkan_readback_large` は通った。

その試験の LLVM IR (a47 の失敗の資料の `out.ll`) では:

- `Prelude.foldl$f2` は、FEAT-0061 の写し (静的な関数の引数の特化) で、`Vulkan.Image.revOnto` の `\r, x => x :: r` のものである。1 要素ごとに、新しい積み上げ値をサンク (`Prelude.foldl$f2$thk1`) にして、末尾呼び出しで回る。そのサンクは、前の積み上げ値を `cirka_force` してから cons を作る。`Nil` で最後の積み上げ値を `cirka_force` すると、サンクの鎖を再帰でたどり、深さがリストの長さになる。リストの引数も、評価済みと分からない値として `cirka_force` で確かめている。
- `Vulkan.Image.storedBack$w` は、`$staticN` を頭に持つ cons (`1 :: le16 n` など) をサンク (`$thk38`〜`$thk41`) にして `foldl$f2` に渡す (入れ子の `revOnto` の呼び出しではない)。
- 同じ形の `Prelude.foldl$f3` は、サンクを作らずに cons を作る。
- `Main.main` の中にも、同じ形のサンクが 35 ある (`Main.main$init$lam2$thk3`〜`$thk37`。どれも `cirka_force` と構成子の割り当てだけをする)。

正格な言語の評価の順序も変わる。a51 (実行 52558290380、試験のコミット cb129ebd) で、`strict_copy_argument_error`
(`too big` で止まるべきプログラム) は、期待の `6` の後に `6` と `9` を出した (ログの `+6` と `+9`)。失敗する CAF を正格なフィールドに持つ
構築子を、使われないからと評価せずに捨て、プログラムが何も知らせずに先へ進んだ (結果が黙って変わるので、重大度を critical とする)。
同じ a51 で `float_in_keeps_strict_constructors_of_unevaluated_globals` は `(let ((w W (con W () bad))) 3)` で失敗し、
`strict_fold_copies_stack` のネイティブの debug は何も出さなかった。a50 (実行 52554034293) では `vulkan_image_png_stack` のネイティブの
debug が `stack overflow` (終了コード 2) で止まった (下の原因)。

a55 (実行 52568637263、d9ed6586 に FEAT-1051 を足した 1a6b37cb) では、d9ed6586 の試験も含めて、足した試験がすべて赤になった:

- run v010 の 4 つ:
  - `strict_copy_argument_error` は -O2 で `+6` と `+9`;
  - `strict_let_nested_constructor_error` は -O2 で `+9`;
  - `strict_fold_caf_head_stack` と `strict_fold_copies_stack` は、debug のネイティブの出力がインタプリタと違う (何も出さない)。
- core の 2 つと mir の 2 つ (FEAT-1051 の記録)。
- achc diff の `strict_bang_constructor_error` は、-O2 で `+unreachable`。

CI はコンテナに `CIRKA_GHC` を渡さないので、achc diff の GHC との突き合わせは CI では動いていない (BUG-0341)。

06-ir.md の決まりでは、CirkaLang の `let` はすべて `let!` (正格) になり、`Lazy` だけがサンクになる。正格の言語のコードに、`Lazy` でないサンクができている。

BUG-0338 の修正は、PNG の各段を `foldl` (`revOnto`・`reverse`・`crc32`・`length`) で書いた。そのため、末尾呼び出しなら一定のスタックで回るという前提が、この写しでは成り立たない。

## 再現手順

```sh
# CI の cirkalang-run (a47) で、BUG-0338 の枝の vulkan_image_png_stack
# ネイティブの debug の実行の LLVM IR で、@"_C16Prelude.foldl$f2" が
# @"_C21Prelude.foldl$f2$thk1$thk" のサンクを割り当てる
```

## 期待される動作

CirkaLang のプログラムでは、`Lazy` のほかにサンクを作らない。特化の写しも、元の関数と同じく、引数を評価済みの値として扱う。`foldl` は特化しても一定のスタックで回る。

## 原因

a50 (実行 52554034293、BUG-0338 の修正と stderr の末尾を出す試験の枠 b14682bc、`vulkan_image_png_stack` だけ) で、
ネイティブの debug の実行が `stack overflow` (終了コード 2) で止まることを確かめた。IR が示すとおり、サンクの鎖を
`cirka_force` が再帰でたどり、スタック (4 MiB) を使い切る。

サンクを作るのは Core → MIR (`crates/cirka-mir/src/lower.rs`) である。遅延の位置 (呼び出しの引数・遅延 `let`) の
構成子は、正格なフィールドの値が評価済みと分かるときだけその場で作り (`Lowerer::builds_now` / `safe_now`)、
そうでなければ `Lowerer::thunk` でサンクにする。`safe_now` と `builds_value` は大域変数のうちトップレベルの関数
(`Top::Fun`) だけを評価済みとし、関数でない大域変数 (`Top::Caf`) はまだ評価されていないかもしれない値とみなす。

- 最初の原因は **statics** (`crates/cirka-core/src/statics.rs` の `static_cons`、BUG-0048、Core の最後のパス) である。
  リテラルだけの構成子 (`I# 255`) を大域変数 `$staticN` に置き換える。置き換える前は、それを正格なフィールドに持つ
  構成子 (`255 :: rest`) は値だった (`safe_now` が `I# 255` を受け付ける)。置き換えた後は、フィールドが `Top::Caf` の
  大域変数になり、値でなくなる。`$staticN` は MIR で静的な構成子のオブジェクト (`Module::static_globals`) になり、
  評価済みなのに、そう扱われない。
- 同じ判定が `ww::is_value` / `safe` (`crates/cirka-core/src/ww.rs`) にもあり、`whnf_params` (MIR が `force` を
  省く仮引数、FEAT-0066) もそのような構成子や `$staticN` そのものを渡す呼び出しを「評価済みでない引数」と数える。
- `foldl$f2` (`revOnto` の `\r, x => x :: r` の写し) の呼び出しには、`storedBack$w` の `1 :: le16 n` などの
  `$staticN` を頭に持つ cons (`$thk38`〜`$thk41`。入れ子の `revOnto` の呼び出しではなく、この cons である) と、
  `png` の `120 :: 1 :: Nil`・`137 :: 80 :: …` から来る積み上げ値がある。そのため `whnf_params` の最大不動点で、
  `foldl$f2` の 2 つの仮引数はどちらも評価済みでなくなる。すると本体の `x :: z` (末尾のフィールドが正格で、`z` が
  評価済みと分からない) は作れず、1 要素ごとにサンク `foldl$f2$thk1` になる。`Nil` でそれを `cirka_force` すると、
  鎖の長さの深さの再帰になる。
- `foldl$f3` は `reverse` (`\acc, x => x :: acc`) の写しで、呼び出しは `Nil` と呼び出しの結果 (評価済み) だけを
  渡す。仮引数は評価済みになり、cons をその場で作る。
- `main$init$lam2` の 35 個のサンクも同じで、`$staticN` を頭に持つ cons と、そのサンクを末尾に持つ次の cons である。
- **`Expr::is_value` の穴** (`crates/cirka-core/src/expr.rs`): アトムだけの構築子を、正格なフィールドが CAF でも値とする。
  大域変数もすべて値とする。float-in と同じ誤りを、それを使うパスが持つ。単純化器の `let_strict` は `let! b = K (K2 bad)` の内側の
  `K2 bad` を「値なので」遅延の `let` に浮かせ、`b` が使われなければ両方を捨てる (`bad` は評価されない)。
- 関連して、**float-in** (`crates/cirka-core/src/strict.rs` の `float_expr`) は、アトムだけの構成子の `let!` を
  「値なので遅延と同じ」として遅延 `let` にする。アトムが失敗しうる CAF (関数でない大域変数) で、正格なフィールドに
  入るときは値ではない。構成子が使われなければ、CAF の評価 (と失敗) が起こらなくなり、正格な言語の評価の順序が
  変わる (`tests/cirkalang/run/v010/strict_copy_argument_error.cirka`)。

### `Expr::is_value` とその判定を使う箇所

修正で、構築が何も評価しないかの判定を 1 つにした (`cirka_core::value::Values::value`。06-ir.md §3)。各箇所:

- 変えた: `strict.rs` の float-in (`float_expr`)。CAF を正格なフィールドに持つ構築子の `let!` を遅延にしない。
- 変えた: `strict.rs` の `float_dict_lets`。そのような `let!` を大域変数に移さない (大域変数は初めて使うときに評価され、順序が変わる)。
- 変えた: `strict.rs` の正格化 (`Strictifier` の `let` と正格な引数、616・660 行付近)。そのような値を「もう値」として遅延のままにしない。
- 変えた: `strict.rs` の先行評価 (`Speculator` の `let` と `bind_cheap`、798・885 行付近)。同じ判定に揃えた (`Spec::ok` が先に関数でない大域変数を断るので、結果は変わらない)。
- 変えた: `opt.rs` の `let_strict` の 2 つの浮上 (2336・2372 行付近)。CAF を正格なフィールドに持つ内側の構築子は遅延に浮かせず、次の規則で `let!` に束縛する。
- 変えた: `ww::is_value` / `safe` (`whnf_params`・`whnf_results`) と `value_through_casts`、`cpr.rs` の `shape_of` と `Rets`。静的な定数と関数を値とし、CAF を値としない。
- 変えた: `lower.rs` の `builds_value` / `builds_now` / `safe_now` (1 つの `builds_value` にした)。
- 変えた: `opt.rs` の `known_globals` (`known_global` を使う `let_strict` の「評価済みなので代入」と `known_scrut` の大域変数の `case`)。アトムの構築子のうち、構築が何も評価しない (`Values::value` が成り立つ) ものだけを既知とする。辞書のフィールドはすべて遅延 (aCHC の `classes.rs` の `strict: vec![false; n]`、CirkaLang の trait の辞書も `strict` が偽) なので、辞書は既知のままで、メソッドの静的な選択は失われない。`w = W bad` は既知でなくなる。`static_globals` で絞らないのは、辞書のフィールドが関数 (MIR ではクロージャ) で、辞書が静的なオブジェクトにならないため。
- 変えない: `opt.rs` の `beta` (2125 行付近) と `unroll.rs` の `bindable` (351 行付近)。線形の仮引数を遅延の `let` に束縛できるかで、Core Lint の Strict-Linear と同じ形の判定でなければならない。遅延の束縛は何も評価しない (MIR は作るかサンクにする)。
- 変えない: `opt.rs` の既知の構築子の `case` (3284 行付近)。線形のフィールドの束縛の可否で、評価の判定ではない。
- 変えない: `ww.rs` の `Spec::ok` の遅延の `let` (891 行付近)。遅延の束縛は MIR が作るかサンクにするかで、どちらも評価しない。変数が評価済みかは `ok` が別に決める。
- 変えない: `lint.rs` (876・911 行付近)。Lint は形の規則 (遅延の束縛が線形の値を捕まえない、unboxed の再帰の束縛がない) を検査する。
- 変えた: float-in の変数。前はすべての変数を評価済みとみなした (`any_var`) ため、aCHC で仮引数がサンク (`f (error "bad")`) のとき `let !w = W x` を遅延にして捨てた (BUG-0339 より古い誤り、BUG-0340)。評価済みと分かる変数 (`whnf_params` の仮引数、`let!`・`case` の束縛子、構築で計算したフィールドと newtype のフィールド、unboxed の束縛子、遅延に束縛した値) だけを数える。CirkaLang の代償: 評価済みと分からない変数を計算するフィールドに持つ構築子の `let!` は、使う経路へ沈まずに `let!` のまま残る。
- 変数の扱いは、ほかの Core のパス (正格化・先行評価・単純化器の浮上・`known_globals`) では前と同じ (評価済みとみなす)。正格化と先行評価は、値と判定したものを正格にしない側にだけ使うので、誤って値とみなしても遅延のまま残るだけである。`known_globals` は大域変数の最上位で、局所の変数がない。単純化器の浮上は内側の構築子を遅延に束縛するが、外側の `let!` がそれを評価し、その `let!` は `total` でも float-in でも捨てられない。ただし外側のフィールドが遅延のときは、外側の `let!` は内側を評価せず、遅延に束縛した内側の構築子は単純化器の `known` に入る。その穴は BUG-0340 の 3 つ目の場所で、この単位では直さない。`ww` と Core → MIR は評価済みと分かる変数だけを値とする。
- 変えた: 辞書の `let` の大域化 (`float_dict_lets`) の変数。鎖の束縛のうち `let!` と、値の遅延の `let` だけを評価済みとする (BUG-0340、c95684d9。試験 4cc08c9c)。

## 修正

- [x] 回帰テストを追加 (6d5ea8e4: `static_constructor_globals_are_values`・`float_in_keeps_strict_constructors_of_unevaluated_globals`・run v010 の `strict_fold_copies_stack`・`strict_copy_argument_error`。`tests/ir_hashes.rs` の `IRTHUNKS`)
- [x] 回帰テストを追加 (d9ed6586: run v010 の `strict_fold_caf_head_stack` (頭が実行時に計算する CAF の積み上げ値)・`strict_let_nested_constructor_error`、core の `let_strict_keeps_constructors_of_unevaluated_globals_strict`、mir の `nested_static_constants_are_static_objects`、achc diff の `strict_bang_constructor_error`。`static_constructor_globals_are_values` は `main` で `go` の結果を `let!` に束縛するように直した: `total` の引数の呼び出しは遅延の位置で、それ自体がサンクになるため)
- [x] 修正 (23c8e29b): 1 つの判定 `cirka_core::value::Values::value` と、MIR の静的なオブジェクトと同じ規則の `value::static_globals` (最小不動点)。上の箇所がそれを使う。Core → MIR は静的な大域変数を `force` せずに使い、入れ子の静的な定数も静的なオブジェクトになる。`force` せずに使った大域変数を `Module::unforced` に記録し (`whnf` と、静的な定数をそのまま渡す `lazy` の両方で。`lazy` の分は 4ce9651c、試験 b69022ee)、MIR の検証器が Perceus の後にすべてのビルドで、そのすべてが `Module::static_globals` にあることを確かめる (M0104、b20a5e59。最初の debug だけの確かめ `check_statics` を置き換えた)。`known_globals` も同じ判定にした (78698f06。試験 e2a2851f と `known_globals_are_values`)。float-in は評価済みと分かる変数だけを数える (b52c1ca2。試験 acdc188f の achc diff `strict_bang_constructor_parameter`)。辞書の `let` の大域化も同じ (c95684d9、BUG-0340)。float-in の合わせた解析 (0ed05be7、暖かい開始 8e33c472) は、`main` とコールバックの処理関数から届く束縛だけを解析し、float-in はそれだけを書き換える (aa711c16、試験 298d785e)。全体の実行 (a59e = 実行 52613032249) と IR の門 (a59d = 実行 52610591212) が通った
- [x] 残ったサンクの分類: 統合 (main be8463cc) の後の IR の門 52691869424 で CirkaLang の release に残った 40 本・352 のサンク (a59d では 42 本・551) を、持ち上げた元の関数ごとに出どころ (`Lazy`・定数の初期化・まだ説明できないもの) に分ける。先に、`Prelude.foldl` の特化に残った 7 個 (7 本に 1 個ずつ) と、`Vulkan.mapIO`・`Vulkan.Sys` の Storable の `peek`・`Vulkan.candidates` のサンクが、要素ごとに増えてリストの長さだけ深い再帰を残す形かを確かめる (診断の実行)。深さが伸びる形なら、長いリストで落ちる試験を先に作り、この票の続きとして直す。どれも伸びない形なら、残りは性能の話として別の票にし、この票を閉じる。U7b・U7c はこれを待たない。結果 (2026-12-30): 深さが伸びる形はなかった。352 個は、辞書の `zeroed` 334 (FEAT-1052)、`foldl` の写しの worker が `Nil` で組み立て直す対 7 (FEAT-1055)、`Lazy` 11 で、この票を閉じた (メモ)

## メモ

- MIR の検証器での確かめ (MIR のサンクごとの出所と、モジュールの正格の印) は FEAT-1050 で行う。
- コンパイル時間は `ci-bench` で確かめる: `Values::new` (静的な定数の最小不動点を含む) が単純化の 1 回ごとと、各パス (float-in・正格化・先行評価・辞書の大域化・`Spec::new`・Core → MIR) で走り、float-in は `whnf_params` を 1 回走らせるようになった。
- 変わると見込む IR: (1) 定数のリストのリテラルを持つプログラムすべて。正格なフィールドに静的な定数を持つ `$staticN` の初期化が `force` を
  しなくなり、静的なオブジェクトになる (確保と `force` が減る。CirkaLang の `List` はフィールドが正格)。`$staticN` を頭に持つ cons は遅延の
  位置でその場で作り、サンクにならない (`main$init$lam2` の 35 個、`storedBack$w` の 4 個、`foldl$f2` の要素ごとのサンク)。(2) 関数でない
  大域変数を正格なフィールドに持つ構築子の `let!` が残る (float-in が遅延にしない)。(3) `whnf_params` が関数と静的な定数の引数を評価済みと
  数え、その仮引数の `force` が消える (aCHC の高階関数の引数など)。
- 変わると見込む snapshot (`*.snap`): CirkaLang と aCHC の MIR・LLVM IR のダンプのうち、文字列以外のリテラルの構築子を入れ子にした定数を
  正格なフィールドに持つもの (`$staticN` の初期化の `force` が消え、LLVM では静的なデータになる)、トップレベルの関数を引数に渡すもの
  (仮引数の `force` が消える)、関数でない大域変数を正格なフィールドに持つ構築子を束縛するもの (`let!` が残る)。Core のダンプは、
  float-in の変化がある所だけ変わる。aCHC の正格なフィールドはまれなので、aCHC の変化は主に (1) と (3) である。
- IR の門の基準は a53 (実行 52562744285、cb129ebd) のまま取り直さない。b95e7a60 は `IRTHUNKFN` の行を `IRTHUNKS` の後に足しただけで、サンクの数え方は同じ (`thunk_names` の長さ) で、新しい行は合計の後に出て `IRHASH` の行と合計に入らない。10-testing.md の取り直しの決まりは基準の値が変わりうるときのためのもので、今回は当たらない (2026-12-29 のレビュー)。
- 「後」の表では、CirkaLang のプログラムに残ったサンクを、持ち上げた元の関数 (`IRTHUNKFN`) ごとにソースを読んで出どころ (`Lazy`・定数の初期化・まだ説明できないもの) に分ける。同じライブラリの関数は多くのプログラムに出るので、理由は関数ごとに 1 度書く。aCHC は合計と、増えたプログラムの名前だけを挙げる。
- a56 (実行 52573322387、3b86ad14) の確保の増加 (`fold_accumulator`・`borrow_unit_loop`・`borrow_loop`) の原因: float-in (b52c1ca2) が、CPR の worker が返す箱なしの組の箱入りのフィールド (`case step$w a n of UTup2 v k -> let! b = P v k`) を評価済みと数えず、`whnf_params` もそれを次の呼び出しに渡すループの仮引数を評価済みとしないため、wrapper が組み直す箱の `let!` が沈まずに 1 歩ごとに作られた。`whnf_params` と `whnf_results` を 1 つの最大不動点にした `ww::whnf_params_and_results` を float-in だけが使い、呼び出しが評価済みで返す組のフィールドを `ev` に入れる (試験 82b8e25d、修正 0ed05be7。`owned_loop` と `borrow_loop` に `max-allocs: 100` を足した)。`float_dict_lets` と `known_globals` は、局所の束縛の鎖か閉じた最上位の構築子だけを見るので、組のフィールドも仮引数も現れず、変えない。
- 2026-12-29 a57ya (実行 52586712070、4e25928b) で `owned_loop` と `fold_accumulator` は直ったが、`borrow_loop` と `borrow_unit_loop` の確保は変わらなかった。診断の実行 (a57ya2、実行 52596240144。main に入れない枝 `diag/p5-b0339-borrow` の 331dba6a で、float-in の前後と最適化の最後の Core と、合わせた解析の事実が落ちた場所を出した) で原因が分かった。float-in の時点で、`main` から届かない入口 (`Main.sink` → `Main.sink$w` → `Main.sink$io` → `Main.sink$io$w`、outer も同じ) が残っていた。`Main.sink$w` の Borrow の閉包 `λw. Main.sink$io a j k w` の引数 `w` が、繰り返し `Main.sink$io$w$c` の配列の仮引数と、出口で返す配列の結果を落とした。そのため繰り返しの中の使われない `let! (t (con MkPair w u))` 4 つが `let!` のまま残り、1 回りごとに `MkPair`・`MkUr`・`I#` を作った。`owned_loop` の届かない入口には閉包がなく、仮引数は呼ぶ所がないので評価済みのままだった。最適化の最後 (届かない入口を dce が消した後) の合わせた解析では、繰り返しの事実はすべて評価済みになる。
- 2026-12-29 直した (試験 298d785e、修正 aa711c16)。float-in は、`main`・コールバックの処理関数・(何かが raise するときの) 例外の hook から届く束縛 (`opt::live_globals`。dce と単純化器と同じ判定) だけを解析し、書き換える。届く集合は float-in の 1 回の呼び出しにつき 1 度だけ求める。届かない束縛の事実は空虚なので使わず、その本体は書き換えない。後のパスは、届かない束縛への新しい参照を作らない (新しい参照は、届く束縛の展開と写しからしか生まれない)。float-in の前に dce を足す案は採らない。途中で束縛を消すと、後のパスが同じ名前を作り直すため (単純化器の注釈)。`whnf_params`・`whnf_results`・`evaluated_params` と Core → MIR は変えない。`main` が名指さない `f` を試していた float-in の単体試験 3 つは、`main` が `f` を名指すように直した (試すコードと assert は同じ。全部の一覧は 298d785e の説明)。合わせた解析の暖かい開始と仕事の数 (8e33c472。IR の門の `IRFLOATIN-*` の行は 18b72d41) も入った。`owned_loop` の import の後の空行を戻した (5517bc71。a57z で `owned_loop` の IR のハッシュは変わらず、ソースの位置は IR に届かない)。
- 2026-12-29 a58 (実行 52599584542、08151e9a = 直す前の木): achc-diff は GHC 9.4.7 と 133 本を比べ、`GHC disagrees` は 0 件。`strict_bang_constructor_error` (この票) と `strict_bang_constructor_parameter` (BUG-0340) は「-O2: output differs」だけで赤だった (`+unreachable`・`+done two`)。2 つの期待出力は GHC と一致し、直す前の aCHC が間違っていた。GHC の側の確かめは、これで済んだ。単体は、`known_global` の 2 つ・`float_dict_lets_keep_strict_constructors_of_lazy_variables`・a55 の 4 つの、計 7 つが赤だった。
- 2026-12-29 IR の門 (a59d、実行 52610591212、a21f89c4 = この票・BUG-0340・BUG-0341・FEAT-1051 と main 7b49b115 の木) を、a57z (実行 52594119990、3b74e845 = main のコンパイラ) と比べた。1001 本のうち同じは 252、変わったのは 749 (CirkaLang の release 181・debug 168、aCHC の release 205・debug 195)、足したものと消えたものは 0。CirkaLang の release 271 本で、サンクのあるプログラムは 141 → 42 本、サンクは 8356 → 551 (減ったのは 138 本、増えたのは 0 本。debug は 138 → 41 本、8168 → 544)。ディレクトリごとでは、v010 が 96 → 35 本 (7777 → 513)、v006 が 8 → 4 (196 → 20)、bench/sprites が 142 → 7、v007 が 38 → 1、v003 が 20 → 10 (遅延のストリーム)。v002・v001・v004・v005・packages・bench/n-body は 0 になった。aCHC の release 244 本は 35443 → 35451 で、増えたのは `strict_bang_constructor_error` (7 → 11) と `strict_bang_constructor_parameter` (16 → 21) の 2 本だけ。前は評価を飛ばして出力が違っていたので、正格なフィールドの変数が評価済みと分からない所にサンクが残るのは正しい変化である。合わせた解析の繰り返しは最大 3 回 (`h2/numeric.hs`)、work/first は最大 2.06 (`diff/expr_parser.hs`) で、作業リストの票の条件 (5 回か 10 倍を超える) に届かない。`ci-bench` (基準 7b49b115) で印の付いたものは 0。`chess-step` は時間 0.903・命令数 0.894 で速くなった。1% を超えて動いたほかのものは、命令数が同じか、noisy の幅が重なる。
- 2026-12-29 全体の実行 (a59e、実行 52613032249、a21f89c4。Windows のテストと macOS のランタイムのクロスを含む) が通った。残ったサンクは、IRTHUNKFN で 130 の関数に分かれる (Prelude 189・Vulkan 151・Main 95・Vulkan.Sys 89・Gui 22 ほか)。分類は「残ったサンクの分類」の箱で行い、それが済むまでこの票は in-progress のままにする (2026-12-29 のレビューの決定。悪くなったプログラムがないので、main に入れる条件からは外した)。
- 2026-12-29 診断の実行 a59g (実行 52620388857。main に入れない枝 `diag/p5-b0339-thunks` の e918cb16 で、Core → MIR がサンクを作る所ごとに、持ち上げた元の関数と式の形を記録した) で、MIR で数えたサンクと LLVM IR のサンクの関数は、271 本すべてで一致した (計 551。IR の門の `IRTHUNKS` とも一致)。形は、`let!` で始まる計算が 335 (36 本)、評価済みと分からない変数を持つ構築子が 214 (22 本)、`case` が 2。`Prelude.foldl` の特化 (ゲームの 7 本。1 本あたり 26 か所の `con Prelude.:: [var:z]` と 1 か所の `con Prelude.MkPair [var:z,var:z]`) と `Vulkan.parseOne$w` (16 本の `con Prelude.:: [var:acc]`) は、積み上げ値を包む cons が 1 要素ごとにサンクになる形で、最後に評価するとき、リストの長さだけ深く再帰する (この票の元の形)。原因: float-in は合わせた解析 (`ww::whnf_params_and_results`) で積み上げ値を評価済みと証明し、`let!` の cons を遅延にして呼び出しの引数へ沈める。Core → MIR は 2 つの解析を別々に使う (`lower.rs` の `whnf_params_counted` と `whnf_results_counted`)。積み上げ値の最初の値が unboxed の組の結果を通してしか評価済みと分からないので、MIR は証明できず、サンクにする。直し (レビューで決定): Core → MIR も、下ろす Core で計算した合わせた解析から、仮引数と結果の事実を取る。その条件として、MIR は飽和した呼び出しと組を返す所ごとに、事実が評価済みと言う値を自分の判定でも評価済みと言えるかを、すべてのビルドで確かめる (言えなければ内部エラー)。赤の試験 (小さいスタックで動かす `Game.Input.carry`・同じ形の `foldl`・`parseOne` の相互再帰・組を積む `foldl`) と、この確かめを先に作る (枝 `fix/p5-b0339-mir-joint`)。
- 2026-12-29 ガードのレビューで足した 2 点 (枝 `fix/p5-b0339-mir-guard-more`。赤の試験 f87f7f21、修正 c13dc86d と 2356342b): (1) `ww` の解析 (`whnf_params`・`whnf_results`・合わせた解析) は、仮引数を `split_fun` ではなく MIR と同じ `ww::value_params` (すべての `Λ` を通して `λ` を数える。MIR の `lam_chain` もこれを呼ぶ) で数え、呼び出しを `ww::value_spine` (値の引数の間の型適用も飛ばす。MIR の `spine` もこれを呼ぶ) でほどく。`λx. Λb. λy.` (値の仮引数の後の多重度 0 の型の束縛) で、事実の長さが MIR と違って MIR が事実を捨てる一方、解析は本体で `x` を評価済みとして `g x` の事実に渡していた。(2) コールバックの処理関数・export した関数・例外の hook の仮引数の事実を、Core → MIR が事実を求めた直後に 1 度ずつ確かめる (`check_entry_facts`。真の事実は内部エラー)。
- 2026-12-29 Core → MIR も合わせた解析の事実を使う (枝 `fix/p5-b0339-mir-switch`。赤の試験 71d041fe、修正 3668f9ac): `Lowerer::run` は、下ろす Core で `ww::whnf_params_and_results_counted(p, None, …)` を 1 度呼び、仮引数と結果の事実を取る (`live = None` ですべての束縛を数えるので空虚な事実はなく、最後の dce の後は float-in と同じ事実、届かない束縛が残れば弱いだけ)。信頼する呼び出しと戻りはガードが確かめる。まだコンパイルも実行もしていない (CI 待ち)。
- 2026-12-29 残ったサンクの分類 (診断の実行 a59i = 52631732479。BUG-0339 の最初の修正の後、CirkaLang の release の 271 本で 551 個):
  - 蓄えに cons や組を積むもの 205 個 (深さが伸びる): `Prelude.foldl` の複製 189 個 (ゲームの 7 本。`Game.Input.Holder`・`Game.Input.Change` の cons と `MkPair` 7 個) と `Vulkan.parseOne$w` の 16 個 (`Vulkan.Instr` の cons)。切り替え (Core → MIR が合わせた事実を使う) の前は、どれも合わせた解析 (`whnf_params_and_results`) だけが評価済みと分かる蓄えと見ていたが、切り替えで消えたのは `parseOne$w` の 16 個だけで、`foldl` の複製 189 個は残った (理由は未解明。下の 2026-12-30 の IR の門の項)。
  - `(let! (t (List X) (Foreign.zeroedList$sN$w K)) (con Foreign.MkCArray (X) t))` が 323 個: `Storable (CArray n a)` の `zeroed` (辞書の関数でないメソッド) と見られる。設計どおりで、性能の票 FEAT-1052 にした。
  - v003 の遅延の列が 10 個 (`Lazy`)。
  - 残りの 13 個の出どころ: `Lazy` 1 (v007/array_reads)、辞書のメソッド 2 (v006/storable の `main$init$lam2` と `sizes$init`、入れ子の CArray の `zeroed`)、遅延の位置に置いた値 10 (v010/game_paced の `MkPacedRun` 8、v010/wide_results_tail の `pong4$w$c` の `a :: xs` 1、v006/extern_callbacks の `mkPtFn$handler` 1 = BUG-0342)。
- 2026-12-30 守りだけ (b10ccf8b、足すものの前) の全体の実行 52633677697 は赤だった: cirkalang-run 32 件、cirkalang-rest 2 件 (`gui_sdl_programs_compile`・`cirkalang_fmt_to_v2_conversions`)、misc 2 件 (`bench_bullet_hell_runs_its_words`・`bindgen_run`)。ICE は 4 種類だけで、どれも `Foreign.cirka` の `impl[many n : Int, erased a : _, Storable a] Storable (CArray n a)` (と `Eq (CArray n a)`) の辞書の形 `λn. Λa. λdict. …` から来た: `Foreign.pokeArrayN` の仮引数 2・`zeroedList`・`peekArray`・`resize` の仮引数 1 (渡した変数はどれも `n`)。解析は `n` を評価済みと数え、MIR は長さの合わない事実を捨てて `n` を分からないものとして渡した。守りに足すもの 1 (`value_params`) は、`CArray` を使うプログラムで必ず要るものだった。この 36 件の既存の試験が、`type_binder_after_parameter.cirka` とともに回帰を守る。
- 2026-12-30 守りに足すもの (b976025a) の確認 (実行 52645502785、`lint,unit,cirkalang-run,misc`) は緑だった。unit は 1336 通過・0 失敗・1 無視、cirkalang-run は 244 通過・0 失敗・0 スキップで、守りだけで落ちた 32 件はすべて通った。misc は 241 通過・0 失敗・9 無視で、`bench_bullet_hell_runs_its_words` と `bindgen_run` も通った。どのログにも ICE の行はない。
- 2026-12-30 切り替え (95927f18。守りと足すものを含む) の確認 (実行 52647457656、`lint,unit,cirkalang-run,cirkalang-rest,apps,misc`) は緑だった。unit は 1338 通過・0 失敗・1 無視で、MIR の単体 `lazy_cons_onto_jointly_evaluated_accumulators_is_built_at_once` も通った。cirkalang-run は 248 通過・0 失敗・0 スキップで、71d041fe の 4 つの実行の試験 (4 MiB のスタック) も通った。cirkalang-rest は 82 通過・0 失敗で、守りだけで落ちた `gui_sdl_programs_compile` と `cirkalang_fmt_to_v2_conversions` も通った。apps は 13 通過 (656 例)、misc は 241 通過・0 失敗・9 無視。どのログにも ICE の行はなく、守りだけで落ちた 36 件はすべて通った。
- 2026-12-30 守りと足すもの 2 点 (b976025a) の IR の門 (実行 52653920317) を a59d と比べた。IR のある 995 版は 1 つも変わらず、足されたのは新しい試験 `type_binder_after_parameter` の release と debug の 2 つだけだった (サンクは 0)。IRTHUNKS・IRTHUNKFN も同じで、IRFLOATIN は測った版の数 (989 → 991) だけが違う。守りと足すものは、既存の試験の生成コードを変えない。値の仮引数の後に型の束縛子が来る `Eq (CArray n a)`・`Storable (CArray n a)` の辞書の関数も変わらなかった。辞書の関数の本体では `n` がメソッドの閉包に捕まるだけで、その関数自身は `n` を force しないから、と見ている (ダンプは取っていない見立て)。
- 2026-12-30 切り替え (95927f18) の IR の門 (実行 52657971571) を、守りと足すものの実行 (52653920317) と比べた。IR のある版は 997 → 1005 で、足した 8 は 71d041fe の 4 つの試験の release と debug (サンクはすべて 0)。同じ 891、変わった 106 (CirkaLang の release 51・debug 40、aCHC の release 9・debug 6)、消えたものは 0。変わった版の IR はすべて小さくなった (大きさの合計 241,485,083 → 240,817,903)。サンクが増えた版は 0:
  - CirkaLang のサンクは release 551 → 526、debug 544 → 519。消えたのは `Vulkan.parseOne$w` の 16 (16 本で各 1)、game_paced の `MkPacedRun` 8 (`Main.main$init$lam1`)、wide_results_tail の `pong4$w$c` の `a :: xs` 1。IRTHUNKFN のほかの違いは Vulkan の lambda の番号の付け替えだけ (番号を外して版ごとに足すと同じ)。aCHC のサンクの数は変わらない。
  - サンクの数が同じで変わった 70 の版 (CirkaLang 55、aCHC 15) は、合わせた事実で force が減ったと見ている。IR が小さくなったことと合うが、関数ごとには見ていない見立てである。
  - `foldl` の複製 189 個 (game_input・game_keys・game_fixed・game_run・game_run_limit・game_fixed_run・game_test の 7 本、各 27) は、切り替えの後も残った。理由は未解明。189 個は `Game.Input` の `released1`・`padRemoved` の `foldl (\acc, h => letGo …) (cs, Nil) hs` の写しで、worker が組の蓄えを 2 つの仮引数に分け、それに `Holder` と `Change` を積む (a59i の形の記録では、game_input の 27 個は `Change` の cons 4、`Holder` の cons 22、`MkPair` 1 で、評価済みと分からない引数はどれも蓄えの `z`)。
  - 赤の試験 `game_input_carry_stack` が見るのは `carry` (`foldl pushEvent (reverse kept) es`、`G.Event` の cons) で、`letGo` の fold ではない。残った 189 個は、次の単位で診断の実行 (game_input の 1 本) をして、事実が落ちる所を調べてから直す。
- 2026-12-30 統合 (main be8463cc。BUG-0340 を含む) の後の IR の門 52691869424 で、CirkaLang の release のサンクは 352 個・40 本 (a59d では 551 個・42 本)。数は、`IRTHUNKFN` の行の数を、持ち上げた元の関数ごとに (`$lam`・`$clo`・`$thk` の番号と `$f` の番号を除いた名前で) 足したもの。
  - 多いもの (個数、本数、1 本あたり): `Vulkan.mapIO$io$f…` 91 (31 本、30 本は 3 個・1 本は 1 個)、`Main.main$init` 67 (26 本、1〜5 個)、`Vulkan.Sys.impl$Storable$419$peek` 60 (30 本、2 個)、`Vulkan.Sys.impl$Storable$416$peek` 32 (32 本、1 個)、`Vulkan.candidates$c` 31 (31 本、1 個)、`Gui.loopFrom$w$c` 16 (8 本、2 個)、`Vulkan.open$w$c` 8 (4 本、2 個)、`Prelude.foldl$f…$w$w` 7 (7 本、1 個)、`Vulkan.present$w$c` 6 (3 本、2 個)。
  - 残りの 34 個は 11 本にあり、lazy_stream の 10 個 (`fibs`・`filterS`・`from`・`mapS`・`sieve` に 2 個ずつ) を含む。ほかの 10 本は 1 本に 1〜5 個。`Vulkan.parseOne` のサンクは 0 になった (a59d では 16)。
- 2026-12-30 foldl の特化に残った 7 個は、game_input・game_keys・game_fixed (`Prelude.foldl$f5$w$w`)、game_test (`$f8`)、game_run (`$f24`)、game_run_limit (`$f26`)、game_fixed_run (`$f29`) に 1 個ずつある (統合の前の main の IR の門 52673228472 では 27 個ずつ、189 個。BUG-0340 の直しで減った)。どの値のサンクかは、まだ確かめていない。レビューの判定 (2026-12-30) により、この 7 個と上の Vulkan のサンクの形を、U7b・U7c を止めずに次の単位で確かめる。
- 2026-12-30 残ったサンクの分類 (352 個・40 本): 深さが伸びる形は 0 個。
  - 数え方: 診断の枝 `diag/p5-b0339-shapes4` (main be8463cc に、`diag/p5-b0339-thunks` の 3 コミットを cherry-pick したもの。main には入れない) の `thunk_shapes` を misc で流した (実行 52727794121)。`DIAGTHKX` の行 (サンクごとに、サンクにした Core の式を 1 行、300 字まで) を式の形で分けた。`DIAGTHK` の個数は、プログラムごとと合計 (352 個・40 本) で IR の門 52691869424 の `IRTHUNKFN` と一致する。関数ごとでは 10 個 (5 本に 2 個ずつ) の名前が違うが、3 段より深く入れ子の lambda から持ち上げたサンクに `Lowerer::fresh_name` (`SHOWN = 3`) が根の関数の名前を付けるためで、同じサンクである。
  - 辞書の `zeroed` (332 個・34 本): `impl Storable (CArray n a)` の `zeroed` (= `MkCArray (zeroedList n)`)。式 `(let! (t (Prelude.List E) (Foreign.zeroedList$sN$w n)) (con Foreign.MkCArray (E) t))` に両端まで合うものを数えた。局所の自由変数がないので、前の回の値を捕まえられない。要素と長さ: `CChar` 256 が 184 (`Vulkan.mapIO` の写し 91、`Vulkan.Sys` の `peek` 92、`Main.namesOf$io` 1)、`CUInt` 2 が 31 (`Vulkan.candidates`)、`VkMemoryHeap` 16 と `VkMemoryType` 32 が 31 ずつ、`VkOffset3D` 2 が 30 (15 本。フレームごとの `Gui.loopFrom`・`Vulkan.present`・`Gui.present`・`Main.oneRound`)、`CFloat` 4 が 17、ほか 8。
  - 入れ子の辞書の `zeroed` (2 個、storable の `Main.main$init$lam2`・`Main.sizes$init`): `CArray 2 (CArray k CFloat)` の `zeroed` で、内側の辞書を受け取る汎用の `Foreign.zeroedList$w$w` を使う。CAF の初期化とループでない IO にだけある。
  - `foldl` の写しの `Nil` の対 (7 個・7 本に 1 個ずつ): `Game.Input` (`lib/cirkalang/game/Game/Input.cirka` 295・308 行) の `foldl (\acc, h => letGo …) (cs, Nil) hs` の写し (`$f5`・`$f8`・`$f24`・`$f26`・`$f29`)。7 個とも式は `(con Prelude.MkPair (…) z z)` で、worker が 2 つに分けた対の積み上げ値を `Nil => z` で組み立て直すもの。
  - `Lazy` (11 個): lazy_stream の `delay` の本体 10 個 (`fibs`・`from`・`mapS`・`filterS`・`sieve` に 2 個ずつ) と、array_reads の `delay (\_ => panic "never forced")` (41 行) 1 個。`Lazy` のほかのサンクがあるのは 38 本。
- 2026-12-30 2 本を IR の文で確かめた (`ir_text` の診断の実行 52721521818・52724496178。復号した文は、どれも門の `IRHASH` の長さと FNV-1a 64 に一致):
  - vulkan_spirv_file の 9 個 (辞書の `zeroed`): release の IR で割り当ては 9 か所、見出しは 0x0300000000000001 (サンク、捕まえる値 0 個)。本体は `Foreign.zeroedList$sN$w` を 1 回呼ぶだけ。使う所ごとに作る 5 欄の `Storable` の辞書の最後の欄に入り、一度も強制されずに辞書と一緒に解放される (遅延の `let` にするのは `crates/cirkalang-lower/src/lib.rs` の 928 行あたり)。
  - game_input の 1 個 (`Prelude.foldl$f5$w$w$thk1`): 見出しは 0x0302000000000001 (捕まえる値 2 つ)。ループの 3 つの写し (`$u`・`$slow`・`$slow$u`) の出口でだけ、呼び出し 1 回に 1 つ作り、割り当ての直後に強制する。ループの次の回には渡さない (深さ 1)。
- 2026-12-30 閉じた: 深さが伸びる形がないので、「修正」の最後の項目の決まりどおり、残りを性能の票にした。辞書の 334 個は FEAT-1052 (FEAT-1050 では許す出どころ)、`Nil` の対の 7 個は FEAT-1055 (新規。FEAT-1050 の前になくす)、`Lazy` の 11 個は設計どおり。
