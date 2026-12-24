# FEAT-1035: 共通 MIR の高速なバイトコード VM とストリーミング I/O

- 状態: in-progress
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P1
- 依存: FEAT-0307
- 設計: [06-ir.md](../../design/06-ir.md), [05-runtime.md](../../design/05-runtime.md), [08-ffi.md](../../design/08-ffi.md)

## 概要

ビルド (LLVM IR の生成・clang・リンク) をせずにプログラムを速く実行できるように、共通 MIR を平らなバイトコードに変えて実行する VM を
加える。CirkaLang (`cirka`) と aCHC (`achc`) の両方が使う (ビルドなしの実行と REPL は FEAT-0309)。

いまの参照インタプリタ `cirka_mir::interp` (`crates/cirka-mir/src/interp.rs`) はネイティブのランタイムと意味を合わせてあり、解放後の
使用・二重解放・リーク・確保数を検査する。ただし次の制約がある:

1. 構造体の木を直接たどって解釈するので、ループが遅い。
2. 標準出力をためてから出すので、対話的なプログラムに使えない。
3. `cirka` / `achc` から呼べない (`cirka-mir interp` だけが使う)。
4. 実行のたびに Prelude・`Std` を推敲し直す (FEAT-0309 のモジュールのキャッシュで扱う)。

フロントエンドごとに別のインタプリタを作るのではなく、共通 MIR の上に 2 つの層 (速いバイトコード VM と、厳密に検査する参照
インタプリタ) を置く。共通基盤はフロントエンドに依存させない (AGENTS.md §1 の原則 6)。

追加の要求 (Antigravity、2026-12-20) による。実装は Phase 1-4 (FEAT-0307) のレビューと main へのマージの後の Phase 2A で行う。

## 作業内容

- [ ] MIR からバイトコードへの変換と VM (`crates/cirka-mir/src/vm.rs`、または新しいクレート `cirka-vm`。外部クレートは使わない)
  - LLVM IR の生成・clang・リンカを通さず、MIR を 1 ms 未満で小さなバイトコードの列に変えて、そのまま実行する
  - 参照インタプリタと同じオブジェクトの表現・Perceus の参照カウント・クロージャとサンク・例外のアンワインドの意味を共有する
  - 平らな命令列のディスパッチと数値のレジスタ化で、参照インタプリタの 10 倍以上の速さを目指す
- [ ] ストリーミング I/O とランタイムの外部関数
  - `stdout` / `stderr` / `stdin` を逐次つなぐ (対話的なプログラムと REPL のため)
  - `Std.Fs`・`Std.Env`・`Std.Time`・`Std.Random`・`Std.Process`・`Std.Net` などのランタイムの `extern` を VM から直接呼ぶ
- [ ] 動的な C FFI の呼び出し (`dlopen` / `dlsym` の基本の経路)
  - C の標準関数などの基本的な `extern "C"` を、ビルドせずに呼ぶ
  - 扱わないシグネチャは、ネイティブのビルドを案内する診断にする
  - 将来の `--jit` の余地を設計に残す (このチケットでは作らない)
- [ ] 2 つのモードの切り替え
  - 速いモード (既定): バイトコード VM
  - 厳密な検査のモード (`--interp=safe`): 参照インタプリタで、解放後の使用・二重解放・リーク・確保数を検査する

## 受け入れ条件

- [ ] `tests/mir/` のすべてのテストで、バイトコード VM が参照インタプリタ・ネイティブの実行と同じ出力と終了コードを返す
- [ ] 参照インタプリタと比べた性能を、ループ・再帰・データ構造の 3 題材以上で、各 3 回以上の中央値で計測し、大きく速くなることと、
  MIR の実行部分の起動時間が 50 ms 未満であることをこのチケットに記録する
- [ ] `CIRKA_LEAK_CHECK=1` に当たるリークの検出とメモリ安全の検査が動き、`tests/workspace.rs` の `dependency_direction` を満たす
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 起票のときに気づいた点 (Phase 2A の設計で確かめる):
  - 新しいクレートを作るなら、[01-architecture.md](../../design/01-architecture.md) のクレートの一覧と依存の向き
    (`tests/workspace.rs` の `dependency_direction`) に加える。
  - `unsafe` はランタイムと FFI の境界に限り、すべてに `// SAFETY:` を書く (AGENTS.md §8)。`dlsym` で得た関数の呼び出しもここに入る。
  - 外部クレート (libffi など) を使わないので、動的な FFI で扱うシグネチャ (整数・ポインタ・浮動小数点の引数の数と並び) を限り、
    その範囲を仕様に書く。
  - 計測はすべて Docker のコンテナの中で行う。
- P2A-VM1 (バイトコードの変換と VM の核、2026-12-24):
  - 変換は `crates/cirka-mir/src/bytecode.rs`、実行は `crates/cirka-mir/src/vm.rs` (`interp` の子のモジュール、公開名は
    `cirka_mir::vm`)。新しいクレートは作らない (ADR-180)。設計は [06-ir.md](../../design/06-ir.md) §2.6、ADR-180〜182。
  - VM はインタプリタの機械 (ヒープ・オブジェクト・RC・eval/apply・サンク・例外と後始末・ランタイムの関数) を共有し、
    関数の本体の実行だけを置き換える。確保・解放・再利用の回数と出力はインタプリタと同じになる。解放した枠は再利用する。
  - 入口は `cirka_mir::vm::run` / `run_with_args` と `cirka-mir vm foo.mir`。テストは `tests/mir.rs` の `mir_run_vm`
    (run・perceus のすべてをインタプリタと比べる。`skip-backend: interp` は参照がないので飛ばす) と、`bytecode.rs`・`vm.rs` の
    単体テスト。
  - 残り: ストリーミング I/O・`Std.*` の extern・`dlopen` の FFI・`fast` / `safe` の切り替え (P2A-VM2)、Docker での計測
    (P2A-VM3)。受け入れ条件の印は CI と計測の後に付ける。
