# 12. CirkaLang 言語設計 (プロトタイプ v0.0.x)

CirkaLang は第一段階の **試作B** として、aCHC と並行して作る (ADR-020)。プロトタイプは v0.0.1 から始め、
プロトタイプごとに v0.0.2, v0.0.3, … と版を上げる。プロトタイプ以降は v0.1.0、言語仕様が完全に固定されたら v1.0.0 とする (ADR-024)。

本書は全版に共通する方針と、各版で入れる機能の設計。各版の厳密な仕様は、その版の仕様チケット
(v0.0.1 は FEAT-0200) で `docs/design/cirkalang/spec-v0.0.N.md` として確定する。第二段階の最初の版 v0.1.0 は
[spec-v0.1.0.md](cirkalang/spec-v0.1.0.md) (§9.1)。

## 1. 目標と性格

| 性質 | 由来 | CirkaLang での実現 |
|------|------|--------------------|
| GC なしのメモリ安全と性能 | Rust / Koka / Lean 4 | Perceus 精密 RC + 一意性 (Clean) + 所有権・借用・RAII。共通基盤 (04, 05) |
| 表現力 | Haskell | 純粋関数型、ADT、パターンマッチ、トレイト (型クラス)、高階関数、モナド |
| 証明 | Idris 2 / Lean 4 | QTT に基づく依存型、全域性検査、等式証明、部分集合型の SMT 自動証明 |
| 一意性による破壊的更新 | Clean | 宇宙 `LType`、`Unique a` |
| 実用性 | Rust / C | 正格評価、C FFI、libc ベースの std、スレッド、ソケット、syscall、Vulkan compute (GUI は遠隔環境で任意) |

## 2. aCHC との主な違い

| 項目 | aCHC (Haskell) | CirkaLang |
|------|----------------|-----------|
| 評価 | 遅延 | **正格** (`Lazy a` で明示的に遅延: ADR-022) |
| 型システム | HM + 型クラス (完全推論) | **QTT 依存型** + トレイト。トップレベルは型注釈必須 (局所的には推論) |
| 型注釈の記号 | `::` | `:` (Idris / Lean と同じ)。リストの cons は `::` |
| 多重度 | `a %1 -> b` | `(1 x : A) -> B` (Idris 2 と同じ)。`0` は消去 |
| 一意性 | 種 `LType` | 宇宙 `LType` (`Type ⊑ LType`) |
| 型クラス | Haskell 型クラス | **トレイト** (一貫性あり: 孤児実装の禁止) |
| 文字列 | `[Char]` | UTF-8 の `String` (所有) / `Str` (借用) |
| エラー | `error` (どこからでも) | 純粋コードは `Result`、`panic` は回復不能エラーのみ |
| 全域性 | なし | `total` / `covering` / `partial` を区別。型・証明に使う関数は `total` 必須 |
| 数値デフォルト | `Integer` | `Int` (64bit。オーバーフローは debug で検査、release でラップ) |

## 3. 構文の素描 (v0.0.1 の目安)

```
module Main

import Core.List

-- 代数的データ型 (型引数は暗黙に 0 多重度 = 消去)
data List (a : Type) where
  Nil  : List a
  (::) : a -> List a -> List a

-- トップレベルは型注釈必須。パターンマッチは等式で書く
map : (a -> b) -> List a -> List b
map f []        = []
map f (x :: xs) = f x :: map f xs

-- 多重度: 1 は線形 (ちょうど1回)、0 は消去 (実行時に存在しない)
swap : (1 p : (a, b)) -> (b, a)
swap (x, y) = (y, x)

-- 依存型: 長さ付きベクトル
data Vect : (0 n : Nat) -> (a : Type) -> Type where
  VNil  : Vect 0 a
  VCons : a -> Vect n a -> Vect (S n) a

append : Vect n a -> Vect m a -> Vect (n + m) a

main : IO ()
main = do
  let xs = map (* 2) [1, 2, 3]
  println (show xs)
```

- レイアウト規則は Haskell と同様 (`where` / `let` / `do` / `case`)。
- 暗黙引数 `{a : Type}` は自動で束縛し、多重度 0 (消去) とする (v0.0.x の構文。v0.1.0 の構文では型変数を宣言する: §9.1 の
  設計判断 21)。
- 詳細な文法は各版の仕様書で EBNF として確定する。

## 4. 型システム

### 4.1 コア: QTT による依存型 (ADR-023)

- 内部表現 **TT**: 依存関数型 `(π x : A) -> B` (π ∈ {0, 1, ω})、宇宙、データ型、case tree、`let`。
- **双方向型検査** + メタ変数の単一化 + NbE (評価による正規化) で定義的等価性を判定する (Idris 2 の elaborator を参考)。
  - 評価は型が要求する所でだけ計算する (BUG-0250、ADR-322)。大域定義は要るときにだけ展開し、大域定義かプリミティブを頭に持つ被検査項の
    場合分けは、展開の外 (推敲器が `let` の値・被検査項・依存型の引数を、TT Lint が引数を評価する所) では止まったまま残す
    (`Ev::case_in_eval`)。展開 (`Ev::unfold`、`whnf`・変換・洗練の探索 `Ev::unalias` が呼ぶ) の中は以前と同じに被検査項を簡約し、
    止まった場合分けは展開の後に選ぶ。燃料は展開の回数を数え、評価が作る値の大きさは数えない (要求された評価の値は共有されずに写されるので、
    燃料の内でもメモリが指数的に増えうる。BUG-0251)。
  - 値を比べる所は、閉じた呼び出しの上で止まった場合分けを先に選ぶ (`Ev::select_stuck`): 一つの変数の上で止まった二つの場合分けの比較
    (`unify_spines` は選択肢を `Unfold::Conv` で要求のもとで読み戻す)、メタ変数の解の読み戻し (`rename`)、`normalize_folded`、
    前提条件の認識 (`Ev::precondition`)。どれも以前の評価が作った値を見るので、定義的等価性は変わらない。
- 多重度の検査は QTT の使用量計算 (aCHC の 03 §2 と同じ半環 0/1/ω)。**0 の項は実行時に消去** されるため、型・証明は実行時コストゼロ。
- トップレベル定義は型注釈必須。局所変数・ラムダ・暗黙引数は推論する。
- 型の中で使う関数は `total` (全域) でなければならない (型検査の停止性と証明の健全性のため)。

### 4.2 宇宙と一意性

```
Type   : 共有可能な値の型 (多重度 ω で束縛できる)
LType  : 線形専用の値の型 (多重度 1 / 0 でしか束縛できない)。Type ⊑ LType
```

- 規則 U-Bind (03 §2.2 と同じ): `x :ω A` なら `A : Type`。
- `Unique : Type -> LType`。`freeze : (1 _ : Unique a) -> a`、`unique : a -> Unique a` (RC==1 なら O(1))。
- データ型の宇宙はフィールドの宇宙の上限 (一意性の伝播)。`data Socket : LType where ...` と明示もできる。
- 型変数は既定で `Type`。`{a : LType}` と書けば線形専用型でも具体化できる。

### 4.3 トレイト

```
trait Eq (a : Type) where
  (==) : a -> a -> Bool

impl Eq Int where
  x == y = primEqInt x y

-- 法則を証明として持たせることもできる (v0.0.4 以降、任意)
trait Monoid (a : Type) where
  empty : a
  (<+>) : a -> a -> a
  0 assoc : (x, y, z : a) -> (x <+> y) <+> z = x <+> (y <+> z)
```

- 辞書渡しで実装し、全体プログラムコンパイルで **特殊化 (単相化)** する (ADR-010)。性能上は Rust のトレイトと同等を目指す。
- 一貫性: 実装はトレイトか型の定義モジュールにのみ置ける (孤児実装の禁止)。
- 法則のフィールドは多重度 0 なので実行時の辞書には含まれない。

### 4.4 所有権・RAII・借用

- `Drop` (純粋な終了処理) / `Release` (IO の終了処理) の自動挿入は aCHC (03 §3) と同じ考え方で、正格評価なのでより単純にできる (v0.0.2、spec-v0.0.2.md §5.5、ADR-062)。
  aCHC との違い: 分岐の一部でだけ使う `Release` だけの値も、使わない枝のアクションの終わりで解放できる。型変数の `Drop a` / `Release a` を文脈から取れる。
  線形な値を保持する部分適用・アクションを線形に扱い (ADR-060)、結果が線形なアクションは `IO1` で表す (ADR-061)。
- 借用 (v0.0.3、spec-v0.0.3.md §2、ADR-071):
  - スコープ付き借用 `borrow x (\r, a => …)` で、`r` で添字付けた借用モナド `Borrow a r` / `BorrowIO a r` の中で参照 `Ref a r` を通して読み書きする
    (aCHC の 02 §5 と同じ考え方)。`Ref` / `MutRef` の区別は操作 (`using` / `update`) で表すので 1 種類にした。
  - 実行時は所有者を受け渡す状態の関数で、Core の状態トークンの最適化 (06-ir.md §1.6) によりクロージャも参照数の操作も残らない。
  - 糖衣 `borrow x as a in e` でリージョンを書かずに済む (省略規則の試作)。Rust 風の `&x` / `&mut x` は採らなかった (ADR-071)。
- リージョン (v0.0.3、spec-v0.0.3.md §3、ADR-073): `withRegion` の中で値をアリーナのセルに置き、参照数を持たないハンドル (`In r a` / `RefIn r a`) で指す。循環を含むグラフをリーク 0 で表せる。

### 4.5 証明と検証 (v0.0.4、詳細は [13-verification.md](13-verification.md))

- 全域性: 網羅性 + 終了性 (構造的再帰・size-change・尺度注釈)。
- 等式型 `x = y`、`Refl`、`rewrite`、`with` 抽象。
- **部分集合型** `{x : A | p}` = 「値 `x` と、多重度 0 の証明 `p x`」。証明義務は **SMT (Z3) で自動的に解き**、解けなければ手動証明を書く。
- 契約 `requires` / `ensures` / `invariant` は部分集合型への糖衣。v0.1.0 の v2 構文の `requires` は関数全体の事前条件で、
  消去される暗黙の仮引数 `{u : () | p}` への糖衣 (§9.1 の設計判断 25)。
- 証明できた事実で境界検査などを除去する (ADR-019)。

### 4.6 効果 (v0.0.7)

- v0.0.6 までは `IO` モナド。
- v0.0.7 で **ケイパビリティ** (能力トークン) と **Koka 風の行多相な効果型** を試作する。ハンドラは evidence passing、末尾再開形は関数呼び出しと同じコスト。
- 能力は `main` が受け取る偽造できないトークン `Cap k` で、標準ライブラリの外の資源に名前で触れる操作が多重度 0 で取る (spec-v0.0.7.md §1、ADR-103)。
- 効果は `Eff es a` (型レベルのリストを行とするモナド) と `effect` 宣言で試作する。所属 `Has e es` はコンパイラが解き、
  ハンドラ (`handle`・`handleWith`) は末尾再開形 (spec-v0.0.7.md §2、ADR-104)。

## 5. 評価と実行時

- 正格評価。`Lazy a` / `delay` / `force` で明示的に遅延 (共通基盤のサンクを使う)。
- 循環が生じうるのは `Lazy` の自己参照と可変参照 (`Ref`/`IORef` 相当) だけ。静的に警告し、リージョンを勧める。
  v0.0.3 (spec-v0.0.3.md §4、ADR-074): 局所の `let` は再帰せず可変の参照はリージョンだけなので、自己参照はトップレベルの値に限られ、W0310 で警告する。`&&` / `||` は短絡する。
- 例外: `Result` が基本。`panic` は v0.0.x では abort。共通基盤のアンワインド (FEAT-0040) の上で、v0.1.0 (FEAT-0302) から unwind し、例外の経路でも `Drop`/`Release` を実行する。
- メモリモデル・ランタイム・バックエンドは共通基盤 ([04](04-memory-model.md) / [05](05-runtime.md) / [07](07-backend.md))。

## 6. TT から共通 Core への変換 (消去)

1. 多重度 0 の束縛・引数・フィールド (型・証明・暗黙引数) を削除する。
2. 値に依存した型は Core では表せないため、Core 型 `Any` に落とし、必要な箇所に `cast` を入れる
   (Agda / Idris の型消去と同様)。Core Lint は `Any`/`cast` を考慮して検査する。
3. トレイトは辞書 (レコード) に、データ型は Core の ADT に、case tree は Core の `case` に変換する。
4. `let` はすべて正格 (`let!`)、`Lazy` だけサンクにする。
5. 以降は共通の Core 最適化・MIR・Perceus・LLVM。

## 7. ライブラリ (プロトタイプ期)

| 名前 | 内容 | 版 |
|------|------|----|
| `lib/cirkalang/core` | プリミティブ型・`Maybe`/`Result`/`List`/`Nat`・基本トレイト・`Unique`/`Drop`/`Release`・`Lazy`・証明用の型 (`=`, `Fin`, `Vect`, `Dec`) | v0.0.1〜 |
| `lib/cirkalang/std` | libc ベースの fs / io / env / process / time (v0.0.2)、thread / net (v0.0.5)、os (syscall) (v0.0.5)、math (v0.0.6) | v0.0.2〜 |

第二段階 (v0.1.0〜) で specs 02 の core / base / std / 外部パッケージ構成に整理する ([09-libraries.md](09-libraries.md) §2)。

## 8. プロトタイプの版とテーマ

| 版 | テーマ | 主な内容 | 評価項目 |
|----|--------|----------|----------|
| **v0.0.1** | 最小の正格言語・所有権・ネイティブ | 構文、QTT エラボレータ、消去、共通 Core への変換、プリミティブ、`Unique`/`Drop` の最小限 | binary-trees / n-body が Rust 比でどうか |
| **v0.0.2** | 実用 CUI | トレイト、文字列・配列、RAII と `Result`、`extern "C"`、std (fs/io/env/process)、パッケージ | 小さな CUI ツールを Rust と比較 |
| **v0.0.3** | 借用・リージョン・性能 | 借用 (スコープ付き + 構文の試作)、リージョン、`Lazy`、共通の最適化 | G3 (Rust の 1.5 倍以内) の達成 |
| **v0.0.4** | 証明と検証 | 全域性、等式証明、証明付き標準型、部分集合型 + SMT、契約、検査除去 | 証明の書き味・検証時間・性能に影響しないこと |
| **v0.0.5** | 並行性・サーバ・syscall | スレッドと `Send` (型の構造から決まる。`Sync` は持たない、ADR-088)、線形なソケットと一度だけ実行される継続を受け取る非同期 I/O (ADR-089)、std.os | HTTP サーバの性能を Rust と比較 |
| **v0.0.6** | Vulkan compute・数値計算 | 構造体/共用体/コールバックの FFI、bindgen、Vulkan コンピュートシェーダのサンプル (Docker / lavapipe)、数学・線形代数ラッパー | 実用 C ライブラリを安全に包めるか |
| **v0.0.7** | 効果・能力・セッション型 | ケイパビリティ、効果型の試作、セッション型 | 効果型の書き味とコスト |

### v0.0.1 の評価 (FEAT-0207)

- 性能: binary-trees は Rust の 1.60 倍、n-body は 52.9 倍 ([bench-report.md](bench-report.md))。原因は数値のボックス化と
  配列の欠如であり、v0.0.2 の一意な配列 (FEAT-0211) と v0.0.3 の worker/wrapper・unboxing (FEAT-0041) で対処する。
  CirkaLang は正格なので、正格な `Int`/`Float` の引数・戻り値は常に unboxing してよい (FEAT-0041 に記録)。
- 書き味: `&&` が短絡しないので境界検査が入れ子の `if` になる (v0.0.3 で短絡させた、FEAT-0222)。
  `Pair` などの型引数に LType を入れられない (宇宙多相か LType への一般化を v0.0.2 のトレイトとともに検討)。
  `show` がないので数値の出力が型ごとの関数になる (v0.0.2 のトレイト)。
- 所有権: 資源を持たない型の規則 (ADR-030) と、`let` をスコープとして数える規則により、
  `freeze u + 1` や `do` の中の `let 1` が自然に書けた。線形な構造の中の `List Int` も普通の関数に渡せる。
- 正格評価と `do`: `e; rest` を `e >> rest` にすると後続が先に評価されるため `e >>= \_ => rest` に変更した。
  v0.0.2 でモナド一般の `do` にするときも同じ脱糖を使う。

### v0.0.2 の評価 (FEAT-0215)

- 性能 ([bench-report.md](bench-report.md) の「CirkaLang v0.0.2」): 配列のソート・mandelbrot・spectral-norm は Rust と同等、binary-trees は Rust の 0.49 倍、
  文字列処理は 1.6〜2.0 倍、n-body は 10.3 倍。トレイトは全体特殊化で辞書が残らず、`UArray` の `Unbox` も消えた。
  残る差は (1) case の後の計算が結果を箱で受け取ること (結合点、FEAT-0080)、(2) レコードの `Float` フィールドの箱 (v0.0.3、FEAT-0041)。
- 書き味: トレイト・`Result` と `?`・`Std.*` で、ファイルと標準入出力を扱う CUI ツール (`bench/cli-grep`、`run/v002/tool_wc`) が CirkaLang だけで書けた。
  `import M as X` で標準ライブラリの同名の関数 (`length` `read` …) を並べて使える。
  `do` の中の `let` に複数行の `case` を書けない、`_ <-` で結果を捨てられない、組のパターン束縛 `(a, b) <-` がないことは不便で、v0.0.3 の構文の整理に回す (FEAT-0224 で `p <- e | q => h` を入れた。複数行の `case` は字下げで書ける)。
- 所有権: 線形な `File` / `Builder` / `Vec` と `Ur` の組み合わせは素直に書けた。`(File, Result IOError String)` を返す API は
  `case` が一段増えるので、借用 (v0.0.3、FEAT-0220) で `&File` を渡せる形にする。
  `Unique` を速さの約束に留めた (ADR-065) ことで、配列を受け取る高階関数・部分適用に制限がかからなかった。
- FFI: 包む型 (`CInt` など) とスカラーだけの規則で、libc の関数と `withCString` が型安全に呼べた。構造体・コールバックは FEAT-0047 (v0.0.6)。

### v0.0.3 の評価 (FEAT-0223)

- 性能 ([bench-report.md](bench-report.md) の「CirkaLang v0.0.3」): G3 (Rust の 1.5 倍以内) は 7 題材中 5 つで達成。n-body は借用と一意な `UArray` で
  10.3 倍から 1.46 倍になった。文字列処理 (string-split 1.60、cli-grep 1.91) は 1 行あたりの確保が残り、FEAT-0080 / FEAT-0082 で扱う。
- 借用: 状態のモナドとして表したことで、新しい型規則なしに持ち出しを禁止でき、実行時のコストもない (所有版と確保・RC 操作が同じ)。
  書き味は `do` で読み書きを並べられて素直だが、補助関数のシグネチャに `Ref (Unique (U.UArray Float)) r` のような長い型が並ぶ
  (型の別名がないため。第二段階で検討)。結果が `()` の計算の非末尾呼び出しの組の確保は FEAT-0081。
- リージョン: 循環するグラフを `RefIn` で書け、リーク 0 で解放された。ノードの型をリージョンで添字付ける必要があり、`Region` を別モジュールから取り込む手間がある。
- 遅延: `Lazy` と無限ストリームは問題なく書けた。局所の `let` が再帰しないので循環の検出はトップレベルの値だけで足りた。`&&` の短絡で境界検査が平らに書ける。
- `do`: `p <- e | q => h` で `Result` と線形な組の入れ子の `case` がなくなった。

### v0.0.4 の評価 (FEAT-0235)

- 性能に影響しないこと: 証明・部分集合型・契約は多重度 0 で消え、あるプログラムとないプログラムで MIR が一致する
  (`cirkalang_proofs_are_erased`、`cirkalang_contracts_modes`)。証明を使わない既存の 7 題材は v0.0.3 と同じ LLVM IR を生成した
  ([bench-report.md](bench-report.md) の「CirkaLang v0.0.4」)。
- 証明は性能を上げうる: 境界を契約で示した二分探索は、`search` の境界検査がなくなって `--contracts=off` より 4〜6% 速い。
  効果は検査がループの費用の大きな部分を占めるときに限られる (要素が箱の `Array` では読み込みの方が重い)。
- 検証の時間: 検証済みサンプル 3 本で 0.4〜1.0 s (検証なしは 0.2〜0.25 s)。Z3 の答えは記録され、変わらない義務は問い合わせない。
- 書き味:
  - ソート: 長さを型に持つ `Vect` で、長さを保つことは型検査だけで示せた。整列は、3 要素のソーティングネットワークの結果の型
    (`invariant a <= b && b <= c`) を Z3 が示した。任意の長さの整列には「挿入が整列を保つ」補題の帰納法が要り、サンプルには入れていない。
  - 配列: 再帰の引数に `requires 0 <= i` などを付けるだけで `A.index` の境界が示され、示せないときの反例も分かりやすい。
    実行時に作った配列の大きさは検証から見えないので、呼ぶ側で一度 `if` で確かめる必要があった (FEAT-0244)。
  - 構文解析: 位置が入力の中にあることを `ensures` (補助の述語 `within`) で保ち、相互再帰する関数を 1 つずつ示せた。
    このため、結果がレコードのときのフィールドの推論と、部分集合型の結果を持つ呼び出しを展開しない扱いを加えた
    (以前は相互再帰の展開で検証が終わらなかった)。
  - `Int` のラップ: 数学の整数のつもりで書いた性質 (`n + 1 > n`、`fib n >= 0`) は `9223372036854775807` などの反例で落ちる。
    範囲の条件を書く手間は増えるが、検査の除去を安全にするには必要で、境界の証明 (二分探索の `lo + (hi - lo) / 2` など) はそのまま通った。
- 見つかった問題: 検証が `Int` のラップを無視しており、検査の除去と組み合わさるとメモリ安全が破れていた (BUG-0018、ADR-082)。
  トレイトのメソッドを使う不変条件の ICE (BUG-0017)、メタ変数の表のずれによる ICE (BUG-0019)。いずれも修正し、回帰テストを加えた。
- 既知の制限は `CHANGELOG.md` の v0.0.4 (高階の位置の部分集合型、`LType` の部分集合型、型の中のトレイトのメソッド、非線形の義務など)。
  高階の位置の部分集合型は v0.1.0 で扱う (§9.1 の設計判断 27、FEAT-0306)。

### v0.0.5 の評価 (FEAT-0243)

- 性能 ([bench-report.md](bench-report.md) の「CirkaLang v0.0.5」): HTTP サーバ (`bench/http-server`) は 1 接続で Rust と同等 (34.2k / 33.5k 要求/s、
  p50・p99 は CirkaLang が小さい)、16・64 接続では Rust の 0.78 倍のスループット (時間で 1.28 倍。G3 の範囲)。最大 RSS は 2.6 MB (Rust 2.2 MB)。
  差は 1 要求あたり 15〜20 回の確保 (継続のクロージャ、未知の継続へ渡す `Result` とソケットの箱、文字列の連結とビュー) で、
  システムコールの数は変わらない。継続渡しの形そのものではなく、確保の除去で詰められる (FEAT-0086)。
  既存の 8 題材は v0.0.4 から悪化せず、G3 は文字列処理の 2 つ以外で達成している。
- スレッド: `Send` が型の構造から決まるので `impl` を書かずに済み、スレッドへ渡せない値は値を渡す境界で E1261 と注 (`ThreadBound` の
  フィールドなど) で分かる。辞書は生成コードに残らない。`MVar`・`Chan` は Haskell と同じ書き方で、8 スレッドのテストを TSan の構成で
  30 回実行して競合はない。結果と `MVar` の中身が種 `Type` に限られ、線形な値をスレッドへ渡せないのは制限として残る。
- 非同期 I/O: 線形なソケットと一度だけ実行される継続 (ADR-089) で、同じソケットへの同時の操作 (E0303)・閉じ忘れ・何度も実行される
  ハンドラへの捕捉 (E0305) が型と所有で防がれた。HTTP サーバは注釈を除いて 40 行で書け、`async`/`await` なしでも読みやすいが、
  処理を順に並べると継続の入れ子が深くなる (`http_echo.cirka` の自己テスト)。継続を包む `Monad` (タスクの形) では線形なソケットを
  文から文へ渡せないので、線形な bind か効果 (v0.0.7) で比べる。
- OS 層: `Child` を線形にしたことで回収を忘れられず、pid の再利用による誤った `kill` もない。シグナルはハンドラなしで `Signals` を
  ループで受け取れた。ランタイムのスレッドがシグナルを受けてプロセスを終える問題を、起動時のマスクで直した (ADR-090)。
- 証明との組み合わせ: `Data.Array` の大きさの契約 (FEAT-0244) で、検証済みサンプルの呼ぶ側の `if` がなくなった。型と検証で示せない
  ライブラリの事実は `trusted` で与え、`prim` と同じくライブラリに閉じた (ADR-091)。ライブラリの義務はライブラリのテストで示すので、
  ライブラリを使うだけなら Z3 は要らない。
- 見つかった問題: 利用者のプログラムがプリミティブを宣言でき、検査のない配列の読み出しでメモリ安全が破れた (BUG-0023、critical)。
  インライン化が一度だけ呼ばれる worker を指数的に複製し、HTTP エコーのコンパイルが終わらなかった (BUG-0021)。遅延構築子 (BUG-0020)、
  照合した変数と未解決のメタ変数 (BUG-0022)、ランタイムの単体テストの不安定 (BUG-0024)。いずれも修正し、回帰テストを加えた。
- 既知の制限は `CHANGELOG.md` の v0.0.5 (線形な値のスレッド間の受け渡し、全二重のソケット、`stopLoop` で捨てた継続の終了処理、
  タスクの形、子の終わりの待ち、一意な配列と文字列のビューの大きさなど)。

### v0.0.6 の評価 (FEAT-0253)

- 性能 ([bench-report.md](bench-report.md) の「CirkaLang v0.0.6」): 既存の題材は v0.0.5 から悪化しない (Z3 の要らない 7 題材を v0.0.5 の
  コンパイラで作ったプログラムと交互に比べて 0.93〜1.02 倍)。G3 (Rust の 1.5 倍以内) の未達は cli-grep (1.68) だけになり、string-split は
  FEAT-0254 の証明で 1.43 に入った。新しい stencil は Rust の 1.01 倍、HTTP サーバは v0.0.5 と同じ (16 接続で Rust の 0.79 倍のスループット)。
- 評価項目「実用 C ライブラリを安全に包めるか」への答え: 包める。zlib (構造体を持つ API)・Vulkan (約 2 万行のヘッダ)・OpenBLAS / LAPACKE を、
  利用者のコードが C のポインタや解放の責任を持たない API に包めた。足りなかったのは非公開の構成子 (FEAT-0256) と、大きなヘッダの
  コンパイル時間 (FEAT-0255) で、どちらもこの版で加えた。以下はその内訳。
- FFI: zlib (構造体を持つ API) は extern ブロックの宣言と `Release` を持つ線形な型で、C と同じ呼び出しの順に書けた。Vulkan の約 2 万行のヘッダは
  bindgen でそのまま取り込め、使う項目だけを検査するので `cirka check` は 2 秒で済む (FEAT-0255。前は 51 秒)。
  構造体を値で渡す呼び出しは引数ごとに `malloc` するが、Vulkan などの多くの API はポインタで渡すので問題にならなかった。
- 抽象化と安全性: 非公開の構成子 (FEAT-0256) で、C のポインタやハンドルを持つ型 (Vulkan のバッファ、`Matrix`、`Sized`) を利用者が偽造できなくなった。
  Vulkan のラッパ (約 650 行) は新しい言語機能なしに、リージョン (`withRegion`) と非公開の構成子だけで書け、計算が途中で失敗しても資源は作った逆順に破棄される。
  C を直接呼ぶ部分 (`unsafe` 相当) は extern ブロックと、それを使うライブラリのモジュール (`Vulkan`・`Linalg`) に閉じ、利用者のコードは安全な API だけを使う。
- 型と証明の実用性: ワークグループ数のような静的な制約は部分集合型が評価だけで決まり (Z3 不要)、実用的だった。パイプラインに依存する数
  (渡すバッファの数) は型に持たせると利用者のコードが重くなるので実行時の検査にした。行列の次元を型に持つ `Linalg` は次元の誤りを型で防ぎ、実行時のコストはない。
  一意な配列の大きさを型に持つ `Sized` (FEAT-0254) は、ループの添字の関係を `requires` に書くだけで、ループの入口の解析 (FEAT-0069) が示せない添字
  (`i - 1`) の検査まで消せた。一方、`ensures` を加えた関数の自己呼び出しの結果が恒等関数 (`primRefine`) を通るため末尾呼び出しでなくなり、
  文字列処理が 2.2 倍遅くなる後退を計測で見つけた (Core の簡約で修正)。証明が実行時のコストにならないことは、ベンチの命令数で確かめ続ける必要がある。
- 数値計算の性能: BLAS / LAPACK に unboxed 配列の領域をコピーなしで渡せるのは、オブジェクトを動かさない (GC のない) ランタイムの利点で、
  512×512 の積で C の直接呼び出しの 1.02 倍になった (FEAT-0257)。3 点ステンシルは Rust と同じ時間で走る。
- 見つかった問題: ランタイムの `siginfo_t` の大きさの誤りがスタックを壊した (BUG-0025、critical)、検査器が配列を作る繰り返しを評価して指数時間 (BUG-0029)、
  型の前方参照が診断なしに誤りの項になった (BUG-0030)、同じ呼び出しの訳が深さで変わり証明できなかった (BUG-0031)。いずれも修正し、回帰テストを加えた。
  リリースのベンチでは、コンパイル時間の改善 (FEAT-0255) が隠れていた Core の最適化の不具合を表に出し、in-place のクイックソートが
  2 乗の時間になっていた (BUG-0032)。ベンチのテストは小さな入力で結果だけを見るので見逃した。ベンチのテストで一意な配列が複製されないことも
  確かめ、クイックソートの実行テスト (`-- max-array-copies: 0`) を加えた。型の中の多重定義された演算でのインスタンス解決の ICE (BUG-0026) は残る。
- 既知の制限は `CHANGELOG.md` の v0.0.6 (FFI のビットフィールドと構造体の値渡しのコスト、Vulkan の同期実行と単一のキュー、`Linalg` の倍精度と `dgemm` だけ、
  `Sized` の大きさを変える操作がないことなど)。

### v0.0.7 の評価 (FEAT-0263)

- 性能 ([bench-report.md](bench-report.md) の「CirkaLang v0.0.7」): 既存の題材は v0.0.6 から悪化せず (交互の比較で 0.95〜1.05 倍)、
  G3 (Rust の 1.5 倍以内) を 12 題材すべてで達成した (cli-grep 1.49 は BUG-0035 で確保が半減した結果で、境界にある)。効果の操作は
  Rust と同じ速さ (effects 1.00)、セッション型の往復は 1.15 (スレッドを起こすカーネルの時間が大半)。明確に Rust を上回るのは binary-trees (0.43)
  だけで、array-sort・mandelbrot・spectral-norm・stencil は同等 (0.97〜1.01)、binary-search 1.45・n-body 1.44・cli-grep 1.49・
  string-split 1.39・HTTP サーバ 1.29 は差が残る。差の原因の調査と改善は FEAT-0091 で行う。
- 評価項目「効果型の書き味とコスト」への答え: コストはない。ハンドラが分かる所では、効果の操作は通常の関数呼び出しと同じコードになり
  (`bench/effects` の命令数は Rust の 1.04 倍、ハンドラを名前で呼ぶ版と同じ)、能力は多重度 0 で消える。書き味は、末尾再開形の効果
  (状態・環境・出力・外の資源へのインターフェース) なら行の多相 (`Has e es =>`) と `effect` 宣言で軽く書けるが、外側の効果を使うハンドラ
  (`handleWith` と `runIn`) と、構成子に操作を宣言の順で渡すハンドラは重い。継続を捕らえる効果は扱えない。
  あわせて、関数がどの種類の外部作用を起こしうるかは能力 (`Cap k`) で型に表せ、セッション型はプロトコルを型に表せた。以下はその内訳。
- 能力 (FEAT-0260): 当初案の「線形なトークンを操作ごとに返す」(13-verification.md §4.1) は、安全性が同じで書き方が重いので、共有できる
  偽造できないトークンにした (ADR-103)。std の操作を使うテスト 11 本とベンチ 2 本の書き換えは、`main` で能力を受け取って渡すだけで済んだ。
  偽造できないことは、消去される値の全域性 (BUG-0033、E0507) に依っており、この作業中に `primRewrite` と `panic` で任意の型を変換できる
  穴が見つかった (先に修正した)。信頼の境界は `extern` ブロックで、能力の保証は `extern` を書かないコードに限られる。
- 効果 (FEAT-0261、試作): 行の多相 (`Has e es`) と `effect` 宣言で、状態・環境・出力・外の資源へのインターフェースを、型システムに行の単一化を
  入れずに書けた。ハンドラの選択は効果専用のパスでなく、共通 Core の一般の最適化 (io-arity・辞書と静的な引数の特殊化・`Any` に詰めた構成子)
  で消え、`bench/effects` の命令数は Rust の 1.04 倍。効果は能力の要る操作のインターフェースになり、テストでは偽のハンドラに替えられた。
  一方、継続を捕らえるハンドラ・効果の中の線形な値・名前で書くハンドラはなく、外側の効果を使うハンドラは `handleWith` と `runIn` を書く必要があり重い。
- セッション型 (FEAT-0262、試作): 依存型 (型の中で評価される `dual`) と線形型と、型の引数で選ばれる `Drop` の実装 (`End` の端点だけを捨てられる) で、
  言語に構文や型の規則を足さずに、ライブラリとプリミティブ 1 つで書けた。プロトコルの違反・途中での放棄・双対でない相手は型エラーになり、展開した型の注記で違いが分かる。
  実行時は 2 つのチャネルで、`offer` の確保も FEAT-0090 で消え、直接チャネルを使う版と同じ確保の数・ほぼ同じ命令数で走る。
  ループの `enter` と de Bruijn 添字の `Var k`、二択の選択は書きにくく、委譲・名前付きの選択・依存するプロトコルは v0.1.0 に持ち越す。
- 共通基盤: 効果とセッション型の計測から、`case` が選んだ動作のクロージャ (BUG-0034、FEAT-0088)、静的なオブジェクトの dup/drop (FEAT-0089)、
  すぐに分解される構成子 (FEAT-0090) の改善が出て、HTTP サーバの要求ごとの命令数も 28% 減った。抽象 (効果・セッション型) のコストを
  直接の版と比べるベンチは、共通 Core の弱点を見つけるのに役立った。
- 見つかった問題: 消去される位置の証明を `panic` で作れた (BUG-0033、critical)、`do` の途中の `if` のクロージャ (BUG-0034)、使わない反復のサンク
  (BUG-0035)、読むだけのフィールドの借用による一意な配列の複製 (BUG-0036)、型の不一致に続く E1254 の重複 (BUG-0037)。いずれも修正し、回帰テストを加えた。
  型の中の多重定義された演算でのインスタンス解決の ICE (BUG-0026) は残る。
- 既知の制限は `CHANGELOG.md` の v0.0.7 (効果は末尾再開形だけ、セッション型の委譲・多者間・デッドロックの検出がない、能力の保証は `extern` の外だけ など)。
- v0.1.0 (FEAT-0300) への入力: 効果とセッション型を言語に組み込むか (専用の構文・継続・再帰の型の等価性)、能力の弱め方と取り消し、
  aCHC への取り込み (H7、FEAT-0160〜0163) の結果。

- 版の順序は優先順位 (性能・メモリ安全 → 証明 → 実用性の拡大) に従う。評価の結果で内容を入れ替えてよいが、版番号はリリース順に付ける。
- 各版のリリースチケットで、ベンチ結果・評価メモ・既知の制限を記録し、`CHANGELOG.md` を更新してタグ `cirkalang-v0.0.N` を打つ。
- v0.0.6 では Docker 内で Vulkan のコンピュートシェーダだけを扱う。ウィンドウを使う GUI は遠隔の macOS / Windows で任意に検証する (CX、FEAT-0290、[15-gpu-and-remote.md](15-gpu-and-remote.md))。
- CirkaLang で評価した機能は aCHC の後期に取り込む: v0.0.4 の後に依存型・検証 (H5, H6)、v0.0.7 の後に効果・能力・セッション型 (H7) ([14-achc-advanced.md](14-achc-advanced.md))。
- v0.0.7 の後、aCHC の評価 (FEAT-0132, 0164) と合わせて v0.1.0 の言語仕様を作る (FEAT-0300)。

## 9. 第二段階 (v0.1.0 〜 v1.0.0)

プロトタイプで得た評価をもとに、次を決めて作り込む。

- 言語仕様の確定と文法の整理 (プロトタイプ間で揺れた構文の統一)。
- aCHC の評価から: Haskell の何を残し何を捨てるか (遅延の扱い、型クラスとトレイトの差、`do` 記法など)。
- 借用の最終形 (スコープ付き借用か、ライフタイム推論付きの構文か)。
- 効果システムを標準にするか (`IO` との関係)。
- 標準ライブラリ: core / base / std / 外部パッケージ ([09-libraries.md](09-libraries.md))、パッケージマネージャ。
- 分離コンパイルとビルドの高速化、診断の品質、ツール (LSP。整形器 `cirka fmt` は Phase 1-3 (FEAT-0306) で作り、LSP から使う)。
- v1.0.0: 仕様を固定し、以後は互換性を保つ。

### 9.0 第一段階の評価のまとめ (FEAT-0300)

第一段階 (aCHC 前期 H1–H4、CirkaLang v0.0.1〜v0.0.7) の評価を、プロジェクトの優先順位 (AGENTS.md §1: 性能と GC なしのメモリ安全 → 証明 → 実用性の拡大) と、
aCHC の軸 (`.hs` は `.js`、`.chs` は `.ts`) に沿ってまとめる。各軸は「分かったこと / 足りなかったこと / 第二段階の答え」の順に書く。
細部は §8 の「v0.0.N の評価」、[achc-evaluation.md](achc-evaluation.md) (FEAT-0132)、[compat-report.md](compat-report.md)、[bench-report.md](bench-report.md) にある。

1. **性能 (CirkaLang)**
   - 分かったこと: v0.0.1 は binary-trees が Rust の 1.60 倍、n-body が 52.9 倍だった (数値の箱と配列の欠如。FEAT-0207)。v0.0.3 で G3 (Rust の 1.5 倍以内) を 7 題材中 5 つ、
     v0.0.7 で 12 題材すべてで達成した (FEAT-0223・0263)。FEAT-0091 の交互の計測 (2026-11-26) では、13 の計測のうち 11 で Rust より速く (比 0.22〜0.99)、HTTP サーバは同等 (1.00)。
   - 足りなかったこと: HTTP サーバは Rust を上回れず同等にとどまる (システムコールの数が同じで、io_uring は Docker の seccomp が禁じる。bench-report.md「HTTP サーバが同等にとどまる理由」)。
     FEAT-0091 のチケットは blocked のまま。最終目標 (GHC -O2 と Rust の両方を上回る。ADR-047) のうち、GHC -O2 を上回ることは aCHC の `.hs` では未達 (次の項)。
   - 第二段階の答え: 構文だけを変え、推敲以降を共通にして性能を保つ (v0.1.0。ライブラリの v2 への書き換えの前後で LLVM IR の差 0 行、ADR-169)。13 題材の `main` との比は FEAT-0307 のリリースの計測で
     bench-report.md の「CirkaLang v0.1.0」に記録する。
2. **性能 (aCHC `.hs` / `.chs`)**
   - 分かったこと: 素の `.hs` は最初の計測で GHC -O2 の 2.8〜6 倍だった。差の主因は GC の有無ではなく、サンクの生成と辞書渡しの残り (最適化器の成熟度) で、RC のコスト自体は binary-trees で Rust より速い
     (achc-evaluation.md §1・§2)。その後の最適化 (FEAT-0078・0083 など) で GHC 比は mandelbrot 0.23、n-body 0.78、spectral-norm 1.17、binary-trees 2.50、fannkuch-redux 4.35 になった
     (bench-report.md「遅延の意味論の修正」「安価な遅延束縛の先行評価」)。`.chs` は線形に受け渡す配列なら速く、n-body は 1 ステップの確保が 0 で GHC -O2 の 0.82 倍 (最初の計測)。
   - 足りなかったこと: `.hs` が GHC -O2 と同等という目標を満たすのは、上の 5 題材のうち mandelbrot と n-body だけ。残りは正格性解析の精度とリストの融合 (achc-evaluation.md §7)。
   - 第二段階の答え: Haskell の意味 (遅延) を変えない aCHC では残る差を最適化で詰める。CirkaLang は既定を正格にして、サンクの費用を言語から除く (ADR-022、achc-evaluation.md §5.1・§6 の 1)。
3. **GC なしのメモリ安全**
   - 分かったこと: GC なしで普通の Haskell は動く。互換性計測の実行できた 123 本 (GHC testsuite 104・nofib 19) はリーク 0。循環は knot-tying の 8 本 (368 本中 2.2%) だけで、
     試行削除の局所回収器 (ADR-043) で動く (compat-report.md §3)。CirkaLang の借用は消去されてコストがなく、n-body は借用と一意な `UArray` で 10.3 倍から 1.46 倍になった (§8 の v0.0.3 の評価)。
   - 足りなかったこと: aCHC では、一意な値をサンクが捕捉すると型だけでは RC==1 を保証できず、実行時に確かめる (ADR-040)。借用をライブラリのモナドで書くと当初は約 130 倍遅かった (BUG-0011 の修正後も約 7 倍。
     achc-evaluation.md §4.2。後に FEAT-0057 で確保が同じになった)。CirkaLang の `panic` は abort のままで、`Drop`/`Release` が動かない。
   - 第二段階の答え: 正格評価・循環を作れない設計を維持する (achc-evaluation.md §6 の 1・8)。借用は言語の機能として消去する (同 §6 の 2、CirkaLang v0.0.3)。panic のアンワインドは FEAT-0302 (v0.1.X。spec-v0.1.0.md §11)。
4. **証明系 (依存型・検証)**
   - 分かったこと: 証明・部分集合型・契約は多重度 0 で消え、あるプログラムとないプログラムで MIR が一致する (v0.0.4)。境界を示した二分探索は検査がなくなり `--contracts=off` より 4〜6% 速い。
     検証済みサンプルの検証は 0.4〜1.0 s。実用 C ライブラリ (zlib・Vulkan・BLAS/LAPACK) を安全な API に包め、大きさを型に持つ配列は検査を消せた (v0.0.6)。
   - 足りなかったこと: 洗練型に、示していない洗練が通る健全性の穴が 5 件あり (BUG-0074・0080・0081・0082・0114。いずれも critical。FEAT-0307 で塞いだ)。`Int` のラップの無視でメモリ安全が破れた (BUG-0018)。
     宇宙の階層がなく (`Type : Type`)、含意による部分型付け・スコープを持つ型変数などは v0.1.X に残る (spec-v0.1.0.md §11・§12)。
   - 第二段階の答え: 洗練の比較・変位・別名の展開・インスタンスの解決の規則を確定し、契約を v2 の構文に載せた (spec-v0.1.0.md §4.8・§4.9、ADR-170〜173、§9.1 の設計判断 34〜39)。
5. **効果・能力・セッション型**
   - 分かったこと: 効果の操作はハンドラが分かる所で通常の呼び出しと同じコードになり、`bench/effects` は Rust と同じ速さ。能力は多重度 0 で消える。セッション型はライブラリとプリミティブ 1 つで書け、往復は Rust の 1.15 倍 (v0.0.7、FEAT-0261・0262)。
   - 足りなかったこと: 継続を捕らえるハンドラ・効果の中の線形な値はなく、外側の効果を使うハンドラは重い。セッション型の委譲・多者間・デッドロックの検出がない。aCHC への取り込み (H7、FEAT-0160〜0164) は todo。
   - 第二段階の答え: 言語に組み込まず、v0.1.0 は v0.0.7 の効果・能力・セッション型を引き継ぐ。拡張は v0.1.X (spec-v0.1.0.md §11「効果・セッション型・能力の拡張」)。
6. **実用性 (CUI・サーバ・FFI・書き味)**
   - 分かったこと: CUI ツール (v0.0.2)、HTTP サーバ・スレッド・OS 層 (v0.0.5)、Vulkan コンピュートと線形代数 (v0.0.6) が CirkaLang だけで書けた。
   - 足りなかったこと: レイアウト規則と記号の多義が、人と AI の読み違いのもとになる (§9.1 の目的)。標準ライブラリの構成 (core / base / std。09-libraries.md §2) の設計、ビルドなしの実行、利用者向けの文書は未了 (FEAT-0301・0308・0309)。
   - 第二段階の答え: AI-First 構文 (v2、ADR-151) を v0.1.0 の既定にし、`cirka fmt`・JSON の診断・書き誤りの案内を加えた (FEAT-0303〜0307)。標準ライブラリの設計は FEAT-0301、`--interp` と REPL は FEAT-1035・0309、利用者向けの文書は FEAT-0308。
7. **aCHC の軸 (`.hs` は `.js`、`.chs` は `.ts`)**
   - 分かったこと: `.hs` の意味は変えず、Haskell モードのモジュールはリークの診断だけを `warn` に緩め、安全性の検査は常にエラーにする (ADR-042)。`.hs` と `.chs` は 1 つのプログラムに混在できる (FEAT-0125)。
     互換性計測は GHC testsuite 321 本と nofib 47 本のうち 123 本が通る (2026-11-05)。未対応は拡張の不足が大半 (153 本)。後期 H5 (GADTs・型族・DataKinds・関数従属など、FEAT-0140〜0148・0155〜0157) は done。
   - 足りなかったこと: `.chs` の書き味は `(u, Ur x)` の受け渡しと `case` の入れ子で冗長で、`Type` 変数との衝突 (E0310) がある (achc-evaluation.md §4.2)。H6・H7 (FEAT-0150〜0154・0160〜0163) と後期の評価 (FEAT-0164) は todo で、依存型・検証・効果を Haskell の拡張にしたときの書き味はまだ評価していない。
   - 第二段階の答え: Haskell から捨てるもの (既定の遅延・knot-tying・`String = [Char]` など) と残すもの (代数的データ型・型クラス・`do`) を決め (achc-evaluation.md §5)、10 項目を CirkaLang への入力にした (同 §6)。この統合が反映するのは前期 (FEAT-0132) までで、後期の評価 (FEAT-0164。§8 末尾は v0.1.0 の入力としていた) の結果は反映できていない。後期の残りは 11-roadmap.md §3 の H6・H7。

#### 9.0.1 プロトタイプから引き継ぐもの・作り直すもの (FEAT-0300)

共通基盤はフロントエンドに依存しない (AGENTS.md §1 の原則 6、[01-architecture.md](01-architecture.md) §3 の依存方向の規則)。v0.1.0 の変更は CirkaLang のフロントエンドに閉じ、共通基盤に入れたものは
フロントエンドを知らない口にした (例: bindgen の整形器は関数として受け取る。ADR-179)。

| 部品 | v0.1.0 | 後 (v0.1.X 以降) |
|------|--------|------------------|
| 共通基盤 (共通 Core・MIR・Perceus・LLVM・ランタイム・FFI ABI・SMT) | **引き継ぐ**。消去後の Core 以降は構文によらず同じ (spec-v0.1.0.md §6)。v0.1.0 の言語の作業で足したのは診断の JSON 出力 (`cirka-diagnostics` と driver の `--error-format=human|json`) と bindgen の v2 のプリンタ (FEAT-0306)。性能の改善 (FEAT-0091 の一連、LLVM 23 への更新 FEAT-1000) も共通基盤の側で行い、両フロントエンドが使う | Core の簡約 (BUG-0112・0113。aCHC も使う `cirka-core`)、MIR のバイトコード VM (FEAT-1035)、panic のアンワインド (FEAT-0302、FEAT-0040 の機構) |
| CirkaLang のフロントエンド: 構文 (`cirkalang-syntax`) | **作り直す**。v2 のパーサを新設 (レイアウトなし)。同じ AST を作るので推敲以降は構文を知らない。legacy は読み続ける (ADR-151・169) | 構文への改修は v0.1.X (FEAT-0303)。`--lift-requires` (未決事項 35) |
| 同: 名前解決 (`cirkalang-resolve`) | **改める**。型変数は v2 ではすべて宣言する (束縛されていない小文字は E1101)。関数の型は宣言の順によらない (E1123) | スコープを持つ型変数 (未決事項 18) |
| 同: 推敲・検査・Core への変換 (`cirkalang-elab`・`-check`・`-lower`) | **引き継ぎ、洗練型を直す**。QTT・消去・Core への変換は v0.0.7 のまま。洗練の比べ方 (変位・別名・インスタンス) と契約を直した (§4.8・§4.9。ADR-170〜177)。診断は指すファイルの構文で書く (ADR-162・178) | 含意による部分型付け・関数以外の宣言の洗練 (未決事項 23・26)、BUG-0115・0116。効果・セッション型・能力の拡張 (spec §11) |
| ライブラリ (`lib/cirkalang` の core / std) | **引き継ぐ**。宣言と型は変えず、28 ファイルを v2 に書き換えた (`Vulkan.Sys` は bindgen で再生成)。Prelude の `show` は出力の長さに比例する時間にした (BUG-0111) | 標準ライブラリの設計・core / base / std への再編・パッケージマネージャ (FEAT-0301、09-libraries.md §2)。`ExitCode` (FEAT-0301)。UTF-8 でない文字列の `show` (BUG-0123) |
| ツール (`cirka` の build / run / check / test、`fmt`、`bindgen`) | **引き継ぐ。足す**。`cirka fmt` と `--to-v2` を新設、`bindgen --syntax=v2` を足し、`--error-format=json` と書き誤りの案内を加えた (FEAT-0306・0307)。ソース内のテスト (ADR-048) は引き継ぐ | `--interp`・REPL・モジュールのキャッシュ (FEAT-0309)、LSP (§9)、利用者向けの文書 (FEAT-0308)、bindgen の名前の付け替え (未決事項 33) |
| aCHC (`achc-*`・`lib/cirka-base`) | **引き継ぐ (v0.1.0 では変えない)**。v0.1.0 の作業 (FEAT-0303〜0307) は CirkaLang のフロントエンドとライブラリに閉じる | H6・H7 とその評価 (FEAT-0150〜0154・0160〜0164。ADR-027 の着手条件は満たした)、`achc run --interp` (FEAT-0309) |
| テストとベンチ | **引き継ぐ**。legacy のテストは `-- syntax: legacy` を明示して通し続け (ADR-169)、主なテストとベンチを v2 に移す (FEAT-0307。ライブラリと bench の 14 のソースを書き換える前後の `-O2` の LLVM IR は 148 ファイルとも同じ)。診断のテストは v2 と legacy の両方 | v0.1.0 の 13 題材の計測の記録 (bench-report.md「CirkaLang v0.1.0」)、Rust を上回れない題材の調査 (FEAT-0091) |

### 9.1 v0.1.0 の構文 (AI-First 構文、FEAT-0303、ADR-151)

v0.1.0 は表層構文を刷新する。目的は、人と AI (コードの生成・修正) が字下げや記号の読み違いなく読み書きできること。移行は段階的に
行い (FEAT-0304〜FEAT-0307)、Phase 1-4 (FEAT-0307) で既定を v2 にし、確定した仕様を [spec-v0.1.0.md](cirkalang/spec-v0.1.0.md) にまとめた
(以後の v0.1.0 の構文への改修は v0.1.X)。Phase 1-4 は洗練型の健全性の穴 (BUG-0080・0081・0082・0114) も塞いだ (設計判断 34〜39)。

- **明示のブロック**: オフサイドルール (レイアウト) をやめ、ブロックは `{ … }`、並びは `;` で区切る。字下げは意味を持たない。
- **意味ごとに分けた予約語と記号**: 関数は `fn`、場合分けは `match e { P => e; … }`、多重度は `erased` (0)・`lin` (1)・`many` (ω)、
  暗黙引数と型の仮引数は角括弧 (`[implicit a : Type]`、`erased` も書ける)、洗練型は `refined(x : A | p)`、命題的等価は `x === y`
  (`=` は定義と束縛だけ)。ほかの予約語: `effect`・`extern`・`struct`・`union`・`enum`・`borrow`・`borrowIO`。
- **型変数はすべて宣言する** (FEAT-0305): v2 のモジュールでは、型の中の束縛されていない小文字の名前は暗黙引数にならず、E1101
  (定義されていない名前) になる。`Nat` を `nat` と書き誤ると黙って暗黙引数になり、使う所の型エラーになっていた。legacy の
  モジュール (ライブラリを含む) は spec-v0.0.1.md §4.5 のとおり自動で束縛する (設計判断 21)。
- **宣言の順によらない関数の型** (FEAT-0305): 関数の型 (シグネチャ・洗練型・契約) は、プログラムのどこで宣言した関数も使える
  (以前は前で宣言した関数だけで、後の関数は E1121)。推敲器が関数の型と本体を依存の順に推敲する。型が互いの関数を使う関数は
  E1123。両方の構文で同じ (設計判断 26)。
- **ASCII だけ**: タブは字句エラー (E1001)。`ω` は書けない (E1001。`many` を案内する)。
- **単一のブロックの関数**: `fn name[implicit a : Type](x : A, lin y : B) -> R requires (p) ensures (r => q) { … }`。本体が
  1 つの `do` なら外側のブロックを省いて `fn main() -> IO () do { … }` と書く。legacy の等式の並び (`f p = e` を複数行) は
  `match` で書く。`requires (p)` は関数全体の事前条件で、`p` はすべての仮引数を使える (仮引数のない関数にも書ける。設計判断 25)。
- **ブロックの形**: `do { … }`・`data T(…) -> Type { … }`・`trait C(…) { … }`・`impl C(…) { … }`・`effect E { … }`・
  `extern "C" … { … }`・`borrow x as a { … }` / `borrow x as a in r { … }` (領域に名前を付ける)・`borrowIO x as a { … }`・
  `if (c) { … } else if (d) { … } else { … }`・`tests { … }` / `test "name" { … }`。関数・テスト・借用・`if` の枝の本体は
  `do { … }` でもよい (`fn … do { … }`・`test "n" do { … }`)。宣言のブロックの最後の項目の `;` は省ける (`data T { A; B }`)。
- **構文のモード**: 移行の間は、フロントエンドのフラグ `--syntax=legacy|v2` と `cirka.toml` の `[package] syntax` で選ぶ (既定は v2。
  legacy = v0.0.7 の構文は `--syntax=legacy` と `syntax = "legacy"` で読む。移行の間の既定は legacy で、Phase 1-4 で v2 にした: 設計判断 44)。フラグはビルドするパッケージ (または単一のファイルのプログラム) の構文で、その `syntax` より優先する。
  依存するパッケージはそれぞれの `syntax` で読む。v2 のパーサはレイアウトを通さずに既存の AST (`ast::Module`) を作り、推敲
  以降の段は構文のモードを知らない。名前解決が構文のモードから受け取るのはモジュールごとの 1 つのことだけ: 型の中の束縛されて
  いない小文字の名前を暗黙に束縛するか (legacy)、報告するか (v2) (設計判断 21)。`impl` の変数の見える範囲もこれで決まる
  (v2 では宣言した変数が後の種で見え、同じ名前の大域の名前を隠す。設計判断 5)。
- 文法の詳細: Phase 1-1 で解析する範囲を下に書き (FEAT-0304)、v0.1.0 の確定版は [spec-v0.1.0.md](cirkalang/spec-v0.1.0.md) (§2・§3) にまとめた。

#### v2 の文法 (Phase 1-1 の範囲、FEAT-0304)

v2 のパーサ (`crates/cirkalang-syntax/src/parser_v2.rs`) が読む範囲を書く。v2 の構文は legacy と同じ AST を作る。上の方針が決めて
いない所は、既存の AST に素直に対応する最も簡単な形にした (下の「設計判断」)。v0.1.0 の確定版は
[spec-v0.1.0.md](cirkalang/spec-v0.1.0.md) にある (Phase 1-4 で確定した所は、設計判断 34 以降と未決事項の **確定** に書く)。

**字句**: legacy の字句に次の違いがある (`lexer::lex_v2`)。

- 予約語 `fn` `match` `erased` `lin` `many` `implicit` `refined` `effect` `extern` `struct` `union` `enum` `borrow` `borrowIO` と、
  記号 `===` が加わる。legacy の予約語 (`data` `let` `case` `where` `total` `with` など) は v2 でも予約語。`as` `link` `type` `const`
  `packed` `test` `tests` は、その位置でだけ意味を持つ語で、名前にも使える。legacy では新しい予約語も名前のまま読む。
- タブはコメントとリテラルの中でも E1001。報告はファイルに 1 つで、最初のタブの並びを示し、ほかの並びの数を注記する (タブで
  字下げしたファイルが行ごとのエラーで埋まらないように)。`ω` は E1001 (`many` を案内し、`many` として読み続ける)。多重度を
  書けない所の `ω` も E1001 だけを報告する (同じ位置の構文エラーは字句エラーの結果なので出さない)。
- コメントは legacy と同じく `--` から行末まで (`-->` のように記号が続くものは演算子)。ブロックコメント `{- -}` はない (`{` は常に
  ブロックを開く。`{-1}` は `-1` のブロック)。
- 字下げと改行は意味を持たない (レイアウトの段を通さない)。

**文法** (EBNF。`{ x }` は 0 回以上、`[ x ]` は省略できる。式のブロック (`block`・`do`・`match`) の `;` は項目の区切りで、最後の
項目の後の `;` は省略できる。ブロックで終わらない宣言 (構築子と extern の宣言を含む) は `;` で終わる。宣言のブロック (`data`・
`trait`・`impl`・`effect`・`tests`・`extern` とその `enum`・`struct`・`union`) の最後の項目は `;` を省いてブロックの `}` で終えて
よい (下の EBNF では `;` と書く)。トップレベルでは省けない (設計判断 2)。`;` だけの空の項目は読み飛ばす):

```ebnf
module      = { item } ;
item        = "module" ModName ";"
            | "import" ModName [ "as" ModName ] [ "(" [ ImportName { "," ImportName } ] ")" ] ";"
            | decl ;
decl        = { modifier } declBody ;
modifier    = "private" | "total" | "partial" | "covering" | "trusted" ;   (* 順は自由。total などは fn だけ *)
declBody    = fnDecl
            | "data" UName [ "(" [ dparams ] ")" ] [ "->" expr ] [ "deriving" "(" [ QUName { "," QUName } ] ")" ]
              "{" { con } "}"
            | "trait" UName [ "[" bitems "]" ] [ "(" [ dparams ] ")" ] "{" { decl } "}"
            | "impl" [ "[" bitems "]" ] opExpr "{" { decl } "}"   (* 変数は implicit・erased・many。設計判断 5 *)
            | "effect" UName [ "(" [ dparams ] ")" ] "{" { decl } "}"
            | "extern" String { "link" String } "{" { externItem } "}"
            | "test" String [ "(" [ params ] ")" ] body
            | "tests" "{" { decl } "}"
            | ( "infix" | "infixl" | "infixr" ) Int fixOp { "," fixOp } ";"
            | "prim" Name ":" expr ";" ;

fnDecl      = "fn" ( LName | "(" Op ")" ) [ "[" bitems "]" ] "(" [ params ] ")" [ "->" expr ]
              { "requires" "(" expr ")" | "ensures" "(" ensuresArg ")" | "decreasing" "(" expr ")" }
              ( body | ";" ) ;                                (* requires は関数全体の事前条件。設計判断 25 *)
ensuresArg  = binder "=>" expr                                (* binder は結果を名付ける: \r => … *)
            | expr ;                                          (* 結果の関数 *)
body        = block | doBlock ;                               (* do { … } は外側のブロックを省いた形 *)
bitems      = bitem { "," bitem } ;
bitem       = ( "implicit" | mult ) binder ":" expr            (* 暗黙の仮引数 *)
            | opExpr ;                                         (* 制約 (インスタンス引数) *)
params      = param { "," param } ;
param       = [ mult ] binder ":" expr                        (* 名前と型。effect の操作では名前はラベル *)
            | [ mult ] binder                                 (* 名前だけ (本体のない fn では型) *)
            | [ mult ] expr                                   (* 型だけ。refined(x : A | p) は x を名付ける *)
            | "..." ;                                         (* extern の関数だけ *)
mult        = "erased" | "lin" | "many" ;
binder      = LName | "_" ;

dparams     = dparam { "," dparam } ;
dparam      = mult LName ":" expr | LName [ ":" expr ] ;
con         = [ "private" ] conName { "," conName } ":" expr { "invariant" "(" expr ")" } ";"
            | [ "private" ] conName { atom } ";" ;                (* フィールドの形。-> の型が関数型 (添字) なら E1002 *)
conName     = UName | "(" ConOp ")" ;                          (* ConOp は : で始まる演算子 *)

externItem  = "fn" LName [ "[" bitems "]" ] "(" [ params ] ")" "->" expr [ "=" String ] ";"
            | "type" UName [ "=" expr ] ";"
            | "const" UName ":" expr "=" Literal ";"
            | "enum" UName ":" opExpr "{" { UName "=" [ "-" ] Int ";" } "}"
            | [ "packed" ] "struct" UName "{" { LName ":" expr ";" } "}"
            | "union" UName "{" { LName ":" expr ";" } "}" ;

block       = "{" { "let" letBind ";" } expr [ ";" ] "}" ;
letBind     = [ mult ] LName [ ":" expr ] "=" expr ;

expr        = "\" lamBinder { "," lamBinder } "=>" expr
            | "[" bitems "]" "->" expr                         (* "[" の直後が implicit か多重度、または対応する "]" の
                                                                  直後が "->" のとき。リストは "->" の左にならない *)
            | "(" [ mult ] binder ":" expr ")" "->" expr       (* 名前は 1 つ *)
            | arrow ;
arrow       = opExpr [ "===" opExpr ] [ "->" expr | "=>" expr ] ;   (* => の左が制約の形 (大文字の名前の適用かその組) なら E1002 で `[C a] -> T` を案内する。=== は連ねない *)
opExpr      = [ "-" ] operand { BinOp operand } ;              (* ラムダのオペランドで終わる *)
operand     = closed | "\" … | app ;
closed      = block
            | "if" "(" expr ")" body { "else" "if" "(" expr ")" body } "else" body
            | ( "match" | "with" ) opExpr "{" { pat "=>" expr ";" } "}"
            | "rewrite" opExpr block
            | doBlock
            | ( "borrow" | "borrowIO" ) atom "as" LName [ "in" LName ] body ;   (* in r: 領域の名前 *)
doBlock     = "do" "{" stmt { ";" stmt } [ ";" ] "}" ;           (* 文は 1 つ以上。do { } は E1002 *)
stmt        = LName "<-" expr [ "?" ]
            | pat "<-" expr { "|" pat "=>" expr }
            | "let" letBind
            | expr [ "?" ] ;
app         = atom { atom } ;
atom        = QName | Literal | Hole | "_" | "Type" | "LType"
            | "(" ")" | "(" expr ")" | "(" expr ":" expr ")" | "(" expr "," expr { "," expr } ")"
            | "(" Op ")" | "(" BinOp opExpr ")" | "(" expr BinOp ")"         (* 演算子と区間 *)
            | "[" [ expr { "," expr } ] "]"
            | "refined" "(" LName ":" expr "|" expr ")" ;
lamBinder   = binder | "(" [ mult ] binder ":" expr ")" ;
BinOp       = Op | "`" QName "`" ;                            (* (- e) は区間ではなく符号の反転 *)
fixOp       = Op | "`" Name "`" ;
pat         = (* legacy と同じ: 構築子の適用、構築子の演算子 (::)、リテラル、変数、_、組、リスト *) ;
```

**AST への対応** (legacy の書き方で示す):

| v2 | AST (legacy の書き方) |
|----|----|
| `fn f[implicit a : T, C a](x : A, lin y : B) -> R { e }` | `f : {a : T} -> C a => (x : A) -> (1 y : B) -> R` と `f x y = e` |
| `fn f[implicit b : Type](A, b) -> R;` (本体なし) | `f : {b : Type} -> A -> b -> R` (名前だけの仮引数は型。型変数は角括弧で宣言する。設計判断 3・21) |
| `requires (p)` | 消去される暗黙の仮引数 `{0 requires$ : {u$ : () \| p}}` (legacy では書けない名前)。`p` が名を挙げる最後の仮引数の後 (角括弧より前には置かない。仮引数のない関数では唯一の仮引数) に置く。関数全体の事前条件で、各適用が示す (legacy の `requires` は最後の明示的な仮引数を洗練する。設計判断 25) |
| `ensures (q)` / `decreasing (m)` | spec-v0.0.4.md §4 の契約 / 尺度 |
| `ensures (r => q)` (`r` は結果を名付ける) | `ensures \r => q` (`ensures (\r => q)` と同じ。設計判断 23) |
| `fn f(x : A) -> R do { s }` (テスト・借用・`if` の枝の本体も) | `f x = do s` (`{ do { s } }` と同じ。設計判断 7) |
| `impl … { fn m(x, y) { e } }` | `m x y = e` (型はトレイトから) |
| `{ let x = a; let y = b; e }` | `let x = a; y = b in e` (続く `let` は 1 つの `let`) |
| `match e { P => a; Q => b }` | `case e of P => a; Q => b` |
| `match (x, y) { (P, Q) => a; _ => b }` (`x`・`y` は仮引数・ラムダ・パターンが束縛する相異なる変数) | `case (x, y) of (P, Q) => a; _ => b` (推敲器が節 `f P Q = a; f _ _ = b` と同じく `x` と `y` をそのまま照合する。組を作らない。設計判断 19) |
| `if (c) { a } else if (d) { b } else { e }` | `if c then a else if d then b else e` |
| `do { x <- m; let y = e; f y }` | `do` (続く `let` は 1 つのまとまり) |
| `with e { … }` / `rewrite p { e }` | `with e of …` / `rewrite p in e` |
| `borrow x as a { e }` / `borrowIO x as a { e }` | `borrow x (\_, a => e)` / `borrowIO x (\_, a => e)` |
| `borrow x as a in r { e }` / `borrowIO x as a in r { e }` | `borrow x (\r, a => e)` / `borrowIO x (\r, a => e)` (領域に名前を付ける。設計判断 22) |
| `refined(x : A \| p)` | `{x : A \| p}` (仮引数と `->` の左では `x` を束縛する) |
| `[implicit a : Type, C a] -> B`・`[C a] -> B` (型の中) | `{a : Type} -> C a => B`・`C a => B` |
| `a === b` / `erased` `lin` `many` | `a = b` / `0` `1` `ω` |
| `data T(a) { C a; D; }` | `data T a = C a \| D` (構築子がすべてフィールドの形で `->` の型がない: 宇宙を推論する短い形) |
| `data T(a : Type) -> Type { C : T a; }` | `data T (a : Type) : Type where C : T a` |
| `data P(a : LType, b : LType) -> LType { MkP a b; }`、`data T(a : Type) { A : T a; B a; }` | `data P (a : LType) (b : LType) : LType where MkP : a -> b -> P a b`、`data T (a : Type) where A : T a; B : a -> T a` (`->` の型があるか、型を持つ構築子と混ざると、フィールドの形の構築子は型の形になる) |
| `trait Ord[Eq a](a : Type) { … }` / `impl[implicit a : K, C a] H { … }` | `trait Eq a => Ord (a : Type) where …` / `impl {a : K} -> C a => H where …` (`implicit` の変数は多重度 0。legacy の `{a : K}` は種が値の型なら ω なので、v2 では `many a : K`。設計判断 41) |
| `impl[implicit a : Type, erased n : Nat, Show a] Show (V a n) { … }` | `impl {a : Type} -> {0 n : Nat} -> Show a => Show (V a n) where …` (v2 では `implicit` も `erased` も 0 で同じ意味。legacy の `impl {a : Type} -> Show a => Show (V a n)` は頭の `n` を多重度 0 で自動で束縛するので同じ。設計判断 5・21・41) |
| `C : [implicit m : Nat] -> a -> V a m -> V a (S m);` (構築子) | `C : {m : Nat} -> a -> V a m -> V a (S m)` (legacy では `m` を書かずに自動で束縛できる。設計判断 21) |
| `effect E(s : Type) { fn op(A) -> R; }` | `effect E (s : Type) where op : A -> R` |
| `effect E { fn op(x : A, B) -> R; }` | `op : A -> B -> R` (名前はラベルで、型に残らない。設計判断 3) |
| `data T { A; B }` (宣言のブロックの最後の `;` を省く) | `data T = A \| B` (`data T { A; B; }` と同じ。設計判断 2) |
| `extern "C" link "l" { fn f(A, ...) -> R = "sym"; }` | `extern "C" link "l" where "sym" f : A -> ... -> R` |
| `test "n" (c : Cap X) { e }` / `tests { … }` | `test "n" (c : Cap X) = e` / `tests where …` |

**設計判断** (方針が決めていなかった所):

1. 関数適用は legacy と同じ並置 (`f x y`)。`f(x, y)` は `f` を組 `(x, y)` に適用する (多引数の呼び出しにはしない。設計判断
   24)。宣言の頭 (`fn f(…)`・`data T(…)`・`trait C(…)`・`effect E(…)`・`test "n" (…)`) の括弧だけが仮引数の並び。`impl` の頭は
   型の式 (`impl[implicit a : Type] Show (List a)`、多引数のトレイトは `impl Convert Int String`)。
2. 宣言 (トップレベル・`trait` などの中・構築子・extern の宣言) は `;` で終わり、ブロックで終わる宣言 (`fn … { … }`・
   `data … { … }` など) は `;` が要らない。宣言のブロック (`data`・`trait`・`impl`・`effect`・`tests`・`extern` とその `enum`・
   `struct`・`union`) の最後の項目の `;` は省略できる (`data T { A; B }`・`trait C(a : Type) { fn m(a) -> a }`。ブロックの `}` が
   項目を終える。FEAT-0305)。トップレベルでは省略できない (E1002): トップレベルの `;` は回復の手がかり (設計判断 14) で、
   宣言の間の足りない `;` はその場所で見つかる。ブロックの中でも、項目の間の `;` は必須 (E1002)。式の
   ブロックの項目 (`do` の文・`match` の選択肢・ブロックの `let` と値) は `;` で区切り、最後の `;` は書いても書かなくてもよい。
3. `fn` の仮引数はそれぞれ型を持つ (`(x : A, y : B)`。legacy の `(x, y : A)` は書けない)。本体のある `fn` は仮引数に名前を
   必須にする (使わないものは `_ : A`)。本体のない `fn` (シグネチャだけ・`trait` のメソッド・`effect` の操作・extern の関数) は
   型だけを書ける。そこでは名前だけの仮引数は型で、型変数は角括弧で宣言する
   (`fn map[implicit a : Type, implicit b : Type](a -> b, List a) -> List b;`。設計判断 21)。ただし `effect` の操作は角括弧を
   書けない (E1122) ので、操作の型で使える型変数は `effect` の仮引数だけ (未決事項 7。下のラベルとあわせて確定)。
   - `effect` の操作の仮引数には名前を書ける (`fn tick(n : Int) -> ();`。FEAT-0305)。名前は読む人のためのラベルで、操作の型は
     名前のない引数の型 (`tick : Int -> ()`)。ラベルはシグネチャの残りから使えない: 後の仮引数の型 (名前だけの仮引数は型)・
     結果の型・`ensures` で使うと E1122 (操作は依存型の関数にならない。`requires` は操作に書けない: E1008、設計判断 25)。
     診断は使った所とラベルを示し、ラベルの名前を変えるよう案内する。後の仮引数や型の中の束縛子 (`(n : Int) -> Vect n Int`・
     `ensures (r => …)`) が同じ名前を束縛すれば、その先はラベルを指さない。型の仮引数と同じ名前のラベル
     (`effect S(s : Type) { fn swap(s : s) -> s; }`) は、後の `s` がラベルを指すので E1122 になる (ラベルの名前を変える)。
   - 多重度・`refined`・角括弧は従来どおり E1122 で、型だけの書き方もそのまま書ける。ラベルは AST に残らない (同じラベルを
     2 度書いても検査しない。`cirka fmt` は表層の表で保つ: 設計判断 31、ADR-166)。本体のある操作は従来どおり本体が E1122 (「an effect may
     contain only the signatures of its operations」) で、シグネチャは本体のない操作と同じ規則で検査する (名前はラベルで、
     それだけでは E1122 にしない)。
4. `-> R` のない `fn` は `impl` のメソッドだけ (`fn show(x) { … }`。型はトレイトから)。ほかの場所では E1005。
5. 角括弧の項目は、`implicit x : A` (多重度なし)・`erased x : A` などの暗黙の仮引数か、制約 (それ以外の式)。`implicit` なしの
   `x : A` は E1002。型の中でも `[implicit a : Type, Show a] -> B` と書ける (`[` の直後が `implicit` か多重度のとき、または対応する
   `]` の直後が `->` のとき。リストは `->` の左にならないので `[Show a] -> T` も制約。ほかはリスト)。`trait` の角括弧は親トレイトの
   制約だけ、`impl` の角括弧は変数と制約。`impl` の変数は `implicit`・`erased` (どちらも多重度 0。関数の `implicit` と同じ)・`many`
   (ω。メソッドが実行時に使う値の変数) で書き、`lin` は E1006 (FEAT-0305。FEAT-0307 で `implicit` を 0 に決めた: 設計判断 41。
   FEAT-0305 では legacy の `impl {a : K} ->` と同じく種で決めていた。spec-v0.0.6.md §1.2)。値の型の変数を実行時に渡すには
   `many n : Nat` と書く (`impl[implicit a : Type, many n : Nat, Show a] Show (Vect a n)` は `n` を実行時に渡すので、`n` を消去する
   関数からは使えない: E0304)。添字を消去する `Show (Vect a n)` は `erased n : Nat` (`implicit n : Nat` でも同じ)。
   - 変数の見える範囲: 宣言した変数は後の種・制約・頭で見え、同じ名前の大域の名前を隠す (関数の角括弧と同じ)。legacy の
     `impl {a : K} ->` では種から変数は見えず (E1101)、宣言した変数は頭と制約で名前が見つからないときだけ変数になる
     (spec-v0.0.3.md §2.4。`deriving` が宣言する変数は除く: 設計判断 21)。
   - 種が前の変数の `implicit` (`impl[implicit k : Type, implicit a : k]`) も 0 (多重度は種によらない)。メソッドが実行時に使う
     なら `many` と書く。消去された `impl` の変数をメソッドが実行時に使うと E0304 で、案内は `many` を示す (BUG-0120 が、消去された
     変数から推論した実行時の暗黙引数も同じ E0304 にした)。
   - 型は実行時に渡せない: `many` を種の変数に付けると E1240 (種を `_` と書いても、頭から種と分かれば同じ)。`many a : k` の
     インスタンスを `k` が `Type` の所で使うと、その使用が E1240 (内部エラーにしない)。種を `_` と書いた `implicit` の変数は 0 に
     決まるので、BUG-0072 (種が型に解ける `_` の変数も ω になった) は v2 では起きない (legacy は設計判断 41)。
6. 束縛子は名前 1 つ (`(x : A) -> B`、`(lin x : A) -> B`)。`->` が続かない `(x : A)` は型注釈。
7. ブロック `{ let …; e }` は純粋な式で、最後の項目が値。動作を並べるのは `do { … }`。本体が 1 つの `do` なら外側のブロックを
   省いて書く: `fn main() -> IO () do { … }`・`test "n" do { … }`・`borrow x as a do { … }`・`if (c) do { … } else do { … }`
   (FEAT-0305)。`{ do { … } }` と同じ AST で、こちらも書ける。`rewrite` の本体と `match`・`with` の選択肢は変えない。ブロックを
   動作の並びにはしない (`{ let …; e }` の型が変わる)。`fn f(…) -> R = do { … }` は E1002 で、`=` を省くよう案内する。`let` は
   変数だけを束縛する (局所関数は `let f = \x => e;`)。
8. `if` は条件を括弧で囲み、`else` を必須にする。`else if` は入れ子の `if` になる。
9. `}` で閉じる構文 (`if`・`match`・`do`・ブロックなど) は演算子のオペランドになれる (`if (c) { 1 } else { 2 } + 3`)。関数適用の
   引数にはならない (括弧で囲む)。ラムダは右にできるだけ伸びる。
10. `deriving (…)` は `data` の頭に書く (`data Color deriving (Eq) { Red; Green; }`)。ブロックの後には続けない。
11. extern の関数のシンボル名は `= "symbol"`、可変長引数 `...` は仮引数の並びに書く。`type`・`const`・`struct` などの宣言は
    legacy と同じ内容を `;` とブロックで書く。
12. `module`・`import`・固定性宣言・`prim` は legacy と同じ形で `;` で終える (位置の規則 E1003 も同じ)。
13. 入れ子は 256 段まで (超えると E1010 を 1 回)。パーサはスタックを使い果たさない。E1010 は入れ子の上限のための新しいコードで、
    将来用の構文 (`mutual` など) の E1004 とは分ける。
14. エラーは位置を持ち、legacy の書き方には v2 の書き方を案内する (`case` → `match`、`=` → `===`、`0 x :` → `erased x :` など)。
    回復は宣言の単位 (次の `;`・閉じた `}`・宣言の始まりまで読み飛ばす) と、ブロックの項目の単位 (次の `;` か `}` まで)。
    - ブロックに、そこに書けない宣言の予約語が現れたら、その先の `{` と `}` の釣り合いを見る (字句の列から前もって計算する。
      線形時間)。ブロックが後で閉じるなら、宣言はブロックの中に置かれている: 式のブロック (本体・`do`・`match`) では
      「宣言はブロックの中に書けない」(E1003。局所関数は `let f = \(x : A) => e;` か、トップレベルの `fn` を案内する)、構築子と
      extern の宣言のブロックでは同じ E1003 を報告し、宣言を括弧の釣り合う所まで読み飛ばして、ブロックを読み続ける。閉じない
      なら `}` の閉じ忘れとし、閉じていない最も内側のブロックの `{` を示して 1 回だけ報告する (続く宣言はトップレベルで読む)。
      式の位置に現れた宣言の予約語 (`let g = fn(…) …`) は、その項目のエラーとして読み飛ばす。
    - 宣言のブロックの閉じ忘れ: `data` のブロックは宣言の予約語 (`private` を除く) で、`extern` のブロックは `fn` 以外の宣言の
      予約語で、extern の `struct` などのブロックは extern の宣言で終わる (`trait`・`impl`・`effect`・`tests` は中の宣言を読んで
      E1006 などを報告するので、釣り合わないときだけ)。ファイルの終わりでは、それまでのエラーの有無によらず閉じ忘れを報告する。
      extern のブロックの関数の本体のエラー (E1007) はそのブロックの `{` も示す。
    - 足りない `;` は、宣言では前の字句の終わりを示す (「add `;` here」)。式のブロックの項目では、次の項目が次の行にあれば同じく
      前の字句の終わりを、同じ行なら現れた字句を示す。
    - エラーはソースの位置の順に並べる。
15. 構文のモード: `--syntax=` はビルドするパッケージ (単一のファイルのプログラムでは、そのファイルとそのディレクトリのモジュール)
    の構文で、その `cirka.toml` の `syntax` より優先する (aCHC の `--ownership=` が `achc.toml` より優先するのと同じ。01-architecture.md)。
    依存するパッケージはそれぞれの `syntax`、なければ既定で読み、フラグの影響を受けない。ライブラリ (`lib/cirkalang`) は
    プログラムの構文によらず `LIBRARY_SYNTAX` (v2。FEAT-0307 で legacy から変えた: 設計判断 44) で読む。既定は `cirkalang_syntax::Syntax::DEFAULT` の 1 か所で切り替える
    (`cirka` のフラグとパッケージ、`cirkalang-resolve` の `Options` の既定、`cirka bindgen` の出力の既定 (`cirka::bindgen_syntax`。
    FEAT-0306、ADR-160) が使う)。ローダ (`Loader::load`) はモジュールの本文と
    構文を一緒に返す (読んだファイルと構文が食い違わない。プログラムのファイルが読めずにライブラリの同名のモジュールを読んだときも
    ライブラリの構文になる)。構文には、それを選ぶ者 (`cirkalang_syntax::Chooser`: プログラム・名前の付いた依存するパッケージ・
    コンパイラ) が付き、E1011 の案内はそれが変える所を示す (FEAT-0306、ADR-163)。
16. 構築子: フィールドの形の構築子 (`C a b;`) は、`->` の型のない `data` で全部がこの形なら legacy の短い形 (宇宙を推論する)。
    それ以外 (`->` の型がある、または型を持つ構築子と混ざる) では、legacy の GADT の形の型 `C : a -> b -> T p1 … pn` にする
    (`p1 … pn` は `data` の仮引数)。`->` の型が構文の上で関数型 (添字を持つ型。`-> (erased n : Nat) -> Type`) なら結果の型の
    添字が決まらないので、構築子ごとに E1002 とし、型の形を案内する (``an indexed data type needs constructor types: `VNil : Vect a …;` ``)。
    関数型の別名などを `->` の型に書いたときは、legacy の GADT の形と同じく推敲の診断になる (E1201 か E1200)。
17. ほかの言語や legacy の書き方への案内 (文法は変えず、診断だけ): `if (x === 1)` (`===` は型。値は `==` で比べる)、
    `a === b === c` (`===` は連ねない)、型の中の `=` (`-> n = n`・`(p : n = n)`。`===` を案内)、名前のない `fn (x : A) …`
    (「関数の名前」を求め、ラムダ `\(x : A) => e` を案内)、`let mut x` (束縛は変えられない。`mut` は読み飛ばす)、
    `private import M;` (E1005。`import` と `module` に修飾子はない)、`impl Show a => Show (List a)` (角括弧の制約を案内し、
    `=>` の後を頭として読み続ける)、トップレベルの `struct`・`enum`・`union` (extern のブロックだけ。`data` を案内)、仮引数の
    並びの最後の `,` (その `,` を示し、並びを読み続ける)。
18. 診断コード: v2 のパーサは legacy と同じコードを使う (E1001 字句、E1002 構文、E1003 位置、E1004 将来用の構文、E1005 修飾子と
    仮引数、E1006 `trait` / `impl` の中身、E1007 extern、E1008 契約、E1122 効果の操作)。新しいコードは E1010 (入れ子の上限) と
    E1011 (構文のモードの違うファイル。設計判断 29、ADR-163) と、`cirka fmt` の E1012 (`--to-v2` が v2 で書けない形。設計判断
    32) と E1013 (`--to-v2` なしの `cirka fmt` に渡した legacy のファイル。設計判断 30) だけ。
    v0.1.0 の仕様書 (`spec-v0.1.0.md`) の診断の表に載せる。
19. 変数の組への `match` (FEAT-0305、ADR-153): `match (x1, …, xk) { … }` (k ≥ 2) は、次のとき `x1 … xk` を引数とする関数の
    節と同じ多列の照合にする。推敲器の規則で、AST とパーサは変えない (legacy の `case (x, y) of` も同じ。ほとんどは緩和だが、
    型の推論が変わる場合がある: 下記)。
    - `xi` は相異なる変数で、仮引数・ラムダ・パターンが束縛するもの (`let` の変数や、外側の照合ですでに精密化した変数でない)。
    - 選択肢はどれも k 個の成分の組のパターンか `_`。

    このとき:
    - いずれかの選択肢が分解する (変数と `_` 以外のパターンを書く) `xi` を、選択肢ごとに照合して精密化する (依存型のパターン照合)。
      ほかの変数の型と結果の型も精密化され、ありえない組み合わせには選択肢が要らない (書くと W1231)。証明も `match (n, m)` で書ける。
      ほかの列の添字がすでに精密化した変数 (`match (xs, n)` で `xs : Vect n a` の `n`) は、その値を知って照合するので、列の順序に
      よらない (節も同じ。先頭の節が添字を変数で受ける `vlen n VNil = 0; vlen (S k) (VCons _ xt) = …` も通る)。
    - 変数と `_` だけで受ける `xi` は精密化しない。期待する型がまだ分からない `match` (注釈のない `let`、多相な関数や暗黙引数を
      取る関数の引数) の型は、そうした変数に依存できる (`vsum (match (b, n) { (True, _) => v; _ => v; })`)。分解する変数には、
      単一の変数への `match` と同じく依存できない (BUG-0022 と同じ制限。注釈で型を与える: `(match (n, m) { … } : Vect n Int)`)。
      組を作る従来の照合は変数を精密化しなかったので、それで通った legacy の `case (x, y) of` が、この場合に E1200 になりうる
      (v0.1.0 の CHANGELOG に載せる)。
    - 停止性の判定 (size-change 原理) はその変数自身の分解を見る (`vzip` が `total` を通る)。尺度と洗練型の証明義務の経路の条件も
      その変数についての条件になる (`(_, 0)` の後の選択肢では `b /= 0`)。
    - 組を作らない (どの最適化の段階でも MIR と LLVM IR が節と同じ)。所有権と消去は節と同じ規則になる (成分を組に移さない)。
    - 欠けた場合は組で示す (``missing case: `(Red, Green)` ``。成分は外側の括弧を省き、演算子の構築子は `_ :: _` と書く)。

    ほかの組への `match` (変数でない成分・同じ変数を 2 回・`let` の変数・組全体を名前で受ける選択肢・長さの違う組のパターン) は
    従来どおり組を作って照合する。-O1 以上では最適化 (既知の構築子への case) が組を消すが、変数は精密化されず、停止性の判定も
    組を通して見ない。仮引数を照合する先頭の `match` を節に戻す脱糖 (未決事項 3 の案) は採らない: 先頭以外・入れ子の `match` に
    効かない、パーサには選択肢の右辺が照合した仮引数を名前で使うか分からない (as パターンがない)、`decreasing` から見える仮引数が
    変わる、診断が節の言い方になる。
20. `partial` な関数では、節と同じく `match` (`case`) の欠けた場合も `panic` する (FEAT-0305。メッセージは
    ``関数名: missing case `例` ``)。v2 には節の並びがないので、`partial` で場合を省くには `match` を使う。型と消去される値
    (`let 0` など) の中の `match` は計算されないので、欠けた場合は従来どおり E1230 (そこに `panic` を置くと何でも証明できる。
    spec-v0.0.4.md §2.4)。legacy の `case` も同じ (緩和)。
21. 型変数の宣言 (FEAT-0305、ADR-154): v2 のモジュールでは、型の中の束縛されていない小文字の名前を暗黙引数にしない
    (legacy の spec-v0.0.1.md §4.5 の自動の束縛をしない)。型変数はすべて角括弧 (`fn f[implicit a : Type](x : a) -> a`・
    `impl[implicit a : Type] …`) か型の前 (`[implicit a : Type] -> …`) で宣言する。
    - 対象: `fn` (`trait` のメソッド・`tests` の中・extern の関数を含む) の型、構築子の型、`data` の `->` の後の型、`prim` の型、
      `impl` の角括弧と頭、およびその中の洗練型と契約 (`requires`・`ensures`) の述語。本体 (`let` の注釈・ラムダの束縛子の型・
      `match` など) は従来どおり (legacy でも束縛しない。定義されていない名前は使うごとに E1101)。
    - 診断: E1101 (`` `x` is not defined ``、主ラベル「not in scope」)。宣言 1 つにつき名前ごとに 1 回で、同じ宣言の後の使用は
      副ラベル「also used here」にする (直す箇所と診断の数をそろえる)。案内 (help) は 2 つ: 大文字と小文字だけが違う 2 文字以上の
      型 (`data`・`prim`・トレイト) が修飾なしでただ 1 つ見えていれば ``did you mean `Nat`?``、続いて宣言の仕方
      (``if `x` is a type variable, declare it: …``): 関数は角括弧を付けた頭 (`fn f[implicit x : Type]` に仮引数の並びが続く。
      演算子は `fn (+++)[…]`)、`impl` は `impl[implicit x : Type] …`、構築子・`data` の型・`prim` は型の前
      (``… declare it in front of the type: `[implicit x : Type] -> …` ``)。extern のブロックから展開した型 (定数・フィールドの関数) は型変数を持てないので宣言の案内を出さない。
      取り込んだモジュールの private な名前は従来どおり E1106。同じ位置の E1101 がすでにあれば報告しない (`effect` の操作の型は
      ハンドラのフィールドの型と同じ位置で、フィールドの E1101 だけが出る)。
    - 関数と構築子の `[implicit x : _]` は legacy の自動の束縛 (`{0 x : _}`: 種を推論し、多重度 0) をそのまま書いたもの。
      `impl` の角括弧では `[erased x : _]` がそれにあたる (FEAT-0307 で `implicit` が 0 に決まったので `implicit x : _` も同じ意味。
      `--to-v2` は書く形を `erased x : _` のままにする: 設計判断 5・41、BUG-0072、未決事項 20)。
    - `deriving` と `effect` が生成するコードは自分の変数を宣言する (両方の構文で同じ): 導出したインスタンスの変数は `data` の
      仮引数 (種は推論し、多重度 0)、`effect` の操作は仮引数ごとの `{0 p : _}` と行の `{0 es : _}`。legacy の自動の束縛と同じ
      順序・位置なので、legacy のプログラムの名前解決の結果と TT は変わらない。ただし、見えている大域の名前と同じ名前の仮引数
      (Prelude の `id` など) は、以前は (束縛しなかったので) その大域の名前になり、プログラムは型エラーになった。いまは両方の構文で
      仮引数になる (`effect` の束縛子は Π なので大域の名前を隠し、legacy の `impl` でも `deriving` が宣言する変数は大域の名前を
      隠す。`run/v010/generated_param_names.cirka`)。
    - 実装: 名前解決がモジュールの構文から受け取るのは 1 ビット (`Syntax::binds_free_names`) だけ。このビットは `impl` の変数の
      見える範囲も決める (設計判断 5)。AST に構文の印を持たないので、`same-ast-as` の比較と推敲以降の段は構文を知らないまま。
    - 互換性: v2 のプログラムで型変数を宣言せずに書いていたもの (Phase 1-1 の `fn first(p : Pair a b) -> a`、構築子の
      `VCons : a -> Vect n a -> …`、本体のない `fn map(a -> b, …)`) は E1101 になる (v0.1.0 の CHANGELOG に載せる)。
22. 借用は領域に名前を付けられる (FEAT-0305): `borrow x as a in r { e }` は `borrow x (\r, a => e)` で、`borrowIO` も同じ。
    - 領域は `borrow` の型 (`(0 r : Region) -> Ref a r -> Borrow a r b`) から多重度 0 になり、本体の注釈で使える
      (`(A.lengthB a : Borrow (Unique (A.Array Int)) r Int)`)。`in r` がなければ領域は名前を持たない (`\_`。legacy の糖衣と同じ)。
    - `in _` は E1002 (`in _` を省く案内。名前のない形の書き方を 1 つにする)。`in` の後に名前がなければ E1002 で、本体が続けば
      名前のない形として読み続ける。本体がブロックでなければ E1002 (legacy の `borrow x as a in e` は `e` の頭を領域の名前と読み、
      本体のブロックを案内する)。
    - `in` は両方の構文の予約語で、v2 ではほかに使わない。`borrow` と `borrowIO` は v2 の予約語なので、関数として書くには修飾名を
      使う (`B.borrow x (\r, a => e)`。修飾名は予約語にならない)。`as` の後を `(r, a)` にする形・`borrow[r] x`・`@ r` は、パターン
      や型の適用に見えるので採らない。
23. 事後条件は `ensures (r => p)` と書く (FEAT-0305): `r` は結果を名付け、`ensures (\r => p)` と同じ (結果の型 `R` を
    `{result$ : R | (\r => p) result$}` に洗練する。spec-v0.0.4.md §4)。
    - 結果の関数ならほかの書き方も受け付ける (`ensures (\r => p)`・`ensures (isSorted)`)。束縛子 `r` は仮引数を隠してよい
      (`\r` と同じ)。
    - `\` のない束縛子は `ensures ( … )` の中だけ: `(` の直後が名前か `_` で、その後が `=>` のとき。ほかの所の小文字の `x => e` は名前解決が
      `\` のないラムダとして案内し (制約の矢印は型の中の `C a => T` で、これは E1002 になる。設計判断 41)、ラムダは `\x, y => e`。型を書く束縛子は `ensures (\(r : R) => p)` と書く。決まった名前 (`result`) は使わない
      (本物の変数を隠す暗黙の束縛子になる)。
    - `requires (p)` と `invariant (p)` は `Bool` の述語で、束縛子を持たない (`requires` は関数全体の事前条件。設計判断 25)。
24. 導入しないもの (FEAT-0305 で確定)。FEAT-0305 では (b) と (c) の `(x, y : A)` だけを診断が案内した。ほか ((a)・(c) の
    `(x y : A)` とシグネチャ・(d)・(e)) の案内は Phase 1-3 (FEAT-0306) で加えた (設計判断 29、ADR-162):
    - (a) `f(x, y)` の多引数の呼び出し: 関数適用は並置 (`f x y`・`impl Convert Int String`・`[Convert a b]`) で、`f(x, y)` は
      `f` を組 `(x, y)` に適用する (設計判断 1)。並置と括弧の呼び出しを混ぜると組の型 `Show (a, b)` と区別できない。型の
      不一致 (E1200) で、組の成分をそれぞれの引数として検査し、`f x y` への書き換えを案内と提案に載せる (FEAT-0306)。
    - (b) 単一の式の関数 `fn f(x : A) -> B = e;`: 本体はブロックか `do { … }` (E1002。「the body of a function is a block」)。
    - (c) 複数の名前の束縛子と複数の名前のシグネチャ。`(x, y : A)` は E1005 (「the parameter `x` needs a type」。仮引数ごとに
      型を書く案内)、`(x y : A)` は E1005「a parameter names one variable」(`(x : A, y : A)` を案内)、`[implicit a b : Type]` は
      E1002 (`[implicit a : Type, implicit b : Type]` を案内)、関数の型の `(x y : A) -> B` は E1002「a binder names one variable
      in the v2 syntax」、`(x : A, y : B) -> C` は E1002 で、どちらも仮引数を 1 つずつ書く `(x : A) -> (y : B) -> C` を案内する。
      書き換えは名前ごとの多重度 (`erased`・`lin`) を保つ。legacy の `put, replace : s -> ()` にあたる v2 の `fn put, replace(…)`
      は E1002「a `fn` declares one function」で、`fn` を分けた書き換えを案内する (FEAT-0306)。1 つの束縛子は名前 1 つ
      (設計判断 6。編集で壊れにくい)。`data` の構築子の並び `C, D : T;` は残す。
    - (d) ブロックコメント: コメントは `--` から行末まで。`{- … -}` と `/* … */` は書けない。FEAT-0306 (ADR-164) で `/*` と
      `*/` を予約し (演算子の名前にならない。ブロックコメントの外でこれらを含む演算子は使うたびに E1001)、字句解析の後の段で
      ブロックコメントを見つけて、1 つにつき E1001 を 1 回 (`--` の行への書き換えの提案付き) にする。`{-` で始まる式
      (`{-1}`) は、閉じる `-}` がなければ今までどおり読む。
    - (e) ラムダの記法は `\x, y => e` のまま (`\` のない形は `ensures` の引数だけ。設計判断 23)。ほかの所の小文字の `x => e` は、
      `x` が定義されていなければ `\` を案内する E1101 1 つ (`\` を補う提案付き。FEAT-0306) になる。大文字の名前の適用が左にある
      `C a => T` は制約の矢印として E1002 になる (設計判断 41)。
25. `requires (p)` は関数全体の事前条件 (FEAT-0305、ADR-156)。legacy (spec-v0.0.4.md §4.1) のように最後の明示的な仮引数を
    洗練しない。それでは仮引数のない関数に書けず、後の仮引数を使う述語・最後の仮引数が消去されるか線形の関数では書けないか
    `--contracts=check` の検査が消え、部分適用 (`map (clamp lo hi) xs`) は義務を持たない。
    - 脱糖 (パーサ): `requires (p)` ごとに、消去される暗黙の仮引数 `{0 requires$ : {u$ : () | p}}` を関数の型に加える。置き場所は
      `p` が名を挙げる最後の仮引数 (角括弧のものを含む) の後で、角括弧より前には置かない。仮引数のない関数では唯一の仮引数。
      名の判定は `p` の修飾のない名前すべてで、束縛子が隠す名前も数える (過大な近似で、置き場所が後ろになるだけ)。結果の関数型の
      中には置かない。いくつもの `requires` はそれぞれ別の仮引数で、同じ場所ではソースの順。節のパターンは変わらない。
    - 推敲 (構文によらない規則): 型が `()` の洗練 (`{u : () | p}` = `subsetOf () p`) で多重度 0 の暗黙の引数は推論しない。そこに
      達する適用が `()` に洗練型の印 `primRefine` を付けて渡し、印の場所 (`RefineSite`) は事前条件であることと、適用の頭が
      宣言した型にその仮引数を持つ名前の関数ならその名を持つ (`id clamp 5 1 3` の `id` や局所の関数の名は持たない)。ほかの
      暗黙の引数は従来どおり推論する。この型の引数は以前は推論できず E1210 だったので、受け付けるプログラムが増えるだけ。
      legacy で同じ型を書いても、legacy のモジュールから v2 の関数を呼んでも同じ義務になる。
    - 意味: `p` は仮引数のすべてを順序によらず使える。名を挙げる仮引数を渡す適用は、経路の条件と仮定のもとで (評価または Z3 で)
      `p` を示し、本体は `p` を仮定する。完全な呼び出し・部分適用・仮引数のない関数の各使用 (CAF は CAF のまま。最初の使用が
      示されてから評価される) が義務を持つ。名を挙げる仮引数を渡さない関数の値 (`requires (d /= 0)` の `map (safeDiv n) ds`)
      は型エラー (E1200) で、ラムダ (`\d => safeDiv n d`) を案内する。型の表示は `(d : Int) -> {requires d /= 0} -> Int`。
    - 型: 事前条件の違う関数は別の型。`subsetOf () p` は `()` に簡約されるが、単一化は多重度 0 の暗黙の仮引数の事前条件をそれで
      比べず述語を単一化し、事前条件は事前条件か未知の型 (メタ変数) とだけ単一化する。そうしないと `if (c) { strong } else
      { weak }` や `[weak, strong]` が通り、値の適用は `weak` の事前条件だけを示して、`strong` の本体が仮定するものを示さない。
      不一致は E1200 で、注「functions with different preconditions have different types」とラムダの案内を付ける。述語の含意に
      よる部分型はない (未決事項 23)。ラムダの案内は、両方が関数型で最初に違う仮引数が事前条件のときだけ付ける (`putStrLn
      clamp` や仮引数の型の違いには付けない)。定義を展開して読み戻す型は事前条件を書いたまま保つ (不一致の注と、`with`・
      `rewrite` の目標。目標の事前条件が `()` になると、事前条件の関数と単一化しない)。
    - 費用: 証明の引数は消去される。`--contracts=off` と、すべて示せた `verify` では、`requires` のない同じプログラムと同じ
      MIR・LLVM IR (`-O0`・`-O2`) になる (`cirkalang_preconditions_cost_nothing`)。`check` は示せなかった事前条件を呼び出しの
      前に検査する: 証明の引数はその場では消えるので、適用を正格な `let pre$ = checkContract {()} p msg () in …` で包む (検査は
      引数の評価より前。引数の `panic` や停止しないことでだけ違いが見える)。違反すると「contract violated in `caller`:
      precondition of `f`: p」で止まる。
    - 診断: コードは変えず、事前条件を名で示す (E0501「the precondition of `Main.clamp` does not hold: `5 <= 1`」・「cannot
      prove the precondition of `Main.clamp`: `n <= 0`」、W0507・W0503 も同じ)。印の場所が関数の名を持たないとき (`id clamp 5
      1 3`・局所の関数) は述語で示す (「the precondition `5 <= 1` does not hold」、実行時「contract violated in `caller`:
      precondition: p」)。示せないときの案内は「check the arguments, add a condition (`if`), or require it of the caller
      (`requires`)」。
    - 実行時に検査できない義務: 呼び出し側の多重度 0 の変数を実行時に使う述語は検査のコードにできない (E0501「… cannot be
      checked at run time: it uses the erased `m`」。以前は lowering の内部エラー。洗練型の値の検査も同じ)。型・消去される
      引数・`let 0` の値の中で使うか、消去される値を枝 1 つの `match` で分解する (フィールドは消去される) だけなら検査できる。
      消去される値で枝を選ぶ (`if`、枝が 2 つ以上か既定の枝のある `match`) のは使うことで E0501 (lowering は消去される値の
      照合の最初の枝だけを残すので、以前はその枝だけを検査し、壊れた事前条件を通すか正しいプログラムを止めた)。消去される
      位置の値と適用は検査ごと落ちる (BUG-0075)。
    - 述語の中の印 (`requires (g m x > 0)` の `g` の事前条件、洗練の中の洗練): 印の場所は述語を書いた所で作られ、述語の使用で
      共有される。実行時に検査するかは場所ではなく印の置かれた位置 (外側の印の場所の並びと場所。`cirkalang-check` の `Place`)
      で決め、外側の述語が実行時に検査される所でだけ、それとともに検査する。そこで消去される変数を使えば E0501 で、外側の適用
      を副ラベル「it would be checked here」で示す。メッセージは外側の印の定義を名で示す (以前は述語の中の印を消去されるもの
      として E0501 を飛ばし、lowering の内部エラーになった。メッセージは署名の定義を示した)。
    - E1008: `trait` のメソッド (メソッドの部分集合型と `ensures` は、述語が関数やトレイトのメソッド (`>` など) を使うと E1121
      (設計判断 26)、`ensures` はほかに誤った E1200 になる: BUG-0073)・`effect` の操作 (操作の型は名前のない引数の並びで、
      仮引数を加えられない)・`main` (呼ぶ所がない) の `requires`。`impl` のメソッドは従来どおり型がないので契約を書けない
      (E1008)。
    - legacy の `requires` は変えない (spec-v0.0.4.md §4.1。未決事項 22)。
26. 関数の型の前方参照 (FEAT-0305、ADR-155): 関数の型 (シグネチャ・`refined(…)`・`requires`・`ensures`。legacy の
    `{x : A | p}`・`requires`・`ensures` も) は、プログラムのどこで宣言した関数も使える (spec-v0.0.6.md §5.3 では前で宣言した
    関数だけで、後の関数は E1121。BUG-0030)。規則は推敲器 (`cirkalang-elab` の `order.rs`) が決め、両方の構文で同じ。
    - 型の順: 関数の型は、その型が名を挙げる関数の型の後に推敲する。名を挙げる関係のグラフの強連結成分を、依存するものを先に、
      ほかはソースの順に並べる (明示のスタックの Tarjan。長い鎖でもスタックを使い切らない)。後ろの関数を使わないプログラムは
      ソースの順のまま推敲する。
    - 循環: 型が互いの関数を使う関数 (`lo` の `ensures` が `hi` を使い、`hi` の `ensures` が `lo` を使う) は、どちらの型も他方の
      型なしには検査できない: E1123「signature cycle: `lo` -> `hi` -> `lo`」を循環ごとに 1 度、最初の使用を主ラベル (「the type of
      `lo` uses `hi`」)、経路のほかの使用を副ラベルにして報告する。推敲は型の分からない使用のたびに E1123 を出し (推敲がその誤りを
      数える)、循環の型を推敲した後に最初の 1 つだけを残す: 推論する組 `(hi x, 0)` は、まず型の組として推敲して診断を捨てるので、
      最初の使用で 1 度だけ出すと捨てられ、誤りの項が残った (TT Lint の内部エラー。FEAT-0305 のレビュー)。型が関数自身を使う
      (`fact` の `ensures` が `fact`) のも E1123 (「the type of `fact` uses `fact` itself」)。性質を別の補題 (`ensures` を持つ
      `total` な関数) に書くよう案内する。本体どうしの相互再帰 (`isEven`・`isOdd`) は循環ではなく、型がそれらの関数を使うのもよい。
    - 本体の順: 本体も、名を挙げる大域 (型の中のものを含む) を定義する本体の後に推敲する。後ろの関数で型を計算する本体
      (`vappend` の結果の型 `Vect a (plus n m)`、本体の注釈 `let v : Vect Int (plus 1 1)`) は、その定義を展開できる。強連結成分の
      中は項目の順 (各モジュールで `data`・`trait`・`impl` をソースの順に、その後に関数をソースの順に) で、互いに使う関数は前の
      ものの定義だけを見る。インスタンスの探索は見つけた実装を名で挙げないので、関数・`trait`・`impl` の本体は、項目の順でその前の
      最後の `trait`・`impl` にも依存する (前に動いた本体も、項目の順で見えた実装の定義を見る)。関数は同じモジュールの `trait`・
      `impl` の後に来るので、`impl` (や `trait` の既定のメソッド) とそれが使う関数は 1 つの成分になる。その成分では `trait`・
      `impl` を先に項目の順に (以前と同じ)、その後に関数を互いの依存の順に推敲する: `impl` が使う関数も、後ろの関数の定義で計算
      できる (`impl_uses_later_functions`)。関数が成分の `impl` を通してだけ届く定義 (インスタンスの探索が見つけた実装のメソッドが
      成分の関数を呼ぶ) は関数の順を決めず、その関数が前に来たときだけ見える。`data` も節点 (何も推敲しない) で、構築子を使う本体は、
      その不変条件 (`invariant`) が使う関数の本体の後に推敲する。`data` は最後の `trait`・`impl` に依存しない。
    - 展開の順: 本体は項目の順のときより多くの定義を見るので、単一化は、合わない 2 つの定義のうち高さ (本体が名を挙げる定義の
      高さの最大に 1 を足したもの) の高い方だけを先に展開する (Lean・Coq の lazy delta reduction。高さが同じなら両方)。両方を
      一度に展開すると、`double n = twice n` のもとで `double ?n =? twice n` が、`?n` と `n` で止まった 2 つの `match` の比較になり、
      `twice` に定義があるとき E1200 になった (後ろの関数を本体で呼ぶだけの、以前に通ったプログラムが通らなくなった。項目の順でも
      `twice` を前に宣言すると同じ。FEAT-0305 のレビュー、`unfold_order`)。
    - 出力の順: 本体が加えるもの (TT の定義の順・診断・消去される位置の使用・インスタンスの探索が要求した extern の実装) と
      シグネチャの診断は、項目の順に戻す。後ろの関数を使わないプログラムは以前と同じ TT・Core・MIR・LLVM IR になり (洗練型の
      印の場所の番号だけが推敲の順で決まる。番号は印を引くためだけに使う)。診断の順は推敲の順によらず、段ごとに項目の順
      (シグネチャの診断が本体の診断より前。以前と同じ)。
    - 残る制限: 関数以外の宣言の型は関数の型より前に、データ型の型・primitive と extern の関数の型・構築子の型 (`trait` の
      メソッドと `effect` の操作を含む)・`impl` の頭の順に検査し、データ型と構築子はソースの順に検査する。そこで型の分からない
      名前は E1121 で、文を場合ごとに分けた: 前のデータ型の型で後のデータ型を使う (「`B` is used before its declaration」と
      宣言の移動の案内)、前の構築子の型で後のデータ型の構築子を使う (同じ)、データ型の型・型の別名で構築子や関数を使う
      (「cannot be used in the type of a data type or a type alias」)、構築子・`trait` のメソッド・`effect` の操作の型で関数や
      トレイトのメソッド (`>`・`==` など。メソッドの選択子の型は `trait` の段で決まる) を使う (「`f` cannot be used in this
      type」と、使えるのは関数の型と構築子の不変条件だけという案内。不変条件は関数の型の後にもう一度検査する)、`impl` の頭で関数を
      使う (同じ文と、`impl` の頭は関数の型より前に検査するという注)。`trait` のメソッドの洗練が関数やトレイトのメソッドを使うのも
      E1121 (以前は TT Lint の内部エラー。BUG-0073 の一部)。`impl` のメソッドと `trait` の既定のメソッドは、同じモジュールの
      関数の定義で計算しない (成分の中で関数より先に推敲する。以前と同じ): メソッドの `let v : Vect Int (plus 1 1)` で後ろの
      `plus` を計算すると E1200。また、関数の型は関数の定義を計算しない (型はすべての本体より前に推敲する。以前から):
      `Vect Int (plus (S Z) n)` を `S` の形と照合するシグネチャは `plus` の位置によらず E1200 で、注「the types of functions are
      checked before the definitions of functions, so `plus` is not computed here」を付ける。いずれも未決事項 26。
27. 関数の値の強制子 (FEAT-0306、ADR-157・158、BUG-0074): 洗練された仮引数・結果を持つ関数の値を、洗練の違う関数の型の所で
    使うと、その所で値を変換し、違いを義務にする。規則は推敲器 (`cirkalang-elab` の `coerce.rs`) が型で決め、両方の構文で同じ
    (legacy の `{x : A | p}`・`requires`、v2 の `refined(…)`)。
    - 置く所: 値を期待する型に照合する所 (関数の引数・定義の本体・注釈・`let` の型) と、束縛子に洗練を書いたラムダ
      (`\(d : {d : Int | d /= 0}) => …` を `Int -> Int` の所で使う)。値は強制子 `primCoerce {A} {B} w f` (Prelude の非公開の
      prim。実行時は `f`) になる。消去される `w` は `f` を η 展開したラッパー `\coerced$ => \x => coerced$ (primRefine p site x)`
      で、期待する型の仮引数に、値の型が求める洗練の印を付けて渡す。期待する型が求める結果の洗練は、値の結果をその結果の型で
      束縛して (`let r = coerced$ x in primRefine q site r`) 印付けする (値の型の結果の洗練は仮定される)。関数を取る仮引数の
      型の中も同じ。計画はラッパーの束縛子の順 (`coerced$`・仮引数・結果の `let r`) の深さで作るので、洗練が名を挙げる前の
      仮引数 (`Data.Array.index` の配列、legacy の `requires` が名を挙げる仮引数) はラッパーの束縛子を指す。ラッパーは仮の項の
      ある所で、その所の型から (同じ印の場所で) 作るので、評価が仮の項を浅い所や別のラムダの中に写しても、その文脈の束縛子を
      指す。束縛子の注釈が期待する型の洗練を忘れるだけのラムダ (`(Int -> Int) -> Int` の所の `\(g : {d : Int | d /= 0} -> Int)
      => g 5`、`Int -> {r : Int | r > 0}` の所の `\(g : Int -> Int) => …`) は、期待する型の値が注釈の型の値でもあるので、強制子
      なしに仮引数を期待する型にする (合わない注釈だけを比べて E1200 にする)。
    - 決める時: 洗練が一致するかは定義の終わり (メタ変数を解いた後) に決め、一致すれば何も置かない (`map (divNZ 10) ys` で
      `ys : List {d : Int | d /= 0}`、`Data.Array.generate n (f n)`)。関数の型の仮引数の位置で洗練だけが解くメタ変数
      (`map (divNZ 10) xs` の `map` の `a`) は、ほかの制約 (`xs` の型) を待ち、残れば洗練された型を既定にする:
      `map (divNZ 10) [1, 2]` のリテラルはその洗練に照合され、評価で示される。型が後で洗練型と分かるリテラル
      (`g (id [0])`・`flip map [0] (divNZ 10)`) も印を持つ (以前は印がなかった)。そのメタ変数に照合した値で型がまだ分からない
      もの (遅れた値: `5 - 5`・`zero`・`sum [1, -1]`・合成の中の `\x => x - 1` の本体) は、メタ変数が決まった後 (リテラルの
      既定の前) に型をメタ変数の基の型と単一化し、メタ変数の洗練を印にする (すぐに洗練型に照合したのと同じ)。値の型を
      メタ変数と単一化すると、`-`・`fromInt`・`sum` の型の変数が洗練型で具体化され、結果が洗練されたものとして信じられて
      義務が消える (BUG-0081 の仕組み。`map (divNZ 10) [5 - 5]` が通って 0 で割った。FEAT-0306 のレビュー)。同じ理由で、既定を
      与える時にトレイトの制約を持つメタ変数 (`flip map [1 - 1] (divNZ 10)`) には基の型を既定にし、関数の値の使用が強制子で
      洗練を示す (未決事項 30)。パターンの照合が型を要るメタ変数 (`divNZ 10` とともに渡す `\d => case d of { 1 => … }`) には、
      その所で洗練された既定を与える。
    - 義務: `cirkalang-check` はラッパーの印を、ラッパーの仮引数に値を束縛して義務にする。ラッパーの仮引数は期待する型を
      持ち、その洗練は仮定されるので、`{d : Int | d > 0} -> Int` の所の `divNZ 10` は含意 (Z3) で示せ、`Int -> Int` の所では
      示せない。診断はコードを変えず、関数と仮引数を名で示す (E0501「cannot prove the refinement of the parameter `d` of
      `Prelude.divNZ`: `d /= 0`」、結果は「… of the result of `Main.neg`: …」、ラムダは「… of this lambda: …」)。注は「it is
      used as a value of type `Int -> Int`, whose parameter does not have this refinement」(結果は「whose result must have this
      refinement」) で、案内は仮引数なら「pass a function that checks its argument and handles the values without this
      refinement, or give this refinement to the type of the values it is applied to」、結果なら「give the function a result
      type with this refinement, or pass a function that checks its result」。
    - 実行時の検査 (`--contracts=check`): 示せなかった強制子はラッパーを実体化して `let coerced$ = f in \x => coerced$
      (checkContract p msg x)` になり、違反すると「contract violated in `Main.divAll`: parameter `d` of `Prelude.divNZ`: d /= 0」
      で止まる。示せた強制子は `f` のまま。消去される位置の強制子は、印と同じく検査しない (BUG-0075)。
    - 費用: lowering は強制子と印 (`primRefine`) を呼び出しなしに値にする (-O0 でも。以前は -O0 で恒等関数を呼び、-O2 でも
      簡約器が呼び出しを展開するまで、洗練された定数のインライン展開などが妨げられることがあった)。一致する強制子・示せた
      強制子と `off` では、洗練のない同じプログラムと同じ MIR・LLVM IR になる (-O0・-O2。
      `cirkalang_refined_values_cost_nothing`)。
    - 厳密な比較 (ADR-158): 強制子を置けない所 (リストやデータの中の関数) では、関数の型の洗練が同じでなければ別の型で、
      E1200 に注「the types differ only in the refinements of a function type inside them, which must be the same there」と
      案内「write the same refinements in both types: a function value takes other refinements only where it is checked against
      a function type, not inside another type (a list, `IO`, a data type) nor where a type variable stands for its type」を
      付ける (構文を挙げない。`IO (Int -> Int)` の所の `pure (divNZ 10)` も型の変数の所なので E1200)。厳密なのは推敲器の
      単一化だけ。FEAT-0306 では型の別名を展開せず (別名で書いた洗練は値の照合でも仮定でも見えず、展開して等しいとすると
      `List (nz -> Int)` の所に `List ({d : Int | d /= 0} -> Int)` の値を渡せて、`check` でも検査なしに 0 で割ったため)、片側だけ
      別名で書いた洗練は E1200 にして注と案内を付けていた。FEAT-0307 (設計判断 35) は洗練を探す所をすべて別名を展開するように
      し、この E1200 と注を除いた。同じ洗練の別名は通り、違う洗練は普通の E1200 になる。データ型の引数の中の洗練
      (`List {d : Int | d /= 0}` と `List Int`) は FEAT-0306 では緩いままだったが、FEAT-0307 で変位で比べる (設計判断 34)。
    - 対象外: v2 の `requires` (設計判断 25) は消去される仮引数で、事前条件の違う関数は別の型のまま (含意による部分型はない。
      未決事項 23)。型の別名で書いた洗練は、強制子の計画でも値の照合でも見る (FEAT-0307、設計判断 35)。関数の型の仮引数の結果の洗練は、
      その仮引数の適用の結果について仮定する (FEAT-0307、設計判断 38。FEAT-0306 では仮定しなかった)。
    - 表示: 洗練型は診断と `--dump=tt` で `{x : A | p}` と表示する (以前は `subsetOf A (\x => p)`)。FEAT-0307 で、主ラベルの
      ファイルが v2 なら `refined(x : A | p)` など v2 の記法で表示することにした (設計判断 42)。legacy の表記は変わらない。
28. 型を実行時に渡す適用 (FEAT-0306、ADR-159、BUG-0076): 型は実行時に存在しないので、多重度 0 でない仮引数に型を渡す適用は、
    適用の所で E1240「a type is passed at runtime to `Main.h`」にする (以前は Core Lint の内部エラー)。宣言の所の E1240 (種が
    `Type` の ω の仮引数) は、仮引数の型が変数 (`(a : k)`) だと決められないので、`k` に `Type` を渡す `h Type Int` で検査する。
    仮引数の型を引数が解く `const 1 Int`、構築子のフィールド (`[Int] : List Type`)、多重度 ω と宣言した暗黙の仮引数 (v2 の
    `[many a : k]`) も同じ。仮引数の型がまだメタ変数なら定義の終わりに検査する。実行時の `let` に型や型を返す関数を束縛する
    所 (`let t = Int in 1`・`do` の `let`) と、`case` で型を照合する所 (`case Int of …`) も、書いた所で E1240 にする (以前は
    同じ内部エラー。「a type is bound at runtime to `t`」に注「in code that runs, `t` is bound to the type `Int`; types do not
    exist at runtime」と案内「make the binding of `t` erased (multiplicity 0), or use the type only in types」、「a type is
    matched at runtime」に案内「a type exists only at compile time: match on a value instead」)。型・消去される値・多重度 0 の
    `let` と、型を値に持つ定義 (`t : Type`。lowering が残さない) の本体は対象外。適用の注は「`Main.h` takes `a` at run time,
    and here `a` is the type `Int`; types do not exist at runtime」(名のない仮引数は「takes its 2nd argument」)、案内は「make
    the parameter `a` of `Main.h` erased (multiplicity 0), or do not pass a type here」(関数か仮引数の名が分からなければ「a
    type exists only at compile time: use it in a type, or pass it to a parameter of multiplicity 0」)。規則は `cirkalang-elab`
    の `runtime_types.rs`。FEAT-0306 の項目 2 からは、案内は変える所 (仮引数ならその関数の宣言、`let` ならその束縛) のファイルの
    構文で書く (`erased a : …` と `(0 a : …)`、`let erased t = …;` と `let 0 t = …`。設計判断 29)。名前のない仮引数の案内 (「use it in a
    type, or pass it to …」。呼ぶ所の誤り) は呼ぶ所のファイルの構文で書く (FEAT-0307。ライブラリが v2 になり、legacy のプログラムが
    `Prelude.const` や `::` に型を渡すと、v2 にしかない語を案内していた)。

29. 診断の案内 (FEAT-0306 の項目 2、ADR-162): よくある書き誤り (ほかの言語・legacy の書き方) には、エラーを 1 つだけ出し、
    書き換えた例を案内に載せる (1 行 60 文字以下のソースの引用か、`…` の雛形。機械で当てられる提案 `suggestions` も付ける)。
    文法も型付けも変えない: 推敲器と検査器が知るのはファイルごとの構文 (`rast::Module::syntax`・`tt::Program::v2_files`) だけで、
    それは案内の文言を選ぶのに使い、受け付けるプログラムは変えない (ADR-156 の「推敲は構文によらない」はそのまま)。文言は
    指すファイルの構文で書き、両方の構文を並べた文にはしない。同じコード・主な位置・文言の診断は 1 つにまとめる (BUG-0085)。
    - パーサ (v2): `::` と `:`、選択肢の `->`、`|x| e`、述語・型の中の `=`、`ω`、局所の `where`、ブロックコメント、`let mut`・
      `return`・`x: i32`・`&x`・`!x`・`Vec<T>`、`fn put, replace(…)` (名前ごとに同じ宣言として読み続ける)、`(x y : A)`
      (`(f a : T) -> B` という注釈も同じ形として拒むが、それは `f a -> B` と書く)、`trait`・`effect` の足りない `;`、閉じない
      `extern` (1 回)、予約語の名前 (`borrow`・`borrowIO` は除く)。
    - 名前解決 (両構文): ほかの言語の名前 (`i32`・`Vec`・`println`・`None`・`len`・`!=` など、表は `cirkalang-resolve` の
      `hints.rs`)、`ensures (result …)`・`ensures ((r : R) => p)`、`ensures` の外の `x => e` (`\` の付いたラムダ)、フィールドの
      形の構築子の型変数。
    - 推敲 (両構文): `f(x, y)` (仮引数が組になりえず、明示的な仮引数が成分の数以上残るとき。成分は続く引数として同じ道筋で
      検査する。種の仮引数は組の型を取りうるので対象外)、`zero()`、場合の欠けた照合 (照合の種類と構文ごとに足す選択肢を示し、
      `partial` は欠けた場合が `panic` になる所でだけ案内する)、事前条件のある関数の値 (関数・仮引数・ラムダを名で示す)、
      E1240 (`erased a : …` / `(0 a : …)`)。
    - 検査 (両構文): E0502 の尺度の書き方 (v2 は見出しの `decreasing (e)`)、関数の値の洗練の E0501 のラムダ
      (`\d => if (d /= 0) { … } else { … }` / `if d /= 0 then … else …`)。
    - E1011 (ADR-163): legacy のモードで読んだファイルが v2 として読めれば (逆も)、構文のモードの違いを 1 つのエラーにする。
      案内は構文を選ぶ所を示す (プログラムは `--syntax=` か `cirka.toml`、依存するパッケージはその `cirka.toml`)。v2 のモードで
      legacy のファイルを読んだときは、`cirka fmt --to-v2` での変換も案内する (FEAT-0306 の項目 3)。
30. 整形 (FEAT-0306 の項目 3、ADR-165): `cirka fmt` は v2 のモジュールを 1 つの正規の形に書く (`crates/cirkalang-fmt`。例は
    `tests/cirkalang/fmt/*.fmt`)。
    - 幅 100・字下げ 2。波括弧の並び (ブロック・`match`・`do`・宣言のブロック) は、ソースで 1 行なら幅に収まる限り 1 行、
      そうでなければ 1 項目 1 行。適用・演算子・関数の頭などは幅を超えたときに折り返す (後置の `,` は書かない)。
    - `if (…) { … } else if (…) { … } else { … }` の枝 (本体) は連なり全体で 1 つの並びとする: すべての枝がソースで 1 行で、
      連なり全体が幅に収まれば 1 行、そうでなければすべての枝を開く (`} else if (…) {`・`} else {` を行の頭にそろえる)。
      ソースで 1 行の枝も、ほかの枝が複数行なら開く (1 つの枝だけを 1 行に残さない)。
    - 適用の最後の引数 (閉じた形・本体が閉じた形のラムダ・空でない組とリスト) と演算子の列の最後の項 (閉じた形・本体が
      閉じた形のラムダ) は、ほかの項が最後の項の始まりとともに 1 行に収まれば、その行から続ける (`f a (\x => do {`・
      `m >>= \x => do {`)。収まらないとき、またはほかの項がコメントや複数行の並びを持つときは、最後の項も 1 行に 1 つ
      (`f` の次の行から `a`・`(\x => do {`)。この選択は幅とほかの項だけで決まり、ソースの改行 (前の整形が幅で折り返した
      行を含む) によらないので、整形は冪等。
    - 正規の形は Phase 1-2 で確定した形 (未決事項 21): 本体が 1 つの `do` の関数・テスト・借用・`if` の枝は外側のブロックを
      省いた `do { … }`、名前を持つ領域は `in r`、事後条件は `ensures (r => p)`、`else if`、宣言のブロックの項目の後の `;` は
      最後の項目にも書く。`do` の最後の文の後には `;` を書かない。空行は 1 行にまとめる。リテラルは書いたとおり (`0xFF`・`1_000`)。
    - コメントは位置の順にすべて残す。行だけのコメントはその行に、行末のコメントは行末に置く。1 行のコメントは 1 つまで:
      行をまとめたために 2 つのコメントが 1 行の末に来るとき (ブロックを 1 行にしたときなど) は、2 つ目を次の行に置く (1 つの
      コメントにしない)。並びの項目 (仮引数・import の名前・組とリストの要素・角括弧の項目) とブロックの最後の項目の行末の
      コメントは、その項目の後 (続く `,`・`)`・`]`・`}` の前) に置き、並びの最後の項目の後の行だけのコメントは並びの中に置く。
      `if` の枝の `}` と `else` の間のコメントは `else` の前に置き、`else` を次の行から書く (`} -- 理由` の次の行に `else {`)。
      legacy の行末のコメントは、その行の式の後に出る (`--to-v2` が加える `}` の前。未決事項 37)。
    - 毎回、出力を構文解析し直し、AST (位置を除く)・コメントの並び・ラベルが同じことを確かめる。違えばファイルを変えず、
      内部エラーとして報告する。
    - CLI: `cirka fmt [--check] [--stdout] [--to-v2] [--no-sorts] [--syntax=…] [--error-format=…] [FILES...]`。ファイルと
      ディレクトリ (の `*.cirka`) をその場で、変わったときだけ書き換える。`--check` は書き換えずに `would reformat: …` を示し
      1 で終わる。FILES がなければ標準入力から標準出力へ。ファイルの構文は `--syntax=` → 最も近い `cirka.toml` → 既定
      (legacy) で決め、ファイルの頭の印は読まない。legacy と決まったファイルは整形しない: v2 として読めれば E1011 (「format it
      with `cirka fmt --syntax=v2`」)、そうでなければ E1013 (「`cirka fmt` formats the v2 syntax, and `F` is read in the legacy
      syntax」。`--to-v2` での変換と構文の選び方を案内する)。
31. 表層の表 (FEAT-0306、ADR-166): コメント・関数の頭の仮引数の書き方 (`effect` の操作などのラベルと、本体のない関数の
    仮引数の数) は AST に入れず、`cirkalang_syntax::parse_with_surface` が返す `Surface` に持つ。AST の変更はフィールドの形の
    構築子の印 `ConDecl.from_fields` だけで、整形はこれで `C a b;` と `C : a -> b -> T;` を書き分ける。表を作らない構文解析
    (コンパイラ) の結果と速度は変わらない。
32. legacy から v2 への変換 (FEAT-0306、ADR-167): `cirka fmt --to-v2` は legacy のモジュールを名前解決し (テストも)、推敲して、
    AST を次の規則で v2 の AST にし、整形して書く (例は `tests/cirkalang/fmt-to-v2/*.v2`)。
    - 節: 1 つの `fn` にし、変数でない列・違う変数の列への `match` を本体にする (2 列以上は変数の組への `match`。ADR-153 で
      費用 0)。仮引数の名前は、シグネチャの名前、なければ全節で同じ変数、なければ最初の節の変数、なければ `x0`・`x1` …。
      予約語・本体の使う名前・ほかの仮引数の名前は避ける (シグネチャの名前が本体の大域の名前を捕まえるなら、変数の名前を
      使う)。仮引数と違う変数の節は、変数を仮引数の名前に付け替える (捕まえるなら列を `match` に残す)。使わない仮引数は `_`。
      尺度 (`decreasing`) は関数の頭に移す。legacy の尺度はその節の中で読むので、引数のパターンである変数は仮引数の名前に
      付け替える (一度に。`f k a` の節で `(a : Int) -> (k : Int)` の頭なら、尺度の `k` は `a`)。
    - 型変数: legacy が自動で束縛した変数 (名前解決が `record_auto_bound` で記録する) を、関数・構築子・`prim`・extern・トレイトの
      メソッドは角括弧の `implicit x : _`、`impl` は `erased x : _` として宣言する (どちらも legacy と同じ意味)。推敲で種が
      分かれば `Type`・`LType` と書く (`impl` の変数・推敲にエラーのあるモジュール・`--no-sorts` は `_`)。legacy の `impl` が
      種を書いて宣言した変数 (`impl {n : Int} ->`) は、推敲した辞書の型の多重度で書く: ω なら `many n : Int`、0 なら `implicit`
      (推敲しないとき (`--no-sorts`、推敲の誤り) は書いた種で決める: 型の種と `_` は `implicit`、ほかは `many`)。頭が束縛した変数は
      `erased x : _` のまま (FEAT-0307、設計判断 41。`Foreign` の `Eq (CArray n a)` は `many n : Int` になる)。
    - 契約: legacy の `requires` は最後の明示的な仮引数の洗練 `refined(x : A | p)` にする (名前のない仮引数には名前を付ける。
      v2 の `requires` には持ち上げない: 未決事項 35)。`ensures`・構築子の `invariant` はそのまま。
    - 糖衣: `let f x = e` は `let f = \x => e`、入れ子の `let` は 1 つのブロック、`do` の続く `let` は 1 つ、`(x, y : A)` と
      `f, g : T` は 1 つずつ (legacy は `A` を組の外で読むので、`A` の使う組の名前 (最後を除く) は付け替える: 大域の型 `k` なら
      `(k, j : k)` は `(k1 : k) -> (j : k)`)、`case` は `match`、定数 `n : Int` は `fn n() -> Int`。`borrow x (\r, a => e)` は糖衣のまま。
    - E1012 (ファイルを変えず、すべてまとめて報告する): v2 の予約語の名前と、演算子 `===` (v2 の命題の等しさ) と `/*`・`*/` を
      含む演算子 (ADR-164。構築子の演算子も) (定義と使用。legacy で名前を変える)・明示的な仮引数の後の暗黙の仮引数・
      2 つ目からの節が使われない・節の引数の数の違いと型より多い引数・構築子のパターンが束縛する変数を使う尺度と、付け替える
      仮引数の名前を自分で束縛する尺度・`borrow`/`borrowIO` の関数としての使用・大域の名前と同じ `impl` の変数 (legacy は頭で
      その名前を大域として読む)・入れ子が v2 の上限を超える宣言。
    - 結果は v2 で構文解析し直して変換した AST と同じことと、v2 のモジュールとして名前解決できることを確かめる (できなければ
      内部エラー)。import するモジュールはコンパイラと同じく読む (パッケージはその依存、ほかはモジュールのディレクトリと
      ライブラリ)。ライブラリと依存するパッケージはそれぞれの構文で、ほかは legacy で読むが、legacy で読むもののうち v2 として
      だけ読めるもの (前の `--to-v2` で変換したもの) は v2 で読む (パッケージを 1 ファイルずつ変換できる)。
    - CLI は 2 段: すべてのファイルを変換してから、すべて変換できたときだけ書く (`--check` は書かない、`--stdout` は出力する)。
      1 つでも変換できなければ何も書かず、注 (「no file was written: N of M files cannot be converted」) で知らせる: 直して
      同じコマンドをもう一度実行すれば、すべて変換する (変換の途中のパッケージを残さない)。書いたら
      `cirka.toml` の `syntax = "v2"` (か `--syntax=v2`) を案内する。v2 として読めるファイルは E1011 (「format it with
      `cirka fmt --syntax=v2`」)。
    - 試験 (`tests/cirkalang.rs` の `cirkalang_fmt_to_v2_*`): 変換した legacy のライブラリの写し (`tests/cirkalang/fmt-to-v2/lib/`。
      移す前の 27 モジュールを凍結したもの。`Data/{Nat,Fin,Vect,Borrow}`・`Foreign` の 5 つは変換した `.v2` の写しも持ち、ライブラリの
      モジュールと同じ) と実行テストを、コマンド (`cirka check/run --syntax=v2`) と、変換したモジュールを読むプロセス内のビルドで
      検査・実行する。BUG-0074 のプログラムは `--contracts=check` で同じ違反を報告する。凍結した legacy のライブラリと tests/ の
      legacy のソース (失敗の試験を含む) はすべて変換でき、結果は整形済み。例外は試験の表の 5 つ: Prelude なしでだけ正しい 2 つ
      (未決事項 39)、テストが名前解決できない 1 つ (未決事項 38)、v2 の予約語を変数の名前にした 2 つ (`erased`・`effect`。E1012)。
      失敗の試験のソースで変換できないものは、それぞれのエラー (E1012 でも内部エラーでもない) になる。`lib/cirkalang/vulkan/Vulkan/
      Sys.cirka` は bindgen の出力なので変換の対象にしない (`cirka bindgen --syntax=v2` で作り直した: 設計判断 43)。
      `cirkalang_library_is_formatted` は、ライブラリ (28 ファイル) が `cirka fmt --check --syntax=v2` を通ることを確かめる。
33. v2 の `fn borrow` (FEAT-0306、ADR-168): v2 の構文は `borrow`・`borrowIO` を `fn` の宣言の名前と import の並びで受け付ける
    (ほかの所では予約語)。v2 のモジュールが `borrow` を定義すると、legacy と同じく、そのモジュールの `borrow x as a { … }` は
    その定義を指す。
34. データ型と `IO` の引数の中の洗練の比較 (FEAT-0307、ADR-170、BUG-0080、未決事項 27): 推敲器の厳密な比較 (`Ev::strict_refinements`。
    `primCoerce` のある Prelude で推敲するときだけ) は、データ型とプリミティブの型の構成子の引数の中の洗練を、その引数の
    変位で比べる。検査器・Core Lint・lowering の評価器は洗練を無視して比べたままにする (洗練の義務は推敲器が置く印と強制子だけから
    生まれ、洗練が加わる所を推敲器が E1200 にするか印にするので、検査器が仮定する洗練はどこかで示されたか実行時に検査されたものだけ)。
    - 規則: 共変の引数は洗練を忘れてよい (`List {d : Int | d /= 0}` を `List Int` として使う)。加えるのは E1200 (`List Int` を
      `List {d : Int | d /= 0}` として使う。要素ごとの義務は作らない)。ただし相手がメタ変数なら、メタ変数が洗練型をそのまま取る
      (`choose pos ys` の `a`)。反変の引数 (関数の型の仮引数) は逆向き。不変の引数は洗練が同じでなければならない。両側に洗練が
      あるときは基の型を同じ向きで比べ、述語は同じでなければならない (含意は示さない。含意による部分型付けは設計判断 45)。
      型の別名は、展開すると型の構成子・関数の型になるときに展開して比べる。
    - 変位: データ型の仮引数は、構築子の型から全データ型の最小不動点で求める (`elab/variance.rs`。結果は `Program::variances`)。
      フィールドは共変、関数の型の仮引数は反転、結果はそのまま、型の構成子の引数はその変位と合成する。添字 (`nparams` より後の位置)・
      型の変数の適用の下・洗練の述語の中・メタ変数・分からないもの・データ型自身の型に出る仮引数・使われない仮引数は不変
      (分からないものは不変にするので、判断を誤っても健全な側に倒れる)。
    - プリミティブの型 (`Prim::variance`): 共変は `IO`・`IO1` (動作の結果を取り出すだけ。`primPure`・`primBind`)、`RIO r a`・
      `Eff es a` の `a` (結果を取り出すだけ。領域 `r` と効果の行 `es` は型の添字で不変)、`Lazy` (`primDelay` が作り `primForce` が
      取り出すだけ)、`Thread` (`primJoin`)、`Array` (共有された配列は読むだけ。書き込みの `primArrayWrite` は `Unique (Array a)` が要り、
      `primArrayThaw` は共有された配列を複製する)、`Unique` (ほかに参照がない)。`MVar`・`Chan`・`Cell`・`Ref`・`In`・`RefIn`・`Borrow`・
      `BorrowIO`・`UArray`・`Handle`・`Arena`・リージョンと能力の引数は書き込める、または添字なので不変で、表にないプリミティブも不変。
      例: `List`・`Maybe`・`Pair` は共変、`data Pred a = MkPred (a -> Bool)` は反変、`data Endo a = MkEndo (a -> a)` は不変。
    - 頭がメタ変数の適用 (`?m ?a` と `IO {r : Int | r > 0}`): パターン単一化で解けなければ一階の近似で頭を解き (`?m := IO`)、最後の
      引数を変位で比べる (`Ev::sub_flex`)。`pure (pos 3)` は `IO Int` として使える。型の別名で展開すると型の構成子の適用になるもの
      (`myIO a = IO a`) も同じ。対称な単一化 (`Ev::unify`) も、データ型・中立項・構築子の引数の洗練を厳密に比べる (`unify_part`。
      以前は `subsetOf` を whnf で展開して同じとしていた)。
    - F2 (結果の型を先に単一化する): 結果の型が明示的な引数に依らず、期待する型のデータ型・プリミティブの型の引数の共変・不変の
      位置に洗練があるとき、引数を照合する前に結果を期待する型と単一化する (失敗は無視する)。`readPos x = pure x` (`IO {r : Int | r > 0}`)
      は `x` に印が付き (`verify` では示せないので E0501、`check` では実行時の検査)、`pure (n + 1)` は経路の条件のもとで示せる。反変の位置の
      洗練は、洗練のない結果をそのまま使えるので先に単一化しない。
    - ラムダの注釈 (`check_lam`): 注釈を期待する型、期待する仮引数の型を実際の型として比べる (呼ぶ側が期待する型の値を渡すので。
      以前は逆向きで、緩く比べていた間は違いが出なかった)。`\(xs : List {d : Int | d /= 0}) => …` を `List Int -> …` の所で使うと E1200。
      不一致を示す向きは変えない (expected はラムダを使う所の仮引数の型、found は注釈)。
    - 診断: E1200 に、洗練の違う所の型の構成子についての注と案内を付ける: 「a refinement inside the argument of `List` cannot be added
      without checking the elements」と、`map`・`match` などで要素ごとに検査する案内 (`IO` は結果を束縛して `pure x` で返す案内、ほかの
      プリミティブは作る所で検査する案内)。反変・不変・述語の違い・型の変数が先に洗練型に解かれていた場合・ラムダの注釈には、それぞれ
      別の注を付ける。案内は書く人の構文で書く (ADR-162)。
    - 限界: 洗練を加えられるのは値を 1 つずつ照合する所 (リテラルの要素・`pure` に渡す値・`map` の関数の結果・構築子のフィールド) だけ。
      述語の含意は示さない。型の変数は最初に照合した値の型 (洗練型ならそのまま) に解かれるので、結果が引数の順に依る
      (`append nzs ints` は E1200、`append ints nzs` は `List Int` として通る。洗練のない値を先に渡すか、`(nzs : List Int)` と書く。
      直すには型の変数の下限を集めて後で解く仕組みが要る)。型の別名を通して使うデータ型の仮引数 (別名の本体は変位の計算の後に
      推敲される) は不変になる。構築子の値の引数は型の仮引数も含めて厳密に比べる (`Refl : forget [1] = [1]` は E1200)。
    - 既存のプログラム (`lib/`・`tests/`・`bench/`) にデータ型の引数に洗練を加える使い方はなく、期待出力は変わらない。
      テストは `fail/refine/data_argument_refinements{,_v2}` など (規則別の一覧は BUG-0080)、費用ゼロは
      `cirkalang_refined_values_cost_nothing`・`cirkalang_preconditions_cost_nothing`・`cirkalang_proofs_remove_checks`。
35. 型の別名で書いた洗練 (FEAT-0307、ADR-171、BUG-0082、未決事項 31): 洗練を探す所は、メタ変数を解いたうえで型の別名を展開してから
    探す (`Ev::refinement`・`refinements`・`unalias`・`is_alias`)。別名は、本体を持つ定義で、その型を引数に適用した結果が `Type`・`LType`
    になるもの (`above n = {x : Int | x > n}` のような引数を取る別名を含む。`prim` とデータ型は展開しない)。
    - 使う所: 推敲器の値の照合 (`check_refined`)・定義の型からの洗練の除去 (`unrefine`・`unrefined_result`)・強制子の計画・整数リテラルの
      既定・厳密な単一化 (`unify_part`・`sub_part`)、検査器の仮定 (`walk::subset_layers`。束縛・`let`・フィールド・呼び出しの結果)。
      `x : nz; x = 0` は直接書いた洗練型と同じ E0501、`d : nz` の `divNZ 10 d` は示せ、`xs : List nz` は `List {d : Int | d /= 0}` の
      仮引数に渡せる。`hs = gs` (同じ洗練の別名) は通り、違う洗練の別名だけが E1200 (設計判断 27 の別名の注は除いた)。
    - 打ち切り: 展開は型検査の燃料の内で行い、固定の段数では切らない (切ると洗練を見落とし、健全でない)。入れ子の洗練は 64 層まで
      探す (`REFINEMENT_DEPTH`)。自身の洗練に展開されつづける別名 (`t = {x : t | True}`、`u n = {x : u (n + 1) | True}`) と、64 層より
      深い別名の鎖は、定義の所で E1220「the refinements of `t` do not end within 64 layers」にして本体を誤りの項にする
      (`Elab::endless_refinements`)。洗練を探す途中でスタックの予算が尽きた型も燃料切れとして報告し、印のないまま通さない。
      使う所で 64 層を超えた型は一般の燃料切れの E1220 になる (注は正確でない)。
    - 検査器の診断は、示す述語の中の他の洗練の印を省く (`small = {x : nz | x < 10}` に `10` を照合すると `10 < 10`)。E1200 の注のための
      型の表示は、引数のない別名だけを展開する (比較そのものは引数付きの別名も展開する)。
    - 費用ゼロ: 別名の洗練は直接書いた洗練と同じく、`contracts/` の費用ゼロの試験 (洗練のない版と MIR・LLVM IR が同じ) に加えた。
36. トレイトの制約と洗練 (FEAT-0307、ADR-172、BUG-0081、未決事項 28・30): トレイトの制約を持つ関数の暗黙の引数を入れる所
    (`insert_implicits`) で、制約の型の中の未解決のメタ変数をすべて「基の型だけを取るメタ変数」(`Metas::base_only`) にする。
    - 印を付ける所: すべてのトレイトの制約 (`Eq`・`Ord`・`Show`・`Num`・`Has`・`Unbox` も)。型の分からない整数リテラルの目標 (`Goal::Int`)
      には付けず、保留になる整数リテラルの `Num` の目標 (`check_int`) には付ける。`Send` には付けない (インスタンスで選ばず型の構造から
      決まり、メソッドも持たず、洗練を検査しない値を作らない。付けると `newMVar`・`newChan`・`newMutex`・`spawn` を洗練型で使えず、`MVar`
      が不変なので E1200 になった。決定からの逸脱)。印を付ける途中でスタックの予算が尽きれば E1220。
    - 解く所: 印のあるメタ変数は、どこかに洗練を持つ型 (別名は展開して探す。型の構成子・構築子・中立項の引数、関数の型、ラムダの本体、
      止まった照合の中を含む。`Ev::refined_anywhere`) では解かない。引数として渡した型の関数 (`Wrap nzOf`) は、本体が洗練を与えれば
      洗練を持つ (自分と洗練のない型だけを使う再帰する型の関数は持たない)。期待する側では、共変に忘れてよい洗練を落とした型で解く
      (`Ev::strip_refinements`)。不変・反変の位置で洗練型と比べると不一致。解に現れるメタ変数にも印を伝える。
    - 既定: 関数の値の洗練だけが解く型の変数 (設計判断 27) が印のあるメタ変数なら、洗練をすべて落とした型を既定にする
      (`trait_goal_on` の特別扱いを置き換えた)。未決事項 30 は基の型のまま: `both (divNZ 10) (\d => d * 2) 5` の `a` は `Int` になり
      `verify` で E0501、`check` で実行時の検査、束縛子に洗練を書けば通る。
    - 結果: 洗練型で具体化した制約のある関数 (`maximum`・`sort`・`sum`) の結果は洗練を持たず、洗練が要る所で義務になる (`sum ys` の結果を
      `divNZ` に渡すと E0501)。洗練を落とせない所 (不変な型の引数) では E1200: 制約のある関数が作る `Cell nz`・`UArray nz`・
      `Either nz Int` の `do`・`Eff (State nz :: es)`。v0.1.0 の既知の制限 (spec-v0.1.0.md §12。`fail/refine/base_only_invariant{,_v2}`)。
      E1200 の注は制約のトレイトと適用した大域の名前を言う。
37. 洗練はインスタンスの解決に関わらない (FEAT-0307、ADR-173、BUG-0114・BUG-0121、未決事項 28): インスタンス (効果のハンドラを含む) を
    選ぶ型の洗練は、位置付きの E1263「a refined type cannot choose an instance」にする (`elab/refined_instances.rs`)。表示と案内は、報告するファイルの構文の記法 (v2 は `refined(d : Int | p)`、legacy は `{d : Int | p}`) で書く。
    - 洗練: 直接書いたもの・型の別名 (別名の別名も)・引数の中 (`List {d : Int | d /= 0}`)・引数として渡した型の関数の本体の中
      (`Dflt (Wrap nzOf)`)。
    - 位置 (ラベルで区別する): `impl` の頭・`impl` の制約・型に書いた制約 (`[C t]`・`C t =>`)・`Has` の効果の引数・スーパートレイト・
      `impl` の変数の種 (`impl {n : {x : Int | x > 0}} ->`。実行時に渡す `many` も消去される `erased` も。BUG-0121。種に書いた型の別名は、ほかのモジュールから取り込んだものも E1121)・使う所。使う所は、
      探索が基の型の実装を見つけた目標の引数に洗練が残るときで (実装のない目標は今までどおり E1253 や型の不一致)、明示の引数で渡した型・
      制約より前の引数で解けたメタ変数・整数リテラルの型だけが該当する (ほかは設計判断 36 で基の型になる)。適用した大域の型に書いた制約の
      洗練は宣言の所で報告済みなので繰り返さない。
    - 宣言の所の検査は推敲の最後に行う (小文字の型の別名は関数の本体と一緒に推敲されるので、それより前には中身が分からない)。各型は
      項目 1 つ分の燃料で調べ、尽きれば E1220。同じ位置の同じ種類は 1 回。述語が推敲できなかった型には重ねない。`Send` の制約と `Drop`・
      `Release` の探索 (値を受け取るだけ) は拒まない。型の別名は `impl` の頭・スーパートレイト・変数の種にはもともと書けない (E1121)。
    - 案内: 基の型を書き、メソッドの中 (`if`、v2 では `requires` を持つ関数の呼び出し) か値を作る所で検査することを示す。`impl` の変数の
      種は値を作るのではなく型から照合されるので「or where the values are made」は付けない。`Has` は「the handler of an effect is found by
      its base type」。洗練が関数型・ラムダ・止まった `match` の中にあるときは型全体を示す。
    - 探索 (`search`・`head_key`・`impl_key`・`match_val`・`effect_rel`・`overlaps`) は変えない (どこにも洗練が残らない)。洗練の層で
      照合すること (受け取るだけのトレイトでは洗練を保つ) と、`impl` の変数の種の洗練を使う所で前提条件と同じに証明することは
      v0.1.X (spec-v0.1.0.md §11)。それまでは洗練された値のインスタンスは基の型のものが選ばれ、メソッドの結果は基の型の値。
38. 関数の変数の結果の仮定と、尺度の仮引数の洗練 (FEAT-0307、ADR-174・175、未決事項 25・29):
    - 未決事項 29 (採用): 局所の関数の変数 (引数で受けた関数) を頭とする適用の結果は、大域の関数と同じく、具体化した結果の型の洗練を
      持つと仮定する (`Tr::stand_in` が変数の型 `Facts::var_types` から作る。`g : Int -> {r : Int | r > 0}` の `divNZ 100 (g x)`・`let y = g x`・
      `g x + 1` が通る)。仮定するのは値が実行時に計算される所の呼び出しだけ (`Tr::run_time_calls`): 計算されない呼び出し (消去される
      引数・型・述語・測度の中) は、関数が止まらないかもしれないので仮定しない (決定からの逸脱。大域の関数は消去される値の中では
      全域でなければならないが、変数はそう分からない)。関数を渡す所では強制子 (設計判断 27) の義務が結果の洗練を課す。
      `apply neg 5` (`neg : Int -> {r : Int | r < 0}` を `Int -> {r : Int | r > 0}` の所で使う) は E0501。
    - 未決事項 25 (採用、Unit S3 のレビューで狭めた): `decreasing` と、測度を探す `Int`・`Nat` の仮引数の検査は、まず今までどおり (経路の条件と
      `Nat` が負でないことだけで) 調べる。示せなければ、関数の仮引数の洗練 (事前条件を含む。`Facts::param_types` の部分集合型の層) を仮定して
      もう一度調べる。仮定するのは、すべての再帰呼び出しの引数が、同じ仮定と経路の条件の下でその洗練を持つことも示せたときだけ
      (`measure::meets`)。そうすれば、最初の呼び出し (示すか、関数が走る前に実行時に検査する。検査が走らない所は設計判断 39 で E0501) から
      帰納的に、どの呼び出しの仮引数も洗練を持つ。仮定したときの呼び出しの検査が失敗すれば、その失敗 (その反例) を報告する。`meets` が示せないときと、仮定する洗練がないときは、仮定しないときの失敗を報告する
      (`measure::check`)。局所の束縛子 (`let`・パターンの変数)
      の洗練は仮定しない。実行時の検査は全域性の根拠にしない。両方の構文で同じ (legacy の `requires` も仮引数の洗練として仮定される)。
      `requires (n >= 0)` と `if (n == 0)` の再帰が通り、洗練を保たない呼び出し (`n - 2`) や減らない尺度は E0502 (証明として使う関数は E0506)。
      以前に通ったプログラムの意味は変わらず、受け付けるプログラムが増える (CHANGELOG に書く)。
      - 理由 (Unit S3 のレビューの指摘 A2): 最初の実装は自己呼び出しの所で束縛子が教えること (`Walker::assumed`) をすべて仮定したが、洗練を
        満たすとは限らない再帰呼び出しが二つあった。単一化で解いた暗黙の引数 (BUG-0117) と、`--contracts=check` (と W0503) で実行時にだけ
        検査される引数 (証明として使う関数や消去される所で使う関数は実行されないので、その検査は走らない)。`boom n = boom (n - 1)` と
        `spin` が `Void` の全域な証明になった。
      - `off` は利用者が契約を免除する選択なので、前提条件の下でだけ減る `total` な関数は、破る入力で止まらないことがある (`total` は「前提条件を
        満たす入力で停止する」)。型の中や消去される所で呼び出しをコンパイル時に正規化するとき、止まるのは燃料だけ (E1220。BUG-0116)。
      - v2 の `requires` がこの検査に届く道 (Unit S3 のレビュー): `parser_v2.rs` の `requires_at` が `requires (p)` を、`p` が使う最後の仮引数の
        直後の消去される先頭の仮引数 (型 `subsetOf () p`) にする。だから `Facts::param_types` の中にある。仮定するのは、すべての再帰呼び出しが適用する
        仮引数だけ (`measure.rs` の `k`) なので、`requires` の仮引数まで適用しない部分適用の自己呼び出しは何も仮定しない。
    - 反例の SMT の変数名は、同じ名前の変数がいくつかあるとき最初の (いちばん低いレベルの、仮引数の) 変数を名前のままにする
      (以前はすべてに `$レベル` を付けた)。不透明な値と関数の変数の代わりの変数は `~` で始まる名前にし (`~t3`・`~v90000`)、変数の名前と
      重ならない (以前の `t$3` はレベル 3 で束縛し直した `t` と同じ定数で、`t /= 0` から `g 3 /= 0` が示せた。`verify/fail/shadowed_opaques`)。
39. 消去される引数の洗練の検査 (FEAT-0307、ADR-176、BUG-0075): 洗練の印 (`RefineSite`) の「検査が決して走らない」(`erased`) と、新しい
    「実行される適用の消去される引数そのもの」(`hoist`) を分ける。
    - `hoist`: `infer_app` が消去される引数を検査するとき、直接の引数であることと適用が走るかを渡し (`Elab::direct_arg`・`direct_now`)、その
      引数の部分集合型のすべての層の印 (型の別名の層・後で決まる整数リテラルの洗練・遅れた値の印) が受け取る。引数の中の値
      (`half (if c then a else 1) 3` の `a`) は受け取らない。`--contracts=check` と決められない義務 (W0503) では、示せない `hoist` の印を
      v2 の事前条件と同じく適用の前の正格な `let pre$ = checkContract {a} p msg v in …` で検査する (`refine::insert`。引数には印を外した値を残す)。
      この検査は実行時のコードなので、述語か値が消去される変数を使えば E0501「cannot be checked at run time: it uses the erased `m`」。
      頭が強制子を付けた関数の値 (`primCoerce {a} {b} w f …`。注釈を付けた頭) の適用でも、強制子を普通の適用の頭として扱い、消去される引数の検査は
      その前の `let pre$` で走る (以前は引数の中に残り、lowering で消えて走らなかった)。
    - 暗黙の引数 (BUG-0117): 単一化で解いた暗黙の引数は、仮引数の種の外側の洗練の層 (型の別名を展開して探す。`Elab::implicit_marks`) ごとに、明示の
      引数と同じ印を付けて検査する。消去される仮引数は `hoist` (適用が走らなければ `erased`)、消去されない (`many`) 仮引数は値と一緒にその場で検査する。
      種の内側の洗練 (層を外した基の型にある洗練。`[implicit g : Int -> {r : Int | r > 0}]`・`[implicit xs : List {d : Int | d /= 0}]`) は
      印では検査できないので、メタ変数が解けた後に宣言の所で E1264「a refinement inside the type of an implicit parameter is not checked」
      (注は「an implicit argument is found by unification, where only the refinements of its whole type are checked: the refinement `…` would not be」、
      案内は legacy が「make the parameter explicit (`(x : …) ->`): an explicit argument is checked against its type where it is given」、v2 が
      「make the parameter explicit (in the parentheses of `fn`): …」)。暗黙に束縛される変数 (legacy の自由変数) の種も同じ (resolver が自由変数を署名の暗黙の Pi の束縛子にする (`rast::Def::sig`) ので、推敲器には明示した暗黙の仮引数と同じ形で届く)。制約 (トレイト) の仮引数は
      E1263 の側。見つかった引数の型と比べて検査すること (強制子や要素の印) は v0.1.X。
    - `erased` (型の中・`let 0` の値・型である定義・消去される引数の中の分岐・走らない適用の消去される引数・検査されない述語の中) の
      示せない印は、W0507 ではなく E0501「cannot be checked at run time: the value is erased」(注は適用なら「the application is erased」、
      述語の中なら「it is in a predicate that is not checked at run time」。案内は、証明するか事前条件にすること)。`verify` は今までどおり。
    - 示せた印と `--contracts=off` には何も足さない (MIR・LLVM IR は洗練のない版と同じ。`cirkalang_refined_values_cost_nothing` に
      `erased_args` を加えた)。既知の制限: 適用の前で検査する引数の値の中の印 (`total` な `idPos` を使う `half (idPos a) 3` の `idPos` の仮引数)
      は、前の検査が値を計算するときにも走らない印として扱うので、示せなければ `check` でも E0501 (健全な側)。
40. トレイトのメソッドと `effect` の操作の契約 (FEAT-0307、BUG-0073): 局所の部分だけを直した。
    - 関数もトレイトのメソッドも使わない (`primLeInt` のような primitive だけの) メソッドの洗練 (部分集合型の仮引数・結果・`ensures`・
      legacy の `requires`) は、関数の契約と同じく働く: 呼び出し側の義務 (`sz 3 0` は「the refinement `1 <= 0` does not hold」)、
      `impl` のメソッドの仮引数の仮定、実装の結果の義務、呼び出し側の結果の仮定 (`divNZ 100 (sz 3 n)` が通る)。`--contracts=check` では
      示せない義務が実行時の検査になる。v2 のメソッドは `requires` を持たない (E1008) ので、部分集合型の仮引数で書く。
      テスト: `run/v010/trait_method_contracts{,_v2}`・`verify/fail/trait_method_contracts{,_v2}`。
    - `ensures` の E1121 の後に E1200 を重ねない (推敲器の `infer_lam` が、誤りの出た本体の結果のメタ変数を誤りの値に解く)。
    - legacy の `effect` の操作の `requires` は v2 と同じ E1008 (「an operation of an `effect` has no precondition」)。
    - 関数やトレイトのメソッド (`>`・`==` など) を使うメソッドの洗練は E1121 のまま。メソッドの型は関数とトレイトのメソッドを型で使える
      ようになる前に検査するので使えない。未決事項 26 とあわせて v0.1.X。
41. v2 の宣言の記法 (FEAT-0307、ADR-177、BUG-0072・BUG-0120、未決事項 8・19): 設計判断 5・21 を次のとおり改める。
    - 制約は角括弧だけ (未決事項 8): 型の中の `C a => T` と `(C a, D b) => T` (`=>` の左が大文字の名前 (修飾してもよい) の適用か
      その組) は E1002「constraints are written in brackets in the v2 syntax」(ラベル「a constraint before `=>`」。組は「constraints
      before `=>`」)。案内は書き換えた型 (`[Show a] -> a -> String`。長いか複数行なら `[C a] -> T`)、提案は `C a =>` を `[C a] ->` に置き換える
      正確な編集で、当てると同じ AST になる。エラーの後も instance 引数として読み続ける。小文字の `x => e` は従来どおり (名前解決が
      `\` を案内する)。適用していない大文字の名前 (`A => e`) は制約とは見なさない。`impl C a => C (T a)` は従来どおり (「expected `{`」と
      角括弧の案内)。`Has` を実装する E1259 の案内は v2 のファイルでは角括弧で書く。
    - 略記なし (未決事項 19 の (i)): `[implicit a]` (`erased`・`lin`・`many` も) は E1002「expected `:`, found `]`」(`,` が続けば「found `,`」)
      で、案内は書いた語で「write `implicit a : Type`, or `implicit a : _` to infer the sort」。実行時に渡す語 (`many`・`lin`) には「write
      `many k : A` with the type of `k`, or `many k : _` to infer it」 (`Type` を勧めると従うと E1240 になるため)。提案は付けない。束縛子は
      種 `_` として読み続ける。
    - `impl` の変数 (未決事項 19 の (ii)、B1): v2 の `implicit` と `erased` は多重度 0、`many` は ω、`lin` は E1006。名前解決
      (`cirkalang-resolve` の `impl_head_v2`) が v2 のモジュールの `impl` の変数に多重度を与える (`rast::ImplVar::mult`。AST の `mult` は
      `implicit` では `None` のままなので、`cirka fmt` は書いたとおりに残す)。推敲器 (`impl_sig`) は宣言した多重度をそのまま使う
      (`deriving` が宣言する変数は両方の構文で `None` のままで、推敲器が 0 にする)。
    - legacy の `impl` は種で決めるままで、BUG-0072 を直す (spec-v0.0.6.md §1.2): 種を書いた変数 (`impl {n : K} ->`) は、頭を検査した後に
      解けた種で決める。種 (`Type`・`LType`・それで終わる関数の種)・前の変数・まだ解けないメタ変数は 0、値の型なら ω。頭が束縛する変数は 0。
      決める時は定義のメタ変数を解き終えた後 (`solve_pending(true)`。リテラルの既定もここで決まる。`Val (n = 3)` の `3` の `Int`)。頭が型に
      解く `_` は 0 になるので、インスタンスを使う所が型を実行時に渡す (以前は内部エラーになり得た) ことがなくなった。
    - 案内: メソッドが消去された `impl` の変数を実行時に使う E0304 は、種が値の型なら `impl` の構文の言葉で渡し方を案内する (v2「declare it
      `many n : Int` in the `impl` to pass it at run time」、legacy「declare it in the `impl` to pass it at run time: `impl {n : Int} -> …`」)。
      インスタンスを使う所が消去された変数を渡す E0304 の案内は、v2 では「bind `n` with `many`」。`--contracts=check` で、メソッドの実行時の
      検査が `impl` の消去された値の変数を使う E0501 の案内は、`impl` での宣言の仕方を書く (`tt::Program::impl_var_decls`)。
    - BUG-0120: 消去された変数から推論した、実行時に渡す暗黙引数 (v2 の `[many k : Int]`、legacy の `{ω k : Int}`) は、TT Lint の内部エラーでは
      なく、名前で使ったのと同じ E0304 (「erased variable `n` is used at runtime by the implicit argument `k` of `Main.widthOf`」)。型の中の
      `if`・`match` から推論した値は、分岐が 2 つ以上なら `match` する値を実行時に使うとして調べる。
    - `cirka fmt --to-v2` は設計判断 32 のとおり。理由: `implicit` が関数と `impl` で違う意味になると読み違える。`impl` の変数を実行時に渡すのは
      稀 (ライブラリでは `Foreign` の 2 つだけ) なので `many` で明示する方が読みやすい。略記は種の推論に頼るので、誤りが離れた所に出る。
42. 診断と `--dump=tt` の記法 (FEAT-0307、ADR-178、未決事項 34): 推敲した項 (TT) の表示 `tt::print_term` は記法の引数 `tt::Notation`
    (`Legacy`・`V2`) を取る。legacy の記法の出力はバイト単位で従来と同じ。v2 の記法は、v2 の構文に書き方がある形をその書き方で表示する
    (左が legacy、右が v2): `{x : A | p}` → `refined(x : A | p)`、`(0 x : A) ->`・`(1 x : A) ->` → `(erased x : A) ->`・`(lin x : A) ->` (ω は書かない)、
    暗黙の束縛子は続くものを 1 つの角括弧にまとめる (`[implicit a : Type, Show a, many k : Int, lin u : Int] ->`。多重度 0・1・ω は
    `implicit`・`lin`・`many`。instance 引数は制約 `Show a`。前提条件の束縛子で角括弧を閉じる)、`Equal x y` → `x === y` (演算子より弱いので
    被演算子では括弧)、`let x = v in e` → `{ let x = v; e }` (続く `let` をまとめる。多重度は `let erased`・`let lin`)、`case e of { … }` →
    `match e { … }`、2 つの被演算子に適用していない演算子は値なので括弧に入れる (`- 10` → `(-) 10`)、パターンのフィールドは v2 の書き方で
    束縛する (消去されたフィールドも `S k`。演算子の構築子は `y :: ys`)。
    - 表示専用の形: どちらの構文にも書き方がないもの (型の中の前提条件 `{requires p} ->`・暗黙のラムダ `\{x} => e`・どちらのパターンも書かない
      暗黙のフィールド `{x}`) は、両方の記法で同じ。設計判断 25 の型の表示はそのまま。
    - どの記法か: 診断は主ラベルのファイルの構文の記法 (`tt::Program::notation_of(file)`)。v2 のプログラムが import する legacy のモジュールの中の
      誤りは legacy の記法。位置のない (dummy の) 所はプログラムの記法 (ルートのモジュールの構文 `Program::root_file`・`notation()`)。
      `--dump=tt` と TT Lint の内部エラーはプログラムの記法なので、v2 のプログラムの `--dump=tt` では Prelude などの legacy の
      モジュールの定義も v2 の記法になる。検査器の洗練の義務の表示は、検査する所 (`RefineSite::span`) のファイルの記法。
    - 実行時の文: `--contracts=check` で実行時の検査が失敗したときの文 (「contract violated in `Main.use`: …」) も、検査する所のファイルの記法で
      洗練を表示する (コンパイル時の警告 W0507 と実行時の文が同じ形になり、失敗から警告をたどれる)。結果として、FEAT-0306 の双子
      (`tests/driver.rs` の `twin_agrees`) は、述語に `if`・`match`・`let` がある検査の失敗を報告に出せない (それが要るテストは `-- v2-only:`
      で理由を書く)。反例から展開された定義の値を省く判定も記法ごと (legacy は文字列 `case ` を含む値、v2 はキーワード `match` を語として含む値)。
    - 範囲外: 項の表示ではない、診断の文と案内に書き込んだ legacy の言葉 (E0301 の「bound with multiplicity ω」と `(1 x : A)`・
      `{a : LType}`・能力の `(0 c : Cap FileSystem) ->`・E1240 の「multiplicity 0」・E1250 の `x = y`・E0507・E0304・E0303・E0305) は v2 のファイルでも
      legacy のままで、BUG-0122 で扱う。
    - 理由と退けた案: 診断が示す型や項を、v2 のソースにそのまま写せる。legacy の記法の多くの形は v2 では構文の誤り (`ω` は E1001、`{x : A | p}` と
      `{a : K} ->` は E1002)。(1) 両方の構文で 1 つの記法 (どちらかの構文で書く人に、そのファイルに書けない形を見せる)、(2) どちらの構文でも
      ない表示専用の記法 (どちらのソースにも写せず、読む形が 3 つになる) は採らない。
43. `cirka bindgen --syntax=v2` の整形 (FEAT-0307、ADR-179、未決事項 32): `cirka-bindgen` (共通基盤) は CirkaLang の整形器に依存しない
    (原則 6)。CLI に整形の関数を受け取る口 `cli::main_with_format(tool, args, lang, default, format_v2: Option<FormatV2>)`
    (`FormatV2 = fn(&str) -> Result<String, String>`) を置き、`cirka` の `main` が `cirka::format_bindgen_v2` を渡す。`main_with_default` と
    `achc bindgen` は渡さない。整形するのは CirkaLang の v2 の出力だけ (`-o` のファイルにも標準出力にも)。
    - `cirka::format_bindgen_v2` は `cirka fmt` と同じくコンパイラのスタック (`cirka_driver::cli::STACK_SIZE`) のスレッドで
      `cirkalang_fmt::format_v2` を呼ぶ。整形できない理由は最初のエラーの文と位置、整形器のパニックは「the formatter panicked」。
    - 整形できないとき (bindgen か整形器の不具合) は、表示したままの文を書いて警告「the declarations are written unformatted」(note: 整形器が
      整形できない理由、help: 宣言は揃っていて違うのは配置だけなので報告してほしい) を出し、終了コードは 0。`--error-format=json` では同じ診断を
      JSON で書く。
    - 計測 (Docker のリリースビルド、`vulkan_core.h` (VK_HEADER_VERSION 275)、`--syntax=v2 --module=Vulkan.Sys --link=vulkan`、3 回ずつ交互。
      4 コアで負荷平均 7.7〜8.9 の中で測ったのでばらつきが大きい): 整形する bindgen は中央値 2.30 s (1.95〜4.35 s)・ピーク RSS 約 152 MB、整形しない
      版は 1.10 s・約 88 MB。出力は 30,826 行 (整形しない版 21,649 行)・100 桁を超える行 194 (2,502)。`cirka fmt --check` は整形した出力が 0.82 s・
      約 81 MB で終了コード 0。その出力を import する `cirka check` は中央値の比 1.04 (ばらつきの中)・ピーク RSS はどちらも約 446 MB。
      残る 194 行は整形器が分けられない項目 (`const` 131 行・`type` 31 行・ビットフィールドの行末の注釈 19 行・名前の長い列挙の定数)。
    - `lib/cirkalang/vulkan/Vulkan/Sys.cirka` は、この整形した v2 の出力 (30,826 行・1,028,473 バイト。legacy の出力は 20,392 行・982,060 バイト)
      で作り直した。`bindgen_system_headers` が v2 の出力を整形して比べ、legacy の出力と宣言ごとに比べる (`same_declarations_by`)。
44. 既定の構文・ライブラリ・版・テストの印 (FEAT-0307、ADR-169、未決事項 12): 既定の構文 (`Syntax::DEFAULT`) を v2 にする。ライブラリ
    (`lib/cirkalang/` の 28 ファイル) は v2 で書き (`cirka fmt --to-v2` で変換。手の修正は注釈の中の legacy の書き方の例だけ)、`LIBRARY_SYNTAX` を
    v2 にする (同じコミット)。`edition` は `"0.1.0"` の完全一致だけで、エラーの案内は `edition = "0.1.0"` と legacy のソースの
    `syntax = "legacy"` を示す。
    - ゼロ変化の確認: 書き換えの前後で、bench の CirkaLang 14 本と run テスト 134 本の `-O2 --emit=llvm` が 148 ファイルすべて同じ。ライブラリの
      API は変わらない (変換は AST を変えない)。ライブラリの注釈の legacy の書き方は v2 にした。
    - Prelude の `show` (BUG-0111): `String` と `List` の `show` を `Data.String` の連結と同じ 2 パス (バイト数を数え、1 度だけ確保して書き込む)
      にした。出力はバイト単位で同じ。120,000 B で 1,571.6 → 7.3 ms (確保 240,006 → 6)。回帰試験は確保の数の上限 (`-- max-allocs:`。時間の上限は
      置かない)。BUG-0112・BUG-0113 (Core の簡約) は共通基盤にかかるので v0.1.X に送る。
    - テストの印: ハーネスはテストのソースの構文を、(1) ヘッダ `-- syntax: v2|legacy`、(2) 名前 (`.v2.cirka`・`parse-v2/`・`fail/syntax-v2/` は v2、
      ヘッダを書けない `bindgen/gen/<case>.cirka` と `fmt-to-v2/` は legacy)、(3) 最も近い `cirka.toml` の `syntax`、(4) 既定の順で決める。
      `cirka` はヘッダを読まないので、テストは `--syntax=` に直して渡す (`cirka_integration::syntax_flag`)。既定を v2 にする前に、既定に頼って
      legacy と読まれていたテストのソースのすべて (299 ファイル) に `-- syntax: legacy` を付け、legacy のパッケージ 15 の `cirka.toml` に
      `syntax = "legacy"` を加えたので、既定の切り替えでテストは変わらない。v2 に移すファイルは変換のとき印を外す (`--to-v2` は注釈を
      写すので印が残る)。失敗のテストは、診断が「他方の構文で読んでいる」(E1011、または「, but it is read in the」を含む注記) と言うなら、
      期待出力と比べる前に失敗にする (`read_in_its_syntax`。印を残したまま変換したファイルが E1011 を期待出力にして何も確かめなくなるのを防ぐ。
      わざと他方の構文で読む `fail/syntax-mode/` と `packages/wrong_syntax` だけは除く)。
45. 変えないと決めたもの (FEAT-0307): 未決事項 9 (`with`・`rewrite` はブロックの形のまま、`===` は演算子より弱く `->` より強く連ならない)、10 (`= "sym"`。
    `type`・`const`・`packed`・`link`・`as` は文脈の語)、22・35 (legacy の `requires` は最後の明示的な仮引数の洗練のまま。`--to-v2` は `refined(…)` に書き、
    v2 の `requires` に持ち上げる `--lift-requires` は入れない)、23 (含意による部分型付けは入れない。`ensures` は関数型の結果では最後の結果を洗練する。
    `requires` の違う関数は別の型のまま)。BUG-0050 (FEAT-0300 のメモ): `exit` の終了コードは `Int` のまま (0〜255 はそのまま、ほかは 255。ADR-137)。
    ランタイムの `cirka_exit_signal` は標準ライブラリに出さない。`ExitCode` の型は FEAT-0301 (v0.1.X)。

**Phase 1-2 への未決事項** (Phase 1-1 で残したもの。Phase 1-2 (FEAT-0305)・Phase 1-3 (FEAT-0306)・Phase 1-4 (FEAT-0307) で決めたものに **確定**、
**v0.1.X に送る** ものは spec-v0.1.0.md §11 の対象外、**既知の制限** は §12):

1. **確定** (導入しない。設計判断 24 (a)、FEAT-0305): 呼び出しの形: `f(x, y)` を多引数の呼び出しにするか (組への適用のまま)。
   `impl Convert(Int, String)` や制約 `[Convert(a, b)]` も同じ問題。並置と括弧の呼び出しを混ぜると組の型 `Show (a, b)` と区別
   できない。組を案内する診断は Phase 1-3 (未決事項 13)。
2. **確定** (`fn … do { … }`。設計判断 7、FEAT-0305): 本体が `do` の関数の二重の括弧 (`fn main() -> IO () { do { … } }`)。
   ブロックは動作の並びにしない。
3. **確定** (設計判断 19・20、FEAT-0305): 等式の並び (複数の節) をやめたこと: `match` に書くと、節ごとの型の精密化 (依存型の
   パターン照合) と構造的な再帰の判定が弱くなるおそれがあった。推敲器が変数の組への `match` を節と同じ多列の照合にするので
   弱くならない (先頭の `match` を節に戻す脱糖はしない。入れ子・先頭以外の `match` と legacy の `case` にも効く)。`partial` な
   関数の `match` の欠けた場合は、節と同じく `panic` する。
4. **確定** (`borrow x as a in r { … }`。設計判断 22、FEAT-0305): 領域に名前を付ける借用: `borrow` が予約語になり
   `borrow x (\r, a => …)` と書けない。字句では修飾名 (`M.borrow`) は予約語にならない (関数の形は修飾名で書ける)。
5. **確定** (設計判断 24 (b)・(e)、FEAT-0305): 単一の式の関数 (`fn f(x : A) -> B = e;`) は導入しない。ラムダの記法は
   `\x, y => e` のままで、`\` のない束縛子は `ensures (r => p)` の中だけ (設計判断 23)。
6. **確定** (導入しない。設計判断 24 (c)、FEAT-0305): 複数の名前のシグネチャ (legacy の `put, replace : s -> ()`) と、複数の名前の
   束縛子 (`(x, y : A) -> B`)。構築子の並び `C, D : T;` は残す。
7. **確定** (ラベル。設計判断 3、FEAT-0305): `effect` の操作の仮引数に名前を書ける。名前はラベルで、操作の型は名前のない引数の
   型 (シグネチャの残りで使うと E1122)。多重度・`refined`・角括弧は E1122 のままで、操作の型で使える型変数は `effect` の仮引数
   だけ。
8. **確定** (FEAT-0307、ADR-177、設計判断 41) (Phase 1-1 の形のまま残した所): 制約の書き方: 角括弧 `[Eq a]` と型の中の `Eq a => T` の
   両方がある。`trait` の親トレイトの位置 (`trait Ord[Eq a](a : Type)`)。
    結論: 制約は角括弧だけ。型の中の `C a => T` は E1002 で `[C a] -> T` を案内して提案する (読み続けるために instance 引数として読む)。
    小文字の `x => e` は従来どおり (名前解決がラムダの `\` を案内する)。スーパートレイトは `trait Ord[Eq a](a : Type)` のまま。
9. **確定** (変えない。FEAT-0307、設計判断 45): `with` / `rewrite` の形と、`===` の結合の強さ (今は演算子より弱く `->` より強い。legacy の `=` と同じ)。
    結論: `with e { … }`・`rewrite p { … }` はブロックの形のまま。`===` は演算子より弱く `->` より強く、連ならない (E1002)。
10. **確定** (変えない。FEAT-0307、設計判断 45): extern のシンボル名の書き方 (`= "sym"`) と、`type`・`const`・`packed`・`link`・`as` を予約語にするか。
    結論: シンボル名は `= "sym"`。`type`・`const`・`packed`・`link`・`as` と `test`・`tests` は文脈の語で、予約語にしない。
11. **確定** (FEAT-0305、FEAT-0306): ブロックコメントは導入しない (設計判断 24 (d))。`/*` と `*/` は予約し、ブロック
    コメントは E1001 にする (ADR-164)。構築子の演算子 (`(::) : a -> List a -> List a;`) と
    フィールドの形の構築子 (`C a b;`) は今の書き方のまま。
12. **確定** (FEAT-0307、ADR-169、設計判断 44): 既定を v2 にする時期と、ライブラリを v2 に書き換えて `LIBRARY_SYNTAX` を変える時期。
    結論: 既定の構文とライブラリの構文を v2 にする (ライブラリの書き換えと `LIBRARY_SYNTAX` の変更は同じコミット、既定の切り替えは
    その後)。`edition = "0.1.0"` は完全一致だけ。
13. **確定** (FEAT-0306、設計判断 29、ADR-162。下の候補はすべて加えた): ほかの言語の書き方への案内をどこまで増やすか。Phase 1-1 では設計判断 17 のもの (`let mut`・`private import`・
    `impl C a => …`・トップレベルの `struct` など) を加えた。`return`・`x: i32`・`&x`・`match` の選択肢を `,` で区切るなどは未定。
    Phase 1-2 で加わった候補: `f(x, y)` (組が見つかった E1200 に並置の呼び出しを案内する)、`ensures (result …)` (結果を名付ける
    `ensures (r => …)` を案内する。今は `result` が E1101)、`ensures` の外の `x => e` (ラムダの `\`)、`/* */` と `{- -}` (コメント
    は `--`)、複数の名前のシグネチャ `fn put, replace(…)` (名前ごとに `fn` を書く。今は「expected `(`」に引数のない関数の案内が
    付く)、空白で区切った束縛子 `(x y : A)` (`(x : A, y : A)` と書く)、型を書いた `ensures ((r : R) => p)` (`\(r : R) => p`)、
    `trait`・`effect` のブロックの項目の間の足りない `;` (今は `fn` の「expected `{` or `;`」。extern のブロックと同じく前の字句の
    終わりに「add `;` here」と示す)。
14. **確定** (設計判断 2、FEAT-0305): 最後の宣言・構築子の `;` は、宣言のブロックでは省略できる (`data T { A; B }`)。トップレベル
    では省略できない。
15. **確定** (FEAT-0306、ADR-160): `cirka bindgen --syntax=v2` は v2 の宣言 (`extern "C" { fn f(x : A) -> IO R; … }`。シンボル名は
    未決事項 10 の `= "sym"` で、`fn dyn_T(T, A) -> IO R = "dynamic";` など) を出力する。既定はコンパイラの既定の構文に従うので
    (設計判断 15)、既定を v2 にすると一緒に変わる。生成したモジュールを legacy の別のパッケージに置く回避策は要らない。v2 の
    出力は v2 だけの予約語と `test`・`tests`・`property` の名前も避け、表せない型の注釈は行末の `-- unsupported: …` に書く
    (08-ffi.md §6)。Phase 1-4 は `lib/cirkalang/vulkan/Vulkan/Sys.cirka` を `--to-v2` で変換せず `--syntax=v2` で生成し直す
    (legacy の出力と同じ宣言になることを試験で確かめている)。FEAT-0307 で作り直し、出力は `cirkalang-fmt` で整形する (設計判断 43)。
16. **確定** (FEAT-0306、ADR-163。E1011): legacy のモードで v2 のファイルを読んだときの案内はない (`fn` などが名前として読まれ、分かりにくい構文エラーに
    なる)。legacy の診断を変えると legacy のスナップショットが変わるので、v2 の形を見つけたら `--syntax=v2` を案内することを
    診断の段 (Phase 1-3) で検討する。
17. **変えない** (既知の制限): タブを含む行の診断のキャレットの位置は `cirka-diagnostics` の `str_width` (タブを幅 4 と数える)
    による。端末のタブの幅と違うとずれる (以前からの問題。v2 ではタブそのものがエラーで、診断は最初のタブの並びだけを示す)。
18. **v0.1.X に送る** (FEAT-0307、spec-v0.1.0.md §11): スコープを持つ型変数: 角括弧で宣言した型変数を本体 (`let y : a = x;`・ラムダの束縛子の型) で使えるようにするか。今は
    両方の構文で本体からは見えず E1101 (FEAT-0305 の設計判断 21 では扱わない。Phase 1-3 以降)。
    結論: v0.1.0 の範囲を広げないため、v0.1.X で検討する。今は両方の構文で E1101 のまま。
19. **確定** (FEAT-0307、ADR-177、設計判断 41、BUG-0072): 型変数の宣言の略記 (`[implicit a]` で種を推論する。今は E1002 で、`[implicit a : _]` と書く) と、`impl` の角括弧の `implicit`
    の多重度を関数と同じく 0 にするか (今は legacy と同じく種による。種が前の変数なら 0。値の型の変数を実行時に渡すには
    `many`、消去するには `erased`。設計判断 5)。`spec-v0.1.0.md` で決める。種を `_` と書いた `implicit` の変数 (BUG-0072) も
    この判断に関わる。
    結論: (i) 略記 `[implicit a]` は入れない (E1002。案内は `implicit a : Type` か `implicit a : _`)。(ii) v2 の `impl` の `implicit` は
    多重度 0。実行時に渡す変数は `many n : K`。legacy は種で決めるままで、種が `_` の変数は頭を検査した後に決める。
20. **確定** (FEAT-0306、設計判断 32、ADR-167): `cirka fmt --to-v2` は legacy が自動で束縛した変数をすべて宣言して書く: 関数と
    構築子は `[implicit x : _]`、`impl` は `[erased x : _]` (どちらも legacy と同じ意味: 種を推論し、多重度 0)。推敲で種が
    分かれば `implicit x : Type` などと書く (`impl` の変数は `_` のまま)。
21. **確定** (FEAT-0306、設計判断 30・31、ADR-165・166): `cirka fmt` / `--to-v2` は、Phase 1-2 で確定した形を正規の形として
    出力する。`effect` の操作などのラベルは AST を変えずに表層の表に持ち、整形で失わない。
22. **確定** (変えない。FEAT-0307、設計判断 45) (設計判断 25): legacy の `requires` も関数全体の事前条件にするか。ライブラリを v2 に書き換える時期 (未決事項 12)
    にあわせる (legacy の診断とスナップショットが変わる)。
    結論: legacy の `requires` は最後の明示的な仮引数の洗練のまま (legacy の診断とスナップショットを変えない)。ライブラリは
    `--to-v2` が書く `refined(…)` で v2 にした。v2 の `requires` への持ち上げは未決事項 35。
23. **確定** (FEAT-0307、設計判断 45): 事前条件は 1 階: `requires` の関数を関数型の仮引数・結果の位置で使うときは、名を挙げる仮引数を渡すか、ラムダに書く (設計
    判断 25)。事前条件の違う関数は別の型で、述語の含意による部分型 (弱い事前条件の関数を強い事前条件の関数の所で使う) はない
    (ラムダに書く。入れるかは Phase 1-4)。洗練された仮引数 (`refined(…)`・legacy の `requires`) を持つ関数の値は、洗練の
    違う関数の型の所で強制子になり義務を持つ (設計判断 27。以前は義務がなく、`map (divNZ 10) xs` が 0 の検査のない除算に
    なった: BUG-0074、FEAT-0306 で修正)。`ensures` は関数型の結果では最後の結果を洗練する (宣言した `R` そのものではない。v2
    で `R` を洗練するかは Phase 1-4)。
    結論: 含意による部分型付けは v0.1.0 に入れない (spec-v0.1.0.md §11)。`ensures` は関数型の結果では最後の結果を洗練する。
24. 既知の制限 (FEAT-0307、spec-v0.1.0.md §12): `--contracts=check` の検査の述語が呼び出し側の線形の変数を使うと、その値は検査と呼び出しの 2 か所で使われる (参照数で
    正しく動き、リークもない (`lin xs` の `requires (length xs > d)` で確かめた) が、多重度の規則の外で、一意な値の再利用を
    妨げうる。洗練型の値の検査も同じ)。名前の過大な近似による置き場所 (設計判断 25) は、束縛子が仮引数を隠す述語で部分適用を
    必要以上に制限することがある。
25. **確定** (採用、Unit S3 のレビューで狭めた。FEAT-0307、ADR-175、設計判断 38): 尺度 (`decreasing`) の検査は、事前条件 (と仮引数の洗練) を仮定してよいか。
    以前の答え: 経路の条件と `Nat` が負でないことだけを仮定し、事前条件を仮定しない (`cirkalang-check` の `measure::check`。legacy の `requires` も同じ)。`requires (n >= 0)` の関数の `if (n == 0)`
    で止める再帰は、尺度 `n` が負でないことを示せず E0502 になる (`if (n <= 0)` と書く)。事前条件を尺度の仮定に加えるかは Phase 1-4 (`spec-v0.1.0.md`)。
    結論: 尺度の検査は、まず今までどおり調べ、示せなければ仮引数の洗練 (事前条件を含む。両方の構文。legacy の `requires` を含む) を仮定してもう一度
    調べる。仮定するのは、すべての再帰呼び出しの引数がその洗練を持つことも示せたときだけ (`measure::meets`)。局所の束縛子の洗練は仮定せず、実行時の検査は
    全域性の根拠にしない。最初の実装 (束縛子が教えることをすべて仮定) は、洗練を満たさない再帰呼び出し (単一化で解いた暗黙の引数、`check` で実行時にだけ
    検査される引数) を通したので狭めた。受け付けるプログラムが増える。
26. **v0.1.X に送る** (FEAT-0307、spec-v0.1.0.md §11) (設計判断 26): 関数以外の宣言の型で関数やトレイトのメソッドを使うこと (構築子の添字を関数で計算する
    `Vect a (double n)`・`trait` のメソッドの洗練) と、関数の型の中で関数の定義を計算すること。宣言の型も依存の順に推敲し、
    型が要る本体を先に推敲すれば扱えるが、推敲の段の構造 (データ型・構築子・トレイト・関数の型を段ごとにまとめて推敲する) を
    作り直す。型の循環 (E1123) を相互定義として受け付けるかも同じ時に決める (型が互いの値に依存するので、全域性と展開の順の
    規則が要る)。`impl` のメソッドと `trait` の既定のメソッドが同じモジュールの関数の定義で計算することも同じ時に扱う (関数を
    `impl` より先に推敲するには、関数が見る実装を推敲の順が決めないよう、インスタンスの探索が届く実装を関数ごとに知る必要がある)。
    結論: BUG-0073 の (d) (関数やトレイトのメソッドを使う `trait` のメソッド・`effect` の操作の洗練) とあわせて v0.1.X。今は E1121 のまま。
    関数もトレイトのメソッドも使わない (プリミティブだけの) メソッドの洗練は、関数の契約と同じく働く (設計判断 40)。
27. **確定** (FEAT-0307、ADR-170、設計判断 34、BUG-0080) (設計判断 27、BUG-0080): データ型と `IO` の引数の中の洗練は緩く比べるので、`List Int` の値を
    `List {d : Int | d /= 0}` として渡しても、`IO Int` の動作を `IO {r : Int | r > 0}` として返しても義務が生まれない (関数の型の
    結果の洗練から解いたメタ変数 (`choose pos ys`) も同じ)。データ型の引数を変位で比べ、共変の位置で洗練を忘れるのは許し、
    加えるのは E1200 にして要素ごとの検査 (`filter`・`map`) を案内する案。legacy の診断が変わるので `spec-v0.1.0.md` で決める。
    結論: データ型とプリミティブの型の引数の中の洗練を、引数の変位で比べる。共変の位置で洗練を忘れるのは許し、加えるのは E1200
    (要素ごとの検査を案内する)。
28. **確定** (FEAT-0307、ADR-172・173、設計判断 36・37、BUG-0081・BUG-0114) (設計判断 27、BUG-0081): トレイトの制約を持つ多相な関数を洗練型で具体化すると (`sum ys` で
    `ys : List {d : Int | d /= 0}`)、結果も洗練された値として扱われる (インスタンスは基の型の実装で、洗練を保たない)。制約を
    持つ型の変数を、洗練を落とした型で具体化する案。
    結論: トレイトの制約がかかる型変数は基の型だけで具体化し、結果の洗練を信じない。洗練はインスタンスの解決に関わらせず、
    インスタンスを選ぶ型の洗練は E1263。洗練の層でのインスタンスの照合は v0.1.X (spec-v0.1.0.md §11)。
29. **確定** (採用。FEAT-0307、ADR-174、設計判断 38) (設計判断 27): 関数の型の仮引数の結果の洗練 (`g : Int -> {r : Int | r > 0}`) は、その仮引数の適用 (`g x`)
    の結果について仮定しない (`divNZ 100 (g x)` は E0501。保守的で健全。以前から)。強制子のラッパーは値の結果をその結果の型で
    束縛するので、強制子の義務では仮定する。適用の結果でも仮定するかは `spec-v0.1.0.md` で決める。
    結論: 局所の関数の変数の適用の結果は、実行時に計算される所で、具体化した結果の洗練を仮定する (`divNZ 100 (g x)` が示せる)。
30. **確定** (FEAT-0307、ADR-172、設計判断 36) (設計判断 27、BUG-0081): 関数の値の洗練だけが解く型の変数にトレイトの制約がかかると、基の型を既定にする
    ので、`both (divNZ 10) (\d => d * 2) 5` (`both : (a -> Int) -> (a -> Int) -> a -> Int`) は E0501 になる (以前は通った。
    ラムダの束縛子に洗練を書けば通る)。同じ所でもトレイトの制約のない `\d => case d of { 1 => 100; _ => 200 }` は洗練された
    既定で通るので、制約の有無で結果が変わる。洗練型で具体化したトレイトの結果の洗練を信じないようにすれば (未決事項 28)、
    制約があっても洗練された既定を与えられる。BUG-0081 とあわせて決める。
    結論: 基の型を既定のままにする。`both (divNZ 10) (\d => d * 2) 5` は `verify` で E0501、`check` で実行時の検査。束縛子に洗練を
    書けば通る。
31. **確定** (FEAT-0307、ADR-171、設計判断 35、BUG-0082) (設計判断 27、BUG-0082): 型の別名で書いた洗練型 (`nz : Type`、`nz = {d : Int | d /= 0}`) は、値の照合でも
    仮定でも見えない (`x : nz; x = 0` が通り、`d : nz` の `divNZ 10 d` は示せない)。単一化は別名を展開するので、データ型の
    引数を通すと検査されない値が洗練された値として通る (`xs : List nz; xs = [0]` を `List {d : Int | d /= 0}` の仮引数に渡すと、
    `check` でも 0 で割る。以前から)。洗練を探す所で型の別名を展開する案。その時に関数の型の中の片側だけの別名 (今は E1200)
    も展開して比べてよい。
    結論: 洗練を探す所をすべて、型の別名を展開して探す。関数の型の中の片側だけの別名 (E1200) も展開して比べる。
32. **確定** (FEAT-0307、ADR-179、設計判断 43) (FEAT-0306、ADR-160): `cirka bindgen` は行を折り返さない (`vulkan_core.h` の v2 の出力には 100 桁を超える行が
    約 2,500 ある)。`cirka bindgen` が出力を `cirkalang-fmt` で整形するか (共通の `cirka-bindgen` は fmt に依存できないので、`cirka`
    の側で行う) は、fmt の 2 万行での時間を測って決める (項目 3 の計測: `--to-v2` で変換した `Vulkan/Sys.cirka` の 29,560 行の
    整形は、遅い条件のホストで 1.26 s。FEAT-0306 のメモ)。
    結論: `cirka bindgen --syntax=v2` の出力を `cirkalang-fmt` で整形する。`vulkan_core.h` の整形は約 1.2 秒・約 64 MB の増加で、
    整形した出力を import する `cirka check` の時間は中央値の比 1.04 (ばらつきの中)。
33. **v0.1.X に送る** (FEAT-0307、spec-v0.1.0.md §11) (FEAT-0306): 名前が予約語 (v2 の `match`・`test` など、両構文の `data`・`type` など) か大文字で始まる C の
    関数と、CirkaLang の名前にない文字 (`$`・ASCII 以外の文字、BUG-0084) を持つ C の関数は、宣言できないので飛ばす (注釈)。
    シンボル名を付けて別の名前で宣言する案 (`fn match_(x : CInt) -> IO CInt = "match";`、`Upper` は `_Upper`、`a$b` は `a_b`)。
    legacy の出力の名前も変わる (今は `Upper`・`data`・`type`・`a$b` を飛ばす試験がある)。
    結論: v0.1.0 では今のまま飛ばす (注釈)。
34. **確定** (FEAT-0307、ADR-178、設計判断 42) (FEAT-0306): 診断と `--dump=tt` は洗練型を両構文で `{x : A | p}` と表示する (設計判断 27)。v2 のファイルを
    指す診断で `refined(x : A | p)` と表示するには、項の表示 (`tt::print_term`。再帰する表示の全体) に構文を渡す必要があり、
    項目 2 では局所的な変更にならないので見送った。
    結論: 主ラベルのファイルが v2 の診断と、v2 のプログラムの `--dump=tt` は、v2 の記法で書く。legacy の出力は変わらない。
35. **確定** (FEAT-0307、設計判断 45) (設計判断 32、未決事項 22): `--to-v2` の `--lift-requires`: legacy の `requires` を v2 の `requires` (関数全体の
    事前条件) に持ち上げる。関数の型が変わる (最後の仮引数が洗練されず、事前条件が名を挙げる仮引数になる) ので、関数が値と
    して使われない (すべての使用が事前条件の名を挙げる仮引数までの適用である) モジュールでだけ行う規則にする。ライブラリを
    v2 に書き換える時期 (未決事項 12・22) にあわせて決める。
    結論: `--lift-requires` は v0.1.0 に入れない (v0.1.X。spec-v0.1.0.md §11)。ライブラリの v2 への書き換えにも使わなかった。
36. 既知の制限 (FEAT-0307、spec-v0.1.0.md §12): `--to-v2` が書く種は `Type`・`LType` だけ。ほかの種 (`Nat` の添字の変数など)・`impl` の変数・推敲にエラーのあるモジュール
    では `_` (意味は同じで、推論に任せる)。
37. **確定** (FEAT-0306 の項目 3 のレビュー、設計判断 30): 位置のない記号の前のコメント: ブロックの最後の項目の行末の
    コメントは、その項目の後 (`--to-v2` が加える `}` の前) に出る。節を `match` にしたときの最後の節のコメントは最後の腕の後に、
    `then 1 -- 正` のコメントは `1` の後に出る。
38. 既知の制限 (FEAT-0307、spec-v0.1.0.md §12): テストが名前解決できないモジュール (`run/v002/tests_stripped`。テストを除いてだけビルドする) は変換できない: `--to-v2` は
    テストも変換するので、テストも名前解決する。
39. 既知の制限 (FEAT-0307、spec-v0.1.0.md §12): Prelude なしでだけ正しいモジュール (`modules/shapes`。`Num` が Prelude のトレイトと重なる) は変換できない: `--to-v2` は
    コンパイラと同じく Prelude を読む。

**FEAT-0300 のメモの未決事項 (BUG-0050、終了コードの型)** **確定** (FEAT-0307、設計判断 45): 終了コードの型は `Int` のまま (0〜255 は
そのまま、ほかは 255)。ランタイムの `cirka_exit_signal` は標準ライブラリに出さない。`ExitCode` の型は FEAT-0301 (v0.1.X)。

## 10. aCHC からの移行

- aCHC で書いた `.chs` から CirkaLang への機械的な変換ツールは、構文の差分が小さければ第二段階で検討する。
- Haskell ライブラリとの相互運用は、aCHC でコンパイルしたコードを C ABI 経由で呼ぶ形が候補 (共通ランタイム上なので比較的容易)。

## 11. ソース内のテスト (v0.0.2、ADR-048)

Rust の `#[test]` と `#[cfg(test)] mod tests` のように、プログラムの本体とテストを **一つのソースファイルに同居** させる (FEAT-0216)。

```
module Text.Digits

digits : Int -> List Int
digits n = if n < 10 then [n] else append (digits (n / 10)) [n % 10]

private square : Int -> Int
square x = x * x

test "digits は 10 進の各桁を返す" =
  assertEqInt (length (digits 1203)) 4

-- テスト用の補助定義はテストのビルドにだけ存在する
tests where
  sample : List Int
  sample = [1, 2, 3]

  test "非公開の関数も試せる" = do
    assertEqInt (square 7) 49
    assert (length sample == 3) "sample"
```

- `test "名前" = 式` はトップレベルの宣言で、式の型は `IO ()`。`test` は文字列リテラルが続くときだけキーワードになる (文脈キーワード。
  `test` という名前の関数は引き続き書ける)。名前はモジュールの中で一意 (重複は E1112)。
- `tests where { 宣言 }` のブロックには、型注釈・定義・データ型・`test` を書ける。ブロックの中の名前はテストのビルドにだけ存在し、
  ブロックの外のテストでない宣言から使うと E1113。
- テストは同じモジュールの非公開の宣言を使える (Rust と同じ)。
- v0.0.7: テストは能力を引数に取れる (`test "名前" (fs : Cap FileSystem) = 式`)。テスト用の `main` がすべての能力を受け取り、
  各テストに求めるものを渡す。能力でない引数は E1117 (spec-v0.0.7.md §1.2)。
- **ゼロコスト**: `cirka build` / `cirka run` は構文解析の直後に `test` と `tests` ブロックを捨てる。生成コード・コンパイル時間に影響しない。
  `cirka check` はテストも型検査する (使われないテストが壊れたままにならないように)。
- `cirka test [--filter=文字列] パッケージ|ファイル` は、パッケージ (またはファイル) から import でたどれるすべてのモジュールのテストを集めて
  一つの実行ファイルを作り、**テストごとに別のプロセスで** 実行する (panic=abort の間もほかのテストに影響しない)。
  `main` は不要で、テスト用の `main` を生成する (`--list` でテストの一覧を出し、引数 `N` で N 番目のテストを走らせる)。
  Prelude が見つからないとテスト用の `main` を作れない (E1114)。既定のランタイムはリークを検査できる debug。
- 失敗: panic (`assert` の失敗を含む)・0 以外の終了コード・リーク (`CIRKA_LEAK_CHECK=1` で実行する)。panic や `exit` で終わった時点で
  生きているオブジェクトはリークとして扱わない (05-runtime.md)。
  出力は `test Text.Digits "digits は 10 進の各桁を返す" ... ok` の形と、最後の集計。失敗があれば `cirka test` の終了コードは 1。
- Prelude に `assert : Bool -> String -> IO ()` と `assertEqInt : Int -> Int -> IO ()` を置く (失敗すると panic)。トレイト (FEAT-0210) の後に
  `assertEq : (Eq a, Show a) => a -> a -> IO ()` を加える。
- aCHC の `.hs` には入れない (Haskell の意味を変えない)。`.chs` への取り込みは後期に検討する。
