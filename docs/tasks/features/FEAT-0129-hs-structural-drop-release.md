# FEAT-0129: `Maybe`・`Either`・組の構造的な `Drop` / `Release`

- 状態: todo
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

- [ ] 設計: 文脈付きのインスタンス (`instance Release a => Release (Maybe a)` など) を RAII の挿入で使えるようにするか、型検査器が
      構造的に導くかを決める (辞書の作り方、`Drop` と `Release` が混ざる組 (`(Unique a, OwnedPtr T)` は `Release`)、再帰型)。
      03 §3 と ADR に書く
- [ ] `Maybe`・`Either`・組の `Drop`・`Release`
- [ ] W0305 の help の「インスタンスを与えよ」を、構造的に導けない型だけにする
- [ ] `extern_file` の `open` の W0305 が消えることを確かめる (`.warn` を消す)

## 受け入れ条件

- [ ] 使わない `Nullable (OwnedPtr T)` が `IO` の `do` の終わりで解放され、後で消費する値は例外の経路でも守られる (run テスト、リーク 0)
- [ ] `Maybe (Unique a)` などメモリだけの値の扱いと生成コードは変わらない
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

FEAT-0145 の手順 10 (W0305) で見つけた。
