# 13. 検証機能: 仕様と正しさの静的保証

入力: [docs/specs/03-dependent-types.md](../specs/03-dependent-types.md)、[docs/specs/04-features.md](../specs/04-features.md)

性能・GC なしのメモリ安全 (specs 00/01) を最優先とし、その上に載せる **二番目の軸** の機能群。
プログラムが仕様を満たしていること、バグがないことをコンパイル時に確認する。
**まず CirkaLang プロトタイプ (v0.0.4 以降) で設計・評価し** (ADR-016, ADR-017, ADR-020)、その結果を aCHC の後期 (H5–H7) に Haskell の拡張として取り込む (ADR-027、[14-achc-advanced.md](14-achc-advanced.md))。

## 1. 基本原則

| 原則 | 内容 |
|------|------|
| **P1. 実行時コストゼロ** | 型・証明・述語はすべて多重度 0 で **消去** される。生成コードに残るのは、利用者が明示的に選んだ実行時検査 (`--contracts=check`) だけ |
| **P2. 使わなければ影響なし** | 証明や述語を書かないコードは、通常の型検査だけで済む。SMT はコンパイル時にのみ、証明義務があるときだけ動く (結果はキャッシュ) |
| **P3. 自動化優先** | 手で証明を書くより、SMT ソルバ (Z3) による自動証明を優先する。証明の手書きは最後の手段 |
| **P4. 性能にはむしろ効く** | 証明できた事実 (添字が範囲内、除数が非ゼロ、分岐が到達不能) を使って実行時検査を **除去** する (ADR-019) |
| **P5. 信頼の範囲を明示** | `assume`/`believe_me`、FFI 宣言の述語、SMT ソルバ自体が信頼基盤。CirkaLang では、ライブラリだけが書ける信頼する仕様 `trusted` (v0.0.5、ADR-091) とプリミティブ (`prim`) がこれに当たる。`cirka check --report` で仮定の一覧を出す (Lean の `sorry` 数に相当) |

## 2. 取り込む機能と時期

| 機能 | aCHC | CirkaLang プロトタイプ | CirkaLang v0.1.0〜 |
|------|------|------------------------|--------------------|
| **量的型理論 (0/1/ω)** | 多重度 `%0`/`%1`/`ω` (型の消去・線形性のみ) | ◎ v0.0.1 から型検査の基礎 | 同左 |
| **依存型** | ○ H5/H6: GADTs・型族・DataKinds と `foreach` (シングルトンへ脱糖) (FEAT-0140〜0144, 0150) | ◎ v0.0.1 から (QTT。最初は `Vect` 程度に限定)、v0.0.4 で証明に本格利用 | 同左 |
| **全域性・終了性** | ○ H6 (FEAT-0153) | ◎ v0.0.4 | 同左 |
| **等式証明 (`=`, `rewrite`)** | △ H6: `:~:` と反映 (reflection) | ◎ v0.0.4 | 同左 |
| **部分集合型 (洗練型) + SMT** | ○ H6: Liquid Haskell 互換注釈 + `.chs` の洗練型 (FEAT-0151) | ◎ v0.0.4 | 同左 |
| **契約 (requires/ensures/invariant)** | ○ H6 (FEAT-0152) | ○ v0.0.4 | 同左 |
| **証明による検査除去** | ○ H6 (FEAT-0154、共通基盤を共有) | ○ v0.0.4 | 同左 |
| **ケイパビリティ** | ○ H7 (FEAT-0160) | ○ v0.0.7 | 効果システムに統合 |
| **効果システム (Koka 風)** | △ H7: `Eff es a` モナド (FEAT-0161) | △ v0.0.7 で試作 | 採否を決定 |
| **セッション型** | △ H7 (FEAT-0163) | △ v0.0.7 (ライブラリ + 双対性検査) | 組み込みを検討 |
| **対話的証明 (タクティク)** | × | × | 様子見 (Lean への書き出しなどを検討) |

◎ 本格対応 / ○ 対応 / △ 限定・試作 / × 対応しない

**理由の要点**:

- 依存型と全域性は、型検査器の土台から作らないと後付けが難しい。CirkaLang は v0.0.1 から QTT の型検査器を持つので (ADR-023)、v0.0.4 で証明機能を足すのは型検査器の延長で済む。
- 一方で優先順位を守るため、証明を本格的に使うのは性能・メモリ安全の版 (v0.0.1–v0.0.3) の後とする。
- aCHC で依存型や検証を作ると Haskell の型システムの上限に縛られ、CirkaLang で作り直しになる。aCHC での検証は「既存の Haskell コードに注釈を書く」場合の参考実装にとどめる。

## 3. 依存型と証明 (CirkaLang v0.0.4)

### 3.1 全域性

```
total
length : List a -> Nat
length []        = 0
length (_ :: xs) = S (length xs)

-- 構造的再帰でない場合は尺度を示す
total
gcd : (a, b : Nat) -> Nat
gcd a 0 = a
gcd a b = gcd b (a `mod` b)  decreasing b
```

- 関数は `total` (網羅的かつ停止) / `covering` (網羅的) / `partial` を区別する。既定は `covering`。
- **型の中で使う関数・証明として使う関数は `total` 必須**。`partial` な関数の結果は証明に使えない。
- 停止性は構造的再帰と size-change 原理で自動判定し、判定できなければ `decreasing` で尺度を示す (E0502)。
- 確定した規則は [spec-v0.0.4.md](cirkalang/spec-v0.0.4.md) §1。全域性は推論され、`total` は検査の要求である。
  判定は型検査の後の TT に対して `cirkalang-check` が行い、必要な関数 (`total` と宣言した関数・型の中の関数) から辿れる関数だけを調べる。
  トレイトのメソッドは既知のインスタンスまで辿り、尺度の証明義務は Z3 で決める (`Int` / `Nat` の引数は尺度として自動で試す)。
- 変数の組への `match` (`match (xs, ys) { … }`、legacy の `case (xs, ys) of`) は、その変数を引数とする節と同じ多列の照合になる
  ([12-cirkalang.md](12-cirkalang.md) §9.1 の設計判断 19、FEAT-0305)。size-change 原理と尺度はその変数自身の分解と条件を見る
  (`vzip` は `total` を通り、`(_, 0)` の後の選択肢では `b /= 0` が尺度の条件になる)。`partial` な関数では `match` の欠けた
  場合も節と同じく `panic` する (型と消去される値の中を除く。設計判断 20)。

### 3.2 等式と証明

```
appendNilRight : (xs : List a) -> xs ++ [] = xs
appendNilRight []        = Refl
appendNilRight (x :: xs) = rewrite appendNilRight xs in Refl
```

- 命題等価 `=`、`Refl`、`rewrite`、`with` 抽象、`Dec`、`So`、`Void` を `core` に置く。
- 証明は通常の関数として書き、多重度 0 で使えば実行時に消える。
- 確定した規則は [spec-v0.0.4.md](cirkalang/spec-v0.0.4.md) §2。`x = y` は Prelude の `Equal x y`、`rewrite` はプリミティブ `primRewrite` に展開され実行時には本体だけが残る。
  結果が等式か `Void` の関数は証明であり全域でなければならない (E0506)。証明の有無で `-O2` の MIR が同一であることをテストで確かめる。
- **消去される値も全域でなければならない** (BUG-0033、E0507)。多重度 0 の引数・`let 0` の値は実行されないので、そこで `panic` や全域でない関数を使うと
  偽の等式を「示し」、`primRewrite` で `Int` を `String` として読めてしまう (GC のない実行時表現ではメモリ安全の違反になる)。
  消去される値 (型を除く) で使う大域の関数とトレイトの実装は全域性を問い、実行時に束縛した関数・制約で受け取った実装は適用できない。
  実行時の `let` の値は実行されるので (`panic` なら変換の前に止まる) 全域でなくてよい。規則は spec-v0.0.4.md §2.4。

### 3.3 部分集合型 (洗練型) と SMT

```
Pos : Type
Pos = {n : Int | n > 0}

safeDiv : Int -> {d : Int | d /= 0} -> Int

index : (xs : Array a) -> {i : Nat | i < length xs} -> a      -- 境界検査なしでコンパイルできる

-- 一意配列: 長さは書き込みで変わらない
write : (1 arr : Unique (Array a)) -> {i : Nat | i < length arr} -> a
     -> {r : Unique (Array a) | length r = length arr}
```

- `{x : A | p}` は「値 `x : A` と、**多重度 0 の証明** `p x`」の組 (Σ 型) として扱う。実行時は `A` と同じ表現。
- 値を部分集合型に渡すときの証明義務は、まず型検査器の正規化で試し、残りを **SMT (Z3) に問い合わせて自動的に解く**。
  述語の論理は SMT で決定可能な断片 (線形整数算術・真偽値・等号・未解釈関数・`total` な関数の展開) に限る。
- SMT で解けない場合は、利用者が証明項を書く (`{x : A | p}` に `(x ** proof)` を渡す)。
- 失敗時は反例 (Z3 のモデル) をソース上の変数名で表示する (E0501)。資源の上限などで決まらなければ警告 W0503 + 手動証明の案内。
- 所有権との統合: 一意な値には別名がないので、「消費前の値」と「返ってきた値」の関係を素直に述べられる (Flux / Verus と同じ発想)。
- 確定した規則は [spec-v0.0.4.md](cirkalang/spec-v0.0.4.md) §3。`{x : A | p}` は `A` に簡約される型 `subsetOf A p` で、Σ 型の組にはしない
  (変換が要らず、値の表現が同じ)。型検査器が照合の位置に印 `primRefine` を付け、`cirkalang-check` が経路の条件と仮定のもとで評価・Z3 で示す。
  手動の証明は、結果が `{u : () | P}` の全域な関数 (帰納法)・`So`・等式の証明を仮定として渡して行う。線形の型の部分集合型と高階の位置は v0.0.4 では扱わない。

### 3.4 契約

```
binarySearch : (arr : Ref r (Array Int)) -> (key : Int) -> Borrow r (Maybe Nat)
  requires sorted arr
  ensures  \res => case res of
             Just i  => i < length arr && arr ! i == key
             Nothing => not (elem key arr)

data Range : Type where
  MkRange : (lo, hi : Int) -> Range
  invariant lo <= hi
```

- `requires` は引数の部分集合型、`ensures` は結果の部分集合型、`invariant` は構築子の引数の部分集合型に脱糖する。
- 確定した規則は [spec-v0.0.4.md](cirkalang/spec-v0.0.4.md) §4。脱糖は構文解析で行い、`requires` は最後の明示的な引数、`invariant` は最後のフィールドを絞る。
  `check` は示せなかった義務の印 `primRefine` を `checkContract` (Prelude) に置き換えて実行時に検査する。
- 構成子の `invariant` (フィールドの部分集合型) は、値を構成子で分解した所だけでなく、分解していない値の射影についても仮定する
  (v0.0.6、spec-v0.0.6.md §5.3。文字列のビューの長さが負でないことなど)。
- v0.1.0 の v2 構文 ([12-cirkalang.md](12-cirkalang.md) §9.1) では、契約を関数の頭と構築子に括弧で書く: `requires (p)`・
  `ensures (r => q)`・`invariant (p)`。`ensures (r => q)` の `r` は結果を名付け、legacy の `ensures \r => q` と同じ AST になる
  (`ensures (\r => q)` や結果の関数 `ensures (isSorted)` もそのまま書ける。FEAT-0305、§9.1 の設計判断 23)。`ensures` と
  `invariant` の脱糖と検査は legacy と共通で、`requires` は関数全体の事前条件になる (次の項目)。上の例は v2 では次のとおり
  (型変数 `r` は角括弧で宣言する。§9.1 の設計判断 21)。

  ```
  fn binarySearch[implicit r : Region](arr : Ref r (Array Int), key : Int) -> Borrow r (Maybe Nat)
    requires (sorted arr)
    ensures (res => match res {
      Just i => i < length arr && arr ! i == key;
      Nothing => not (elem key arr)
    });

  data Range -> Type {
    MkRange : (lo : Int) -> (hi : Int) -> Range invariant (lo <= hi)
  }
  ```
- **事前条件** (v2 の `requires`、FEAT-0305、ADR-156、§9.1 の設計判断 25): `requires (p)` は最後の引数を絞らず、関数の型に
  消去される暗黙の仮引数 `{0 requires$ : {u$ : () | p}}` を加える。置き場所は `p` が名を挙げる最後の仮引数の後 (角括弧より前
  には置かない。仮引数のない関数では唯一の仮引数)。
  - 推敲器は、多重度 0 で型が `()` の洗練 (`{u : () | p}`) の暗黙の引数を推論せず、そこに達する適用ごとに `()` を印
    `primRefine` 付きで渡す (印の場所は、適用の頭が宣言した型にその仮引数を持つ名前の関数なら、その名を持つ)。`p` はその
    適用で部分集合型の義務と同じく (評価または Z3 で、経路の条件と仮定のもとで) 示され、本体は束縛子の洗練として `p` を仮定
    する。完全な呼び出し・名を挙げる仮引数までの部分適用 (`map (clamp lo hi) xs`)・仮引数のない関数の各使用が義務を持つ。
    名を挙げる仮引数を渡さない関数の値は型エラーで、ラムダに書く。事前条件の違う関数も別の型 (単一化は事前条件を `()` に
    簡約して比べず、述語を単一化する。`[weak, strong]` は E1200)。規則は型で決まり構文によらない (legacy で同じ型を書いても、
    legacy のモジュールから v2 の関数を呼んでも同じ)。
  - 証明は消去されるので、`off` と、すべて示せた `verify` では `requires` のない同じプログラムと同じ MIR・LLVM IR になる。
    `check` では示せなかった事前条件を呼び出しの前に検査する: 適用を正格な `let pre$ = checkContract {()} p msg () in …` で
    包む (証明の引数は lowering で消えるので、その場の `checkContract` では検査されない)。違反すると「contract violated in
    `caller`: precondition of `f`: p」で止まる。
  - 診断はコードを変えずに事前条件を名で示す (E0501「the precondition of `Main.clamp` does not hold: `5 <= 1`」、W0507・W0503
    も同じ)。関数を名で適用しないとき (`id clamp 5 1 3`・局所の関数) は述語で示す (「the precondition `5 <= 1` does not hold」)。
  - 実行時の検査は呼び出し側の多重度 0 の変数を実行時に使えない: そうなる述語は E0501 (「… cannot be checked at run time: it
    uses the erased `m`」。以前は lowering の内部エラー。洗練型の値の検査も同じ)。消去される値で枝を選ぶ (`if`・枝が 2 つ以上の
    `match`) のも使うことになる (枝 1 つの分解は使わない)。述語の中の印 (`requires (g m x > 0)` の `g` の事前条件) は、外側の
    述語が実行時に検査される所でだけ、それとともに検査する。消去される位置の値は検査ごと落ちる (BUG-0075)。
  - `trait` のメソッド・`effect` の操作・`main` の `requires` は E1008。legacy の `requires` は最後の明示的な引数を絞るまま。
- `--contracts`:

| モード | 動作 | 実行時コスト |
|--------|------|--------------|
| `verify` (既定) | 静的に証明する (SMT + 手動)。証明できなければコンパイルエラー | なし |
| `check` | 静的に証明できなかった契約を実行時アサーションにし、コンパイルは通す (開発中・debug 向け) | 未証明の契約のみ |
| `off` | 契約を無視する (証明もしない) | なし |

### 3.5 証明による実行時検査の除去

- 配列の添字・除算・`unreachable` な分岐について、証明済みの事実を Core に注釈し、MIR で境界検査なしのアクセス・`unreachable` に変換する。
- 証明がない場合は従来どおり実行時検査が残る (安全側)。
- 確定した規則は [spec-v0.0.4.md](cirkalang/spec-v0.0.4.md) §5。証明に頼る演算は部分集合型の引数を持つライブラリ関数 (`Data.Array.index`・`divNZ`・`modNZ`・`unreachable`) の中だけにあり、
  `--contracts=off` ではそれらも検査のある演算に戻る。
- 一意な配列 (`LType`) は部分集合型を持てないので、大きさを型の添字に持つ一意な配列 `Sized n a` で添字を示して検査なしに読み書きする
  (v0.0.6、spec-v0.0.6.md §5.1、ADR-100)。文字列のビューは不変条件から添字を示す (§5.2)。

## 4. ケイパビリティ・効果・セッション型 (CirkaLang v0.0.7)

### 4.1 ケイパビリティ

```
readFile : (0 fs : Cap FileSystem) -> String -> IO (Result IOError String)

main : Cap FileSystem -> Cap Network -> IO ()
```

- 能力トークンで、関数がどの種類の副作用 (ファイル・ネットワーク・時刻・乱数・プロセス・環境変数) を使うかを型に表す。
  確定した規則は [spec-v0.0.7.md](cirkalang/spec-v0.0.7.md) §1 (FEAT-0260、ADR-103)。
- 能力 `Cap k` は構成子を持たず、`main` とテストの引数としてだけ得られる。共有でき (線形でない)、標準ライブラリは多重度 0 で取るので実行時に何も残らない。
  当初案の線形なトークン (操作ごとに能力を返す) は、安全性が同じで書き方が重いので採らなかった。
- 能力を取らない生の IO プリミティブは `std` の外に公開しない (`private extern`)。利用者が書く `extern` ブロックは信頼の境界 (Rust の `unsafe` に当たる) である。
- 偽の資源を使うテストは、能力を効果の証拠として扱う効果のハンドラ (§4.2、FEAT-0261) で書く。

### 4.2 効果システム (試作)

```
effect State (s : Type) where
  get : s
  put : s -> ()

counter : Has (State Int) es => Eff es Int
```

- 効果の計算 `Eff es a` の行 `es` は効果の型のリストで、行の多相は行の変数と所属の制約 `Has e es` で表す (Koka の `<state<int>|e>` に当たる)。
  効果はハンドラ (操作の実装の組) の型で、`effect` 宣言がその型と操作を作る。確定した規則は [spec-v0.0.7.md](cirkalang/spec-v0.0.7.md) §2 (FEAT-0261、ADR-104)。
- ハンドラは evidence passing でコンパイルし、末尾再開形 (tail-resumptive) の操作は、ハンドラが分かる所では通常の関数呼び出しと同じコストにする
  (共通 Core の特殊化。06-ir.md)。継続を捕捉する一般のハンドラは v0.0.7 では扱わず、Koka の実装 (Perceus と相性が良い) を参考に v0.1.0 で評価する。
- 能力は効果の本物のハンドラを作るときに要る。効果を使うコードには能力を渡さず、テストでは偽のハンドラを置く (spec-v0.0.7.md §2.6)。
- 試作の結果で、v0.1.0 で効果システムを標準にするかを決める。

### 4.3 セッション型

```
proto : Session
proto = Send Int (Recv Bool End)

send  : Send a => (1 c : Channel (Send a s)) -> a -> IO1 (Channel s)
recv  : (1 c : Channel (Recv a s)) -> IO1 (a, Channel s)
close : (1 c : Channel End) -> IO ()
```

依存型でプロトコルを型の中で使う値 (`Session`) として書き、相手のプロトコル `dual s` は型の中で評価される全域な関数で計算する。
チャネルの端点は `LType` で、`Drop` を `Channel End` にだけ持つので、プロトコルにない操作・端点の二重の使用・途中での放棄・双対でない相手は型エラーになる。
v0.0.7 はライブラリ `Std.Session` として試作した (spec-v0.0.7.md §3、ADR-106)。ループは `Rec` / `Var` (de Bruijn 添字) で書く。

## 5. aCHC での検証 (後期 H6、FEAT-0151〜0154)

CirkaLang v0.0.4 で評価した検証機能を aCHC に取り込む (詳細は [14-achc-advanced.md](14-achc-advanced.md) §3)。
Liquid Haskell 互換の `{-@ @-}` 注釈 (Haskell としてはコメントなので `.hs` に書いても GHC でコンパイルできる) を共通基盤の `cirka-smt` で検証する。
TypeScript の `--checkJs` に相当する。`.chs` では洗練型・契約を構文として書ける (`.ts` の型注釈に相当)。

```haskell
{-@ safeDiv :: Int -> {d:Int | d /= 0} -> Int @-}
safeDiv :: Int -> Int -> Int
safeDiv n d = n `div` d
```

## 6. 実装の配置

| 部分 | クレート | 共有 |
|------|----------|------|
| SMT-LIB2 生成・Z3 呼び出し・キャッシュ・反例 | `cirka-smt` | 共通基盤 (両試作) |
| 全域性・終了性・証明義務の生成 | `cirkalang-check` | CirkaLang |
| 証明済み事実による検査除去 | `cirka-core` (注釈) / `cirka-mir` (変換) | 共通基盤 |
| Liquid 互換注釈・洗練型・契約 | `achc-*` (後期 H6) | aCHC |

外部ソルバのパスは `CIRKA_Z3`。

**問い合わせの答えは機械の速さ・負荷によらない (ADR-130、BUG-0040)。** Z3 の論理ごとの既定の戦略 (非線形整数算術の QF_NIA など) は、
一つのソルバを壁時計の時間で区切って試し (`try_for`)、間に合わなければ別のソルバに切り替える。そのため負荷が高いと反例 (モデル) が変わり、
普段は決まる問い合わせが決まらない (`unknown`) こともあった。

- 問い合わせの台本は `(push)` で始め、Z3 を増分モードにする。答えは SMT コアが出し、時間で切り替わる戦略を通らない。テストの全問い合わせ
  (415 件) で既定の戦略と同じ答え (有効・無効) になり、最も遅いものも 1.90 秒から 0.18 秒になった。
- ソルバは **資源の上限** (`CIRKA_VERIFY_RLIMIT`、Z3 の `rlimit`。既定 500000 で Z3 のおよそ 10 秒分) で諦める。同じ Z3・同じ問い合わせ・
  同じ上限なら、答え (証明・反例・決まらない) は常に同じ。壁時計のタイムアウト (`CIRKA_VERIFY_TIMEOUT`、既定 60 秒) は異常に遅いときの
  安全弁として上限より十分大きくする。
- 決まらなかった理由 (資源の上限・タイムアウト・Z3 の不完全性) を W0503 などの注に出す。資源の上限に達したかは、台本の最後に
  尋ねる使った資源の量 (`(get-info :rlimit)`) で決める (Z3 は上限に達すると、表明の誤り・`unknown`・理由 `canceled` のどれかで報告する)。
  答えの前に Z3 が誤りを報告したときの `sat` は、表明が欠けたモデルかもしれないので反例にしない。
- キャッシュの鍵は台本全体なので、ソルバの使い方を変えると以前の答えは使われない。資源の上限は鍵に含めない
  (決まった答えは上限によらず、決まらない答えはキャッシュしない)。

## 7. 性能への影響のまとめ

| 機能 | 実行時 | コンパイル時 |
|------|--------|--------------|
| 依存型・証明・部分集合型 | なし (消去)。証明済みの検査は削除されむしろ速くなる | 型検査の正規化、証明義務がある場合のみ SMT (キャッシュ) |
| 契約 `verify` / `off` | なし | 同上 |
| 契約 `check` | 未証明の契約のみアサーション | 小 |
| 全域性検査 | なし | 小 |
| ケイパビリティ | なし (ゼロサイズ型) | なし |
| 効果型 (末尾再開形) | 関数呼び出しと同等 | 効果推論 |
| セッション型 | 操作ごとにチャネルの送受信 1 回 (状態は型のみ) | プロトコルの評価 (`dual` など) |
