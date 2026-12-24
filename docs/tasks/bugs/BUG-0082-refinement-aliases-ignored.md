# BUG-0082: 型の別名で書いた洗練型が、値の検査にも仮定にも使われない

- 状態: done
- 重大度: critical
- 発見箇所: FEAT-0306 (項目 1 のレビュー。`hs : List (nz -> Int); hs = gs`)
- 関連: BUG-0074, BUG-0080, FEAT-0306, FEAT-0232

## 現象

洗練型の別名 (`nz : Type; nz = {d : Int | d /= 0}`) で書いた型は、洗練のない型として扱われる。

- 値を `nz` に照合しても印 (`primRefine`) が付かず、何も検査されない: `x : nz; x = 0` も、`f : nz -> Int` への `f 0` も
  診断なしに通る。
- 逆に、`nz` 型の変数の洗練は検査器が仮定しない: `f d = divNZ 10 d` は「cannot prove the refinement `d /= 0`」になる。
- ところが単一化は別名を展開するので、`nz` は `{d : Int | d /= 0}` と同じ型になる。データ型の引数を通すと、検査されない
  値が洗練された値として通り、受け取った側が洗練を仮定する: 下の 2 つ目の例 (`xs : List nz; xs = [0]` を
  `List {d : Int | d /= 0}` の仮引数に渡す) は `--contracts=check` でも診断なしに通り、0 で除算する (SIGFPE、終了コード 136)。
  洗練型だけで書いたプログラムで、BUG-0080 (`List Int` を洗練型のリストとして渡せる緩さ) とは別に起きる。同じ仕組みで
  `Data.Array.index` の添字は範囲外を読みうる (メモリ安全の違反)。FEAT-0306 の項目 1 の前から (`check_refined` は `force`
  だけで型を見る)。

洗練型を名前で書く利用者には、書いた洗練が検査されないことも分からない。

推敲器の厳密な単一化 (ADR-158) は、関数の型の中の洗練を片方だけ別名で書いたもの (`List (nz -> Int)` と
`List ({d : Int | d /= 0} -> Int)`) を、別名を展開して同じ型とみなしていた。`nz` に照合する値には印が付かないので、洗練
された仮引数を持つ関数が検査なしに `0` を受け取った (FEAT-0306 のレビュー。`hs = gs` の後の `h 0` が 0 で除算)。これは
FEAT-0306 で、別名を展開せず違う型 (E1200。別名の注付き) にして塞いだ (`fail/refine/refined_function_alias`)。

## 再現手順

```cirka
module Main

nz : Type
nz = {d : Int | d /= 0}

f : nz -> Int
f d = divNZ 10 d

x : nz
x = 0

main : IO ()
main = printInt (f 0 + x)
```

```sh
cirka check Main.cirka   # f の本体は E0501 (d /= 0 を仮定しない)。x = 0 と f 0 は検査されない
```

```cirka
module Main

nz : Type
nz = {d : Int | d /= 0}

xs : List nz
xs = [0]

g : List ({d : Int | d /= 0}) -> Int
g ds = sum (map (divNZ 10) ds)

main : IO ()
main = printInt (g xs)
```

```sh
cirka check Main.cirka                   # 診断なしに通る
cirka run --contracts=check Main.cirka   # 0 で除算する (SIGFPE。終了コード 136)
```

## 期待される動作

別名の中の洗練型も、直接書いた洗練型と同じに扱う: `x = 0`・`f 0`・`xs = [0]` は E0501 (成り立たない)、`f` の本体は
`d /= 0` を仮定して通る。

## 原因

洗練型を見つける所 (`Elab::check_refined`、強制子の計画の `Ev::refinement`、検査器の束縛 (`fresh`)) が、`force` だけで型を
見て、別名 (本体を持つ定義) を展開しない (12-cirkalang.md §9.1 の設計判断 27。FEAT-0306 の設計の §7 Q10 の案 a)。

## 修正

- [x] 回帰テストを追加 (上の 2 つの例。`verify` と `check`、別名を入れ子にしたもの)
- [x] 修正

洗練を探す所で、メタ変数を解いたうえで型の別名を展開してから洗練を探す (FEAT-0306 の設計の §7 Q10 の案 b)。

### 規則

- 型の別名は、本体を持つ定義で、その型を引数に適用した結果が `Type` か `LType` になるもの (`Ev::is_alias`)。引数を持つ
  別名 (`above : Int -> Type; above n = {x : Int | x > n}`) も含む。primitive (`subsetOf` を含む) とデータ型は展開しない。
- `Ev::refinement` は頭の別名を展開して (`Ev::unalias`) 洗練を一層ずつ見つける。`Ev::refinements` は外側から順に全ての層と
  その下の型を返す (最大 64 層、`REFINEMENT_DEPTH`)。
- 別名の展開は燃料で区切る。決めた 16 段では切らない: 途中で止めると洗練を見落とし、健全でない。燃料切れは E1220。
- 使う所 (`crates/cirkalang-elab/src/eval.rs` の `refinement`・`refinements`・`unalias`・`is_alias`):
  - 推敲器: `check_refined` (値の照合の印)、`unrefine`・`unrefined_result` (定義の本体の型)、強制子の計画
    (`refinement_layers`・`has_refined_parts`・`param_annotation`・`pre_coerce`・`plan`)、トレイトの整数リテラルの
    既定 (`Goal::Int`)、厳密な単一化 (`unify_part`・`sub_part`)。
  - 検査器: `walk::subset_layers` (旧 `subset_parts`。束縛・`let`・フィールド・呼び出しの結果の仮定と、`measure.rs`
    のフィールド)。燃料が残り少ないときは補ってから探す (仮定を落とさない)。
- 厳密な単一化は別名を展開して比べる: `nz -> Int` は `{d : Int | d /= 0} -> Int` と同じ型。値を `nz` に照合すると印が
  付くので、FEAT-0306 で入れた別名の E1200 と注 (`RefinementDifference::Alias`) は除いた。
- 自分を洗練する別名 (`t = {x : t | True}`、引数付きの `u n = {x : u (n + 1) | True}`) は、定義の所で E1220 にし、本体を
  `Term::Error` にする (`Elab::endless_refinements`。洗練を 64 層まで探して終わらないもの)。64 層より深く入れ子になって
  終わる別名の鎖 (`t1 = {x : t0 | p}` … `t64 = {x : t63 | p}`) も区別せず、64 層を超える最初の別名 (`t64`) が同じ E1220 に
  なる。洗練を探す途中でスタックの予算が尽きた型も燃料切れ (E1220) として報告し、印のないまま通さない。
- 検査器の診断は、示す述語の中の他の洗練の印を省く (`refine.rs` の `show`)。`small = {x : nz | x < 10}` に `10` を照合
  すると外側の層の義務は `10 < 10` と出る。省かないと `(primRefine \d1 => d1 /= 0 4 10) < 10` と出ていた。

### 診断

E1220 (両方の構文で同じ):

```text
error[E1220]: the refinements of `t` do not end within 64 layers
  = note: unfolding `t` gives a refinement inside a refinement more than 64 times, as an alias whose refinement unfolds to the alias itself does without end
  = help: write a base type in the refinement that does not unfold to `t`, or nest fewer refinements
```

(レビューの指摘で文言を直した。前の「the refinements of `t` do not end」・「unfolding `t` gives a refinement of `t` again」
は、64 層より深く終わる鎖には正しくなかった。)

別名に照合した値は、直接書いた洗練型と同じ E0501 になる (両方の構文で同じ):

```text
error[E0501]: the refinement `0 /= 0` does not hold
  = note: it evaluates to `False`
```

### テスト

- `tests/cirkalang/fail/refine/refinement_aliases{,_v2}.cirka`: 上の 2 つの例と、別名の別名 (`nz2`)・別名の洗練
  (`small`)・関数の型の仮引数の別名 (`hs`)。評価で反証するので Z3 なしに E0501。
- `tests/cirkalang/verify/pass/refinement_aliases{,_v2}.cirka`: 別名の洗練の仮定 (別名の別名・別名の洗練・引数付きの
  別名・洗練した結果・リストの要素)。Z3 で証明する。
- `tests/cirkalang/fail/refine/endless_refinements{,_v2}.cirka`: E1220 (v2 の `fn t() -> Type { refined(x : t | True) }`
  も同じ所に出る)。
- `tests/cirkalang/fail/refine/refined_function_alias{,_v2}.cirka`: `hs = gs` は通り、違う洗練の別名 (`ks = gs`) は
  E1200。
- `tests/cirkalang.rs` の `cirkalang_refinement_aliases_in_every_mode`: `check` は `verify` と同じ診断。`off` は洗練を
  検査しないので通る (直接書いた洗練型と同じ)。関数の型の別名の E1200 は `off` でも出る。
- 費用ゼロ: `tests/cirkalang/contracts/` の `refined_values{,_none}`・`requires_v2{,_none}`・`proved` に別名の洗練を
  足した。MIR と LLVM IR は洗練のない版と同じ。`proved` では証明した除算の検査が消える。
- `verify/pass/refinement_aliases{,_v2}` の別名の洗練は `small = {x : nz | x < 100}` で、`both p = divNZ 10 p + divNZ
  1000 (100 - p)` は 2 つの層の両方を仮定しないと示せない (レビューの指摘: 前の `pos = {x : nz | x > 0}` では外側の層だけで
  `x /= 0` が出て、内側の層の仮定を確かめていなかった)。
- 単体テスト: 推敲器の `aliases_of_refinements_are_seen`・`endless_refinements_of_aliases`・
  `deep_chains_of_refinement_aliases` (65 層の鎖)、検査器の `aliases_of_refinements_are_assumed`。
- Phase 1-4 で足した legacy のテストには `-- syntax: legacy` を付けた (名前付きのテストは見出しから構文を選ぶ)。

### 変わった期待出力

- `fail/refine/refined_function_alias.stderr`: `hs = gs` は通るようになった (別名を展開して同じ型。`h 0` は `nz` に
  照合して検査する)。違う洗練の別名 (`pos`) の `ks = gs` を足し、それが E1200 (関数の型の洗練が違うという注) になる。
  別名の注は除いた。
- ほかの期待出力は変わらない (コーパス全体で確かめた)。

### コンパイル時間

全ライブラリを import するプログラムの `cirka check` は、この修正と BUG-0080 の修正の前 (24ce7d2) と後で、中央値 1.384 s と
1.400 s (+1.2%)、最小 1.353 s と 1.261 s で、差は測定のばらつきの中にある (交互に 5 回ずつ。BUG-0080 の「コンパイル時間」)。

### 限界

- E1200 の注のための型の表示 (`unfold_aliases`) は、引数のない別名だけを展開する (16 段)。比較そのものは引数付きの
  別名も展開する。
- 洗練は 64 層 (`REFINEMENT_DEPTH`) までしか探さない。定義の所では上の E1220 になる。使う所で 64 層を超えた型 (別名を
  通さずに書いた深い入れ子) と、洗練を探す途中でスタックの予算が尽きた型は、一般の燃料切れの E1220「evaluation during
  type checking ran out of fuel」(注「a computation in a type does not finish」) になる。この場合、注は正確でない (計算が
  終わらないのではなく、洗練が深すぎる)。

### 緩く比べるもの

Lint・lowering・検査器の評価器は `strict_refinements` を持たず、型の比較は `subsetOf` を基の型に簡約して構造を比べる。
これは健全: 洗練の義務は推敲器の付けた印からだけ生まれ、印は値を洗練型 (別名で書いたものも) に照合した所に必ず付く。
検査器の仮定も同じ `Ev::refinement` で別名を展開して探すので、別名で書いた洗練も仮定する。

検査器が別名を展開して仮定するようになったので、この修正の時点で未修正だった BUG-0081 (トレイトで多相な関数の型の変数が
洗練型に解かれ、結果の洗練が仮定される) は別名で書いた洗練にも及んだ: `nz` を別名として `f : List nz -> Int; f ys =
divNZ 10 (sum ys)` は、この修正の前は E0501 (検査器が `sum {nz} ys` の結果の型 `nz` を展開せず、何も仮定しなかった。偶然の
拒否) だったが、この修正の後は証明され、`f [1, -1]` が 0 で除算した。直接書いた `List {d : Int | d /= 0}` と同じ振る舞い。
FEAT-0307 Phase 1-4 の Unit S2 の BUG-0081 の修正で塞いだ: トレイトの制約が対象とする型のメタ変数は基の型だけを取り、
洗練のある型 (別名も展開して探す) では解かない (不一致)。洗練を落とすのは、共変に忘れてよい期待する側と既定だけ。
BUG-0081 の回帰テストは別名で書いたもの (別名の別名も) を含む。

## メモ

- FEAT-0306 の項目 1 のレビューで見つけた。項目 1 では関数の型の中の別名の穴 (上の `hs = gs`) だけを E1200 で塞ぎ、別名を
  見ないことはそのままにした (設計の決定 10: 洗練は `force` だけで探す)。
- 起票の時 (05df8c3) は「どちらの向きでも洗練を使わないので健全性は損なわない」として major にしたが、2 つ目の例のとおり
  データ型の引数を通して検査されない値が洗練された値として通るので critical に直した (レビューの勧めのとおり)。
