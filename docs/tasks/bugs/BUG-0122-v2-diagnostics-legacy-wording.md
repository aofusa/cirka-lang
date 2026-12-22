# BUG-0122: v2 のファイルの診断の文と案内に legacy の書き方 (多重度の数字など) が残る

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0307 の未決事項 34 (Phase 1-4 Unit D2)
- 関連: FEAT-0307, FEAT-0306 (ADR-162)

## 現象

未決事項 34 の確定 (FEAT-0307) で、診断が表示する項は主ラベルのファイルの構文の記法になった (v2 のファイルでは
`refined(x : A | p)`・`(erased x : A) ->`・`[implicit a : Type, C a] ->` など)。しかし、診断の文と案内に書き込んだ例と言葉は、
v2 のファイルでも legacy の書き方のままである。ADR-162 は案内を指す先のファイルの構文の言葉で書くと決めている。v0.1.0 で
既定の構文が v2 になると、利用者がよく見る所有権・消去の診断に legacy の書き方が出る。

`cirka check --syntax=v2` で確かめたもの (リリースビルド、下の再現手順のプログラム):

- E0301 (線形の型の引数を ω で束縛した): 文の「multiplicity ω」と案内の `(1 x : A)` (v2 では `lin x : A`。ω は既定で、
  語は `many`):

  ```text
  error[E0301]: parameter of linear type `Unique Int` is bound with multiplicity ω
    = help: bind it with multiplicity 1, e.g. `(1 x : A)`, or make it shareable with `freeze`
  ```

- E0301 (`Type` の型引数に線形の型): 「= help: declare the parameter in `LType`, e.g. `{a : LType}`」(v2 では
  `[implicit a : LType]`)。
- E1200 (能力がない): 「= help: take it as a parameter, `(0 c : Cap FileSystem) ->`, and pass it here; `main` receives it
  as `main : Cap FileSystem -> IO ()` (spec-v0.0.7.md §1.2)」(v2 では `erased c : Cap FileSystem` と
  `fn main(fs : Cap FileSystem) -> IO ()`)。
- E1240 (型を実行時に渡す束縛子): 「= help: give the binder multiplicity 0 (or leave it out)」(v2 では `implicit` か
  `erased`。呼び出す所の E1240 は既に「make the parameter `a` of `Main.f` erased, `erased a : …`」)。
- E1250: 「`rewrite` needs a proof of an equality `x = y`」(v2 の等しさは `x === y`)。
- E0507: 「= help: pass the proof at run time, or take the function with multiplicity 0 (its callers then show that it is
  total)」(v2 では `erased`)。
- E0304 (消去された変数を実行時に使う。`impl` の変数でも instance の引数でもないとき): 「= note: variables of multiplicity 0
  do not exist at runtime」と「= help: give the binder multiplicity ω (the default) or 1」(v2 では `erased` を外すか
  `many`・`lin`)。

コードを読んで見つけたもの (v2 では未確認):

- E1251 の案内「`rewrite p in e` with `p : x = y` replaces `x` by `y` in the goal」(v2 の書き方は `rewrite p { e }` と
  `x === y`)。
- 最上位の値の型が線形のときの E0301 の案内「make it a function, e.g. `tok : () -> Tok`」(legacy の宣言の形)。
- 消去された変数で場合分けする E0304 (「cannot match on the erased variable `n`」) の注と案内 (上の E0304 と同じ文)。
- E0303 (線形の変数を ω の `let` が捕まえる): 「linear variable `x` is captured by an ω let binding」。`let` の推敲が
  `exit_scope` に渡す「an ω let binding」が `report_captured` の文になる (v2 では「a `many` let binding」、または
  `let lin x = …;` で束縛すると案内する)。
- E0305 (線形の値を捕まえた値を、何度も使える値に束縛する): 案内「bind the value with multiplicity 1, or create the linear
  value where it is used」(`report_shared_holder`。v2 では `let lin x = …;`)。

## 再現手順

```cirka
-- syntax: v2
module Main;

fn shared(u : Unique Int) -> Int { freeze u }

fn notEq(n : Nat) -> plus n Z === n { rewrite n { Refl } }

fn f(erased n : Int) -> Int { n }

fn main() -> IO () { pure () }
```

```sh
cirka check --syntax=v2 Main.cirka   # E0301・E1250・E0304 の文と案内が legacy の書き方
```

ほかの例 (E0301 の型引数、E1200 の能力、E1240、E0507) のプログラムは FEAT-0307 のメモ (未決事項 34・32 の節) の
計測の実行で使ったもの。legacy の同じ診断は `fail/own/shared`・`fail/own/type_param_linear`・`fail/cap/no_cap`・
`fail/proof/erased_runtime`・`fail/proof/rewrite` の期待出力にある。

## 期待される動作

主ラベルのファイルが v2 の構文なら、文と案内の例と言葉を v2 の書き方にする (ADR-162。項の表示と同じ規則)。legacy の
ファイルの診断は変えない。

## 原因

これらの文は `cirkalang-elab` の `elab.rs` (E0301 の `report_ubind`・`check_shareable_one`・`check_shared_type`、E0304 の
`use_var`・`erased_var_help`・`split_con`、能力の E1200 の `unify_or_err`、E0507 の `check_erased_call`、束縛子の多重度を
決める所の E1240、E1250・E1251 の `elab_rewrite`、E0303 の `let` の `exit_scope` の文 (`report_captured` が使う)、E0305 の
`report_shared_holder`) に legacy の書き方で書き込まれていて、`in_v2(span)` で分けていない。
未決事項 34 は項の表示だけを記法に従わせた。

## 修正

主ラベルの位置が v2 のファイルにあるとき (`Elab::in_v2(span)`。resolver の 2 か所は `binds_free`) に v2 の言葉で書く。legacy
のファイルの診断は変えない (バイト単位で同じ)。

- E0301: 文「bound with `many`」、案内「bind it with `lin`, e.g. `lin x : A`, …」(`report_ubind`。`let` の束縛は `let lin x : A = …;`、結果などは例を付けない。`what` で選ぶ)。型引数の案内は
  `[implicit a : LType]` (`check_shareable_one`)。最上位の値と trait のメソッドの案内は `fn f(unit : ()) -> T`
  (`check_shared_type`)。
- E0304: 注「`erased` variables do not exist at runtime」、案内「give the binder `many` (the default) or `lin` instead of
  `erased`」(`use_var`・`split_con`・`erased_var_help`。`impl` の変数の案内は従来どおり `many n : K`)。
- E1200 (能力がない): 案内は `erased c : Cap K` と `fn main(c : Cap K) -> IO ()` (spec-v0.1.0.md §4.13)。`main` の型の
  E1200 の案内は `fn main() -> IO ()` と `fn main(fs : Cap FileSystem, net : Cap Network) -> IO ()`。
- E1240: 束縛子の案内「give the binder `erased` (or leave the multiplicity out)」。`impl` の型の変数の案内
  (`traits.rs`) は legacy の `{0 x : s}` を足した (v2 は従来どおり)。legacy の枝は legacy のソースからは届かない (legacy の `impl`
  の変数は種から多重度を取り、種なら 0。頭には多重度を書けない) ので、テストはない。
- E1250: 「`rewrite` needs a proof of an equality `x === y`」。E1251 の案内は `rewrite p { e }` と `p : x === y`。
- E1252: 案内「use `match` for linear values」。
- E0507: 案内「take the function as `erased` (…)」。
- E0303 (`let` が線形の変数を捕まえる): 「captured by a `many` let binding」。
- E0305: 案内「bind the value with `lin` (`let lin x = …;`), …」(`report_shared_holder`)、最上位の値の案内は
  `fn f(x : A) -> B { … }`。
- W0310 と最上位の値の E0301 の案内は `fn name(unit : ()) -> …` (演算子の名前は括弧で囲む)。resolver の E1101 (`===`) と E1108 (`match`) の文。E1108 の v2 の文は、v2 の構文に引数を持つ局所関数がないので、ソースから届かない (legacy の文だけをテストする)。
- レビュー (MG、低): `impl` の消去された変数の実行時の案内 (`runtime_var_help`。検査器の E0501 の案内も `decl` を通して同じ)
  は、書かれた種をそのまま写していたので、洗練型の種では `many n : refined(x : Int | x > 0)` (E1263) を勧めていた。
  種が洗練されている (直接でも別名でも) ときは基本の型 (`many n : Int`) を勧める。

回帰テスト (v2 と legacy の両方。既存の legacy のテストの期待出力は変わらない):

- `cirkalang-elab` の単体テスト `multiplicity_messages_are_worded_in_the_syntax_of_their_files` (E0301・E0304)。
- `tests/cirkalang/fail/own/`: `shared_v2`・`type_param_linear_v2`・`top_linear_v2`・`method_linear_v2`・`erased_v2`・
  `erased_match` と `_v2`・`holder_arg_v2`・`holder_top_v2`・`let_many_captured` と `_v2`。
- `fail/cap/`: `no_cap_v2`・`main_type_v2`・`forge_function_v2`。`fail/proof/`: `rewrite_v2`・`with_linear_v2`。
- `fail/type/`: `binder_type_at_runtime` と `_v2`、`impl_refined_sort_help` (洗練型の種の案内。legacy では書けない: データ型の仮引数の種は洗練型にできず (E1121)、`impl` で宣言した変数は実行時に渡る)。

- [x] 回帰テストを追加 (v2 と legacy の両方。legacy の期待出力は変わらないこと)
- [x] 修正

## メモ

- 未決事項 34 (項の表示の記法) の範囲外なので、修正せずに起票した。
- Unit D2 のレビューで E0303・E0305 を一覧に加えた (コードを読んで見つけたもの)。
