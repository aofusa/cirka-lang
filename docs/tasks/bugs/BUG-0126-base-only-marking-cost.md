# BUG-0126: 基の型だけを取るメタ変数の印付けが値を何度も複写し、Vulkan のゲートで推敲が 1.6 倍遅い

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0307 の Phase 1-4 のゲート (項目 5、Vulkan の `cirka check`)、7e20677
- 関連: BUG-0081, FEAT-0307, FEAT-0306, FEAT-0255

## 現象

FEAT-0307 の項目 5 のゲートは、Vulkan.Sys (宣言 4,471 個、`vulkan_core.h` 全体) を取り込むプログラムの
`cirka check` の時間を main と比べる。7e20677 (feat/cl-v010-syntax のコードの先頭) で:

- `use` (Vulkan を呼ぶプログラム、`tests/bindgen.rs` の `VULKAN_MAIN`): v2/main = 1.177。上限 1.10 を超えて失敗。
- `none` (取り込むだけ): 1.000。
- 推敲 (elaborate) の段が、どの組 (v2、legacy、ライブラリが v2) でも 3.40-3.58 秒。main と FEAT-0255 の基点では
  2.14-2.22 秒。構文解析と下ろす段は同じ。
- Phase 1-4 の始まり (24ce7d2) では main と同じなので、原因は Phase 1-4 にある。

callgrind (決定的) で `use` の検査を数えると、main 10,394,317,788 Ir、HEAD 12,367,353,292 (legacy の
プログラム) と 12,371,550,981 (v2)、つまり 1.190 倍。自身のコストの main → HEAD:

| 関数 | main | HEAD |
|------|------|------|
| `<tt::Val as Clone>::clone` | 355 M | 882 M |
| `drop_glue::<tt::Val>` | 349 M | 830 M |
| `<tt::Elim as ConvertVec>::to_vec` | 371 M | 702 M |
| `Ev::mark_base_only` | 0 | 142 M |
| `Ev::eval` | 92 M | 187 M |
| malloc / free / memcpy | | +268 M |

小さな新しいもの: `Cxt::clone` 39 M、`Ev::unalias` 15 M、`Ev::refinement` 13 M、`Elab::iterate_variances` 12 M、
`Ev::refinements` 10 M。

含めたコストでは、`Ev::propagate_base_only` (11,512 回) → `mark_base_only` (3,811 回 + 再帰 3,406 回) が、
増えた 1.97 G Ir のうち約 1.69 G Ir を占める。

## 再現手順

```sh
# FEAT-0307 の項目 5 の Vulkan のゲート (Docker 内)。callgrind:
valgrind --tool=callgrind cirka check main.cl   # Bindings = Vulkan.Sys、main.cl = VULKAN_MAIN
```

## 期待される動作

推敲の時間が main と同じ程度 (callgrind で HEAD/main が 1.05 以下、ゲートの時間の上限は 1.10)。
印を付けるメタ変数の集合は変えない。

## 原因

BUG-0081 (87f9888) の基の型だけを取るメタ変数 (base-only) の印付け `Ev::mark_base_only`
(`crates/cirkalang-elab/src/eval.rs`) が、値を何度も複写していた。

- 各段で `self.force(v.clone())` をする。値の複写は深い (引数、スパイン、閉包の環境) ので、木を一度たどるのに
  段の数だけ部分木を複写する。
- 関数型とラムダでは、閉包の本体を `self.inst(&c, Val::var(lvl))` で評価する。`inst` は環境を複写し、評価した
  本体の中の `Term::Lam` はまた環境を複写して閉包を作る。メタ変数の解は文脈の変数の上のラムダの列
  `\x0 .. xk. t` (`Ev::solve`) なので、解を一度たどるのに k² 個の値を複写する。構造体の `peek` や `==` の
  ような、フィールドの多い (`VkPhysicalDeviceLimits` は 106 個) インスタンスの本体では k が大きい。
- `match` では項を複写する (`Term::Case(c.clone())`)。
- `propagate_base_only` は base-only のメタ変数が解かれるたびに解の全体をたどり (`solve` など 3 か所)、
  `elab.rs` はトレイトの目標と定義域をたどる。同じ大きな解を何度もたどる。

## 修正

- [x] 回帰テストを追加
- [x] 修正
- [x] 独立した健全性のレビュー (c85577a)
- [x] callgrind で HEAD/main が 1.05 以下 (Vulkan の `use` の検査、親が測る): 1.025 (legacy)・1.026 (v2)
- [x] FEAT-0307 項目 5 の Vulkan のゲートが通る
      (根拠: bb451a2 の `cirka check` の時間の比 (v2 / `main`、3 回の交互の中央値) は none 1.070・use 1.025 で、限度 1.10 以下。use の callgrind の命令数の比は
      1.026 (legacy も 1.026、10,664,743,239 と 10,665,182,756 に対し `main` は 10,394,317,788 Ir)。7e20677 の最初の計測は use 1.177 で落ち、callgrind は 1.190 だった。
      計測中、ほかの VM が同じ計算機で動いていたため時間の比にはばらつきが乗るが、判定は負荷で変わらない callgrind の比にも支えられている。
      bb451a2 と 7e20677 の生成物の同一性の確認 (671 件が同じ、違いは 0)。bench-report.md「`Vulkan/Sys.cirka` のゲート」)

## メモ

### 修正の内容

`crates/cirkalang-elab/src/eval.rs` の `Ev::mark_base_only` を、値を複写せずに読むようにした。印を付ける集合は
変えない (下の「同じ集合である理由」)。スタックの予算を越えたら燃料切れ (E1220) にする所はそのまま
(`mark_base_only` と新しい `mark_term` の入口で `stack::exhausted()` を見る)。

1. **値は参照のまま読む。** `force(v.clone())` をやめ、頭が解かれたメタ変数でない値はそのまま読む。
   スパイン、引数、`match` の環境も参照で回る。`match` の選択肢は `tt::case_any` (`term_any` の
   `Case` の部分を切り出したもの) で、項を作らずにたどる。
2. **閉包の本体は項としてたどる** (`Ev::mark_term`)。閉包の環境は借りたまま、その下で束縛する新しい変数だけを
   別の `Vec` に積む (`WalkEnv`)。項ごとに、評価した値をたどるのと同じ印を付ける:
   - `Pi` / `Lam`: 束縛の型をたどり、新しい変数を積んで本体へ進む。値の `Pi` / `Lam` を `inst` して
     たどるのと同じ。ラムダの列 `\x0 .. xk. t` は 1 つの環境を伸ばすだけで、複写は k² から 0 になる。
   - 変数: 環境の値をそのまま (参照で) たどる。大域名、型、リテラル: メタ変数を含まない。
   - 未解決のメタ変数、`InsertedMeta`: そのメタ変数と、`eval` が渡す環境の値。
   - 適用: 頭が大域名、未解決のメタ変数、または中立値・構築子・データ型に束縛された変数なら、`apply` は
     引数をスパインに足すだけで何も落とさないので、頭と引数を項のままたどる。
   - それ以外 (`let`、`match`、ラムダや解かれたメタ変数の適用): 評価して値をたどる (`mark_evaluated`)。
     評価で引数や選択肢が落ちることがあるので、ここは前と同じ値をたどる。
3. **同じ解は一度だけたどる** (`Metas::base_marked`)。解の全体を最後までたどった解かれたメタ変数を覚え、
   次に会ったら飛ばす。解がそのまま (適用なし) 現れたときと、変数だけに適用されて現れたとき
   (`?m x y`、文脈の変数に適用された `InsertedMeta`) に飛ばす。それ以外の引数に適用されたときは、適用した値を
   たどる。途中で燃料切れになった walk では覚えない。`propagate_base_only` も同じ所を通るので、解かれた直後に
   たどった解は以後たどらない。

### 同じ集合である理由

- 2 の項のたどり方は、どの形でも「`eval` した値を前の方法でたどる」と同じ印を付ける。評価が何かを落とし
  うる形 (ラムダの適用、構築子での `match`、使われない `let`、解かれたメタ変数の適用) は評価してから
  たどるので、前より多くも少なくもならない。ブリーフにあった「閉包の環境と本体の項のメタ変数をたどる」
  案は、評価が落とす部分 (`(\_ => Int) ?f` の `?f`、構築子で選ばれなかった選択肢、使われない `let` の値)
  にも印を付けてしまい、前より多くなる。多く付けると洗練型を取れるメタ変数を縛り、プログラムを拒みうるので、
  評価が何も落とさない形だけを項のままたどる。
- 3 で飛ばすのは、たどっても新しい印が付かないときだけ。解は変わらない (解の代入は一度だけ)。前に解を
  たどったとき、その中の未解決のメタ変数には印が付いた。そのうち後で解かれたものは、解かれたときに
  base-only だったので `propagate_base_only` がその解をたどった。前に解かれていたものは、その時に解を
  たどった。今たどる値の部分は、前にたどった部分か、その後に解かれたメタ変数の解の部分なので、どちらも
  印が付いている。変数だけに適用した解の値は、解を新しい変数で開いた値と同じ部品からなり (評価は変数の
  番号を比べない)、`match` が変数で止まるのも同じなので、新しい印はない。
- 燃料: 燃料は `match` の頭の定義を展開するときに減る。項のままたどる所は前と同じ `match` を一度ずつ
  評価し、飛ばした walk は評価しないので、使う燃料は前と同じか少ない。前に燃料切れにならなかった定義が
  燃料切れになることはない。

### テスト

`crates/cirkalang-elab/src/tests.rs`。前の walk をそのままテストの中に参照の実装 (`base_only_reference`) として
写し、同じ `Metas` で新しい `mark_base_only` と印の集合が一致することを、1 つ印を付けるごとに確かめる。

- `base_only_marking_of_closures_is_unchanged`: 入れ子の関数型、閉包の環境と `InsertedMeta`、引数を落とす
  ラムダの適用、構築子での `match` (1 つの選択肢だけ)、変数で止まる `match` (全部の選択肢と戻りの型)、
  使われない `let`、環境の未解決のメタ変数の適用。
- `base_only_marking_through_solutions_is_unchanged`: 解かれたメタ変数の連鎖、2 つのメタ変数が同じ解を
  持ち何度も現れる場合、引数を落とす解 (たどった後も、変数以外に適用すれば落とす)、引数で `match` する解
  (構築子に適用すると 1 つ、単独や変数への適用では全部)、閉包の中で環境の構築子に適用された解。
- `base_only_marking_of_metas_solved_later_is_unchanged`: 印を付けた後に `unify` で解かれたメタ変数
  (解かれたときに解に印が付き、もう一度たどっても同じ)、base-only になる前に解かれたメタ変数 (会った所で
  解をたどる)。

BUG-0081 と base-only の既存のテスト (`base_only_marking_stops_at_the_stack_budget` を含む) は変えていない。

### レビュー

c85577a の独立した健全性のレビューでは、健全性の指摘はなかった。`Metas::base_marked` の前提 (解は後から変わらず、
base-only のメタ変数が解かれれば解に印が付く) は、解を書くすべての所で成り立つ: `Ev::solve` と枝刈りの 3 か所は
`propagate_base_only` を呼び、ほかの書き手 (`elab.rs` のエラーにしたメタ変数) は `Val::Error` を入れる。
テストの抜けが 2 つ指摘され、次の commit で足した: 途中で切れた walk が解を覚えないこと
(`cut_base_only_walk_leaves_the_solution_unmarked`)、解の中のメタ変数が後で単一化で解かれた後の、変数に適用した
解の飛ばし (`base_only_skip_after_a_meta_of_the_solution_is_solved`)。

### 測定 (親、Docker のリリースビルド)

- 同一性: 7e20677 と c85577a の `cirka build --emit=llvm --dump=core,mir-opt` を、CirkaLang の run と verify
  (-O0・-O2)、fail (-O0) のテストと bench の 14 ソースで比べた。671 件すべてで、終了コード・メッセージ・
  最適化前の Core・最適化後の MIR・LLVM IR が同じ (うち 301 件は、両方が同じく失敗する fail のテスト)。
- callgrind (Vulkan の `use` の検査、`cirka check --time-passes`、命令数):

  | | main | 修正前 (7e20677) | 修正後 (c85577a) |
  |---|---|---|---|
  | legacy のプログラム | 10,394,317,788 | 12,367,353,292 (1.190) | 10,658,708,243 (1.025) |
  | v2 のプログラム | — | 12,371,550,981 (1.190) | 10,663,793,961 (1.026) |

  残りの差 (+2.6%) は下の小さなコスト、名前の変わった関数 (`lex` → `lex_with`、`infer_refined` →
  `infer_with`) の差、malloc と free。
- CI: c85577a で unit・cirkalang-run・cirkalang-rest・misc (ハーネス 2199 件、失敗 0、skip 15)、4678029 で
  unit、0e81da8 で lint (fmt と clippy、整形のパッチは空)。

### 残り

- FEAT-0307 項目 5 の Vulkan のゲート (実時間) は、feat/cl-v010-syntax への合流の後に測り、通った (修正の項の最後の項目)。
- 小さな新しいコスト (`Cxt::clone` 39 M、`Ev::unalias` 15 M、`Ev::refinement` 13 M、
  `Elab::iterate_variances` 12 M、`Ev::refinements` 10 M、合わせて約 0.09 G Ir、main の 0.9%) は直していない。
  `refinements` の先頭の `force(ty.clone())` は所有した値を返すために要る複写で、明らかに省けるものでは
  ない。`Cxt::clone` と `iterate_variances` は `elab.rs` にあり、BUG-0069 の作業と重なるので触れていない。
  測定で 1.05 を越えたら、これらを別に見る。
