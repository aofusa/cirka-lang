# FEAT-0129: `Maybe`・`Either`・組の構造的な `Drop` / `Release`

- 状態: done
- トラック: aCHC
- マイルストーン: H3
- 優先度: P2
- 依存: FEAT-0122, FEAT-0130, FEAT-0145
- 設計: docs/design/03-type-system.md

## 概要

`Drop`・`Release` のインスタンスは閉じた型についてだけ探し (03 §3)、資源を中に持つ標準の型 (`Maybe`・`Either`・組) には
インスタンスがない。`extern` で NULL を返しうる関数の結果 `Nullable (OwnedPtr T)` (= `Maybe (OwnedPtr T)`、FEAT-0130) も同じで、
使わなければ E0302 になり、後で消費する値は例外の経路で守られずに W0305 になる (FEAT-0145。例: `tests/achc/run/h4/extern_file.chs`
の `open` は `fopen` の結果を `free` の 2 文の後で返すので W0305 が出る)。Rust の `Option<File>` のように、中身のインスタンスから
`Maybe`・`Either`・組の `Drop`・`Release` を導く。

## 作業内容

- [x] 設計: 文脈付きのインスタンス (`instance Release a => Release (Maybe a)` など) を RAII の挿入で使えるようにするか、型検査器が
      構造的に導くかを決める (辞書の作り方、`Drop` と `Release` が混ざる組 (`(Unique a, OwnedPtr T)` は `Release`)、再帰型)。
      03 §3 と ADR に書く
- [x] `Maybe`・`Either`・組の `Drop`・`Release`
- [x] W0305 の help の「インスタンスを与えよ」を、構造的に導けない型だけにする
- [x] `extern_file` の `open` の W0305 が消えることを確かめる (`.warn` を消す)

## 受け入れ条件

- [x] 使わない `Nullable (OwnedPtr T)` が `IO` の `do` の終わりで解放され、後で消費する値は例外の経路でも守られる (run テスト、リーク 0)
- [x] `Maybe (Unique a)` などメモリだけの値の扱いと生成コードは変わらない
- [x] テストを追加し `scripts/ci.sh` が通る

## メモ

FEAT-0145 の手順 10 (W0305) で見つけた。

- 設計 (ADR-140、03 §3.1・§8、08 §7.4): インスタンスは `Cirka.Ownership` のふつうの文脈付きのインスタンス (`Maybe`・`Either`・
  2 つ組・3 つ組) で、解決に二つの規則を足す。`Release` のインスタンスがなく `Drop` が解ける型は `releaseByDrop` で `Release` を
  持ち (`(Unique a, OwnedPtr T)`)、線形専用の型のインスタンスの文脈では閉じた共有の型の `Drop` を何もしない `dropShared` で解く
  (`(OwnedPtr T, Int)` の `Int`)。共有の型の線形の引数 (`Int`・`Maybe Int`) は従来どおり E0302。組の `Release` は前の成分の解放が
  投げても後の成分を解放する (`Unsafe.Ownership.finalizeBoth`)。利用者の型のインスタンスは導かない (書けば同じく使える)。
- メモリだけの値は「`Unique` の値」から「`Drop` の辞書が `Cirka.Ownership` のインスタンスと共有の成分だけでできる値」に広げた
  (`linear::is_unique` → `Tc::drop_is_memory_only`)。利用者の `Drop` を持つ成分があれば資源として守る (`Maybe Conn`)。
  使わない `Maybe (Unique a)` は `drop` を挿入する (以前は E0302)。
- W0305 の help は、インスタンスの文脈をたどって、どちらのインスタンスもない線形専用の成分を挙げる
  (`give `Conn` a `Drop` or `Release` instance (`Maybe Conn` then has one)`)。
- 生成コード: 新旧のコンパイラで、所有権を使う run テスト 26 本の LLVM IR はインスタンスの通し番号 (ライブラリのインスタンスが
  8 個増えた分) を除いて同じ。`Maybe (Unique a)`・`(Unique a, Unique b)`・`Either (Unique a) (Unique b)` を後の文で消費する
  プログラムと使わない `Unique` の IR は完全に同じ。`extern_file` は `catch` のないプログラムなので守りは動作の実行だけになり、
  IR は同じで W0305 だけが消えた。
- テスト: run `h3/raii_structural` (使わない容器の解放の順序、`Drop` と `Release` の混在、共有の成分、成分の解放が投げる場合、
  後で消費する値の守り。リーク 0)・`h4/extern_nullable` (`fmemopen` の流れは閉じたときにだけバッファへ書くので、ブロックの終わりと
  例外の経路で `fclose` したことが見える。インタプリタでも同じ。W0305 の help)、fail/compile `structural_drop` (E0302・E0304)・
  `structural_release_shared` (`Release Int` がない)、typeck `ok/w0305_container` (利用者の容器の W0305 の help)。
