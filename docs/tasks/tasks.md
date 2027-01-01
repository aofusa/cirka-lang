# タスク一覧

aCHC / CirkaLang のチケット一覧。運用ルールは [AGENTS.md](../../AGENTS.md) §5、
トラック・マイルストーン・版の対応と優先順位は [11-roadmap.md](../design/11-roadmap.md) を参照。

- トラック: **共通基盤** (両試作が共有するバックエンド・ランタイム) / **aCHC** (Haskell 拡張の試作) / **CirkaLang** (プロトタイプ v0.0.x) / **第二段階** (CirkaLang v0.1.0 以降)
- 状態: `todo` / `in-progress` / `done` / `blocked` / `wontfix`
- 優先度: `P0` (マイルストーン完了に必須) / `P1` (重要) / `P2` (後回し可) / `P3` (互換性の小さな残り。余裕があれば)
- チケットの状態を変えたら、この一覧も同じコミットで更新する。

## 進捗

| トラック | マイルストーン | 完了 / 全体 |
|---|---|---|
| 共通基盤 | M0 基盤整備 | 5 / 5 |
| 共通基盤 | M1 バックエンド基盤 | 7 / 7 |
| 共通基盤 | M2 Perceus | 3 / 3 |
| 共通基盤 | M3 共通 Core と Core→MIR | 4 / 4 |
| 共通基盤 | SX 共通基盤の拡張 (各トラックの必要に応じて) | 93 / 111 |
| aCHC | H1 Haskell 最小フロントエンド | 6 / 6 |
| aCHC | H2 Haskell 実用化 (スコープ縮小版) | 10 / 10 |
| aCHC | H3 所有権拡張 (.chs) | 10 / 10 |
| aCHC | H4 FFI 拡張と評価 | 2 / 2 |
| aCHC | H5 高度な型システム (CirkaLang v0.0.4 の後) | 12 / 14 |
| aCHC | H6 依存型と検証 (CirkaLang v0.0.4 の後) | 0 / 5 |
| aCHC | H7 効果・能力・セッション型 (CirkaLang v0.0.7 の後) | 0 / 5 |
| CirkaLang | CirkaLang v0.0.1 最小の正格言語・所有権・ネイティブ | 8 / 8 |
| CirkaLang | CirkaLang v0.0.2 実用 CUI | 7 / 7 |
| CirkaLang | CirkaLang v0.0.3 借用・リージョン・性能 | 5 / 5 |
| CirkaLang | CirkaLang v0.0.4 証明と検証 | 6 / 6 |
| CirkaLang | CirkaLang v0.0.5 並行性・サーバ・syscall | 5 / 5 |
| CirkaLang | CirkaLang v0.0.6 Vulkan compute・数値計算 | 8 / 8 |
| CirkaLang | CirkaLang v0.0.7 効果・能力・セッション型 | 4 / 4 |
| CirkaLang | CX 遠隔環境での GUI 検証 (任意) | 1 / 1 |
| 第二段階 | P2 第二段階 (CirkaLang v0.1.0 以降) | 34 / 49 |

## 共通基盤

### M0 基盤整備

| ID | タイトル | 状態 | 優先度 | 依存 |
|---|---|---|---|---|
| [FEAT-0001](features/FEAT-0001-cargo-workspace.md) | Cargo ワークスペースとクレート雛形 | done | P0 | - |
| [FEAT-0002](features/FEAT-0002-docker-dev-env.md) | Docker 開発環境と .env 読み込み | done | P0 | 0001 |
| [FEAT-0003](features/FEAT-0003-test-harness.md) | 統合テストハーネス | done | P0 | 0001 |
| [FEAT-0004](features/FEAT-0004-ci-scripts.md) | CI スクリプト | done | P1 | 0003 |
| [FEAT-0005](features/FEAT-0005-diagnostics.md) | 診断基盤 (cirka-diagnostics) | done | P0 | 0001 |

### M1 バックエンド基盤

| ID | タイトル | 状態 | 優先度 | 依存 |
|---|---|---|---|---|
| [FEAT-0010](features/FEAT-0010-mir-ir.md) | MIR の定義とテキスト形式 | done | P0 | 0005 |
| [FEAT-0011](features/FEAT-0011-mir-verifier.md) | MIR 所有権検証器 | done | P0 | 0010 |
| [FEAT-0012](features/FEAT-0012-mir-interp.md) | MIR インタプリタ | done | P0 | 0010 |
| [FEAT-0013](features/FEAT-0013-runtime-core.md) | ランタイム最小版 | done | P0 | 0001 |
| [FEAT-0014](features/FEAT-0014-llvm-codegen.md) | LLVM IR 生成とリンク | done | P0 | 0010, 0013 |
| [FEAT-0015](features/FEAT-0015-calls-closures-thunks.md) | 末尾呼び出し・クロージャ・サンク | done | P0 | 0014 |
| [FEAT-0016](features/FEAT-0016-m1-baseline-bench.md) | M1 ベースライン性能検証 | done | P1 | 0015, 0011, 0012 |

### M2 Perceus

| ID | タイトル | 状態 | 優先度 | 依存 |
|---|---|---|---|---|
| [FEAT-0020](features/FEAT-0020-perceus-insertion.md) | Perceus: dup/drop の自動挿入 | done | P0 | 0011 |
| [FEAT-0021](features/FEAT-0021-borrow-inference.md) | 借用推論 (borrowed parameters) | done | P1 | 0020 |
| [FEAT-0022](features/FEAT-0022-reuse-analysis.md) | drop 特殊化と再利用解析 (FBIP) | done | P0 | 0020 |

### M3 共通 Core と Core→MIR

| ID | タイトル | 状態 | 優先度 | 依存 |
|---|---|---|---|---|
| [FEAT-0030](features/FEAT-0030-core-ir.md) | 共通 Core IR と Core Lint | done | P0 | 0005 |
| [FEAT-0031](features/FEAT-0031-core-to-mir.md) | Core → MIR 変換 | done | P0 | 0030, 0015, 0020 |
| [FEAT-0032](features/FEAT-0032-driver-common.md) | 共通ドライバ (外部ツール・中間生成物・ダンプ) | done | P0 | 0014, 0003 |
| [FEAT-0033](features/FEAT-0033-core-simplifier.md) | Core 簡約器とインライン | done | P1 | 0030 |

### SX 共通基盤の拡張 (各トラックの必要に応じて)

| ID | タイトル | 状態 | 優先度 | 依存 |
|---|---|---|---|---|
| [FEAT-0040](features/FEAT-0040-unwinding.md) | 例外/パニックのアンワインド | done | P1 | 0031 |
| [FEAT-0041](features/FEAT-0041-core-optimizations.md) | Core 最適化の強化 | done | P0 | 0033 |
| [FEAT-0042](features/FEAT-0042-escape-analysis.md) | エスケープ解析とスタック割り当て | todo | P2 | 0041 |
| [FEAT-0043](features/FEAT-0043-benchmarks.md) | ベンチマーク集と性能レポート | done | P1 | 0016 |
| [FEAT-0044](features/FEAT-0044-debug-info.md) | DWARF デバッグ情報 | todo | P2 | 0032 |
| [FEAT-0045](features/FEAT-0045-concurrency-runtime.md) | 並行性ランタイム (スレッド・アトミック RC) | done | P1 | 0031 |
| [FEAT-0046](features/FEAT-0046-async-io-runtime.md) | 非同期 I/O ランタイム (epoll) | done | P1 | 0045 |
| [FEAT-0047](features/FEAT-0047-ffi-abi.md) | FFI ABI の完成 (構造体・共用体・可変長引数・コールバック) | done | P1 | 0031 |
| [FEAT-0048](features/FEAT-0048-bindgen.md) | bindgen (libclang による C ヘッダ取り込み) | done | P1 | 0047 |
| [FEAT-0049](features/FEAT-0049-region-arena.md) | リージョン用アリーナのランタイム | done | P2 | 0031 |
| [FEAT-0050](features/FEAT-0050-smt-infra.md) | SMT 連携基盤 (cirka-smt) | done | P1 | 0005 |
| [FEAT-0051](features/FEAT-0051-allocator-tuning.md) | アロケータの改善 | todo | P2 | 0043 |
| [FEAT-0052](features/FEAT-0052-remote-scripts.md) | 遠隔検証スクリプト (scripts/remote.sh) | done | P2 | 0002 |
| [FEAT-0053](features/FEAT-0053-target-macos.md) | macOS ターゲットへの移植 | done | P2 | 0052, 0045 |
| [FEAT-0054](features/FEAT-0054-target-windows.md) | Windows ターゲットへの移植 | done | P2 | 0052, 0045 |
| [FEAT-0055](features/FEAT-0055-list-fusion.md) | リスト融合 (foldr/build) | todo | P2 | 0112 |
| [FEAT-0056](features/FEAT-0056-ww-call-by-value-local.md) | worker/wrapper の拡張 (値渡しの引数・局所関数) | done | P1 | 0041 |
| [FEAT-0057](features/FEAT-0057-io-result-unboxing.md) | IO の結果の unboxing (bind を通る値の箱を消す) | done | P2 | BUG-0011 |
| [FEAT-0058](features/FEAT-0058-llvm-optimization-hints.md) | 最適化のヒントを LLVM の属性・メタデータまで運ぶ | done | P1 | 0014, 0021, 0022 |
| [FEAT-0059](features/FEAT-0059-array-element-specialization.md) | 配列要素の単相化 (UElem の特殊化) | done | P1 | 0041, 0056 |
| [FEAT-0060](features/FEAT-0060-runtime-lto.md) | ランタイムの高速経路のインライン化 (bitcode と LTO) | todo | P2 | 0014, 0051 |
| [FEAT-0061](features/FEAT-0061-core-cse-specconstr.md) | 共通部分式除去・ループ不変式の移動・SpecConstr とゼロコストの回帰テスト | done | P1 | 0041 |
| [FEAT-0062](features/FEAT-0062-mir-uniqueness-attrs.md) | 一意性と再利用トークンを MIR の型で区別し引数に nonnull / noalias / readonly を付ける | todo | P2 | 0058 |
| [FEAT-0063](features/FEAT-0063-numeric-loop-codegen.md) | 数値ループの生成コード (libm の組み込み関数・一意性検査のインライン化・要素の TBAA・冗長な一意性検査の除去) | done | P1 | 0058 |
| [FEAT-0064](features/FEAT-0064-fannkuch-unique-arrays.md) | fannkuch-redux の一意な配列版と、読み出しの組・累積引数の箱の除去 | done | P1 | 0041, 0123 |
| [FEAT-0065](features/FEAT-0065-multi-value-returns.md) | 複数の値の返却 (組の結果の CPR) | done | P1 | 0041, 0056 |
| [FEAT-0066](features/FEAT-0066-array-sort-strict-loops.md) | array-sort の差の調査 (要素の箱・ループの force・自己末尾呼び出しのループ化) | done | P1 | 0056, 0063, 0065 |
| [FEAT-0067](features/FEAT-0067-unique-loop-specialization.md) | 一意な配列のループの特殊化 (ループの入口の一意性検査の除去) | done | P1 | 0063, 0066 |
| [FEAT-0068](features/FEAT-0068-array-creation-cost.md) | 配列の作成のコスト (遅い段階の worker/wrapper・`newArray` の初期化の省略・`calloc`) | done | P1 | 0056, 0123 |
| [FEAT-0069](features/FEAT-0069-loop-bounds-check-versioning.md) | ループの境界検査の入口への移動 (帰納的な前提条件によるループのバージョニング) | done | P1 | 0063, 0067 |
| [FEAT-0070](features/FEAT-0070-enter-unique-loops-directly.md) | ループの入口で一意性を確かめ、特殊化した関数へ直接入る | done | P1 | 0067, 0069 |
| [FEAT-0071](features/FEAT-0071-loop-breakers.md) | 相互再帰のループ破りを選び、残りの関数をインライン化する | done | P1 | 0067, 0069 |
| [FEAT-0072](features/FEAT-0072-internal-linkage-and-o3.md) | 生成する関数を internal にし、リリースの LLVM を -O3 にする | done | P1 | 0070, 0071 |
| [FEAT-0073](features/FEAT-0073-cold-copies-of-specialized-loops.md) | 冷たい経路に特殊化した関数の写しを持たせ、ループの入口に定数を伝える | done | P1 | 0070, 0072 |
| [FEAT-0074](features/FEAT-0074-case-of-strict-let-of-comparison.md) | 比較の結果を束縛してから分岐する Core を case-of-case にかける | done | P1 | 0013 |
| [FEAT-0075](features/FEAT-0075-value-only-loop-parameters.md) | ループが読むだけの配列の引数を、入口で値と確かめて反復ごとの force をなくす | done | P1 | 0067, 0070, 0073 |
| [FEAT-0076](features/FEAT-0076-kept-parameters-across-calls.md) | 配列をそのまま返す関数の呼び出しをまたいで一意性の事実を運ぶ | done | P1 | 0067, 0070, 0075, 0077 |
| [FEAT-0077](features/FEAT-0077-strictness-through-newtypes.md) | 正格性解析が newtype のコンストラクタを素通しする | done | P1 | 0112 |
| [FEAT-0078](features/FEAT-0078-unboxed-values-in-speculation.md) | 評価済みの引数の判定で unboxed の値を値として数える | done | P1 | 0056, 0068 |
| [FEAT-0079](features/FEAT-0079-boxes-in-string-loops.md) | 文字列処理のループの箱の除去 (多相の静的引数・積型の worker/wrapper・腕をまたぐ再利用) | done | P1 | 0022, 0056, 0061, 0066 |
| [FEAT-0080](features/FEAT-0080-join-points.md) | Core の結合点 (join point) | todo | P2 | 0079 |
| [FEAT-0081](features/FEAT-0081-cpr-single-boxed-result.md) | 箱入りの値 1 つだけを返す積の結果の分解 | done | P2 | 0065, 0220 |
| [FEAT-0082](features/FEAT-0082-cl-cli-grep-line-allocs.md) | 行ごとの畳み込みの確保の除去 (cli-grep) | done | P2 | 0223 |
| [FEAT-0083](features/FEAT-0083-cheap-speculation-of-lazy-bindings.md) | 安価で失敗しない遅延束縛の先行評価 (サンクの除去) | done | P1 | 0056, 0061 |
| [FEAT-0084](features/FEAT-0084-tsan-in-docker-ci.md) | Docker の CI で ThreadSanitizer を動かす | done | P2 | 0045 |
| [FEAT-0085](features/FEAT-0085-code-alignment-noise.md) | コード配置による性能の揺らぎの抑制 (関数・ループの整列) | todo | P2 | 0043 |
| [FEAT-0086](features/FEAT-0086-cl-server-request-allocs.md) | サーバの要求ごとの確保を減らす (継続・Result・文字列のビュー) | done | P1 | 0243 |
| [FEAT-0087](features/FEAT-0087-simplifier-convergence.md) | 深く入れ子の式で Core の単純化を早く収束させる | todo | P2 | 0255 |
| [FEAT-0088](features/FEAT-0088-io-action-under-case-closure.md) | 場合分けの後の IO の動作をクロージャにしない (状態トークンの適用を結合点の中に押し込む) | done | P2 | 0252 |
| [FEAT-0089](features/FEAT-0089-static-object-rc.md) | 静的なオブジェクト (引数のない構成子・文字列リテラル) の dup/drop の除去 | done | P2 | BUG-0034 |
| [FEAT-0090](features/FEAT-0090-case-of-case-linear.md) | 線形な値を返す case の case-of-case (`Std.Session` の `offer` の確保) | done | P2 | FEAT-0262 |
| [FEAT-0091](features/FEAT-0091-beat-rust.md) | Rust を上回る性能 (Rust より遅い題材の原因の調査と改善) | blocked | P1 | 0263 |
| [FEAT-0092](features/FEAT-0092-strict-arrays.md) | 正格な配列 (要素を評価してから格納し、読み出しで force しない) | done | P1 | 0091 |
| [FEAT-0093](features/FEAT-0093-exhaustive-switch.md) | すべての構成子を覆う switch の既定の腕をなくす | done | P1 | 0091 |
| [FEAT-0094](features/FEAT-0094-literal-loop-unrolling.md) | リテラルの範囲のループの展開 (固定の回数のループを添字が定数の直線のコードにする) | done | P1 | 0091 |
| [FEAT-0095](features/FEAT-0095-libc-byte-ops.md) | 文字列のバイト操作 (コピー・バイトの探索・範囲の比較) を C ライブラリで行う | done | P1 | 0091 |
| [FEAT-0096](features/FEAT-0096-resize-in-place.md) | 大きな文字列をその場で伸縮する (Builder の伸長と build、ファイルの読み込み) | done | P1 | 0091 |
| [FEAT-0097](features/FEAT-0097-inline-byte-ops.md) | バイト列のコピー・検索・比較をインラインで生成する (文字列リテラルの長さの畳み込みと切り詰めのない書き込み) | done | P1 | 0091, 0095 |
| [FEAT-0098](features/FEAT-0098-hoist-checks-of-large-loops.md) | 大きなループの本体の境界検査も入口へ移す (解析の上限を命令数 × 解析の回数で決める) | done | P1 | 0069, 0094 |
| [FEAT-0099](features/FEAT-0099-spin-before-sleep.md) | 同期オブジェクトを待つスレッドは眠る前に変化を見張る (起こす側は mutex を放してから起こす) | done | P1 | 0262 |
| [FEAT-1000](features/FEAT-1000-llvm-23.md) | バックエンドの LLVM を Rust と同じ 23 に上げる (apt.llvm.org のパッケージを Docker イメージの最後の層で入れる) | done | P1 | 0091 |
| [FEAT-1001](features/FEAT-1001-edge-triggered-event-loop.md) | イベントループの待ちをエッジトリガーで登録したままにし、記述子ごとに準備の状態を覚える (空にしたソケットの読み込みと待ちにシステムコールを使わない) | done | P1 | 0091, 0241 |
| [FEAT-1002](features/FEAT-1002-io-fixed-costs.md) | ランタイムの I/O の固定費を減らす (スレッドごとの受信バッファ、空の結果は静的な空文字列) | done | P1 | 0091 |
| [FEAT-1003](features/FEAT-1003-concat-with-empty.md) | 文字列の連結の片方が空なら他方を返し、空の切り出しは静的な空文字列にする | done | P1 | 0091, 0097 |
| [FEAT-1004](features/FEAT-1004-constants-are-not-cafs.md) | トップレベルの定数を使う箇所で値に置き換え、CAF の force をなくす (リテラルはどこでも、リテラルの構築子は分解する箇所で) | done | P1 | 0091 |
| [FEAT-1005](features/FEAT-1005-one-latch-per-loop.md) | 自己末尾呼び出しのループの後ろ向きの辺を 1 つのラッチにまとめる (LLVM がループを入れ子に分けない) | done | P1 | 0066, 0091 |
| [FEAT-1006](features/FEAT-1006-static-constant-constructors.md) | 定数だけを受け取る構築子のトップレベルの定義を静的なオブジェクトにする (CAF にせず、force も確保もしない) | done | P1 | 0089, 1004 |
| [FEAT-1007](features/FEAT-1007-raw-io-syscalls.md) | I/O のシステムコールを libc を通さずに呼ぶ (マルチスレッドのプロセスで取り消しの点のアトミックな操作をなくす) | done | P1 | 1001, 0091 |
| [FEAT-1008](features/FEAT-1008-sum-results.md) | 和型の構築子を返す関数は構築子の番号とフィールドを箱なしで返す (和の CPR) | done | P1 | 0065, 0091 |
| [FEAT-1009](features/FEAT-1009-product-joins.md) | 分岐が作ってすぐ分解する積の値は、フィールドを合流点へ渡す (積の合流点) | done | P1 | 0065, 0074, 0091 |
| [FEAT-1010](features/FEAT-1010-ordered-fp-reductions.md) | 浮動小数点の縮約のループを、加算の順序を保ったままベクトル化する | done | P1 | 1000, 0091 |
| [FEAT-1011](features/FEAT-1011-huge-pages-for-large-objects.md) | 大きな配列を透過的な巨大ページに置く | done | P1 | 0068, 0091 |
| [FEAT-1012](features/FEAT-1012-boxed-sum-results.md) | 和型の構築子を返す関数は、箱のフィールドもそのまま返す | done | P1 | 1008, 0091 |
| [FEAT-1013](features/FEAT-1013-recv-stream-sockets.md) | ストリームソケットの受信は `recv` で行う | done | P1 | 1005, 0091 |
| [FEAT-1014](features/FEAT-1014-lighter-callbacks.md) | イベントループのコールバックごとのランタイムの処理を減らす | done | P1 | 1005, 0091 |
| [FEAT-1015](features/FEAT-1015-short-apply-entry.md) | クロージャの呼び出しの、引数の数が合う場合を短い入口にする | done | P1 | 0091 |
| [FEAT-1016](features/FEAT-1016-socket-receive-fast-paths.md) | ソケットの受信の短い経路 (`errno` は空の結果だけ、空とわかっている受信は短い入口) | done | P1 | 1001, 1013, 0091 |
| [FEAT-1017](features/FEAT-1017-static-objects-inline-rc.md) | 静的なオブジェクトの `dup` / `drop` を関数の外のブロックへ飛ばさずに済ませる | done | P1 | 0089, 1006, 0091 |
| [FEAT-1018](features/FEAT-1018-loop-alignment.md) | ループの先頭を 32 / 64 バイトに揃えるかを調べる (採らない) | done | P2 | 1017, 0091 |
| [FEAT-1019](features/FEAT-1019-inline-byte-search.md) | 文字列のバイトの探索を C ライブラリの `memchr` を呼ばずに行う | done | P1 | 0097, 0091 |
| [FEAT-1020](features/FEAT-1020-static-objects-as-constants.md) | 静的なオブジェクトを LLVM の定数にする | done | P1 | 1006, 1017, 0091 |
| [FEAT-1021](features/FEAT-1021-errno-address-in-tls.md) | `errno` のアドレスを TLS ブロックに覚える | done | P1 | 1016, 0091 |
| [FEAT-1022](features/FEAT-1022-short-byte-copies.md) | バッファから作る短い文字列の写しをインラインで行う | done | P1 | 1002, 0091 |
| [FEAT-1023](features/FEAT-1023-hot-runtime-sections.md) | 演算ごとに動くランタイムの関数をテキストの先頭にまとめる | done | P1 | 1019, 1022, 0091 |
| [FEAT-1024](features/FEAT-1024-lighter-loop-turns.md) | イベントループの 1 回りで、使わない受け箱・タイマーの処理を飛ばす | done | P1 | 1014, 0091 |
| [FEAT-1025](features/FEAT-1025-compact-byte-search.md) | インラインのバイトの探索の熱い経路を短くまとめる | done | P1 | 1019, 0091 |
| [FEAT-1026](features/FEAT-1026-runtime-data-without-got.md) | ランタイムの関数と静的な変数を GOT を通さずに参照し、熱いデータをまとめる | done | P1 | 1023, 0091 |
| [FEAT-1027](features/FEAT-1027-inline-alloc-and-free.md) | 生成コードで小さなオブジェクトの確保・大きさのわかる解放・`errno` の読み出しをインラインで行う | done | P1 | 1026, 1021, 0091 |
| [FEAT-1028](features/FEAT-1028-runtime-rare-paths-out-of-line.md) | 演算ごとに動くランタイムの関数の稀な経路を関数の外に出し、受信を 1 つの関数にする | done | P1 | 1023, 1026, 0091 |
| [FEAT-1029](features/FEAT-1029-case-of-case-nested-returns.md) | case-of-case を、内側の返り値が入れ子の case の中まで既知の構築子で、複製される外側の選択肢が小さいときにも行う | done | P1 | 0074, 0091 |
| [FEAT-1030](features/FEAT-1030-static-object-alignment.md) | 静的なオブジェクトを、大きさを収める 2 の冪 (8〜64 バイト) に揃える | done | P1 | 1020, 0091 |
| [FEAT-1031](features/FEAT-1031-unweighted-static-object-test.md) | `dup` / `drop` の静的なオブジェクトの検査 (RC 0) に分岐の重みを付けない | done | P1 | 1017, 0091 |
| [FEAT-1032](features/FEAT-1032-unwinding-mode-cost.md) | アンワインドの様式の費用 (サンクの入口のフレーム、`invoke` と landing pad) を減らす | todo | P2 | 0040 |
| [FEAT-1033](features/FEAT-1033-exception-code-size.md) | 例外を使うプログラムのコードを小さくする (ハンドラの中へのインライン化、例外の型ごとのコード) | todo | P2 | 0145, 1032 |
| [FEAT-1034](features/FEAT-1034-reuse-through-joins.md) | 再利用のトークンを `switch` の選択肢の合流ブロックへ渡す | done | P1 | 0022, 0079 |
| [FEAT-1035](features/FEAT-1035-mir-bytecode-vm.md) | 共通 MIR の高速なバイトコード VM とストリーミング I/O | done | P1 | 0307 |
| [FEAT-1036](features/FEAT-1036-github-ci.md) | GitHub Actions の CI (`ci/**` ブランチ、Docker、ビルド 1 回・テスト分割) | done | P0 | 0004 |
| [FEAT-1037](features/FEAT-1037-ci-lint-first.md) | CI の書式と clippy を先に検査し、失敗を早く止める | done | P1 | 1036 |
| [FEAT-1038](features/FEAT-1038-vm-own-heap.md) | VM 専用のヒープと型のないレジスタで、参照インタプリタの 10 倍を目指す | todo | P2 | 1035 |
| [FEAT-1039](features/FEAT-1039-vm-remaining-cases.md) | ビルドなしの実行で残る `tests/mir/` の 5 件 (スレッド・イベントループ・`Std.Net`・深い相互の末尾呼び出し) | todo | P2 | 1035, 0309 |
| [FEAT-1040](features/FEAT-1040-library-outputs-and-pic-runtime.md) | ライブラリの出力 (`--emit=obj\|staticlib\|cdylib`)・PIC のランタイム・ランタイムの初期化と終了の C API | done | P1 | 0047, 1026 |
| [FEAT-1041](features/FEAT-1041-bidirectional-ffi-examples.md) | 双方向 FFI のサンプル (`examples/ffi/`) と自動テスト、C との呼び出しの費用の計測 | done | P1 | 1040, 0313 |
| [FEAT-1042](features/FEAT-1042-llvm-ir-identity-gate.md) | LLVM IR の同一性のゲート (実行ファイルの IR のハッシュを出す `ir_hashes`) | done | P1 | 1040 |
| [FEAT-1043](features/FEAT-1043-windows-io-layer.md) | Windows の I/O 層 (ソケット・イベントループ・プロセス・シグナル) | todo | P2 | 0054 |
| [FEAT-1044](features/FEAT-1044-windows-allocator-region.md) | Windows での割り当て器の領域 (予約して、伸びるにつれてコミットする) | todo | P2 | 0054 |
| [FEAT-1045](features/FEAT-1045-c-long-on-llp64.md) | LLP64 (Windows) の C の `long` を 32 ビットで扱う | todo | P2 | BUG-0200, 0054 |
| [FEAT-1046](features/FEAT-1046-ci-bench-compare.md) | CI で、コミットのネイティブ速度を基準のコミットと比べる (`ci-bench`) | done | P1 | 1036, 1042 |
| [FEAT-1047](features/FEAT-1047-ci-memcheck.md) | CI で、ネイティブのプログラムを memcheck にかけ、ケースを絞る (`ci-memcheck`・`ci-cases`) | done | P1 | 1036, 1046 |
| [FEAT-1048](features/FEAT-1048-runtime-tsan-unit-tests.md) | ランタイムのほかの同期の部分の単体テストを ThreadSanitizer で動かす | done | P2 | BUG-0322 |
| [FEAT-1049](features/FEAT-1049-c-long-long.md) | どのターゲットでも 64 ビットの C の整数型 (`CLLong`・`CULLong`) と、Windows の GUI の見本のライブラリから C の `long` をなくす | done | P1 | BUG-0200 |
| [FEAT-1050](features/FEAT-1050-mir-verifier-strict-thunks.md) | 正格なプログラムに `Lazy` のほかのサンクがあれば、MIR の検証器が拒む (サンクの出どころとモジュールの正格の印) | todo | P1 | BUG-0339, BUG-0342, FEAT-1055 |
| [FEAT-1051](features/FEAT-1051-unit-stage-no-fail-fast.md) | CI の `unit` の段は、落ちたテストがあっても残りを動かし、最後にまとめて失敗にする (`cargo test --no-fail-fast`) | done | P2 | BUG-0339 |
| [FEAT-1052](features/FEAT-1052-closed-instance-dictionaries-at-top-level.md) | 引数がすべて定数の文脈つきインスタンスの辞書を、使う所で毎回組み立てず、トップレベルに 1 つだけ置く | todo | P2 | なし |
| [FEAT-1053](features/FEAT-1053-png-screenshot-without-pixel-lists.md) | スクリーンショットの PNG を、画素のリストを作らずに書く | todo | P2 | なし |
| [FEAT-1054](features/FEAT-1054-apps-harness-case-filter.md) | apps のハーネス (`tests/apps.rs`) が `ci-cases` (`CIRKA_TEST_FILTER`) で走らせるケースを絞る | done | P2 | FEAT-0344 |
| [FEAT-1055](features/FEAT-1055-worker-rebuilt-pair-without-thunk.md) | worker が分けた対の積み上げ値を `Nil` で組み立て直すとき、サンクにしない (`foldl` の写しの 7 個) | done | P1 | なし |
| [FEAT-1056](features/FEAT-1056-joint-rules-for-ww-speculate-cpr.md) | 結合解析の規則 R1〜R4 を、worker/wrapper・投機・CPR の評価済みの事実にも足す | todo | P2 | BUG-0344, FEAT-1055 |
| [FEAT-1057](features/FEAT-1057-force-fields-typed-rebind.md) | `force_fields` が開いた遅延の構築子を、型付きの値として束縛し直す | todo | P2 | BUG-0344 |
| [FEAT-1058](features/FEAT-1058-caf-global-args-keep-seeds.md) | 静的な定数でない CAF の大域を渡す呼び出しで、シードを失わない | todo | P2 | BUG-0344 |


## aCHC

### H1 Haskell 最小フロントエンド

| ID | タイトル | 状態 | 優先度 | 依存 |
|---|---|---|---|---|
| [FEAT-0100](features/FEAT-0100-hs-lexer-layout.md) | Haskell 字句解析とレイアウト規則 | done | P0 | 0005 |
| [FEAT-0101](features/FEAT-0101-hs-parser.md) | Haskell 構文解析 | done | P0 | 0100 |
| [FEAT-0102](features/FEAT-0102-hs-renamer.md) | Haskell 名前解決とモジュール | done | P0 | 0101 |
| [FEAT-0103](features/FEAT-0103-hs-typeck-hm.md) | Haskell 型推論 (HM・ADT) | done | P0 | 0102, 0030 |
| [FEAT-0104](features/FEAT-0104-hs-desugar.md) | Haskell 脱糖とパターンマッチのコンパイル | done | P0 | 0103 |
| [FEAT-0105](features/FEAT-0105-achc-cli.md) | achc CLI と achc.toml | done | P0 | 0104, 0031, 0032 |

### H2 Haskell 実用化 (スコープ縮小版)

| ID | タイトル | 状態 | 優先度 | 依存 |
|---|---|---|---|---|
| [FEAT-0110](features/FEAT-0110-hs-typeclasses.md) | 型クラスと deriving | done | P0 | 0105 |
| [FEAT-0111](features/FEAT-0111-cirka-base.md) | cirka-base: Prelude と基本モジュール (縮小版) | done | P0 | 0110 |
| [FEAT-0112](features/FEAT-0112-hs-strictness.md) | 正格性解析と Strict/StrictData | done | P0 | 0033 |
| [FEAT-0113](features/FEAT-0113-hs-io-exceptions.md) | IO・IORef・ハンドル・例外 | done | P0 | 0111 |
| [FEAT-0114](features/FEAT-0114-hs-numerics.md) | 数値型と Integer | done | P0 | 0111 |
| [FEAT-0115](features/FEAT-0115-hs-records-modules.md) | レコード構文とモジュールの完成 | done | P1 | 0110 |
| [FEAT-0116](features/FEAT-0116-hs-ffi-h2010.md) | Haskell 2010 FFI (foreign import ccall) | done | P1 | 0113 |
| [FEAT-0117](features/FEAT-0117-hs-diff-corpus.md) | 差分テスト集 | done | P1 | 0113, 0003 |
| [FEAT-0118](features/FEAT-0118-hs-extensions.md) | GHC 拡張 (初期分) | done | P1 | 0110 |
| [FEAT-0119](features/FEAT-0119-hs-compat-measure.md) | 互換性の計測 (GHC testsuite / nofib の一部) | done | P2 | 0117 |

### H3 所有権拡張 (.chs)

| ID | タイトル | 状態 | 優先度 | 依存 |
|---|---|---|---|---|
| [FEAT-0120](features/FEAT-0120-hs-linear-types.md) | LinearTypes (多重度) | done | P0 | 0110 |
| [FEAT-0121](features/FEAT-0121-hs-unique-ltype.md) | 種 LType と Unique 型 | done | P0 | 0120 |
| [FEAT-0122](features/FEAT-0122-hs-drop-release.md) | Drop / Release による RAII | done | P0 | 0121 |
| [FEAT-0123](features/FEAT-0123-hs-unique-arrays.md) | 一意配列 (Cirka.Array) | done | P1 | 0121, 0022 |
| [FEAT-0124](features/FEAT-0124-hs-borrowing.md) | 借用 (Ref / MutRef / Borrow モナド) | done | P1 | 0121 |
| [FEAT-0125](features/FEAT-0125-hs-chs-mode.md) | .chs モード・CirkaOwnership・ownership レベル | done | P1 | 0122 |
| [FEAT-0126](features/FEAT-0126-hs-cycles.md) | 循環の検出と局所回収器 | done | P2 | 0112 |
| [FEAT-0127](features/FEAT-0127-hs-regions.md) | リージョン (aCHC) | done | P2 | 0124, 0049 |
| [FEAT-0128](features/FEAT-0128-hs-linearity-inference.md) | 線形性の推論 (LType 一般化) | done | P2 | 0121 |
| [FEAT-0129](features/FEAT-0129-hs-structural-drop-release.md) | `Maybe`・`Either`・組の構造的な `Drop` / `Release` | done | P2 | 0122, 0130, 0145 |

### H4 FFI 拡張と評価

| ID | タイトル | 状態 | 優先度 | 依存 |
|---|---|---|---|---|
| [FEAT-0130](features/FEAT-0130-hs-extern-block.md) | extern "C" ブロック (aCHC) | done | P1 | 0116, 0122, 0047 |
| [FEAT-0132](features/FEAT-0132-achc-evaluation.md) | aCHC の評価レポート | done | P0 | 0117, 0125, 0043 |

### H5 高度な型システム (CirkaLang v0.0.4 の後)

| ID | タイトル | 状態 | 優先度 | 依存 |
|---|---|---|---|---|
| [FEAT-0140](features/FEAT-0140-hs-gadts.md) | GADTs と存在型 | done | P1 | 0132, 0235 |
| [FEAT-0141](features/FEAT-0141-hs-type-families.md) | 型族 (TypeFamilies) | done | P1 | 0140 |
| [FEAT-0142](features/FEAT-0142-hs-datakinds-polykinds.md) | DataKinds・PolyKinds・型演算子 | done | P1 | 0140 |
| [FEAT-0143](features/FEAT-0143-hs-fundeps.md) | FunctionalDependencies と制約ソルバの改良 | done | P1 | 0110 |
| [FEAT-0144](features/FEAT-0144-hs-typelits.md) | 型レベル Nat / Symbol (GHC.TypeLits 互換) | done | P1 | 0142, 0141 |
| [FEAT-0145](features/FEAT-0145-hs-exceptions.md) | Control.Exception と例外の経路の Release (aCHC) | done | P1 | 0040, 0140 |
| [FEAT-0146](features/FEAT-0146-hs-gadt-limits.md) | GADT と存在型の制限の解消 | done | P2 | 0140 |
| [FEAT-0147](features/FEAT-0147-hs-arith-overflow.md) | `Int` の除算と負の量のシフトを `ArithException` の `Overflow` にする | done | P3 | 0145 |
| [FEAT-0148](features/FEAT-0148-hs-file-handles.md) | System.IO のハンドル (openFile・hClose・hGetLine・withFile) | done | P2 | 0145 |
| [FEAT-0149](features/FEAT-0149-hs-exception-limits.md) | 例外の制限の解消 (型引数を持つインスタンス・ErrorCall の位置・assert・パターンシノニム) | todo | P3 | 0145 |
| [FEAT-0155](features/FEAT-0155-hs-rankn-rest.md) | RankNTypes の残り (文脈を持つ多相型・具体化・多相型のパターン) | done | P2 | 0143 |
| [FEAT-0156](features/FEAT-0156-hs-mtl.md) | transformers / mtl の部分集合 (cirka-base) | done | P2 | 0143 |
| [FEAT-0157](features/FEAT-0157-hs-recursive-dicts.md) | 再帰的な辞書 (同じ制約に戻るインスタンスの解決) | done | P3 | 0143 |
| [FEAT-0158](features/FEAT-0158-hs-constraint-families.md) | 制約の種の族と制約の変数 | todo | P3 | 0141, 0142 |

### H6 依存型と検証 (CirkaLang v0.0.4 の後)

| ID | タイトル | 状態 | 優先度 | 依存 |
|---|---|---|---|---|
| [FEAT-0150](features/FEAT-0150-hs-dependent.md) | 依存量化 (foreach / 必須型引数) とシングルトン | todo | P1 | 0144 |
| [FEAT-0151](features/FEAT-0151-hs-refinement.md) | 洗練型 (Liquid Haskell 互換注釈 + .chs 構文) | todo | P1 | 0050, 0105, 0235 |
| [FEAT-0152](features/FEAT-0152-hs-contracts.md) | 契約 (requires / ensures / invariant) | todo | P2 | 0151 |
| [FEAT-0153](features/FEAT-0153-hs-totality.md) | 全域性・終了性の検査と reflection | todo | P2 | 0151 |
| [FEAT-0154](features/FEAT-0154-hs-check-elim.md) | 証明による実行時検査の除去 (aCHC) | todo | P2 | 0151, 0234 |

### H7 効果・能力・セッション型 (CirkaLang v0.0.7 の後)

| ID | タイトル | 状態 | 優先度 | 依存 |
|---|---|---|---|---|
| [FEAT-0160](features/FEAT-0160-hs-capabilities.md) | ケイパビリティ (Cirka.Capability) | todo | P2 | 0263, 0113 |
| [FEAT-0161](features/FEAT-0161-hs-effects.md) | 効果システム (Eff es a) | todo | P1 | 0263, 0142, 0143 |
| [FEAT-0162](features/FEAT-0162-hs-concurrency.md) | aCHC の並行性 (forkIO / MVar) | todo | P2 | 0045, 0113 |
| [FEAT-0163](features/FEAT-0163-hs-session-types.md) | セッション型 (Cirka.Session) | todo | P2 | 0162, 0122, 0262 |
| [FEAT-0164](features/FEAT-0164-achc-evaluation-2.md) | aCHC 後期拡張の評価 | todo | P2 | 0150, 0151, 0161 |


## CirkaLang

### CirkaLang v0.0.1 最小の正格言語・所有権・ネイティブ

| ID | タイトル | 状態 | 優先度 | 依存 |
|---|---|---|---|---|
| [FEAT-0200](features/FEAT-0200-cl-spec-v001.md) | CirkaLang v0.0.1 言語仕様 | done | P0 | - |
| [FEAT-0201](features/FEAT-0201-cl-syntax.md) | CirkaLang 字句・構文解析 | done | P0 | 0005, 0200 |
| [FEAT-0202](features/FEAT-0202-cl-resolve.md) | CirkaLang 名前解決とモジュール | done | P0 | 0201 |
| [FEAT-0203](features/FEAT-0203-cl-elab-qtt.md) | CirkaLang エラボレータ (QTT 型検査) | done | P0 | 0202 |
| [FEAT-0204](features/FEAT-0204-cl-erase-lower.md) | 消去と共通 Core への変換 | done | P0 | 0203, 0030 |
| [FEAT-0205](features/FEAT-0205-cl-cli.md) | cirka CLI と cirka.toml | done | P0 | 0204, 0031, 0032 |
| [FEAT-0206](features/FEAT-0206-cl-prim-min.md) | プリミティブ型と最小ライブラリ | done | P0 | 0205 |
| [FEAT-0207](features/FEAT-0207-cl-release-v001.md) | CirkaLang v0.0.1 リリース | done | P0 | 0206, 0016, 0022 |

### CirkaLang v0.0.2 実用 CUI

| ID | タイトル | 状態 | 優先度 | 依存 |
|---|---|---|---|---|
| [FEAT-0210](features/FEAT-0210-cl-traits.md) | トレイト (型クラス) と特殊化 | done | P0 | 0207 |
| [FEAT-0211](features/FEAT-0211-cl-strings-arrays.md) | 文字列と配列 | done | P0 | 0210, 0022 |
| [FEAT-0212](features/FEAT-0212-cl-raii-errors.md) | RAII (Drop/Release) とエラー処理 | done | P0 | 0210 |
| [FEAT-0213](features/FEAT-0213-cl-ffi-std.md) | FFI と libc ベースの std (CUI 向け) | done | P0 | 0212 |
| [FEAT-0214](features/FEAT-0214-cl-packages.md) | パッケージと依存 (cirka.toml) | done | P1 | 0205 |
| [FEAT-0216](features/FEAT-0216-cl-inline-tests.md) | ソース内のテスト (test 宣言と cirka test) | done | P1 | 0207 |
| [FEAT-0215](features/FEAT-0215-cl-release-v002.md) | CirkaLang v0.0.2 リリース | done | P0 | 0211, 0213, 0214, 0216 |

### CirkaLang v0.0.3 借用・リージョン・性能

| ID | タイトル | 状態 | 優先度 | 依存 |
|---|---|---|---|---|
| [FEAT-0220](features/FEAT-0220-cl-borrowing.md) | 借用 | done | P0 | 0215 |
| [FEAT-0221](features/FEAT-0221-cl-regions.md) | リージョン | done | P1 | 0220, 0049 |
| [FEAT-0222](features/FEAT-0222-cl-lazy-cycles.md) | 明示的な遅延 (Lazy a) と循環の扱い | done | P1 | 0215 |
| [FEAT-0223](features/FEAT-0223-cl-release-v003.md) | CirkaLang v0.0.3 リリース | done | P0 | 0220, 0221, 0222, 0224, 0041 |
| [FEAT-0224](features/FEAT-0224-cl-do-patterns.md) | do の構文の整理 (パターンの束縛) | done | P1 | 0215 |

### CirkaLang v0.0.4 証明と検証

| ID | タイトル | 状態 | 優先度 | 依存 |
|---|---|---|---|---|
| [FEAT-0230](features/FEAT-0230-cl-totality.md) | 全域性・終了性の検査 | done | P0 | 0223 |
| [FEAT-0231](features/FEAT-0231-cl-proofs-stdlib.md) | 等式・証明と証明付き標準型 | done | P0 | 0230 |
| [FEAT-0232](features/FEAT-0232-cl-refinement-smt.md) | 洗練型 (部分集合型) と SMT による自動証明 | done | P0 | 0231, 0050 |
| [FEAT-0233](features/FEAT-0233-cl-contracts.md) | 契約 (requires / ensures / invariant) | done | P1 | 0232 |
| [FEAT-0234](features/FEAT-0234-cl-check-elim.md) | 証明に基づく実行時検査の除去 | done | P1 | 0232, 0211 |
| [FEAT-0235](features/FEAT-0235-cl-release-v004.md) | CirkaLang v0.0.4 リリース | done | P0 | 0233, 0234 |

### CirkaLang v0.0.5 並行性・サーバ・syscall

| ID | タイトル | 状態 | 優先度 | 依存 |
|---|---|---|---|---|
| [FEAT-0240](features/FEAT-0240-cl-threads.md) | スレッドと共有 | done | P0 | 0235, 0045 |
| [FEAT-0241](features/FEAT-0241-cl-net-async.md) | ネットワークと非同期 I/O | done | P0 | 0240, 0046 |
| [FEAT-0242](features/FEAT-0242-cl-os-syscall.md) | OS 層 (syscall・シグナル・プロセス) | done | P1 | 0213 |
| [FEAT-0244](features/FEAT-0244-cl-core-size-contracts.md) | core の配列・文字列の関数に大きさの契約を付ける | done | P2 | 0235 |
| [FEAT-0243](features/FEAT-0243-cl-release-v005.md) | CirkaLang v0.0.5 リリース | done | P0 | 0241, 0242 |

### CirkaLang v0.0.6 Vulkan compute・数値計算

| ID | タイトル | 状態 | 優先度 | 依存 |
|---|---|---|---|---|
| [FEAT-0250](features/FEAT-0250-cl-ffi-complete.md) | FFI の完成と bindgen の利用 | done | P0 | 0243, 0047, 0048 |
| [FEAT-0251](features/FEAT-0251-cl-vulkan-compute.md) | Vulkan コンピュートシェーダ (Docker / lavapipe) | done | P0 | 0250, 0256 |
| [FEAT-0252](features/FEAT-0252-cl-math-linalg.md) | 数学・線形代数ラッパー | done | P2 | 0250, 0256 |
| [FEAT-0257](features/FEAT-0257-cl-linalg-zero-copy.md) | Linalg の BLAS / LAPACK に配列の領域を直接渡す (コピーとバッファの除去) | done | P2 | 0252 |
| [FEAT-0254](features/FEAT-0254-cl-unique-array-sizes.md) | 一意な配列と文字列のビューの大きさを証明で追う | done | P2 | 0244 |
| [FEAT-0255](features/FEAT-0255-cl-large-extern-modules.md) | 大きな extern のモジュールのコンパイル時間 | done | P1 | 0250 |
| [FEAT-0256](features/FEAT-0256-cl-private-constructors.md) | 非公開の構成子 (抽象データ型) | done | P0 | 0250 |
| [FEAT-0253](features/FEAT-0253-cl-release-v006.md) | CirkaLang v0.0.6 リリース | done | P0 | 0251 |

### CirkaLang v0.0.7 効果・能力・セッション型

| ID | タイトル | 状態 | 優先度 | 依存 |
|---|---|---|---|---|
| [FEAT-0260](features/FEAT-0260-cl-capabilities.md) | ケイパビリティ | done | P1 | 0253 |
| [FEAT-0261](features/FEAT-0261-cl-effects.md) | 効果システムの試作 | done | P1 | 0260 |
| [FEAT-0262](features/FEAT-0262-cl-session-types.md) | セッション型 | done | P2 | 0240 |
| [FEAT-0263](features/FEAT-0263-cl-release-v007.md) | CirkaLang v0.0.7 リリース | done | P0 | 0261 |

### CX 遠隔環境での GUI 検証 (任意)

| ID | タイトル | 状態 | 優先度 | 依存 |
|---|---|---|---|---|
| [FEAT-0290](features/FEAT-0290-cl-remote-gui.md) | 遠隔環境での GUI サンプル (ウィンドウ + 描画) | done | P2 | 0052, 0053, 0054, 0253 |


## 第二段階

### P2 第二段階 (CirkaLang v0.1.0 以降)

| ID | タイトル | 状態 | 優先度 | 依存 |
|---|---|---|---|---|
| [FEAT-0300](features/FEAT-0300-cl-v010-design.md) | 第一段階の評価と CirkaLang v0.1.0 仕様 | done | P1 | 0132, 0263 |
| [FEAT-0301](features/FEAT-0301-cl-stdlib-design.md) | CirkaLang 標準ライブラリ設計 | todo | P2 | 0300 |
| [FEAT-0302](features/FEAT-0302-cl-panic-unwind.md) | panic のアンワインドと Drop / Release の実行 (CirkaLang v0.1.0) | todo | P1 | 0040, 0300 |
| [FEAT-0303](features/FEAT-0303-cl-v010-syntax.md) | CirkaLang v0.1.0 の AI-First 構文 (表層構文の刷新) | done | P1 | 0263 |
| [FEAT-0304](features/FEAT-0304-cl-v010-parser-base.md) | v0.1.0 構文: 構文モードの切替・字句・レイアウトのバイパス・v2 パーサの基盤 (Phase 1-1) | done | P1 | 0303 |
| [FEAT-0305](features/FEAT-0305-cl-v010-resolve-elab-contracts.md) | v0.1.0 構文: 名前解決・推敲・契約・文法の確定 (Phase 1-2) | done | P1 | 0303, 0304 |
| [FEAT-0306](features/FEAT-0306-cl-v010-diagnostics-fmt.md) | v0.1.0 構文: 健全性の修正・AI 向けの診断・`cirka fmt --to-v2`・bindgen の v2 出力 (Phase 1-3) | done | P1 | 0303, 0305 |
| [FEAT-0307](features/FEAT-0307-cl-v010-migration-release.md) | v0.1.0 構文: 健全性の修正・ライブラリとテストの v2 への移行・v0.1.0 への版上げ (Phase 1-4) | done | P1 | 0303, 0306 |
| [FEAT-0308](features/FEAT-0308-user-guide.md) | 利用者向けのドキュメント (`docs/guide/`) | done | P1 | 0307, 0309 |
| [FEAT-0309](features/FEAT-0309-interp-repl-module-cache.md) | `cirka` / `achc` のビルドなしの実行 (`--interp`)・REPL・モジュールのキャッシュ | done | P1 | 1035, 0307 |
| [FEAT-0310](features/FEAT-0310-cirkalang-lint.md) | CirkaLang の Linter (`cirkalang-lint` と `cirka lint`) | done | P1 | 0307 |
| [FEAT-0311](features/FEAT-0311-cirkalang-lsp.md) | CirkaLang の Language Server (`cirkalang-lsp` と `cirka lsp`) | done | P1 | 0307, 0310 |
| [FEAT-0312](features/FEAT-0312-per-module-checking-cache.md) | モジュールごとの検査とモジュールごとのコンパイルのキャッシュ | todo | P2 | 0309 |
| [FEAT-0313](features/FEAT-0313-cl-export-c-functions.md) | CirkaLang の `export "C" fn` (C から呼べる関数)・C の ABI の検査・C ヘッダの生成 | done | P1 | 1040, 0307 |
| [FEAT-0314](features/FEAT-0314-selfhost-design-frontend.md) | セルフホストコンパイラの設計・字句解析・構文解析・名前解決 (Phase 3A-1) | done | P1 | 0307, 0326 |
| [FEAT-0315](features/FEAT-0315-selfhost-typecheck.md) | セルフホストコンパイラの型検査 (Phase 3A-2a) | done | P1 | 0314 |
| [FEAT-0316](features/FEAT-0316-selfhost-lower-perceus.md) | セルフホストコンパイラの Core・MIR への降下と Perceus (Phase 3A-2b) | done | P1 | 0315 |
| [FEAT-0317](features/FEAT-0317-selfhost-codegen-self-compile.md) | セルフホストコンパイラの LLVM IR の生成・リンク・自分自身のコンパイル (Phase 3A-2c) | done | P1 | 0316, 1040 |
| [FEAT-0318](features/FEAT-0318-selfhost-bootstrap-fixed-point.md) | ブートストラップ (`bootstrap/build.sh`)・Stage 2 と Stage 3 の固定点・Stage 0 と Stage 1 の性能比較 (Phase 3A-3) | done | P1 | 0317 |
| [FEAT-0319](features/FEAT-0319-app-shell.md) | `sh` ベースのシェル `cirka-sh` (`apps/shell/`) (Phase 3B-1) | done | P1 | 0326 |
| [FEAT-0320](features/FEAT-0320-app-calc.md) | 電卓 `cirka-calc` (`apps/calc/`) (Phase 3B-1) | done | P1 | 0326 |
| [FEAT-0321](features/FEAT-0321-app-editor.md) | Vim 風のテキストエディタ `cirka-vim` (`apps/editor/`) (Phase 3B-2) | done | P1 | 0326 |
| [FEAT-0322](features/FEAT-0322-games-chess.md) | チェスのコア (`apps/games-core/chess/`) (Phase 3B-3) | done | P1 | 0326 |
| [FEAT-0323](features/FEAT-0323-games-mahjong.md) | 麻雀のコア (`apps/games-core/mahjong/`) (Phase 3B-3) | done | P1 | 0326 |
| [FEAT-0324](features/FEAT-0324-games-solitaire.md) | ソリティア (クロンダイク) のコア (`apps/games-core/solitaire/`) (Phase 3B-3) | done | P1 | 0326 |
| [FEAT-0325](features/FEAT-0325-games-dungeon.md) | 2D のダンジョン探索 (ローグライク) のコア (`apps/games-core/dungeon/`) (Phase 3B-3) | done | P1 | 0326 |
| [FEAT-0326](features/FEAT-0326-apps-test-harness.md) | `apps/` と `selfhost/` のテストの仕組み (ビルド・整形と Linter の検査・リークの検査) と CI | done | P0 | 1036, 0310, 0307 |
| [FEAT-0327](features/FEAT-0327-phase3-integration.md) | Phase 3 の統合・最終の検証・報告 | done | P1 | 0314, 0315, 0316, 0317, 0318, 0319, 0320, 0321, 0322, 0323, 0324, 0325, 0326 |
| [FEAT-0328](features/FEAT-0328-dense-array-types.md) | 密数値配列 `Std.Dense` の型・所有権・記憶域 (f32・f16・bf16・i8・u8・i32・Q4_0・Q8_0) (Phase 4 P4-1a) | done | P1 | 0327 |
| [FEAT-0329](features/FEAT-0329-simd-kernels.md) | SIMD の数値カーネル (dot・axpy・gemv・sgemm・量子化の内積・RMSNorm・Softmax・RoPE) (Phase 4 P4-1b) | done | P1 | 0328 |
| [FEAT-0330](features/FEAT-0330-dense-bench.md) | 密数値配列とカーネルの性能の計測 (Rust・C の -O3 との比較) (Phase 4 P4-1c) | done | P1 | 0329, 1046 |
| [FEAT-0331](features/FEAT-0331-vulkan-compute-ext.md) | Vulkan コンピュートの拡張 (転送・非同期・行列積と Attention) (Phase 4 P4-2a) | done | P1 | 0251 |
| [FEAT-0332](features/FEAT-0332-vulkan-offscreen-graphics.md) | オフスクリーンの Vulkan グラフィックス (2D スプライト・3D メッシュ・画像の試験) (Phase 4 P4-2b) | done | P1 | 0331 |
| [FEAT-0333](features/FEAT-0333-http-client-url.md) | HTTP/1.1 のクライアントと URL (`Std.Net.Url`・`Std.Net.Http`) (Phase 4 P4-3a) | done | P1 | 0327 |
| [FEAT-0334](features/FEAT-0334-tls-https.md) | TLS の包みと HTTPS (`Std.Net.Tls`) (Phase 4 P4-3b) | done | P1 | 0333 |
| [FEAT-0335](features/FEAT-0335-gui-input-audio.md) | GUI・入力・音声の共通層 (`lib/cirkalang/gui/`) (Phase 4 P4-4) | done | P1 | 0332, 0290, 1043 |
| [FEAT-0336](features/FEAT-0336-phase4-integration.md) | Phase 4 の統合・最終の検証・報告 | done | P1 | 0328, 0329, 0330, 0331, 0332, 0333, 0334, 0335 |
| [FEAT-0337](features/FEAT-0337-games-2d-design.md) | Phase 5 の節 (11-roadmap.md) と 2D のゲームの設計書 (`22-games-2d.md`) (Phase 5A U0) | done | P1 | 0335, 0336 |
| [FEAT-0338](features/FEAT-0338-games-common-and-solitaire-gui.md) | ゲームの共通の層 (`lib/cirkalang/game/`) とソリティアの GUI (Phase 5A U1a・U1b) | done | P1 | 0337, 0335, 0324 |
| [FEAT-0339](features/FEAT-0339-chess-gui.md) | チェスの GUI (Phase 5A U2) | done | P1 | 0338, 0322 |
| [FEAT-0340](features/FEAT-0340-shooter-fixed-screen.md) | 固定画面のシューティング (新しいコア・再生の app・GUI) (Phase 5A U3) | done | P1 | 0338 |
| [FEAT-0341](features/FEAT-0341-roguelike-gui.md) | ローグライクの GUI (Phase 5A U4) | done | P1 | 0338, 0340, 0325 |
| [FEAT-0342](features/FEAT-0342-bullet-hell-shooter.md) | 弾幕シューティング (新しいコア・再生の app・GUI) (Phase 5A U5) | done | P1 | 0340, 0338 |
| [FEAT-0343](features/FEAT-0343-platformer-action.md) | 横スクロールのアクション (新しいコア・再生の app・GUI) (Phase 5A U6) | done | P1 | 0340, 0338 |
| [FEAT-0344](features/FEAT-0344-mahjong-gui.md) | 麻雀の GUI (Phase 5A U7) | done | P1 | 0338, 0341, 0323 |
| [FEAT-0345](features/FEAT-0345-phase5a-integration.md) | Phase 5A の統合・最終の検証・報告 (Phase 5A U8) | done | P1 | 0338, 0339, 0340, 0341, 0342, 0343, 0344 |
| [FEAT-0346](features/FEAT-0346-distribution-design.md) | 配布 (Release のアーカイブと Docker イメージ) の設計書 (`23-distribution.md`) とロードマップ・Phase 7 の範囲 | done | P1 | 0337 |
| [FEAT-0347](features/FEAT-0347-release-workflow.md) | Release のワークフロー (OS ごとの `cirka` のアーカイブと SHA-256) | in-progress | P1 | 0346, 0345, 0350, 0351, 0352, 0353, 0354 |
| [FEAT-0348](features/FEAT-0348-distribution-image.md) | 配布のイメージ (linux・windows・macos 向けにクロスビルドできる 1 つの Docker イメージ) | todo | P1 | 0346, 0347, 0350, 0351, 0352, 0353 |
| [FEAT-0349](features/FEAT-0349-phase7-selfhost-complete.md) | Phase 7A (Stage I): Rust のコードをすべて CirkaLang に移す (LLVM・Clang・Z3 は使ってよい) (親チケット) | todo | P1 | 0346, 0348 |
| [FEAT-0350](features/FEAT-0350-dist-driver-layout.md) | 配布 D1: インストール後の配置の探し方と LLVM の道具 | done | P1 | 0346, 0345 |
| [FEAT-0351](features/FEAT-0351-dist-windows-mingw.md) | 配布 D2: mingw-w64 (UCRT) での Windows 向けのリンク | done | P1 | 0346, 0345 |
| [FEAT-0352](features/FEAT-0352-dist-macos-link.md) | 配布 D3: Linux から macOS へのリンク (Open SDK) | in-progress | P1 | 0346, 0345 |
| [FEAT-0353](features/FEAT-0353-dist-macos-real-mac.md) | 配布 D4: Open SDK でリンクしたプログラムを本物の Mac で確かめる | in-progress | P1 | 0352 |
| [FEAT-0354](features/FEAT-0354-dist-macos-build-image-sdk.md) | 配布 D5: ビルド用のイメージの macOS の SDK を Open SDK にする | done | P1 | 0346, 0345 |
| [FEAT-0355](features/FEAT-0355-ci-windows-mingw.md) | CI の Windows のビルドを mingw-w64 にする (配布 D6) | todo | P2 | 0351 |
| [FEAT-0356](features/FEAT-0356-phase7b1-native-backend-and-linker.md) | Phase 7B-1 (Stage III-a): 自前の最適化するネイティブバックエンドと内蔵のリンカ (親チケット) | todo | P2 | 0349 |
| [FEAT-0357](features/FEAT-0357-phase7b2-gpu-compile.md) | Phase 7B-2 (Stage II): 全段を GPU で行うコンパイル `--gpu` (親チケット) | todo | P2 | 0349, 0356 |
| [FEAT-0358](features/FEAT-0358-phase7c-builtin-smt-and-syscall-runtime.md) | Phase 7C (Stage III-b): 内蔵の SMT ソルバと、依存のない実行環境 (`FROM scratch`) (親チケット) | todo | P2 | 0356, 0357 |

## バグチケット

| ID | タイトル | 状態 | 重大度 | 関連 |
|---|---|---|---|---|
| [BUG-0001](bugs/BUG-0001-runtime-unit-test-race.md) | ランタイムの単体テストが並列実行で時々異常終了する | done | minor | FEAT-0013 |
| [BUG-0002](bugs/BUG-0002-opt-known-case-field-occurrences.md) | Core 簡約器の case-of-known でフィールドの束縛が消える | done | major | FEAT-0033 |
| [BUG-0003](bugs/BUG-0003-codegen-closure-stub-captures.md) | 捕捉数の異なる同一関数のクロージャが入口スタブを共有する | done | critical | FEAT-0110 |
| [BUG-0004](bugs/BUG-0004-exhaustiveness-var-column.md) | 変数を含む列の網羅性検査が誤って W0610 を出す | done | minor | FEAT-0110 |
| [BUG-0005](bugs/BUG-0005-pattern-failure-message.md) | パターン照合の失敗の実行時エラーが GHC の文言・位置と異なる | done | minor | FEAT-0104 |
| [BUG-0006](bugs/BUG-0006-lint-recursive-kind.md) | 関数型を介して自身を含むデータ型で Core Lint がスタックオーバーフローする | done | major | FEAT-0119 |
| [BUG-0007](bugs/BUG-0007-derived-read-gaps.md) | 導出した Read が演算子のフィールド名と逆引用符の中置構築子を読めない | done | minor | FEAT-0119 |
| [BUG-0008](bugs/BUG-0008-newtype-pattern-forces.md) | newtype の構築子パターンが値を評価してしまう | done | major | FEAT-0119 |
| [BUG-0009](bugs/BUG-0009-strict-linear-tuple.md) | タプルの成分の線形専用値が正格に評価されない | done | major | FEAT-0123 |
| [BUG-0010](bugs/BUG-0010-test-header-after-pragma.md) | テストのヘッダが `{-# LANGUAGE #-}` の後にあると読まれない | done | major | FEAT-0125 |
| [BUG-0011](bugs/BUG-0011-borrow-monad-overhead.md) | Borrow モナドのループが線形な受け渡しより約 130 倍遅い | done | major | FEAT-0043 |
| [BUG-0012](bugs/BUG-0012-dead-join-undefined-param.md) | どこからも飛ばれない合流ブロックの引数が LLVM IR で未定義になる | done | major | BUG-0011 |
| [BUG-0013](bugs/BUG-0013-cl-do-last-poly-io.md) | CirkaLang の do の最後の文に exit などの多相な IO を書くと型エラーになる | done | minor | FEAT-0203 |
| [BUG-0014](bugs/BUG-0014-lazy-con-strict-fields.md) | 遅延束縛の構築子の正格フィールドが束縛の時点で評価される | done | major | BUG-0008 |
| [BUG-0015](bugs/BUG-0015-cl-linear-instantiation.md) | CirkaLang で線形型の値が Type の型変数や IO の結果を通じて複製できる | done | critical | FEAT-0212 |
| [BUG-0016](bugs/BUG-0016-opt-stale-known-after-beta.md) | β 簡約の後に既知の構築子の表が古い引数を指す | done | major | FEAT-0220 |
| [BUG-0017](bugs/BUG-0017-cl-invariant-trait-method.md) | トレイトのメソッドを使う不変条件が check で ICE になり、W1231 が誤って出る | done | major | FEAT-0235 |
| [BUG-0018](bugs/BUG-0018-cl-smt-int-wraps.md) | 検証が Int を数学の整数として扱い、ラップする演算で偽の証明が通る | done | critical | FEAT-0235 |
| [BUG-0019](bugs/BUG-0019-cl-meta-table-index.md) | 単一化が作るメタ変数で、メタ変数の位置の表がずれて ICE になる | done | major | FEAT-0235 |
| [BUG-0020](bugs/BUG-0020-lazy-con-captured-thunk.md) | 遅延位置の構築子の正格フィールドに入れた捕捉変数・仮引数が要求前に評価される | done | major | BUG-0014, FEAT-0083 |
| [BUG-0021](bugs/BUG-0021-opt-inline-once-copies.md) | インライン化で、常にインライン化される関数を経由して 1 回だけ呼ばれる関数が指数的に複製される | done | major | FEAT-0241 |
| [BUG-0022](bugs/BUG-0022-cl-case-refines-unsolved-metas.md) | 変数での場合分けが、その変数を引数に持つ未解決のメタ変数を解けなくする | done | major | FEAT-0242 |
| [BUG-0023](bugs/BUG-0023-cl-prim-outside-libraries.md) | 利用者のプログラムに `prim` 宣言を書け、検査のない配列の読み出しでメモリ安全を破れる | done | critical | FEAT-0244 |
| [BUG-0024](bugs/BUG-0024-runtime-tests-descriptor-race.md) | ランタイムの単体テストが記述子番号の再利用で競合し、まれに失敗する | done | minor | FEAT-0242 |
| [BUG-0025](bugs/BUG-0025-runtime-siginfo-size.md) | ランタイムの `siginfo_t` が 8 バイト短く、`sigtimedwait` がスタックを壊す | done | critical | FEAT-0242, FEAT-0047 |
| [BUG-0026](bugs/BUG-0026-cl-instance-solution-with-pending-metas.md) | 型の中の多重定義された演算 (`Tagged (2 + 5) Bool`) でインスタンスの解決が ICE になる | done | minor | FEAT-0250 |
| [BUG-0027](bugs/BUG-0027-mir-partial-application-over-closure-arity.md) | 残りの引数が 8 個を超える部分適用が C0200 になる (`-O0` の extern の `IO` 関数など) | done | major | FEAT-0251 |
| [BUG-0028](bugs/BUG-0028-native-libm-from-compiler-builtins.md) | ネイティブのプログラムが libm の一部の関数 (`cbrt`・`fma` など) をランタイムの compiler-builtins から取る | done | major | FEAT-0252 |
| [BUG-0029](bugs/BUG-0029-checker-evaluates-array-loops.md) | 検査器が配列を作る繰り返しを評価して指数時間・メモリを使う | done | major | FEAT-0254 |
| [BUG-0030](bugs/BUG-0030-type-uses-later-function-silently.md) | 型が後で宣言する関数を使うと、診断なしに誤りの項になる | done | minor | FEAT-0254 |
| [BUG-0031](bugs/BUG-0031-same-call-translated-differently.md) | 同じ呼び出しが証明義務の中で深さによって別の項に訳され、仮定と目標が一致しない | done | major | FEAT-0254 |
| [BUG-0032](bugs/BUG-0032-float-in-change-not-reported.md) | float-in が正格な束縛を遅延にした変更を報告せず、死んだ組が一意な配列を共有にする | done | major | FEAT-0255 |
| [BUG-0033](bugs/BUG-0033-erased-proof-forged.md) | 消去される位置の証明を `panic` や全域でない関数で作れ、型の変換でメモリ安全を破れる | done | critical | FEAT-0231, FEAT-0260 |
| [BUG-0034](bugs/BUG-0034-io-step-chosen-by-case-allocates.md) | `do` の途中の `if c then act else pure ()` が、選んだ動作を反復ごとにクロージャとして作る | done | major | FEAT-0261 |
| [BUG-0035](bugs/BUG-0035-thunk-used-in-several-alternatives.md) | 複数の選択肢で使う遅延束縛が、使わない反復でもサンクとして確保される | done | major | BUG-0034 |
| [BUG-0036](bugs/BUG-0036-borrowed-sibling-keeps-parent.md) | 読むだけのフィールドの借用が、マッチしたオブジェクトを生かし、別のフィールドの in-place 更新がコピーになる | done | major | BUG-0034 |
| [BUG-0037](bugs/BUG-0037-cascading-instance-error.md) | 引数の型が合わないと、その引数で決まる型の制約が E1254 として重ねて報告される | done | minor | FEAT-0262 |
| [BUG-0038](bugs/BUG-0038-memcheck-without-valgrind.md) | `scripts/memcheck.sh` が実行テストを valgrind の下で走らせていない | done | major | FEAT-0096 |
| [BUG-0039](bugs/BUG-0039-small-function-inlining-exponential.md) | 小さい関数の連鎖 (次の関数を 2 か所から呼ぶ) をインライン化すると 1 回の簡約で指数的に複製し、Core の最適化が終わらない | done | major | FEAT-0097 |
| [BUG-0040](bugs/BUG-0040-z3-counterexample-depends-on-load.md) | 検証の反例が Z3 の実行時間で変わり、負荷が高いと `verify/fail/overflow` の期待出力と食い違う | done | minor | BUG-0038 |
| [BUG-0041](bugs/BUG-0041-test-case-without-limits.md) | テストハーネスにケースごとの時間とメモリの上限がなく、終わらない 1 ケースがホストのメモリを使い切る | done | major | FEAT-0097 |
| [BUG-0042](bugs/BUG-0042-valgrind-bypasses-size-classes.md) | valgrind の下ではランタイムのアロケータが大きさのクラスを使わず、すべてを malloc で確保する (64 GiB の予約が断られる) | done | minor | FEAT-1001 |
| [BUG-0043](bugs/BUG-0043-region-check-cost.md) | BUG-0042 の修正で解放ごとの領域の判定が重くなり、binary-trees が 4% 遅くなった | done | minor | BUG-0042 |
| [BUG-0044](bugs/BUG-0044-unused-tls-declaration.md) | デバッグ用ランタイムでの -O0 のビルドが、使わないスレッドのブロックの宣言のためにリンクできない | done | major | FEAT-1027 |
| [BUG-0045](bugs/BUG-0045-mir-text-operator-names.md) | 演算子の名前を持つ関数・構築子の MIR のテキストが読み戻せない | done | minor | FEAT-0014 |
| [BUG-0046](bugs/BUG-0046-lazy-con-unboxed-field.md) | 遅延束縛の構築子の unboxed フィールドが、`!` がないと束縛の時点で計算される | done | minor | BUG-0014 |
| [BUG-0047](bugs/BUG-0047-lint-lambda-bottom.md) | Core Lint が、本体の発散するラムダを含む式を発散とみなし、その枝の線形性を検査しない | done | minor | FEAT-0030 |
| [BUG-0048](bugs/BUG-0048-io-results-forced.md) | IO の結果と `IORef` の中身が、アクションを実行した時点で WHNF に評価される (`return ⊥ >>= k` が失敗する) | done | major | FEAT-0145, FEAT-0057 |
| [BUG-0049](bugs/BUG-0049-gnd-superclasses.md) | newtype の導出したインスタンス (GND) が表現型のスーパークラスの辞書を使う (`Exception` の文脈の `show` が表現型のもの) | done | major | FEAT-0118, FEAT-0145 |
| [BUG-0050](bugs/BUG-0050-exit-code-range.md) | 0〜255 の外の終了コードが成功 (0) などになり、インタプリタとネイティブで違う (aCHC の `exitWith` の負のコードがシグナルで終わらない) | done | major | FEAT-0145, FEAT-0040 |
| [BUG-0051](bugs/BUG-0051-instance-context-loop.md) | 文脈が頭部より大きいインスタンスの解決が止まらない (`instance C [[a]] => C [a]` で型検査が終わらない) | done | major | FEAT-0110, FEAT-0143 |
| [BUG-0052](bugs/BUG-0052-instance-head-scoped-tyvars.md) | ScopedTypeVariables でインスタンスの頭部の型変数がメソッドの本体で有効にならない | done | minor | FEAT-0118, FEAT-0143 |
| [BUG-0053](bugs/BUG-0053-pattern-sig-binding.md) | パターンの型注釈が、存在型・GADT の照合の外では型変数を束縛しない | done | minor | FEAT-0118, FEAT-0140, BUG-0052 |
| [BUG-0054](bugs/BUG-0054-derived-instance-context.md) | 導出したインスタンスの文脈が、型のすべての引数に制約を付ける (使わない引数にも) | done | minor | FEAT-0110, FEAT-0143 |
| [BUG-0055](bugs/BUG-0055-instance-head-display.md) | 診断がインスタンスの頭部を内部の形で表示する (多引数クラスの `#MP3`、括弧のない型の適用) | done | minor | FEAT-0118, FEAT-0143 |
| [BUG-0056](bugs/BUG-0056-duplicate-unsolved-reports.md) | 同じ解けない制約を、要求の数だけ E0608 で報告する | done | minor | FEAT-0110, FEAT-0155 |
| [BUG-0057](bugs/BUG-0057-kind-errors-ice.md) | 種の誤りを診断せず、Core Lint の内部エラーになる | done | major | FEAT-0103, FEAT-0118, FEAT-0143 |
| [BUG-0058](bugs/BUG-0058-local-sig-context-no-vars.md) | 型変数のない局所シグネチャの文脈で Core Lint の内部エラーになる | done | major | FEAT-0110, FEAT-0155 |
| [BUG-0059](bugs/BUG-0059-existential-namesake-display.md) | E0621 の型の表示で、存在型の変数が同じ名前の剛体変数と区別されない | done | minor | FEAT-0140, FEAT-0146 |
| [BUG-0060](bugs/BUG-0060-h98-record-field-types.md) | 共有フィールドの型が構築子ごとに違う Haskell 98 のレコードで Core Lint の内部エラーになる | done | major | FEAT-0146 |
| [BUG-0061](bugs/BUG-0061-malformed-utf8-input.md) | 不正な UTF-8 の入力で aCHC のプログラムが落ちるか不正な文字を作る | done | major | FEAT-0148 |
| [BUG-0062](bugs/BUG-0062-utf8-output-encoding.md) | 出力の符号化がサロゲートと U+DC80〜DCFF の文字を GHC と違って扱う | done | minor | BUG-0061 |
| [BUG-0063](bugs/BUG-0063-partial-output-on-exception.md) | 文字列の途中で例外が起きた `putStr` の出力が GHC と違う | done | minor | BUG-0061 |
| [BUG-0064](bugs/BUG-0064-bindgen-timing-under-load.md) | `bindgen_system_headers` の時間の検査がマシンの負荷で失敗する | done | minor | FEAT-0147 |
| [BUG-0065](bugs/BUG-0065-unwind-through-stack-argument-tail-calls.md) | 引数がスタックに渡る関数への末尾呼び出しを通ると例外のアンワインドが壊れる | done | major | BUG-0061 |
| [BUG-0066](bugs/BUG-0066-z3-tests-without-requires.md) | Z3 で証明する CirkaLang の実行テスト 2 つが Z3 のない環境で飛ばされずに失敗する | done | minor | BUG-0061 |
| [BUG-0067](bugs/BUG-0067-io-caf-keeps-actions.md) | `IO` の CAF (`main` など) が実行した動作の連鎖を保持してメモリを使い切る | done | major | BUG-0063 |
| [BUG-0068](bugs/BUG-0068-surrogate-literals.md) | 文字・文字列のリテラルにサロゲートを書けない | done | minor | BUG-0062 |
| [BUG-0069](bugs/BUG-0069-long-expressions-cirkalang.md) | 長い式の推敲と Core への変換が超線形で、深い式で CirkaLang のコンパイラが異常終了する | done | major | FEAT-0304, BUG-0070 |
| [BUG-0070](bugs/BUG-0070-long-expressions-achc.md) | aCHC で長い式の Core → MIR が超線形で、深い式でコンパイラが異常終了する | done | minor | BUG-0069 |
| [BUG-0071](bugs/BUG-0071-long-expressions-core-analyses.md) | -O2 の正格性解析と効果の解析が長い式で二乗の時間になる | todo | minor | BUG-0070 |
| [BUG-0072](bugs/BUG-0072-impl-wildcard-sort-ice.md) | `impl` の変数の種を `_` と宣言すると、型の変数が多重度 ω になる | done | major | FEAT-0305, FEAT-0250 |
| [BUG-0073](bugs/BUG-0073-trait-method-contracts.md) | `trait` のメソッドと `effect` の操作の契約・部分集合型が内部エラーか誤った診断になる | done | major | FEAT-0305, FEAT-0233, FEAT-0210, FEAT-0261 |
| [BUG-0074](bugs/BUG-0074-refined-functions-as-values.md) | 洗練された仮引数を持つ関数を洗練のない関数の値として使うと、証明義務が生まれない | done | critical | FEAT-0305, FEAT-0306, FEAT-0232, FEAT-0233, FEAT-0234, BUG-0080, BUG-0081 |
| [BUG-0075](bugs/BUG-0075-erased-refinement-checks-dropped.md) | `--contracts=check` が消去される引数の洗練を W0507 で「実行時に検査する」と言いながら検査しない | done | major | FEAT-0305, FEAT-0233, FEAT-0234 |
| [BUG-0076](bugs/BUG-0076-types-passed-at-runtime.md) | 種が型の変数の仮引数を多重度 ω にして型で使うと、Core Lint の内部エラーになる | done | major | FEAT-0305, FEAT-0306, BUG-0072 |
| [BUG-0080](bugs/BUG-0080-refinements-in-data-arguments.md) | データ型と `IO` の引数の中の洗練型が比べられず、洗練のない値が洗練された値として通る | done | critical | BUG-0074, BUG-0081, FEAT-0306, FEAT-0232 |
| [BUG-0081](bugs/BUG-0081-refined-trait-polymorphic-results.md) | トレイトで多相な関数を洗練型で具体化すると、結果も洗練された値として扱われる | done | critical | BUG-0074, BUG-0080, FEAT-0306, FEAT-0232, FEAT-0210 |
| [BUG-0082](bugs/BUG-0082-refinement-aliases-ignored.md) | 型の別名で書いた洗練型が、値の検査にも仮定にも使われない | done | critical | BUG-0074, BUG-0080, FEAT-0306, FEAT-0232 |
| [BUG-0083](bugs/BUG-0083-applied-lambda-result-type.md) | 注釈のないラムダをその場で適用すると、結果の型が「expected `Int`, found `Int`」の不一致になる | done | minor | FEAT-0306, BUG-0076, BUG-0088 |
| [BUG-0084](bugs/BUG-0084-bindgen-uncompilable-names.md) | `cirka bindgen` がコンパイルできない CirkaLang を出力する C の名前と型がある | done | minor | FEAT-0306, FEAT-0048, FEAT-0250 |
| [BUG-0085](bugs/BUG-0085-extern-field-diagnostics-repeated.md) | extern の構造体のフィールドの未定義の型が、同じ所に 5 回報告される | done | minor | FEAT-0306, FEAT-0250 |
| [BUG-0086](bugs/BUG-0086-bindgen-libclang-of-cirka-clang.md) | `CIRKA_LLVM_VERSION` の LLVM がないと、`CIRKA_CLANG` の LLVM の libclang があっても bindgen が libclang を読み込めない | done | minor | FEAT-0306, FEAT-0048, FEAT-1000 |
| [BUG-0087](bugs/BUG-0087-achc-bindgen-names.md) | `achc bindgen` が `$`・ASCII 以外の文字・`_` の後の数字で始まる C の名前で、aCHC がコンパイルできない Haskell を出力する | done | minor | FEAT-0306, FEAT-0048, FEAT-0130, BUG-0084 |
| [BUG-0088](bugs/BUG-0088-nested-lambda-parameter-types.md) | 注釈のない入れ子のラムダをその場で適用すると、内側の仮引数の型が解けない | todo | minor | BUG-0083, FEAT-0306 |
| [BUG-0089](bugs/BUG-0089-legacy-parser-binder-retries.md) | legacy の構文解析が、入れ子の `(x : (y : …))` に指数的な時間をかける | todo | minor | BUG-0069, FEAT-0306 |
| [BUG-0110](bugs/BUG-0110-to-v2-deep-nesting-quadratic.md) | `cirka fmt --to-v2` が、数千段の入れ子の legacy の宣言で、E1012 を出すまでに段数の 2 乗の時間とメモリを使う | todo | minor | FEAT-0306, BUG-0069, BUG-0089 |
| [BUG-0111](bugs/BUG-0111-show-string-list-quadratic.md) | Prelude の `show` (String と List) が、出力の長さの 2 乗の時間を使う | done | minor | FEAT-0306 |
| [BUG-0112](bugs/BUG-0112-let-tail-var-not-reduced.md) | Core の簡約が `let x = e in x` を、`e` が構成子・静的な値・未評価の変数のとき `e` にしない | todo | minor | FEAT-0306, FEAT-0254 |
| [BUG-0113](bugs/BUG-0113-whnf-params-utup-fields.md) | Core の `whnf_params` が、積の合流 (UTup) の欄を評価済みと見なさない | done | minor | FEAT-0306, FEAT-1009, BUG-0112 |
| [BUG-0114](bugs/BUG-0114-instance-resolution-drops-refinements.md) | インスタンスの解決が洗練型を基の型として照合し、洗練された実装が洗練のない目標に答える | done | critical | BUG-0081, BUG-0121, BUG-0080, FEAT-0307 |
| [BUG-0115](bugs/BUG-0115-lambda-before-argument-takes-base-type.md) | 引数より先に推敲するラムダの仮引数が基の型になり、洗練を保つ関数の本体を示せない | todo | minor | BUG-0081, BUG-0080, FEAT-0306, FEAT-0307 |
| [BUG-0116](bugs/BUG-0116-growing-type-loop-runs-out-of-fuel-slowly.md) | 引数が育つ型の計算の無限ループが、燃料切れ (E1220) を報告するまでに 150 秒を超える | todo | minor | BUG-0114, FEAT-0307 |
| [BUG-0117](bugs/BUG-0117-refined-implicit-arguments-unchecked.md) | 単一化で解いた暗黙の引数の洗練が、呼び出しの所で証明も検査もされない | done | major | FEAT-0307, BUG-0121, BUG-0075, FEAT-0305 |
| [BUG-0120](bugs/BUG-0120-runtime-implicit-from-erased-variable-ice.md) | 実行時に渡す暗黙引数を消去された変数から推論すると TT Lint の内部エラーになる | done | major | FEAT-0307, FEAT-0305, BUG-0076 |
| [BUG-0121](bugs/BUG-0121-impl-variable-refinement-unchecked.md) | `impl` の変数の種の精緻化 (部分集合型) が、インスタンスを使う所で証明も検査もされない | done | major | FEAT-0307, FEAT-0305, FEAT-0234 |
| [BUG-0122](bugs/BUG-0122-v2-diagnostics-legacy-wording.md) | v2 のファイルの診断の文と案内に legacy の書き方 (多重度の数字など) が残る | done | minor | FEAT-0307, FEAT-0306 |
| [BUG-0123](bugs/BUG-0123-show-string-invalid-utf8.md) | Prelude の `show` が、UTF-8 でない文字列で範囲の外を読み、別のバイトを書く | done | minor | BUG-0111 |
| [BUG-0124](bugs/BUG-0124-erased-match-reported-twice.md) | 消去された変数での場合分けが、同じ位置で E0304 を 2 回報告する | done | minor | BUG-0122 |
| [BUG-0125](bugs/BUG-0125-long-let-chains-cirkalang.md) | CirkaLang の長い `let` の列を、推敲の後の段が再帰でたどる | todo | minor | BUG-0069, BUG-0070 |
| [BUG-0126](bugs/BUG-0126-base-only-marking-cost.md) | 基の型だけを取るメタ変数の印付けが値を何度も複写し、Vulkan のゲートで推敲が 1.6 倍遅い | done | major | BUG-0081, FEAT-0307, FEAT-0306, FEAT-0255 |
| [BUG-0127](bugs/BUG-0127-probe-out-of-fuel-silences-errors.md) | 組の型かどうかを調べる試しの推論が燃料を使い切ると、その定義の残りの誤りが報告されない | done | major | BUG-0069, BUG-0070, BUG-0081 |
| [BUG-0128](bugs/BUG-0128-core-opt-slow-on-deep-expressions.md) | -O2 の Core の最適化が、深い式で長くかかる (`+` の 20,000 項で 323 s) | todo | minor | BUG-0069, BUG-0129 |
| [BUG-0129](bugs/BUG-0129-core-to-mir-cost-on-long-lists.md) | 長いリストのリテラルで、Core から MIR への変換の時間とメモリが大きい (40,000 要素で 7.1 GB) | done | major | BUG-0069, BUG-0128 |
| [BUG-0147](bugs/BUG-0147-verifier-accepts-partly-defined-variables-at-joins.md) | MIR の検証器が、合流で一部の経路だけが定義する数 0 の変数を通す | done | major | FEAT-1035 |
| [BUG-0151](bugs/BUG-0151-test-counts-glued-summary.md) | `scripts/test-counts.py` が libtest の結果の語に続いたハーネスの要約を数え落とす | done | minor | FEAT-1036, FEAT-1037 |
| [BUG-0154](bugs/BUG-0154-staticlib-math-from-compiler-builtins.md) | `--emit=obj\|staticlib` の静的なリンクで、数学関数が compiler-builtins の弱い記号に解決されうる | todo | minor | FEAT-1040, BUG-0028 |
| [BUG-0159](bugs/BUG-0159-win64-seh-epilogue-thunk-stubs.md) | Microsoft x64 で uwtable を付けるとサンクの入口が clang-23 で止まる | todo | minor | FEAT-0054, ADR-243 |
| [BUG-0160](bugs/BUG-0160-macos-signal-numbers.md) | macOS ではプログラムが見るシグナルの番号が Linux と違う | todo | minor | FEAT-0053, ADR-259 |
| [BUG-0165](bugs/BUG-0165-interp-os-layer-unsupported-on-windows.md) | Windows のインタプリタは OS 層 (ディレクトリ・子プロセス) を使えない | todo | minor | FEAT-0054, FEAT-1035 |
| [BUG-0166](bugs/BUG-0166-interp-foreign-calls-need-x86-64-unix.md) | arm64 と Windows のインタプリタは C の関数を呼べない | todo | minor | FEAT-0053, FEAT-0054, FEAT-1035 |
| [BUG-0169](bugs/BUG-0169-interp-os-layer-macos-unverified.md) | インタプリタの OS 層は macOS 向けに整えたが、動かして確かめていない部分が残る | todo | minor | FEAT-0053, FEAT-1035 |
| [BUG-0170](bugs/BUG-0170-macos-errno-round-trip.md) | macOS で set_errno した値が errno で戻らない | done | major | FEAT-0053 |
| [BUG-0171](bugs/BUG-0171-macos-errno-zero.md) | macOS で成功の後の errno が 1067 になる (getContents) | done | major | FEAT-0053, BUG-0170 |
| [BUG-0172](bugs/BUG-0172-apple-clang-musttail.md) | Apple の clang で musttail の末尾呼び出しが失敗する | done | major | FEAT-0053 |
| [BUG-0176](bugs/BUG-0176-remote-owner-rustup-on-first-install.md) | remote.sh の初回のインストールで利用者自身の rustup が動く | done | major | FEAT-0052, BUG-0177, BUG-0178 |
| [BUG-0177](bugs/BUG-0177-remote-temporary-files-outside-workdir.md) | remote.sh の build・run が作業ディレクトリの外に一時ファイルを作る | done | major | FEAT-0052, BUG-0176, BUG-0178 |
| [BUG-0178](bugs/BUG-0178-remote-sync-leaves-stale-files.md) | remote.sh の sync が git から消えたファイルを遠隔に残す | done | major | FEAT-0052, BUG-0176, BUG-0177 |
| [BUG-0179](bugs/BUG-0179-module-lookup-case-insensitive-fs.md) | 大文字と小文字を区別しないファイルシステム (macOS, Windows) でモジュールのファイルを取り違え、aCHC が止まらず CirkaLang が偽の循環を報告する | done | major | FEAT-0052, FEAT-0053, FEAT-0054 |
| [BUG-0180](bugs/BUG-0180-kqueue-event-mapping.md) | kqueue のイベントの写しが epoll と違う | done | major | FEAT-0053 |
| [BUG-0181](bugs/BUG-0181-xnu-per-thread-sigpending.md) | XNU の sigpending はスレッドごとで、別のスレッドの待ちがシグナルを取れない | done | major | FEAT-0053 |
| [BUG-0182](bugs/BUG-0182-libm-cbrt-differs.md) | libm_link が glibc の cbrt の丸めに頼っている | done | minor | FEAT-0053, BUG-0028 |
| [BUG-0189](bugs/BUG-0189-module-lookup-unicode-normalization.md) | モジュール名のファイル探索が、Unicode の正規化 (NFC と NFD) の違うファイル名を区別する (macOS の HFS+・APFS) | todo | minor | BUG-0179 |
| [BUG-0192](bugs/BUG-0192-import-alias-equal-to-module-name.md) | `import A as A;` は通るが、修飾名 `A.x` を使った所で「import していない」(E1101) になる | done | minor | FEAT-0313 |
| [BUG-0193](bugs/BUG-0193-core-to-mir-cost-on-deep-case-chains.md) | 深い `case` の鎖や、関数を要素に持つ長いリストで、Core から MIR への変換が 2 乗の仕事をする (枝ごとの環境の写し・`predecessors()`・`RetWalk`・`lifted_env`) | done | minor | BUG-0069, BUG-0129 |
| [BUG-0194](bugs/BUG-0194-export-type-checks-leftovers.md) | 書き出す関数の型の検査とヘッダの細かい残り (深さの数え方・型引数のある自己参照・名前) | done | minor | FEAT-0313 |
| [BUG-0195](bugs/BUG-0195-staticlib-into-rust-host-duplicate-lang-items.md) | Cirka の静的なライブラリを Rust のプログラムにリンクすると、ランタイムの `rust_begin_unwind`・`rust_eh_personality` が std とぶつかる | done | minor | FEAT-1040, FEAT-1041, BUG-0154 |
| [BUG-0199](bugs/BUG-0199-export-type-walk-exponential.md) | 書き出す関数の型の検査とヘッダの綴りが、入れ子の関数ポインタの幅に対して指数時間になる | done | minor | FEAT-0313, BUG-0194 |
| [BUG-0200](bugs/BUG-0200-c-long-on-llp64-windows.md) | Windows (LLP64) で C の `long` を 64 ビットで渡す (対応するまで拒む) | done | major | FEAT-0054, FEAT-0313 |
| [BUG-0203](bugs/BUG-0203-macos-universal2-slices-swapped.md) | macOS の universal2 の `cirka` と `achc` で、arm64 のスライスが入れ替わっている | done | major | FEAT-0053 |
| [BUG-0204](bugs/BUG-0204-cross-check-own-usage-mark.md) | クロスビルドの検査が、スライスが自分のプログラムであることまでは確かめない | done | minor | FEAT-0053, BUG-0203 |
| [BUG-0205](bugs/BUG-0205-ci-bench-ir-threads-noisy.md) | ci-bench の命令数が、スレッドを使うプログラムで実行ごとに揺れ、誤って「Ir slow」の印が付く | done | minor | FEAT-1046, FEAT-0262 |
| [BUG-0210](bugs/BUG-0210-export-cycle-key-normalizes-aliases.md) | 書き出しの型の循環の鍵が、別名で入れ子にした型を引数に持つ包む型で指数の大きさになる | todo | minor | BUG-0199, BUG-0194, FEAT-0313 |
| [BUG-0211](bugs/BUG-0211-export-stacked-memo-whole-stack-key.md) | 書き出しの型の検査とヘッダの覚えた表が道全体を鍵にし、包む型が段ごとに違うと道の数だけたどる | todo | minor | BUG-0199, BUG-0210, FEAT-0313 |
| [BUG-0212](bugs/BUG-0212-fmt-flat-operator-breaks.md) | `cirka fmt` が、強さの違う演算子の並ぶ式を折り返すとき、すべての演算子の前で改行し、`a == b` を 2 行に割る | done | minor | FEAT-0306, FEAT-0320 |
| [BUG-0213](bugs/BUG-0213-musttail-wide-results.md) | 結果が多い関数の末尾呼び出しで、LLVM が `musttail` の末尾呼び出しを作れずに異常終了する | done | major | FEAT-0065, FEAT-0319 |
| [BUG-0214](bugs/BUG-0214-ci-runner-killed-by-runaway-app.md) | app のテストが暴走すると、CI のランナーがメモリを使い切って止まり、ログも残らない | done | major | FEAT-0325 |
| [BUG-0215](bugs/BUG-0215-harness-waits-on-grandchildren.md) | app のハーネスは、プログラムが終わったあとも、パイプを持つ孫のプロセスの終わりを待つ | done | minor | FEAT-0326 |
| [BUG-0220](bugs/BUG-0220-show-float-cut-at-64-bytes.md) | `show` と `print` の `Float` は、位取りの形が 64 バイトを越えると黙って切れる | done | major | FEAT-0320 |
| [BUG-0221](bugs/BUG-0221-shell-refuses-inherited-descriptors.md) | シェルの `n>&m` は、受け継いだ記述子 3〜9 を拒む (sh は書く) | done | minor | FEAT-0319 |
| [BUG-0250](bugs/BUG-0250-checker-runs-closed-test-computations.md) | 型検査が、テストのブロックの閉じた計算を実行して、メモリを使い尽くす | done | major | FEAT-0325 |
| [BUG-0251](bugs/BUG-0251-demanded-evaluation-copies-values.md) | 型検査の要求された評価は値を共有せずに写すので、燃料の内でもメモリが指数的に増えうる | todo | minor | BUG-0250 |
| [BUG-0252](bugs/BUG-0252-identical-stuck-matches-selected-first.md) | 同じ閉じた呼び出しで止まった同一の場合分けを比べるとき、構造の比較の前に両側を評価する | todo | minor | BUG-0250 |
| [BUG-0253](bugs/BUG-0253-open-stuck-match-reaches-lowering.md) | 実行時の変数で止まった場合分けを型の引数に書くと、降ろす段が内部の誤り (case on a non-variable) で止まる | done | minor | BUG-0250 |
| [BUG-0255](bugs/BUG-0255-cpr-fixpoint-never-ends.md) | セルフホストを -O2 でビルドすると、Core の最適化の「積の結果」(CPR) の段が終わらない | done | major | FEAT-0314 |
| [BUG-0271](bugs/BUG-0271-mir-verifier-jump-redefines-owned-params.md) | MIR 検証器は、`jump` がまだ所有しているブロックの引数を定義し直すのを見逃す | done | minor | FEAT-0316 |
| [BUG-0272](bugs/BUG-0272-mir-perceus-let-discard-leak.md) | `cirka-mir` の Perceus が `let _` の所有の結果を解放しない | done | minor | FEAT-0316, BUG-0271 |
| [BUG-0281](bugs/BUG-0281-selfhost-o2-build-takes-500s.md) | Stage 0 (`cirka`) は、セルフホストを `-O2` でビルドするのに約 500 秒かかる | done | major | FEAT-0318, BUG-0255 |
| [BUG-0284](bugs/BUG-0284-lifted-local-named-like-a-worker.md) | λ 持ち上げた局所関数の名前が worker の名前と重なると、元の関数が分割されない | done | minor | BUG-0281 |
| [BUG-0286](bugs/BUG-0286-trait-method-names-like-workers.md) | トレイトのメソッドの名前が `w`・`c`・`io` だと、Core で worker の名前の形になる | todo | minor | BUG-0284 |
| [BUG-0287](bugs/BUG-0287-validation-layer-output-not-checked-in-interpreter-pass.md) | 実行試験のインタプリタの実行では、Vulkan の検証レイヤーの出力が検査されない | done | minor | FEAT-0251, FEAT-0331 |
| [BUG-0285](bugs/BUG-0285-statement-if-in-do-with-implicit-region-ice.md) | `if` を文として置いた `do` ブロックで、暗黙のリージョンを持つ関数を呼ぶと ICE になる | done | major | FEAT-0331 |
| [BUG-0290](bugs/BUG-0290-interpreter-c-symbols-shared-across-tests.md) | ハーネスの中のインタプリタの実行で、試験どうしの C の補助の記号が衝突する | done | major | FEAT-0331, BUG-0287 |
| [BUG-0300](bugs/BUG-0300-dense-kernel-prims-missing.md) | CirkaLang の prim 表と lowering に、密数値配列のカーネルの prim がない | done | major | FEAT-0328 |
| [BUG-0318](bugs/BUG-0318-wsi-ignores-minimized-size-with-current-extent.md) | 面の currentExtent が決まっていると、最小化の 0 × 0 が効かない | done | minor | FEAT-0335 |
| [BUG-0319](bugs/BUG-0319-gui-window-has-no-swapchain-stats.md) | `Gui` のウィンドウから作り直しの回数を読めない | done | minor | FEAT-0335 |
| [BUG-0322](bugs/BUG-0322-sdl-error-text-read-after-round-trip.md) | macOS で最初のスレッドが持つ文字列 (`SDL_GetError` の文言・文字入力の事象の文) を往復のあとに読む | done | major | FEAT-0335 |
| [BUG-0327](bugs/BUG-0327-first-order-solution-kept-after-failure.md) | 一次近似の単一化が失敗しても、その中で付けたメタ変数の解が残る (領域の逃げの注記が出ない) | done | minor | FEAT-0335 |
| [BUG-0328](bugs/BUG-0328-dense-rmsnorm-short-slow.md) | `Std.Dense` の `rmsnorm` が短い長さで Rust・C より遅い (256 で約 0.27 倍) | todo | minor | FEAT-0330 |
| [BUG-0329](bugs/BUG-0329-aarch64-tailcc-sibcall-leaves-stack-args.md) | macOS arm64 で、スタック引数を取る `tailcc` 関数が C の関数を末尾で呼ぶと、スタック引数が残る | done | critical | FEAT-0335 |
| [BUG-0330](bugs/BUG-0330-mir-roundtrip-tests-bless-wrong-output.md) | MIR の入れ直しの試験が、bless の実行で期待出力を誤った値に書き換えて通る | done | minor | FEAT-0328 |
| [BUG-0331](bugs/BUG-0331-windows-child-test-text-mode-stderr.md) | Windows で `dense::tests::an_error_ends_a_program_that_does_not_unwind` が落ちる (子の標準エラーがテキストモードのままで、改行が CRLF になる) | done | minor | FEAT-0328, FEAT-0335, FEAT-0054 |
| [BUG-0332](bugs/BUG-0332-targets-sweep-fails-under-case-filter.md) | 対象ごとのオブジェクトの試験が、ケースの絞り込み (`ci-cases`) のもとで、絞り込む前の件数と比べて落ちる | done | minor | FEAT-0054, FEAT-1047 |
| [BUG-0333](bugs/BUG-0333-gui-net-together-times-out-under-valgrind.md) | `gui_net_together` が valgrind のもとで、返事を待つ 30 秒の上限を過ぎて落ちる | done | minor | FEAT-0335, FEAT-1047 |
| [BUG-0334](bugs/BUG-0334-arm64-tailcc-overflow-area-cost-unmeasured.md) | macOS arm64 で、`tailcc` の溢れた引数をスレッドの領域に置く分の性能が計られていない | done | minor | BUG-0329 |
| [BUG-0335](bugs/BUG-0335-headless-cues-scanned-every-frame.md) | 画面なしの窓 (`Gui.Headless`) が、フレームごとに台本の残りの事象をすべてたどる | done | minor | FEAT-0335 |
| [BUG-0336](bugs/BUG-0336-table-pipes-cut-columns.md) | 表のセルの中の縦線が、GitHub で表の列を切る | done | minor | FEAT-0342, FEAT-0308 |
| [BUG-0337](bugs/BUG-0337-bullet-hell-mac-frame-time.md) | 弾幕の一番重い場面で、Mac の実機のフレームの時間の p99 が回によって 8 ミリ秒を超える (`setSprites`) | done | major | FEAT-0342 |
| [BUG-0338](bugs/BUG-0338-png-writer-stack-per-byte.md) | 最後のフレームを PNG に書くと、1920×1440 の絵で Mac のスタックがあふれる (`Vulkan.Image.png` がバイトごとに再帰する) | done | major | FEAT-0343, FEAT-0342 |
| [BUG-0339](bugs/BUG-0339-cirkalang-specialized-copies-make-thunks.md) | CirkaLang の `foldl` の特化の写し (FEAT-0061) が、積み上げ値を 1 要素ごとにサンクにする (評価でリストの長さの深さの再帰になる) | done | critical | BUG-0338, FEAT-0061 |
| [BUG-0340](bugs/BUG-0340-strict-field-variables-assumed-evaluated.md) | 変数をすべて評価済みとみなすため、正格なフィールドにサンクでありうる変数を持つ構築子の `let!` が、その変数を評価しなくなる (aCHC の `let !w = W x`。float-in・辞書の `let` の大域化・単純化器の既知の構築子) | done | critical | BUG-0339 |
| [BUG-0341](bugs/BUG-0341-ci-skips-ghc-comparisons.md) | CI のテストは GHC と比べない (`CIRKA_GHC` がコンテナに渡らず、比べないことがどこにも出ない) | done | major | FEAT-1036 |
| [BUG-0342](bugs/BUG-0342-callback-struct-arguments-read-late.md) | C から呼ばれる関数 (コールバックと輸出) の値渡しの構造体の引数が、C のアドレスを後で読むサンクになる | done | critical | BUG-0339, FEAT-1050 |
| [BUG-0343](bugs/BUG-0343-ir-text-overflows-test-stack.md) | `ir_text` が大きなプログラムでテストのスレッドのスタックをあふれさせる | done | minor | BUG-0340, FEAT-0336 |
| [BUG-0344](bugs/BUG-0344-ir-growth-after-bug0340.md) | BUG-0340 の直しの後、参照数と箱のコードで IR が大きくなる (worker/wrapper が箱をほどかない、値を CPS の奥まで運ぶ) | done | minor | BUG-0340, BUG-0339, BUG-0343 |
| [BUG-0345](bugs/BUG-0345-callback-late-leftover-count-varies.md) | `callback_struct_args_late` のリリースのランタイムで、残るオブジェクトが時々 1 つ多い (デバッグは 2、リリースは 3) | done | major | BUG-0342, BUG-0344 |
| [BUG-0346](bugs/BUG-0346-drop-spec-nested-fields.md) | drop の特殊化が、入れ子の欄 (欄の欄) の dup を扱わない (BUG-0344 の木で `bench/lazy-nth` が 1.37 倍遅い) | done | major | BUG-0344, FEAT-1055 |
| [BUG-0347](bugs/BUG-0347-reuse-nested-fields.md) | 欄の欄を取り出す形で、再利用 (FBIP) が効かない (BUG-0344 の木で `bench/lazy-nth` の命令数が 1.103 倍) | done | major | BUG-0346, BUG-0344, FEAT-1055 |
| [BUG-0348](bugs/BUG-0348-dead-strict-box-after-cpr.md) | CPR の worker に、使わない正格な束縛 (`Lazy#` の箱とサンク) が残る (`bench/lazy-nth` の `mapS` で 1 要素ごとに割り当て 2 つが無駄) | done | minor | BUG-0347, BUG-0344 |
| [BUG-0349](bugs/BUG-0349-macos-cirka-minos-13.md) | macOS の `cirka`・`achc` が macOS 13.0 を要求する (対象は 11.0) | done | major | FEAT-0354 |
| [BUG-0350](bugs/BUG-0350-moltenvk-minos-12.md) | 同梱の MoltenVK 1.4.2 が macOS 12.0 を要求する (配布の下限は 11.0) | done | minor | BUG-0349 |
| [BUG-0351](bugs/BUG-0351-achc-version-unknown-in-docker.md) | Docker の中で作った `achc` の `--version` が `aCHC unknown` を出す | done | minor | FEAT-0351 |
| [BUG-0352](bugs/BUG-0352-mingw-link-warnings-hidden.md) | mingw の形のリンクで lld の警告が利用者に見えない | done | major | FEAT-0351, FEAT-0347 |
| [BUG-0353](bugs/BUG-0353-unix-link-warnings-hidden.md) | Linux・macOS のリンクで、成功したときのリンカの警告が利用者に見えない | todo | minor | BUG-0352, FEAT-0351 |
| [BUG-0354](bugs/BUG-0354-stand-in-clang-etxtbsy.md) | 偽の clang を書いた直後に起動する試験が、まれに「Text file busy」で落ちる | done | minor | BUG-0352, FEAT-0347 |
| [BUG-0355](bugs/BUG-0355-other-fresh-scripts-etxtbsy.md) | 偽の道具を書いた直後に起動するほかの試験も、「Text file busy」で落ちうる | done | minor | BUG-0354 |

新しいチケットは `features/_TEMPLATE.md` / `bugs/_TEMPLATE.md` をコピーして作成する。
