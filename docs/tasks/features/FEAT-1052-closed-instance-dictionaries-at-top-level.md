# FEAT-1052: 引数がすべて定数の文脈つきインスタンスの辞書を、使う所で毎回組み立てず、トップレベルに 1 つだけ置く

- 状態: todo
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P2
- 依存: なし (着手は U7a の後)
- 関連: BUG-0339, FEAT-1050
- 設計: [16-performance.md](../../design/16-performance.md)

## 概要

BUG-0339 の修正の後、CirkaLang の release の 271 本で Core → MIR が作るサンクは 551 個ある。そのうち 323 個が次の形をしている (BUG-0339 の残ったサンクの分類。診断の実行 a59i = 実行 52631732479)。

```
(let! (t (Prelude.List X) (Foreign.zeroedList$sN$w K)) (con Foreign.MkCArray (X) t))
```

出どころの見立ては次のとおり (まだ確かめていない)。

- `lib/cirkalang/core/Foreign.cirka` の `impl[many n : Int, erased a : _, Storable a] Storable (CArray n a)` の `fn zeroed() { MkCArray (zeroedList n) }` である。これは、引数のない (関数でない) メソッドである。
- 文脈つきのインスタンスなので、辞書は、使う所で `n` と `Storable a` の辞書から組み立てられる。
- `cirkalang-lower` の構築子の下ろし (`lazy_from`、`crates/cirkalang-lower/src/lib.rs` の 924 行から) は、辞書の関数でないメソッドを、わざと遅延の `let` に束縛する。辞書自身を使ってメソッドを定義できるようにするためである。
- そのため、辞書を組み立てるたびに、`zeroed` のサンクが 1 個できる。`zeroed` を使わない `peek` や `poke` でも作られる。辞書とメソッドのクロージャの確保も、そのたびに起きる。

| 関数 | 配列 | 辞書を組み立てる頻度 |
|---|---|---|
| `Vulkan.mapIO$io$f1`・`Vulkan.mapIO$io$f2` | `CChar` 256 | リストの要素ごと |
| `Vulkan.Sys` の `Storable` の `peek` の lambda | `CChar` 256 | `peek` ごと |
| `Main.main$init$lam*`・`Vulkan.open`・`Vulkan.runGpu` | `VkMemoryHeap` 16、`VkMemoryType` 32、`CFloat` 4 | 初期化ごと |
| `Gui.loopFrom`・`Gui.present`・`Vulkan.present`・`Main.oneRound` の lambda | `VkOffset3D` 2 | フレームごと |
| `Vulkan.candidates` | `CUInt` 2 | 候補ごと |

辞書のメソッドが遅延なのは設計どおりで、意味も深さも変わらない。この票は性能だけを扱う。フレームごとの道 (`present` の `VkOffset3D`) は、窓のアプリの毎フレームの確保に効く。

## 作業内容

- [ ] 見立てを確かめる: BUG-0339 の診断の枝 (`diag/p5-b0339-thunks`) で、サンクを受け取る構築子の名前 (`…$Dict` か) を出す
- [ ] 引数がすべて定数 (大域の辞書・リテラル・自由変数のない値) の、文脈つきのインスタンスの辞書の組み立てを、トップレベルの束縛 (静的な値か CAF) に 1 つだけ置き、使う所はそれを参照する。辞書の確保、メソッドのクロージャの確保、関数でないメソッドのサンクが、使うたびには起きなくなる
- [ ] 外に出すのは辞書に限る。一般の定数式を外に出す変換 (full laziness) はしない (大きな値を持ち続けるため)
- [ ] `zeroed` を作る所で先に評価する案は採らない (使わないゼロの列を毎回作ることになり、自分の辞書を使うメソッドでは意味も変わりうる)
- [ ] 設計 (16-performance.md) に書く

## 受け入れ条件

- [ ] フレームごとの道 (`Gui.present`・`Vulkan.present`) の確保の数を、直す前と後で記録する
- [ ] IR の門で、`MkCArray (zeroedList …)` のサンクが減り、サンクの増えるプログラムがない
- [ ] 辞書を共有しても意味が変わらないことの試験 (自分の辞書を使うメソッドを含む)
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 2026-12-29 BUG-0339 の残ったサンクの分類から起こした (レビューの決定で、バグではなく性能の票にした)。着手は U7a の後。麻雀の実測で効くと分かれば早める。
- 2026-12-30 BUG-0339 の分類 (BUG-0339 のメモ) で、main be8463cc の CirkaLang の release に残ったサンク 352 個のうち 334 個 (34 本) がこの票の類と分かった: `Storable (CArray n a)` の `zeroed` 332 個と、内側の辞書を受け取る入れ子の `CArray` の 2 個 (storable)。フレームごとの道 (`Gui.loopFrom`・`Vulkan.present`・`Gui.present`・`Main.oneRound`) には `VkOffset3D` 2 が 30 個 (15 本) ある。vulkan_spirv_file の IR (実行 52721521818) では、9 個とも使う所ごとに作る 5 欄の `Storable` の辞書の最後の欄に入り、一度も強制されずに辞書と一緒に解放される。
