# 12. CirkaLang 言語設計 (プロトタイプ v0.0.x)

CirkaLang は第一段階の **試作B** として、aCHC と並行して作る (ADR-020)。プロトタイプは v0.0.1 から始め、
プロトタイプごとに v0.0.2, v0.0.3, … と版を上げる。プロトタイプ以降は v0.1.0、言語仕様が完全に固定されたら v1.0.0 とする (ADR-024)。

本書は全版に共通する方針と、各版で入れる機能の設計。各版の厳密な仕様は、その版の仕様チケット
(v0.0.1 は FEAT-0200) で `docs/design/cirkalang/spec-v0.0.N.md` として確定する。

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
- 暗黙引数 `{a : Type}` は自動で束縛し、多重度 0 (消去) とする。
- 詳細な文法は各版の仕様書で EBNF として確定する。

## 4. 型システム

### 4.1 コア: QTT による依存型 (ADR-023)

- 内部表現 **TT**: 依存関数型 `(π x : A) -> B` (π ∈ {0, 1, ω})、宇宙、データ型、case tree、`let`。
- **双方向型検査** + メタ変数の単一化 + NbE (評価による正規化) で定義的等価性を判定する (Idris 2 の elaborator を参考)。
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
- 契約 `requires` / `ensures` / `invariant` は部分集合型への糖衣。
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
- 分離コンパイルとビルドの高速化、診断の品質、ツール (フォーマッタ・LSP)。
- v1.0.0: 仕様を固定し、以後は互換性を保つ。

### 9.1 v0.1.0 の構文 (AI-First 構文、FEAT-0303、ADR-151)

v0.1.0 は表層構文を刷新する。目的は、人と AI (コードの生成・修正) が字下げや記号の読み違いなく読み書きできること。移行は段階的に
行い、既定の切り替えと仕様書 `docs/design/cirkalang/spec-v0.1.0.md` は Phase 1-4 で行う (以後の v0.1.0 の構文への改修は v0.1.X)。

- **明示のブロック**: オフサイドルール (レイアウト) をやめ、ブロックは `{ … }`、並びは `;` で区切る。字下げは意味を持たない。
- **意味ごとに分けた予約語と記号**: 関数は `fn`、場合分けは `match e { P => e; … }`、多重度は `erased` (0)・`lin` (1)・`many` (ω)、
  暗黙引数と型の仮引数は角括弧 (`[implicit a : Type]`、`erased` も書ける)、洗練型は `refined(x : A | p)`、命題的等価は `x === y`
  (`=` は定義と束縛だけ)。ほかの予約語: `effect`・`extern`・`struct`・`union`・`enum`・`borrow`・`borrowIO`。
- **ASCII だけ**: タブは字句エラー (E1001)。`ω` は書けない (E1001。`many` を案内する)。
- **単一のブロックの関数**: `fn name[implicit a : Type](x : A, lin y : B) -> R requires (p) ensures (q) { … }`。legacy の等式の並び
  (`f p = e` を複数行) は `match` で書く。
- **ブロックの形**: `do { … }`・`data T(…) -> Type { … }`・`trait C(…) { … }`・`impl C(…) { … }`・`effect E { … }`・
  `extern "C" … { … }`・`borrow x as a { … }`・`borrowIO x as a { … }`・`if (c) { … } else if (d) { … } else { … }`・
  `tests { … }` / `test "name" { … }`。
- **構文のモード**: 移行の間は、フロントエンドのフラグ `--syntax=legacy|v2` と `cirka.toml` の `[package] syntax` で選ぶ (既定は
  legacy = v0.0.7 の構文)。v2 のパーサはレイアウトを通さずに既存の AST (`ast::Module`) を作り、名前解決以降の段は構文のモードを
  知らない。
- 文法の詳細: Phase 1-1 で解析する範囲を下に書き (FEAT-0304)、v0.1.0 の確定版を `spec-v0.1.0.md` にまとめる。

#### v2 の文法 (Phase 1-1 の範囲、FEAT-0304)

v2 のパーサ (`crates/cirkalang-syntax/src/parser_v2.rs`) が読む範囲を書く。v2 の構文は legacy と同じ AST を作る。上の方針が決めて
いない所は、既存の AST に素直に対応する最も簡単な形にした (下の「設計判断」)。v0.1.0 の確定版は Phase 1-4 の `spec-v0.1.0.md`
で決める。

**字句**: legacy の字句に次の違いがある (`lexer::lex_v2`)。

- 予約語 `fn` `match` `erased` `lin` `many` `implicit` `refined` `effect` `extern` `struct` `union` `enum` `borrow` `borrowIO` と、
  記号 `===` が加わる。legacy の予約語 (`data` `let` `case` `where` `total` `with` など) は v2 でも予約語。`as` `link` `type` `const`
  `packed` `test` `tests` は、その位置でだけ意味を持つ語で、名前にも使える。legacy では新しい予約語も名前のまま読む。
- タブはコメントとリテラルの中でも E1001 (続くタブで 1 つ)。`ω` は E1001 (`many` を案内し、`many` として読み続ける)。
- コメントは legacy と同じく `--` から行末まで (`-->` のように記号が続くものは演算子)。ブロックコメント `{- -}` はない (`{` は常に
  ブロックを開く。`{-1}` は `-1` のブロック)。
- 字下げと改行は意味を持たない (レイアウトの段を通さない)。

**文法** (EBNF。`{ x }` は 0 回以上、`[ x ]` は省略できる。式のブロック (`block`・`do`・`match`) の `;` は項目の区切りで、最後の
項目の後の `;` は省略できる。宣言 (構築子と extern の宣言を含む) は `;` か `}` で終わる。`;` だけの空の項目は読み飛ばす):

```ebnf
module      = { item } ;
item        = "module" ModName ";"
            | "import" ModName [ "as" ModName ] [ "(" [ ImportName { "," ImportName } ] ")" ] ";"
            | decl ;
decl        = { modifier } declBody ;
modifier    = "private" | "total" | "partial" | "covering" | "trusted" ;   (* 順は自由。total などは fn だけ *)
declBody    = fnDecl
            | "data" UName [ "(" dparams ")" ] [ "->" expr ] [ "deriving" "(" [ QUName { "," QUName } ] ")" ]
              "{" { con } "}"
            | "trait" UName [ "[" bitems "]" ] [ "(" dparams ")" ] "{" { decl } "}"
            | "impl" [ "[" bitems "]" ] opExpr "{" { decl } "}"
            | "effect" UName [ "(" dparams ")" ] "{" { decl } "}"
            | "extern" String { "link" String } "{" { externItem } "}"
            | "test" String [ "(" [ params ] ")" ] block
            | "tests" "{" { decl } "}"
            | ( "infix" | "infixl" | "infixr" ) Int fixOp { "," fixOp } ";"
            | "prim" Name ":" expr ";" ;

fnDecl      = "fn" ( LName | "(" Op ")" ) [ "[" bitems "]" ] "(" [ params ] ")" [ "->" expr ]
              { "requires" "(" expr ")" | "ensures" "(" expr ")" | "decreasing" "(" expr ")" }
              ( block | ";" ) ;
bitems      = bitem { "," bitem } ;
bitem       = ( "implicit" | mult ) binder ":" expr            (* 暗黙の仮引数 *)
            | opExpr ;                                         (* 制約 (インスタンス引数) *)
params      = param { "," param } ;
param       = [ mult ] binder ":" expr                        (* 名前と型 *)
            | [ mult ] binder                                 (* 名前だけ *)
            | [ mult ] expr                                   (* 型だけ。refined(x : A | p) は x を名付ける *)
            | "..." ;                                         (* extern の関数だけ *)
mult        = "erased" | "lin" | "many" ;
binder      = LName | "_" ;

dparams     = dparam { "," dparam } ;
dparam      = mult LName ":" expr | LName [ ":" expr ] ;
con         = [ "private" ] conName { "," conName } ":" expr { "invariant" "(" expr ")" } ";"
            | [ "private" ] conName { atom } ";" ;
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
            | "[" ( "implicit" | mult ) … "]" "->" expr        (* bitems と同じ。リストと区別する *)
            | "(" [ mult ] binder ":" expr ")" "->" expr       (* 名前は 1 つ *)
            | arrow ;
arrow       = opExpr [ "===" opExpr ] [ "->" expr | "=>" expr ] ;   (* => の左は制約 (組で複数) *)
opExpr      = [ "-" ] operand { BinOp operand } ;              (* ラムダのオペランドで終わる *)
operand     = closed | "\" … | app ;
closed      = block
            | "if" "(" expr ")" block { "else" "if" "(" expr ")" block } "else" block
            | ( "match" | "with" ) opExpr "{" { pat "=>" expr ";" } "}"
            | "rewrite" opExpr block
            | "do" "{" { stmt ";" } "}"
            | ( "borrow" | "borrowIO" ) atom "as" LName block ;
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
| `fn f(A, b) -> R;` (本体なし) | `f : A -> b -> R` (名前だけの仮引数は型変数) |
| `requires (p)` / `ensures (q)` / `decreasing (m)` | spec-v0.0.4.md §4 の契約 / 尺度 (`requires` は最後の仮引数を洗練する) |
| `impl … { fn m(x, y) { e } }` | `m x y = e` (型はトレイトから) |
| `{ let x = a; let y = b; e }` | `let x = a; y = b in e` (続く `let` は 1 つの `let`) |
| `match e { P => a; Q => b }` | `case e of P => a; Q => b` |
| `if (c) { a } else if (d) { b } else { e }` | `if c then a else if d then b else e` |
| `do { x <- m; let y = e; f y }` | `do` (続く `let` は 1 つのまとまり) |
| `with e { … }` / `rewrite p { e }` | `with e of …` / `rewrite p in e` |
| `borrow x as a { e }` / `borrowIO x as a { e }` | `borrow x (\_, a => e)` / `borrowIO x (\_, a => e)` |
| `refined(x : A \| p)` | `{x : A \| p}` (仮引数と `->` の左では `x` を束縛する) |
| `a === b` / `erased` `lin` `many` | `a = b` / `0` `1` `ω` |
| `data T(a) { C a; D; }` | `data T a = C a \| D` (構築子がすべてフィールドの形で `->` の型がない: 宇宙を推論する短い形) |
| `data T(a : Type) -> Type { C : T a; }` | `data T (a : Type) : Type where C : T a` |
| `trait Ord[Eq a](a : Type) { … }` / `impl[implicit a : K, C a] H { … }` | `trait Eq a => Ord (a : Type) where …` / `impl {a : K} -> C a => H where …` |
| `effect E(s : Type) { fn op(A) -> R; }` | `effect E (s : Type) where op : A -> R` |
| `extern "C" link "l" { fn f(A, ...) -> R = "sym"; }` | `extern "C" link "l" where "sym" f : A -> ... -> R` |
| `test "n" (c : Cap X) { e }` / `tests { … }` | `test "n" (c : Cap X) = e` / `tests where …` |

**設計判断** (方針が決めていなかった所):

1. 関数適用は legacy と同じ並置 (`f x y`)。`f(x, y)` は `f` を組 `(x, y)` に適用する。宣言の頭 (`fn f(…)`・`data T(…)`・
   `trait C(…)`・`effect E(…)`・`test "n" (…)`) の括弧だけが仮引数の並び。`impl` の頭は型の式 (`impl Show (List a)`、
   多引数のトレイトは `impl Convert Int String`)。
2. 宣言 (トップレベル・`trait` などの中・構築子・extern の宣言) は `;` で終わり、ブロックで終わる宣言 (`fn … { … }`・
   `data … { … }` など) は `;` が要らない。最後の宣言の `;` も省略できない (E1002)。式の
   ブロックの項目 (`do` の文・`match` の選択肢・ブロックの `let` と値) は `;` で区切り、最後の `;` は書いても書かなくてもよい。
3. `fn` の仮引数はそれぞれ型を持つ (`(x : A, y : B)`。legacy の `(x, y : A)` は書けない)。本体のある `fn` は仮引数に名前を
   必須にする (使わないものは `_ : A`)。本体のない `fn` (シグネチャだけ・`trait` のメソッド・`effect` の操作・extern の関数) は
   型だけを書ける。そこでは名前だけの仮引数は型変数 (`fn map(a -> b, List a) -> List b;`)。
4. `-> R` のない `fn` は `impl` のメソッドだけ (`fn show(x) { … }`。型はトレイトから)。ほかの場所では E1005。
5. 角括弧の項目は、`implicit x : A` (多重度なし)・`erased x : A` などの暗黙の仮引数か、制約 (それ以外の式)。`implicit` なしの
   `x : A` は E1002。型の中でも `[implicit a : Type, Show a] -> B` と書ける (`[` の直後が `implicit` か多重度のときだけ。ほかは
   リスト)。`trait` の角括弧は親トレイトの制約だけ、`impl` の角括弧は `implicit` の変数と制約。
6. 束縛子は名前 1 つ (`(x : A) -> B`、`(lin x : A) -> B`)。`->` が続かない `(x : A)` は型注釈。
7. ブロック `{ let …; e }` は純粋な式で、最後の項目が値。動作を並べるのは `do { … }`。このため本体が `do` の関数は
   `{ do { … } }` と二重になる (未決事項)。`let` は変数だけを束縛する (局所関数は `let f = \x => e;`)。
8. `if` は条件を括弧で囲み、`else` を必須にする。`else if` は入れ子の `if` になる。
9. `}` で閉じる構文 (`if`・`match`・`do`・ブロックなど) は演算子のオペランドになれる (`if (c) { 1 } else { 2 } + 3`)。関数適用の
   引数にはならない (括弧で囲む)。ラムダは右にできるだけ伸びる。
10. `deriving (…)` は `data` の頭に書く (`data Color deriving (Eq) { Red; Green; }`)。ブロックの後には続けない。
11. extern の関数のシンボル名は `= "symbol"`、可変長引数 `...` は仮引数の並びに書く。`type`・`const`・`struct` などの宣言は
    legacy と同じ内容を `;` とブロックで書く。
12. `module`・`import`・固定性宣言・`prim` は legacy と同じ形で `;` で終える (位置の規則 E1003 も同じ)。
13. 入れ子は 256 段まで (超えると E1004 を 1 回)。パーサはスタックを使い果たさない。
14. エラーは位置を持ち、legacy の書き方には v2 の書き方を案内する (`case` → `match`、`=` → `===`、`0 x :` → `erased x :` など)。
    回復は宣言の単位 (次の `;`・閉じた `}`・宣言の始まりまで読み飛ばす) と、ブロックの項目の単位 (次の `;` か `}` まで)。式の
    ブロック (本体・`do`・`match`) に宣言の予約語 (`fn`・`data` など) が現れたら `}` の閉じ忘れとし、閉じていない最も内側の
    ブロックの `{` を示して 1 回だけ報告する (続く宣言は読む)。エラーはソースの位置の順に並べる。
15. 構文のモード: `--syntax=` より `cirka.toml` の `syntax` を優先し、ワークスペースの各パッケージはそれぞれの構文で読む。
    ライブラリ (`lib/cirkalang`) はプログラムの構文によらず `LIBRARY_SYNTAX` (legacy) で読む。既定は `cirka::DEFAULT_SYNTAX` の
    1 か所で切り替える。

**Phase 1-2 への未決事項**:

1. 呼び出しの形: `f(x, y)` を多引数の呼び出しにするか (今は組への適用)。`impl Convert(Int, String)` や制約 `[Convert(a, b)]`
   も同じ問題。並置と括弧の呼び出しを混ぜると組の型 `Show (a, b)` と区別できない。
2. 本体が `do` の関数の二重の括弧 (`fn main() -> IO () { do { … } }`): `fn … do { … }` を許すか、ブロックを動作の並びにするか。
3. 等式の並び (複数の節) をやめたこと: `match` に書くと、節ごとの型の精密化 (依存型のパターン照合) と構造的な再帰の判定が
   弱くなるおそれがある。仮引数をそのまま照合する先頭の `match` を節に戻す脱糖を検討する。
4. 領域に名前を付ける借用: `borrow` が予約語になり `borrow x (\r, a => …)` と書けない (`borrow x as a in r { … }` など)。
   字句では修飾名 (`M.borrow`) は予約語にならない。
5. 単一の式の関数 (`fn f(x : A) -> B = e;`) を許すか。ラムダの記法 (`\x, y => e`) をそろえるか。
6. 複数の名前のシグネチャ (legacy の `put, replace : s -> ()`) と、複数の名前の束縛子 (`(x, y : A) -> B`)。
7. `effect` の操作の仮引数に名前を書けるようにするか (今は型だけ。名前付きは E1122)。
8. 制約の書き方: 角括弧 `[Eq a]` と型の中の `Eq a => T` の両方がある。`trait` の親トレイトの位置 (`trait Ord[Eq a](a : Type)`)。
9. `with` / `rewrite` の形と、`===` の結合の強さ (今は演算子より弱く `->` より強い。legacy の `=` と同じ)。
10. extern のシンボル名の書き方 (`= "sym"`) と、`type`・`const`・`packed`・`link`・`as` を予約語にするか。
11. ブロックコメントの記法 (`/* */` など) と、構築子の演算子・フィールドの形の構築子 (`C a b;`) の書き方。
12. 既定を v2 にする時期 (Phase 1-4) と、ライブラリを v2 に書き換えて `LIBRARY_SYNTAX` を変える時期。
13. ほかの言語の書き方への案内をどこまで増やすか (`let mut`・`return`・`x: i32`・`&x`・`match` の選択肢を `,` で区切るなど)。
14. 最後の宣言・構築子の `;` を省略できるようにするか (今は式のブロックだけ省略できる。`data T { A; B }` は E1002)。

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
