# BUG-0330: MIR の入れ直しの試験が、bless の実行で期待出力を誤った値に書き換えて通る

- 状態: done
- 重大度: minor
- 発見箇所: レビュー (CI の実行 52134683076 と 52135303099 の比較、`tests/mir/run/dense_first_error`)
- 関連: FEAT-0328, FEAT-0020, FEAT-0021, 10-testing.md

## 現象

`tests/mir.rs` の `mir_perceus_roundtrip` と `mir_borrow_inference` は、手書きの MIR から dup・drop を外し、Perceus (と借用の推論) で入れ直したモジュールを `run_checked` で走らせる。
その標準出力は `.stdout` と `check_expect` で比べるが、`check_expect` は bless の実行 (`CIRKA_BLESS=1`) では食い違いがあるとファイルを書き換えて成功する。
そのため、入れ直したモジュールの誤った出力が期待出力になり、試験は緑になる。あとで `mir_run_native` が正しい値に書き戻すので、bless のパッチにも残らない。

`dense_first_error` の `shared_write` は両方の試験で食い違っていた (CI の実行 52134683076 で見つかった。試験の誤り)。それでも bless の実行 52135303099 では、両方の試験が 37/0 と 46/0 で通った。

## 再現手順

`dense_first_error.mir` の `shared_write` を 40894107 の前の形に戻し、`CIRKA_BLESS=1 cargo test -p cirka-integration --test mir` を走らせる。試験は通るが、`.stdout` は一時的に書き換わる。

## 期待される動作

入れ直したモジュールの実行は、bless の実行でも比べるだけにする。期待出力を書くのは、手書きのモジュールの実行と、Perceus の入力だけを持つ `tests/mir/perceus` の写しの試験だけにする。

## 原因

`run_checked` が、どの試験から呼ばれても `check_expect` (bless では書く) を使う。

## 修正

- [x] `run_checked` に、期待出力を書いてよいかの引数を足す。`mir_perceus_roundtrip` と `mir_borrow_inference` は比べるだけにする
- [x] 回帰テスト: bless を強制し、比べるだけの実行に誤った `.stdout` を与えると、失敗してファイルが変わらないこと
- [x] 10-testing.md の bless の説明に 1 行足す

## メモ

- 2026-12-27: 直るまで、bless の実行での mir の緑を証拠に使わない (レビューの指示)。
- 2026-12-27: 回帰テスト `roundtrip_copy_run_never_blesses_but_owner_run_does` は、bless を引数で強制する。環境変数 (`CIRKA_BLESS`) では強制しない。edition 2024 で `std::env::set_var` は `unsafe` であり、同じバイナリのテストは並列に走るので、ほかのテストまで bless になるため。
- 2026-12-27: コミットは fix/p4-bug0330 の 2 つ (修正と回帰テスト、設計書とチケット)。
