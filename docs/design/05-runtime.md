# 05. ランタイム (`cirka-runtime`)

aCHC と CirkaLang で共有する、Rust で書いた `#![no_std]` の静的ライブラリ `libcirka_rt.a`。依存は libc のみ。
生成コードからは C ABI (`extern "C"`) で呼ばれる。ホットパス(dup/drop の高速経路、確保の高速経路)は
コード生成側で LLVM IR としてインライン展開し、遅い経路だけランタイムを呼ぶ。

ビルドは `release`(既定)と `debug`(検証付き)の2種類。`achc --runtime=debug` で切り替える。

## 1. オブジェクト表現

すべての boxed オブジェクトは 8 バイトのヘッダを持つ。

```
 0        4      6      7      8
 +--------+------+------+------+----------------------------
 | rc:i32 | tag  | nptr | kind | fields...
 +--------+------+------+------+----------------------------
           u16    u8     u8
```

| フィールド | 意味 |
|------------|------|
| `rc` | `> 0`: 単一スレッドの参照数 / `< 0`: スレッド共有(アトミック、絶対値が参照数) / `0`: 不死(静的・リージョン)。生成コードの静的なオブジェクト (文字列リテラル・引数のない構築子・静的な大域変数) は読み取り専用の定数に置く (FEAT-1020) ので、ランタイムは RC 0 のオブジェクトのヘッダにもフィールドにも書き込まない (`dup` / `drop` / 共有マーク / 循環の検査は RC 0 を飛ばす) |
| `tag` | 構築子番号 (CON)、またはクロージャのアリティなど kind ごとの意味 |
| `nptr` | 先頭から何個のフィールドが RC 対象のポインタか (255 以上は拡張ヘッダ) |
| `kind` | 下表 |

**フィールドは「ポインタ → 非ボックス値」の順に並べる**(Lean 4 と同じ)。汎用の解放ルーチンは `nptr` 個のポインタを drop して、オブジェクトを解放するだけでよい。

| kind | 内容 |
|------|------|
| `CON` | データ構築子。フィールド |
| `FUN` | クロージャ: `code_ptr`, `arity`, 捕捉変数 |
| `PAP` | 部分適用: 関数オブジェクト + 適用済み引数 |
| `THUNK` | 未評価: `code_ptr` + 捕捉変数 |
| `BLACKHOLE` | 評価中のサンク |
| `IND` | 評価済みサンク → 値へのポインタ |
| `ARRAY` | `len` + ポインタ要素 (boxed 配列。aCHC の `Cirka.Array`) |
| `BYTES` | `len` + 生バイト (非ボックス配列、`ByteArray#` 相当。aCHC の `Cirka.Array.Unboxed` は 8 バイトの語の列) |
| `BIGINT` | (予約・未使用) 多倍長整数は `BYTES` に `cirka-bigint` の符号化 (符号 1 バイト + u32 limb のリトルエンディアン) で格納する (FEAT-0114) |
| `FOREIGN` | 外部ポインタ + 解放関数 (`ForeignPtr`) |
| `MUTVAR` | `IORef`/`STRef` |
| `MVAR` | 同期オブジェクト: 語 0 が同期構造を指す。tag 0 `MVar`、1 チャネル、2 スレッドのハンドル (§9.4、FEAT-0045) |
| `DENSE` | 密数値配列 (kind 12、[19-dense-simd.md](19-dense-simd.md) §5、FEAT-0328): tag が要素の種類の番号、語 0〜3 が要素数・データのアドレス・データのバイト数・持ち主。データはオブジェクトの中の 64 バイト境界から (大きさは `40 + 56 + データのバイト数`)。`nptr = 1` なら語 3 が外部の記憶域を持つオブジェクトへの数えられた参照 (`ptr_fields` は `(3, nptr)`) で、書き込めない。関数は `cirka_dense_*` (同 §8.2、`cirka_rt.h`) |

- 引数なし構築子・小さい `Int`/`Char`(-16〜255)は静的オブジェクトを共有し確保しない。
- `Int`/`Double` などは、正格性解析と特殊化で多くの場合 unbox される(boxed は多相位置のみ)。
- 将来の最適化候補: ポインタ下位ビットへの小整数・引数なし構築子の埋め込み(タグ付きポインタ)。

## 2. 公開 ABI (抜粋)

```c
// 確保と解放
void*  cirka_alloc(size_t size);                 // 遅い経路。ヘッダは呼び出し側が初期化
void   cirka_free_object(void* obj);             // RC が 0 になったオブジェクトを解放 (ワークリストで反復。
                                                 // ポインタのフィールドがなければすぐ解放、FEAT-1014)
void   cirka_dec_ref_slow(void* obj);            // 共有(アトミック)オブジェクトの drop
void   cirka_mark_shared(void* obj);             // 到達可能な全オブジェクトを共有マーク

// 評価
void*  cirka_force(void* thunk);                 // サンク評価 (ブラックホール・IND 書き換え)
void*  cirka_array_unique(void* a);              // 一意なら a、共有ならコピー (in-place 更新の前。FEAT-0123)

// 循環回収器 (--cycles=collect。04-memory-model.md §5、FEAT-0126)
void   cirka_cycles_enable(void);                // 生成した cirka_main が最初に呼ぶ
void   cirka_cycle_candidate(void* o);           // o (借用) を根に記録 (根のバッファが参照を 1 つ持つ)。有効でなければ何もしない

// リージョン (04-memory-model.md §6、FEAT-0049)。セルは整数 (アドレス) で指す
void*   cirka_region_new(void);                  // リージョン (FOREIGN オブジェクト、所有)
int64_t cirka_region_free(void* r);              // 終了: 全セルを drop しページを返す (冪等)
int64_t cirka_region_cell(void* r, void* v);     // v (借用) を持つ新しいセル
void*   cirka_region_get(int64_t cell);          // セルの値 (呼び出し側の参照)
int64_t cirka_region_set(int64_t cell, void* v); // セルの値を v (借用) に置き換え、古い値を drop
void*  cirka_bytes_unique(void* b);              // 同上 (BYTES)

// バイト列の操作 (FEAT-0095)。範囲は入口で 1 回検査し、外れていれば panic ("index out of bounds")
int64_t cirka_bytes_copy(void* dst, int64_t off, void* src, int64_t i, int64_t n); // memmove。dst は一意 (書き込み中)
int64_t cirka_bytes_index(void* s, int64_t b, int64_t i, int64_t j);  // memchr。[i, j) で最初の b の位置、なければ -1
int64_t cirka_bytes_eq(void* s, int64_t i, void* t, int64_t j, int64_t n); // memcmp。等しければ 1
void*  cirka_bytes_resize(void* b, int64_t n); // b を消費し長さ n の BYTES を返す (内容は先頭から保つ。伸ばした部分は 0)。一意な malloc の塊は realloc でその場で伸縮 (FEAT-0096)
void*  cirka_bytes_from(const void* p, size_t n); // p の n バイトの写しの BYTES。n が 0 ならランタイムの静的な空文字列 (不死。読み込みの空の結果は確保しない、FEAT-1002。MIR インタプリタも同じ外部関数の空の結果を数えない)。64 バイトまでは両端から重ねた 16 (8・4・1) バイトの読み書きで写し、memcpy を呼ばない (FEAT-1022)
void*  cirka_apply_n(void* fun, size_t n, void** args);   // 未知関数の適用 (eval/apply)

// 並行性 (§9、FEAT-0045)。ポインタ引数は借用
void*   cirka_thread_spawn(void* io);            // IO の動作を新しいスレッドで実行。ハンドルを返す
void*   cirka_thread_join(void* h);              // 終了を待って結果を返す (何度でも)
int64_t cirka_thread_id(void);                   // 1 が main のスレッド
void*   cirka_mvar_new(void* v);                 // v を持つ MVar。空は cirka_mvar_new_empty()
void*   cirka_mvar_take(void* m);                // ほかに put / read / try_take / try_put
void*   cirka_mvar_try_take(void* m, void* d);   // 空なら d (dup) を返す。呼び出し側はポインタで比べる
void*   cirka_chan_new(void);                    // ほかに send / recv / try_recv(c, d) / chan_len
int64_t cirka_mutvar_cas(void* r, void* old, void* new); // 値が old なら new に置き換えて 1

// イベントループとソケット (§10、FEAT-0046)。ポインタ引数は借用、失敗は -errno
void*   cirka_loop_new(void);                    // 呼んだスレッドのループ。ほかに watch / unwatch / events / timer / cancel / run / stop
void*   cirka_loop_current(void);                // run 中のループ (コールバックはループを捕捉せずにこれで得る)
void*   cirka_loop_remote(void* l);              // 受け口。cirka_remote_post(rm, io) はどのスレッドからでも呼べる
int64_t cirka_loop_blocking(void* l, void* work, void* done); // work をスレッドプールで実行し、done r をループで呼ぶ
int64_t cirka_net_listen(void* host, int64_t port, int64_t backlog); // ほかに accept / connect / send / resolve …

// 実行時エラー
_Noreturn void cirka_panic(const char* msg, size_t len);   // 内部エラー (捕まえられない。FEAT-0040 の後)
void    cirka_panic_bytes(void* msg);            // メッセージの例外 (アンワインドの様式では保留の枠に置く。§6.2)
int64_t cirka_exception_is_message(void* v);     // 例外の値が BYTES (ランタイムのメッセージ) なら 1 (純粋。FEAT-0145)
void    cirka_exception_hook(int64_t (*hook)(void* v)); // 捕まらなかった例外のフックを登録 (cirka_main が呼ぶ。§6.5)
void    cirka_report_error(void* msg);           // `<prog>: <msg>` を標準エラーへ (標準出力を先に書き出す。§6.5)

// 終了 (§7)
_Noreturn void cirka_exit(int64_t code);         // 終了コードで終える (0〜255 の外は 255)
_Noreturn void cirka_exit_signal(int64_t sig);   // 終了の後始末の後、シグナル sig の既定の動作で終える (終わらないシグナルは 255。FEAT-0145、BUG-0050)

// 起動
int    main(int argc, char** argv);              // ランタイムが提供。cirka_main_closure を実行
```

## 3. アロケータ

- `CIRKA_ALLOC=cirka`(既定): サイズクラス(8 バイト刻み〜256B)ごとのスレッドローカルなフリーリスト + 64KiB ページを `mmap`。
  大きなオブジェクトは `malloc`。Haskell は小さなオブジェクトを大量に確保・解放するため、フリーリストの高速経路は生成コードにインライン化する
  (FEAT-1027、ADR-121、07-backend.md §2): 確保はクラスのリストから先頭を外して `allocs` を増やし (空ならランタイムの `cirka_alloc`)、
  大きさのわかるセルの解放はスレッドの状態の `free_fast` が 1 ならリストに積む (0 ならランタイムの `cirka_free_raw`)。`free_fast` は、
  ランタイムの解放が領域 (方式 1) のオブジェクトを解放したときに 1 になる。方式 1 では小さなオブジェクトはすべて領域から確保されるので、
  生成コードが積むセルはどれも領域のもの。方式 2 (`CIRKA_ALLOC=system`) と何も解放していないスレッドは 0 のままで、`malloc` の塊が
  フリーリストに入ることはない。生成コードが読み書きする TLS ブロックのオフセットはランタイムのテストで固定する。
  領域の状態 (先頭・大きさ・方式) とページごとのサイズクラスの表は 1 つの静的な変数で、表を最後に置く: 確保と解放が読む値と、
  小さなヒープのページのクラスが 1 本のキャッシュラインに入る (FEAT-1026)。統計 (`CIRKA_STATS`) の生きているオブジェクトの数は
  `allocs - frees` として持ち、解放は 1 つの数を増やすだけ。生きている数の最大 (`max_live`、目安) は解放の直前の `allocs - frees` で
  更新する (確保は `allocs` を増やすだけ。生成コードのインラインの確保・解放も同じ)。
  オブジェクトの解放 (`cirka_free_object`) は、ポインタのフィールドがない種類 (と数) を種類のビットの定数との論理積で見分け、
  フィールドをたどらずにセルを返す (FEAT-1028: 種類ごとの `match` は LLVM が飛び先の表にし、解放のたびに読み取り専用のデータの行を読んだ)。
  ゼロ埋めが必要な大きな BYTES は `calloc` で確保する。OS から得たばかりのメモリは書かずに済み、最初の使用時に一度だけ触れる (FEAT-0068)。
- **大きな配列の巨大ページ** (FEAT-1011、ADR-116): 2 MiB 以上の配列は、2 MiB 境界に揃った内側の範囲 (先頭の切り上げから
  末尾の切り下げまで) に `madvise(MADV_HUGEPAGE)` を付け、透過的な巨大ページ (THP) に置く。対象は 0 で埋めて確保するオブジェクト
  (`bytes_new`: unboxed の配列。同じ経路で作る連結・切り出しの文字列も含む) と箱の配列 (`cirka_array_new` / `cirka_array_unique`)。
  ページフォールトは 512 分の 1 になり、大きな配列を走査するループの TLB の外れも減る。`realloc` で伸ばすバッファ (`Builder`) や
  ほかの `malloc` の塊には付けない: 一度書くだけのバッファでは、最初のフォールトでカーネルが 2 MiB を丸ごと 0 で埋めてキャッシュを
  追い出す損が、TLB の得より大きい (すべての大きなオブジェクトに付けると cli-grep と string-split が 6 % 遅くなった)。
  システムの THP の設定が `madvise` (Ubuntu の既定) でも巨大ページになり、`always` では変わらず、`never` や THP のないカーネルでは何もしない (`madvise` の失敗は無視する)。
  代償: 触れた 2 MiB の塊は丸ごと物理メモリを使う (巨大なゼロの配列を疎に使うと常駐メモリが増える)、巨大ページが空いていないと
  カーネルが最初のフォールトでメモリを詰め直すことがある。`CIRKA_THP=0` で無効にする (確保のたびに見ず、最初の大きな確保で一度だけ読む)。
  glibc が先頭に置く塊のヘッダのページは確保の時点で触れられているので、先頭の 2 MiB の塊は小さなページのまま。
- `CIRKA_ALLOC=system`: すべて `malloc`/`free`。valgrind / ASan と組み合わせて使う。
- 第一段階後半で mimalloc 方式(ページ単位のフリーリスト分割)への置き換えを検討(FEAT-0051、ベンチの計測次第)。

## 4. 関数呼び出し規約 (eval/apply)

- **既知関数の飽和呼び出し**: 直接呼び出し(`tailcc`)。最も多いケース。
- **未知関数の呼び出し**: `FUN` のアリティと引数数を比較し、一致なら直接、少なければ `PAP` 作成、多ければ分割して順に適用。
  頻出の引数数 (1〜4) には専用の `cirka_apply_1..4` を生成コード側で用意。`cirka_apply_<n>` の入口は `FUN` で引数の数が合う
  場合だけを調べて本体へ末尾呼び出しし (レジスタを退避しない)、ほかの場合は `cirka_apply_<n>_slow` (インライン化しない) に任せる
  (FEAT-1015)。
- クロージャのコードは第1引数に自分の環境ポインタを受け取る。

## 5. I/O

- `IO a` は Core では `Unit# -> a` の newtype (`Unit#` は GHC の `State# RealWorld` にあたる消去されるトークン。ADR-032)。
- 標準出力はランタイムのバッファに書き、`hFlush`・標準入力の読み込み前・stderr への書き込み前・プロセス終了時にフラッシュする。
  標準入力もバッファ付き (`malloc` の領域。64 KiB から始め、確かめ終えていない行が収まらなければ倍に伸ばす) で、aCHC は文字の単位で
  読む (BUG-0061): `cirka_read_char()` は次の文字のコードポイント、終わりは -1、不正な UTF-8 の列は読まずに `-1 - b` (`b` は列の
  先頭のバイト。GHC と同じく、次の読み込みも同じ列で同じ失敗になる)。`cirka_read_text_line()` は改行まで (改行を含む) のバイト列
  (最後の行は改行がなくてよい。終わりは空) で、行の途中に不正な列があれば何も読まずにその先頭の 1 バイトだけの列を返す (行の全体を
  確かめてから読んだことにする。GHC の失敗した `hGetLine` も行を消費しない)。`cirka_peek_byte` (`isEOF`) は不正なバイトが
  残っていれば偽 (GHC と同じ)。判定は `utf8.rs` (Unicode の表 3-7 の最大の部分列) で、インタプリタと共有する。バイト列からの
  復号 (Core の `prim$unpack_from`) は ASCII 以外で `cirka_utf8_decode(s, i, n)` (`i` からの列が正しければ `文字 << 3 | 長さ`、
  不正なら -1) を呼ぶ。
- aCHC のファイルは丸ごとの読み書きだけ (`readFile`・`writeFile`・`appendFile`)。H2 ではランタイムの `cirka_file_read` / `cirka_file_write` が
  失敗でプログラムを終えたが、FEAT-0145 からはライブラリ (Haskell) が下の終了しない記述子の関数を呼び (この 2 つの関数は除いた)、失敗を GHC と同じ `IOError` の
  例外にする (捕まえて `isDoesNotExistError` などで調べられる。09-libraries.md)。捕まらなければ今と同じ形式
  (`prog: PATH: openFile: does not exist (No such file or directory)`) で終了コード 1。
- ファイルのハンドル (FEAT-0148、`openFile`・`hGetLine`・`hClose`・`withFile` …) も同じ関数の上のライブラリ (`System.IO`) で、ハンドルは記述子・パス・モード・
  先読みした文字列 (`IORef`)・開いているかの印を持つ値。読み込みは `cirka_fd_read_text(fd, max)` で `max` バイトまでを 1 回の `read` で読み、
  終わりで UTF-8 の文字が切れていれば足りないバイトだけ読み足す (正しい列の途中で切れたときだけ。読み足したバイトで不正な列が終わり、次の列がまた切れれば、64 バイトまで続けて読み足す。それでも欠ければそのまま返し、復号が不正な列として扱う。判定は `utf8.rs` (Unicode の表 3-7) でインタプリタと共有)。
  先読みは文字の列で持つので、行や文字が 64 KiB の塊の境目をまたいでもよい。不正な列は先頭のバイト `b` を U+10FFFF を超える
  印の文字 (0x110000 + `b`) にして先読みを終え、読み込みがそこに来たら `IOError` を投げる (BUG-0061、09-libraries.md)。記述子の
  関数 (`cirka_fd_read_text`・`cirka_fd_read`) はバイト列を返し、ライブラリが復号する。書き込みは次項の確定の単位で `write` する。
  `openFile` は `cirka_fd_kind(fd)` (`fstat`: 1 通常のファイル、2 ディレクトリ、0 そのほか、失敗は `-errno`) でディレクトリを断る
  (GHC と同じ `inappropriate type (is a directory)`)。
- aCHC のハンドルへの出力 (BUG-0062・BUG-0063、ADR-149) は GHC の `hPutStr` と同じ単位で確定する。Core の `prim$put_text(d, m, nl, s)`
  (記述子 `d`、バッファリングの様式 `m`: 0 なし・1 行・2 か負 (`-n` は大きさ n) はブロック、`nl` が 1 なら後に改行) は、様式が
  なしなら文字を評価するごとに `cirka_put_char(fd, mode, c)` で書く。そうでなければ文字を積み、2047 文字が積まれたとき (次の文字を
  評価する前)・行の様式で改行の後・文字列の終わりに確定する。文字列の初めの ASCII の 8 バイトまでは整数の語に積み
  (`prim$put_word`。短い文字列はバイト列を確保しない)、確定は `cirka_put_word(fd, w, k, how)` (語の下位 `k` バイト。標準出力の
  バッファへは語を 1 回で書く)。語に収まらなくなれば (ASCII でない文字・9 バイト目) `cirka_bytes_of_word(w, 120)` が語のバイトを
  先頭に持つバイト列を作り、以後はそれに UTF-8 で積み (Core の `bytes_set`、倍に伸ばす)、`cirka_put_commit(fd, staged, k, how)` で
  先頭の `k` バイトを確定する。文字列の評価が例外を投げると、積んだバイト列は
  書かれずに landing pad が drop する (中止の様式では確定していない分が書かれずに終わる)。確定したバイトは、記述子 1 なら標準出力の
  バッファ (行の様式の改行と様式なしの文字の後はフラッシュする)、2 なら stderr、ほかはファイルへすぐ `write` する (ファイルの
  バイトのバッファは持たない。失敗は `-errno`)。UTF-8 で表せないサロゲート (U+D800〜DFFF) は一般化した UTF-8 (`ED A0..BF 80..BF`。
  正しい UTF-8 にはない) で積んで印を付け (`how` の 4)、確定がその前までを書いて `コード + 1` を返す。確定までにサロゲートより
  後の文字も評価するので、その例外が先に投げられる (GHC と同じ)。`cirka_put_char` はサロゲートを書かずに `コード + 1` を返す
  (標準の記述子へは `cirka_std_put_char(fd, c)` がその様式で書き、標準出力のバッファへその場で符号化する)。標準のハンドルの
  失敗 (標準の記述子への書き込みは失敗を返さないので、符号化の失敗だけ) は、GHC の文言のランタイムのメッセージで投げる
  (§6.5 のフックが要らない。捕まえると `IOError` になる: 14-achc-advanced.md §2.2)。文言はランタイムが作り
  (`cirka_std_put_message(fd, mode, r)`)、Core の `prim$std_put_failed` がそれを `cirka_panic_bytes` で投げる。出力がインライン化
  される所で失敗の経路が C の関数の呼び出し 2 つになり、出力するループで case-of-case が残りを写せる大きさに収まる。
  標準の記述子 (0〜2) の様式はランタイムが持つ (`cirka_std_mode`・`cirka_set_std_mode`。最初に聞かれるまでは GHC の既定: 端末
  (`isatty`) なら行、ほかはブロック、stderr はなし)。インタプリタの標準入出力は端末でない。ファイルの様式はハンドルが持つ。
  文字列をバイト列にする Core の関数は、`prim$pack` がサロゲートを一般化した UTF-8 のまま残し (`error` のメッセージ。捕まえた
  `ErrorCall` の文字列は `prim$unpack_msg_from` がそれも復号するので元に戻る)、`prim$pack_fs` (ファイル名) が GHC のファイル
  システムの符号化 (`//ROUNDTRIP`) と同じく U+DC80〜DCFF をバイト 0x80〜0xFF にする (ほかのサロゲートはライブラリが先に
  `IOError` にする)。捕まらなかった例外のメッセージは、GHC の最上位の処理が外部の符号化 (`//IGNORE`) で書くのと同じく、
  `report_error` (`<prog>: <msg>`) がサロゲートを落として書く (判定は `utf8.rs` でインタプリタと共有)。
- CirkaLang の標準ライブラリ (FEAT-0213、`stdio.rs`) は終了しない関数を使う: `cirka_fs_open(path, mode)` / `cirka_fd_close` / `cirka_fs_remove` は
  記述子か 0、失敗は `-errno`。`cirka_fd_read(fd, max)` (`max < 0` で最後まで。記述子 0 は標準入力のバッファを通す。最後まで読むときは通常のファイルなら `fstat` の大きさの
  塊に BYTES の頭と長さの分を空けて直接読み、足りなければ `realloc` で伸ばし、読み終えた塊をそのまま BYTES にする: FEAT-0096) は文字列を返し、
  失敗は空の文字列と `errno` (`cirka_errno` で読む。成功時は 0)。`cirka_fd_write(fd, s)` は記述子 1・2 への書き込みの前に標準出力を書き出す。
  ほかに `cirka_strerror` (glibc の C ロケールの文言を固定の表 `errno_text.rs` で持つ: 0〜133、ほかは `Unknown error N`。ロケールに依存せず、MIR インタプリタも同じ表を使う。GHC が `IOError` に出す文言と一致する)、`cirka_stdin_eof` / `cirka_read_line`、`cirka_getenv` / `cirka_env_has`、
  `cirka_clock_ns` (0 は実時間、1 は単調時計)、`cirka_random_u64` (`getrandom` の 64 ビット。CirkaLang v0.0.7 の `Std.Random`)、
  `cirka_cstring_new` / `cirka_cstring_peek` (`withCString` / `peekCString`)。
  MIR インタプリタは同じ関数を自前で (ファイルは自身の記述子の表で。番号は open(2) と同じく空いている最小のもの) 実装する。
- `IORef` は `MUTVAR` オブジェクト (1 ワードの RC 管理フィールド)。`cirka_mutvar_new` / `read` (dup して返す) / `write`
  (新しい値を dup し、古い値を drop)。外部関数のポインタ引数は借用なので、所有権の受け渡しはランタイム側で数える。
- システムコールは libc 経由(`read`/`write`/`open` …)。
- 生メモリ (FEAT-0116、`Foreign.Storable`): `cirka_mem_read(addr, kind)` / `cirka_mem_write(addr, kind, val)` (kind: 0 `int8_t` 〜 6 `int64_t`)、
  `cirka_mem_read_f` / `cirka_mem_write_f` (`float` / `double`)。アドレスは検査しない (C・GHC と同じ)。非整列アクセスを許す。

## 6. 例外

- **段階1** (aCHC: FEAT-0113、CirkaLang: FEAT-0212): `error`・`undefined`・パターンマッチ失敗・`exitWith` は `cirka_panic`/`cirka_exit` で
  stdout/stderr をフラッシュしてプロセスを終了(GHC と同じメッセージ形式・終了コード 1)。
  aCHC は `error` の呼び出しを型検査で `cirkaErrorCalledAt "<file>:<行>:<列> in main:<モジュール>"` に置き換え、
  GHC の `CallStack (from HasCallStack):` の行を出す。`head []` などライブラリ内部の呼び出し履歴 (GHC の base の行番号) は出さない。
- **段階2 (FEAT-0040、ADR-123〜127)**: Itanium C++ ABI のアンワインド (libgcc の `_Unwind_RaiseException`)。例外は `catch`
  (MIR の `catch apply`、Core の `catch#`) で捕まえられ、例外の経路では生成コードの landing pad が呼び出しの間に持っていた所有の参照を
  drop する (Rust の panic=unwind と同じ)。型による選別・`bracket`/`finally` はフロントエンドのライブラリで、aCHC は段階3、
  CirkaLang の panic で `Drop`/`Release` を実行するのは v0.1.0 の FEAT-0302。
- **段階3 (FEAT-0145、ADR-131〜135)**: aCHC の `Control.Exception` (14-achc-advanced.md §2.2)。型による選別は存在型の `SomeException` で
  ライブラリが行い、ランタイムのメッセージ (BYTES) は捕まえたときに型付きの例外にする (投げる側は変わらない)。捕まらなかった
  BYTES でない値の表示と終了コードはフロントエンドのフックが決める (§6.5)。IO の中で投げる `throwIO`・`ioError`・`exitWith` は
  正確な例外 (Core の `raise_io`)、`.chs` の `Release` と利用者の `Drop` は Core の `cleanup` で例外の経路でも実行する (どちらも
  06-ir.md §1.8)。`catch` のないプログラムは中止の様式のままで、後始末 (`Release`) は走らない (03-type-system.md §3.1)。

### 6.1 二つの様式 (ADR-125)

プログラムに `catch` が 1 つもなければ、例外を捕まえる場所がないので、後始末の結果は誰にも観測されない。このプログラムは
**中止の様式** でコンパイルし、例外は今と同じく `<prog>: <msg>` を表示してその場で終える (後始末をせず、リークを検査しない)。
landing pad も例外の検査も作らないので、`catch` を使わないプログラムの生成コードと性能は段階1と同じである (ゼロコスト)。
`catch` があれば **アンワインドの様式** でコンパイルし、以下のとおりにアンワインドする。様式は MIR のモジュール (プログラム全体)
で決まり (`Module::catches`)、生成した `cirka_main` が最初に `cirka_exception_enable()` でランタイムに知らせる。
捕まらなかった例外の表示と終了コードは、二つの様式で同じである (BYTES でない値はフロントエンドのフックが決める: §6.5)。

### 6.2 例外の値と投げ方 (アンワインドの様式)

- **例外の値** (payload) は任意のオブジェクト (所有の参照 1 つ。Core の型は `Any`)。ランタイムと生成コードが投げる例外は
  BYTES のメッセージ (`panic "msg"` は静的な文字列のオブジェクト、`cirka_panic_bytes(s)` は `s` の dup、ランタイムの誤りは
  確保したメッセージ) で、捕まらなければ `<prog>: <msg>` と表示する。フロントエンドが投げる BYTES でない値は、フロントエンドの
  フックが表示と終了コードを決める (§6.5。フックがなければ `<prog>: uncaught exception` で 1)。
- **例外の枠**: スレッドの状態 (TLS) に `_Unwind_Exception` (クラス `CIRKCIRK`) と値を 1 組置く。landing pad は drop だけを
  行い生成コードを呼ばないので、1 つのスレッドで伝わっている途中の例外は高々 1 つで、確保は要らない。
- **投げるのは生成コードだけ** (ADR-123): 生成した `cirka.raise(p)` (`cold noinline noreturn`) が `cirka_exception_begin(p)`
  (枠に値を入れて `_Unwind_Exception` を返す) の後に `_Unwind_RaiseException` を呼ぶ。Rust のフレームはアンワインドしない:
  panic=abort の Rust では `extern "C-unwind"` の関数もアンワインドを中止する landing pad (`rust_eh_personality` を参照する) を持ち、
  `extern "C"` の関数を通るアンワインドは未定義の動作になる。そのためランタイムから生成コードへの入口はすべて、例外をそこで止める
  生成コードを通る (§6.3)。
- **パーソナリティ関数** `cirka_personality` はランタイム (Rust) にある。LSDA (`.gcc_except_table`) の呼び出しの表から命令の位置の
  landing pad を探し、探索の段では `catch` の節で止まり (ほかの言語の例外は止めない)、後始末の段では landing pad に例外 (`rax`) と
  選択子 (`rdx`) を渡して移る。アンワインダが呼ぶだけで、自身はアンワインドされない。
- **保留の枠** (TLS の 1 語): ランタイムの関数は例外を投げられないので、値を保留の枠に置いて呼び出し元の生成コードへ戻り、生成コードが
  `cirka.raise_pending()` で投げる。枠を使うのは次の関数で、生成コードは呼び出しの後で枠を調べる (`cirka_force` は結果の null で知らせる)。

| ランタイムの関数 | 保留の枠に置く例外 |
|------|------|
| `cirka_force` (サンク・CAF。結果は null) | 評価が投げた例外 (§6.4)、評価中のサンクを同じスレッドで評価した `<<loop>>` |
| `cirka_panic_bytes(s)` | メッセージ `s` (dup) |
| バイト列の操作 (`cirka_bytes_copy` など、範囲外) | 今と同じメッセージ |

  捕まえられないもの (中止の様式と同じくすぐに終える): `exit` (`cirka_exit`。例外ではない)、内部エラー (`no matching switch arm`・
  `bad partial application`・`internal error: …`)、メモリ不足、スタックあふれ、MVar の永久の待ち (1 スレッドで待つ `BLOCKED`)、
  `cirka_arg` の範囲外。

### 6.3 ランタイムから生成コードへの入口 (ADR-127)

| 入口 (生成コード) | 捕まえた例外 |
|------|------|
| `cirka_main` (ランタイムの `main_thread` が呼ぶ) | `cirka_uncaught(ue)` が `<prog>: <msg>` を表示し、値を drop し、終了コード 1 を返す (BYTES でない値はフックに渡し、その結果を返す: §6.5)。終了の処理 (フラッシュ・統計・リークの検査) は `main` が返ったときと同じで、後始末が済んでいるのでリークは 0 でなければならない |
| サンクのスタブ `f$thk` (ランタイムの `evaluate` が呼ぶ。投げうる関数のものだけ) | 保留の枠に置き、null を返す (§6.4) |
| `cirka_call_1` (スレッドの開始・イベントループのコールバック・スレッドプールの仕事) | `cirka_uncaught_exit(ue)` が表示してプロセスを終える (終了コードは `cirka_uncaught` と同じ規則。§9.1 のとおり、スレッドの中で捕まらなかった例外はプロセスを終える。ハンドルに結果が置かれず join が永久に待つことはない) |
| `cb.<name>` (C からのコールバック) | C のフレームへは戻せないので、`cirka_uncaught_exit(ue)` で表示して終える |

`cirka_uncaught_exit` は後始末をしていないスレッドが残りうるので、リークを検査しない (`exit` と同じ)。

### 6.4 例外を投げたサンク (ADR-126)

サンクの評価が例外を投げると、サンクは例外を覚え、再び評価されると同じ例外を投げる (GHC と同じ)。`evaluate` はスタブから null を
受け取ると、捕捉した値の残り (借用の捕捉。所有の捕捉はスタブが取り出し、呼ばれた関数の landing pad が drop した) を drop し、
語 1 に例外の値 (dup)、ヘッダの `nptr` に 1、語 0 にランタイムの関数 `cirka_thunk_reraise` を置いて種類を `THUNK` に戻す
(待っていたほかのスレッドは THUNK を見て評価し、同じ例外を受け取る)。`cirka_thunk_reraise(t)` は語 1 の値を dup して保留の枠に置き、
null を返す。ふつうのサンクと同じ形なので、走査 (解放・共有の印付け・リークの検査・循環の回収) は値を子として辿る。語 1 を
持つため、捕捉のないサンクも 24 バイトで確保する (CAF の静的なサンクも 24 バイト)。
MT のときに覚えた例外は共有マークする。CAF (RC=0 の根) は共有マークの走査が辿らないので、単一スレッドのうちに例外を投げた CAF の例外は、
評価済みの CAF の値と同じく、プロセスが MT になる時点で共有マークする (§9.1。マークしないと、ほかのスレッドが CAF を評価して例外を
dup するのと、例外を捕まえたスレッドがその参照を drop するのとが、原子的でない参照カウントの更新で競合する)。

### 6.5 捕まらなかった例外のフック (FEAT-0145、ADR-132)

ランタイムが表示できるのは BYTES のメッセージだけである。フロントエンドの例外の値 (aCHC の `SomeException`) の表示と終了コードは、
フロントエンドが Core のプログラムに登録するフック (`Program.uncaught_hook`、型 `Any -> Int#`、06-ir.md §1.8) が決める。
`Main.main` をフロントエンドの `catch` で包まないのは、すべてのプログラムが `catch` を持ち、中止の様式 (§6.1) を失うからである。

- **登録**: フックは `raise`・`raise_io` が生きているプログラムにだけ DCE の後も残る。残ったときだけ、コード生成は
  `define internal i64 @cirka.uncaught_hook(ptr %v)` (フックを呼ぶ C の呼び出し規約の入口) を作り、`cirka_main` が
  `cirka_exception_enable()` の前で `cirka_exception_hook(@cirka.uncaught_hook)` を呼ぶ。ランタイムは関数のポインタを静的な変数
  (`AtomicPtr`) に置く。投げる値がメッセージだけのプログラムには、フックの記号も登録もない (生成コードは変わらない)。
- **表示** (`report`。終了コードを返す): BYTES は今と同じく `<prog>: <msg>` を表示して 1。ほかの値は、フックがあれば値を渡して
  (所有の参照ごと) その結果 (`int64_t` のまま。終了状態は §7 の規則で 0〜255 の外は 255)、なければ `<prog>: uncaught exception` を
  表示して 1。値はどの場合も消費する (フックの入口は、値を借用するフックなら呼んだ後に drop する)。BYTES かどうかは投げた値そのもので
  見る (サンクや間接のオブジェクトはフックに渡り、フックが評価して見分ける)。`report` は確保をしない。
  - `cirka_uncaught` (`cirka_main`) はその終了コードを返す。終了の処理 (フラッシュ・統計・リークの検査) は `main` が返ったときと同じ。
  - `cirka_uncaught_exit` (`cirka_call_1`・C からのコールバック) はそのコードでプロセスを終える (リークを検査しない)。
  - 中止の様式の `cirka_raise_abort` は、投げた位置でフックを呼んで `exit_sequence(code)` で終える (これまでは常に 1)。
    中止の様式は後始末をしないので、フックは投げた位置の深いスタックの上で走る。フックが 0 を返す (aCHC の `ExitSuccess`) と、
    リークの検査は同じ位置の `exit 0` と同じオブジェクトを数える (フックは値を消費し、自分の確保を解放する。FEAT-0145 の R4)。
- **フックのスタック** (FEAT-0145 の R3): スレッドのスタックの残りが半分より少なければ (スレッドのスタックの外で呼ばれたときも)、
  ランタイムはフックを新しいスタックの上で呼ぶ (`call_hook`)。新しいスタックはスレッドのスタックと同じ大きさで、予約するだけで
  確保しない (`MAP_NORESERVE`)。下に 64 KiB のガードを置き、フックが走る間はスレッドのスタックの境界 (`stack_lo`・`stack_hi`) が
  そちらを指す (そこでのあふれも §9.1 のとおり `stack overflow` と報告される)。スタックの限界の近くで投げても、フックには少なくとも
  スレッドのスタックの半分が残り、スタックのあふれではなく例外を表示する。写像を作れなければその場で呼ぶ。境界の分からないスレッド
  (ランタイムが作っていない) でもその場で呼ぶ。
- **入れ子**: フックの中で投げられた例外は、フックにもう一度渡さず、ランタイムの書式 (BYTES はそのメッセージ、ほかは
  `uncaught exception`) で表示して終了コード 1 で終える。中止の様式ではスレッドごとのフラグ (`ExcState::in_hook`) で再入を見分ける。
  アンワインドの様式では `@cirka.uncaught_hook` がフックを `invoke` で呼び (フックが投げうるときだけ)、landing pad が捕まえた例外を
  `cirka_uncaught_nested` に渡す。GHC は入れ子の例外も最上位の処理に通して表示する (02-language-extensions.md §10)。
- フックは `cirka_report_error(msg)` で表示する (`<prog>: <msg>` を標準エラーへ。`io::ewrite` が先に標準出力を書き出すので、
  GHC の最上位の処理が標準ハンドルを書き出してから表示するのと同じ順になる)。
- **インタプリタ** (06-ir.md §2.4) も同じ規則で動く。中止の様式の `raise` は、BYTES でない値でモジュールにフックがあれば
  `Exit::Abort(値)` で止まり、`run_main` がフックを呼ぶ。アンワインドの様式で捕まらなかった BYTES でない値 (`Exit::Raise`) も同じ。
- **aCHC のフック** (`Cirka.Base.cirkaUncaught :: Exn -> IO Int`、脱糖器が `$uncaught : Any -> Int#` で包む) は GHC 9.4 の最上位の処理
  (`topHandler`) と同じ: 値を `SomeException` として、`ExitCode` なら何も表示せずにそのコード (`ExitSuccess` は 0) を返し、ほかは
  `showsPrec 0 e ""` を表示して 1 を返す (`displayException` ではない。GHC 9.4.7 で確かめた)。フックの結果は終了コードだけを表すので、
  `ExitFailure n` の n が -127〜-1 なら、フックは返らずに `cirka_exit_signal(-n)` で終える (GHC 9.4 の `exitHelper`。§7、BUG-0050)。
  `exitWith` は `ExitCode` を投げるので (09-libraries.md)、`bracket`・`finally` の後始末は終了の前に走る (それらを使うプログラムは
  `catch` を持ち、アンワインドの様式になる)。
- スレッド (§9.1) で捕まらなかった例外がプロセスを終えるのは今と同じ (ADR-127)。`ExitCode` ならそのコードで終える。

## 7. 起動と終了

1. `main(argc, argv)`: 引数・環境変数 (`CIRKA_*`) を読む。
2. `CIRKA_STACK_SIZE` のスタックを持つスレッドを作成し、ガードページを設定。最初のスレッドはそのスレッドを待つだけで、
   すべてのシグナルをブロックしてから作る。作ったスレッドは起動時のマスクに戻してからプログラムを実行する (§11.3)。
   **macOS** では、最初のスレッドは `join` の前に、主スレッドで呼ぶ頼みの待ち行列 (`cirka_main_thread_call`、`main_thread.rs`、
   21-gui-input-audio.md §6.1) を受け持つ。`main` のスレッドを作る前に受け持ちを始め、プロセスが終わるまで止めない
   (終了の処理の間の呼び出しも最初のスレッドで動く)。繰り返しから戻らないので `join` には進まない。終了は今までどおり
   `main` のスレッドの `_exit` で、終了コードは変わらない。Linux と Windows は待ち行列を受け持たず、`cirka_main_thread_call` は呼んだスレッドでそのまま呼ぶ。
   同じ待ち行列を通る `cirka_main_thread_call_cstr(f, dst, cap)` (`f` が返す文字列を写す) と
   `cirka_main_thread_call_copy(f, a0, a1, a2, a3, tag, want, slot, dst, cap)` (`f` が書いた記録の種類 `*tag` が `want` なら
   `*slot` の文字列を写す) は、最初のスレッドが持つ文字列を、同じ頼みの中で同じスレッドの上で呼び手の `dst` へ写す
   (間に入るほかの頼みが文字列を解放しうるため。BUG-0322)。`dst` は必ず NUL で終え、`cap - 1` バイトを超える文字列は
   UTF-8 の文字の境目で切り、読むのは先頭の最大 `cap` バイトだけ。規則の詳細は 21-gui-input-audio.md §6.1。
3. トップレベルの CAF(定数式)は初回参照時に評価する静的サンクとして配置(RC=0 不死)。リテラルの定数は CAF にせず、Core の簡約が使う箇所で値に置き換える (リテラルの構築子は分解する箇所で。FEAT-1004、06-ir.md §1.3)。定数だけを受け取る構築子の定義はその構築子の静的なオブジェクト (RC=0 不死) にし、`force` も確保もしない (FEAT-1006、06-ir.md §2.2)。
4. `Main.main` の IO アクションを実行。
5. ハンドルをフラッシュし、`CIRKA_STATS=1` で統計の行 (CAF が持つオブジェクトの数 `caf_held` を含む。§8) を出し、debug ランタイムなら `CIRKA_LEAK_CHECK=1` で生存オブジェクトを報告(CAF から到達可能なものは除外)。
6. 終了コードで終わる。

**終了コード** (BUG-0050、ADR-137): `main` の結果、`cirka_exit` の引数、捕まらなかった例外のフックの結果 (§6.5) は `int64_t` のまま
終了まで運び、どれも同じ規則で終了状態にする: **0〜255 はそのまま、それ以外は 255**。`_exit` は下位 8 ビットだけを親に渡すので、
規則がなければ 256 は成功 (0) になる。MIR インタプリタの終了コード (`RunResult::exit_code`) も同じ規則。CirkaLang の `exit` もこれに
従う (v0.0.7 までは下位 8 ビットだった)。

**シグナルによる終了**: `cirka_exit_signal(sig)` は 5. の後始末 (フラッシュ・統計・リークの検査) の後、`sig` が既定の動作でプロセスを
終えるシグナルなら、その動作を既定に戻し (`sigaction`)、呼んだスレッドのブロックを外して自分に送る (`raise`)。GHC 9.4 の
`exitWith (ExitFailure (-sig))` (RTS の `exitBySignal`) と同じで、aCHC の捕まらなかった `ExitCode` のフックが使う (§6.5、09-libraries.md §1.2)。終えるシグナルは
終了・コアダンプが既定の動作のもの (1〜16・24〜27・29〜31 と実時間シグナル 34〜64)。それ以外 (無視されるもの: 17・23・28、
停止・再開: 18〜22、glibc が使う 32・33、範囲外) は送らずに 255 で終わる (GHC も停止・再開のシグナルと終わらなかった場合は 255。
32 は GHC では終わる)。コアダンプのシグナルはコアダンプを抑えない (GHC と同じ)。MIR インタプリタは同じ表を使い、シグナルで
終わる場合の終了コードをシェルの慣例の 128 + シグナル番号にする。テストのハーネスもネイティブのプログラムのシグナルによる終了を
そう表す (`cirka_testkit::run_with_stdin`)。CLI の `run` (`achc`・`cirka`・`cirka-mir`) も、シグナルで終わったプログラムの終了コードを
128 + シグナル番号にする (01-architecture.md §5)。

### 7.1 ライブラリの起動と終了 (FEAT-1040、ADR-238)

ライブラリ (`--emit=obj|staticlib|cdylib`、07-backend.md §4.1) には C の `main` がなく、ホストのプログラムが起動と終了を決める。
ライブラリ用のランタイム (`--cfg cirka_lib`、ADR-236) は、`main` の代わりに C の API を持つ
(`crates/cirka-runtime/include/cirka_lib.h`、`src/library.rs`)。

```c
int cirka_rt_init(void);      /* CIRKA_RT_OK (0)・CIRKA_RT_ON_RUNTIME_THREAD (-2) */
int cirka_rt_shutdown(void);  /* CIRKA_RT_OK (0)・CIRKA_RT_THREADS_RUNNING (1)・
                                 CIRKA_RT_NOT_INITIALIZED (-1)・CIRKA_RT_ON_RUNTIME_THREAD (-2) */
```

- **参照カウント**: 2 つとも、ロックの中の数で数える。スレッド安全で、何度呼んでもよい。最初の init が準備をし、
  最後の shutdown (数が 0 に戻る) が後始末をする。初期化されていないときの shutdown は何もせずに -1 を返す。
  ランタイムが起動したスレッド (`spawn` のスレッド・スレッドプール。C のコールバックの中など) からの init と shutdown は、どちらも
  何もせず (数も変えず) に -2 を返す。そのスレッドは `thread::running` に数えられ、ランタイムの状態を使っているので、後始末はできない。
  初期化済みのランタイムの中で動いているので、init も要らない。init だけが成功すると、C の関数の中の init と shutdown の組が
  呼ぶたびに数を 1 つ残し、ホストの最後の shutdown が後始末をしなくなる。shutdown が 1 を返した後 (数は 0、Cirka のスレッドが動いている)
  にそのスレッドが init すると、初期化をやり直してしまう。見分けは TLS ブロックの `runtime_thread` で行う (ランタイムが起動したスレッド
  (`main` のスレッド・`thread::enter_thread`) だけが 1 にし、ホストのスレッドでは 0 のまま。生成コードが読まない最後の欄)。
  後始末の後の init はもう一度準備をする (何度でも繰り返せる)。
- **準備**: プロセスを MT にし (`become_mt`、§9)、生成コードの `cirka_module_init` を呼ぶ。`cirka_module_init` は `cirka_main` が
  `main` の前にすること (捕まらなかった例外のフックの登録・アンワインドの様式・循環回収) をする。MT にするのは、ホストが自分の
  スレッドから Cirka のコードを呼べるようにするため (ランタイムはホストのスレッドの作成を見られない)。そのため循環回収は働かない (§9.2)。
- **ホストのスレッド**: スレッドは、その前に終わった init の後でだけ Cirka のコードを呼べる。そのスレッドで `cirka_rt_init` を
  呼べば足りる (数のロックで準備の後に順序付けられる)。ホストのスレッドの TLS ブロックは最初の使用で 0 から使い始める (§9.2)。
  スレッドの番号はそのときに付け (init・shutdown・書き出した関数の入口)、スタックの範囲は不明 (0) とする。
- **後始末**: Cirka のコードが起動したスレッドとスレッドプールの仕事 (`thread::running`) は待たない (終わらないスレッドもある。
  `start::finish` と同じ)。標準出力をフラッシュし、その周回の統計 (`CIRKA_STATS=1`、下の「周回ごとの統計」) を報告する。それらのスレッドがもう動いていなければ、
  スレッドプールを止めてそのスレッドの終了を待ち (次の仕事がプールを起動し直す)、debug ランタイムで `CIRKA_LEAK_CHECK=1` なら
  リーク (CAF から到達できるものを除く。前の報告の印は消してから数える) を報告して 0 を返す。動いていれば、プールとリークの報告には
  触れずに 1 (`CIRKA_RT_THREADS_RUNNING`) を返す (それらのスレッドはどのオブジェクトも使いうる)。どちらでも数は 0 になり、
  プロセスを終えずに戻る。ヒープ・評価済みの CAF・TLS ブロックは次の init のために残す。
- **ホストのスレッドの終わり** (ADR-285、Linux): ホストのスレッドは、番号を付けるとき (`tls::assign_id`) に 1 度だけ、glibc の
  `__cxa_thread_atexit_impl(dtor, NULL, &__dso_handle)` でスレッドの終わりのデストラクタを登録する (`library::watch_host_thread`)。
  ランタイムが起動したスレッド (`runtime_thread` = 1) は始まるときに番号が付くので登録しない。スレッドが終わると (ホストの主スレッドでは
  `exit` の中で)、デストラクタ (`library::host_thread_end`) がランタイムのスレッドの終わりと同じく `alloc::thread_exit` (フリーリストを
  プールへ、統計を合計 `TOTALS` へ) と `net::thread_exit` (受信のバッファの解放) を呼ぶ。Cirka のコードは動かさず、確保もしない。
  glibc はこのデストラクタを、スレッドの静的・動的な TLS と `pthread_key` の値を解放する前に呼ぶので、TLS ブロックはまだ使える。
  ヒープとプールは周回をまたいで残るので、最後の shutdown の後や次の init の前に走ってもよい (`HEAP_LOCK` を取るだけ)。
  デストラクタは最後にスレッドの番号を 0 に戻す。glibc はデストラクタを登録の逆の順に呼ぶので、Cirka の最初の呼び出しより前に登録された
  デストラクタ (C++ の `thread_local` など) がこの後で Cirka のコードを呼ぶことがある。その呼び出しは番号を付け直して終わりを再び登録し、
  glibc は呼び出しの途中で登録されたデストラクタも呼ぶので、その分のフリーリストと統計も戻る。`pthread_key` のデストラクタ (glibc はこれらの
  後に呼ぶ) からの最初の呼び出しは対象外で、その分はスレッドに残る (リークで、メモリ安全の違反ではない)。
  登録ごとに glibc は `__dso_handle` の示す共有オブジェクトの参照を持つので、登録が残っている間は `dlclose` してもアンマップしない
  (デストラクタが走った時点でアンマップするのではなく、後の `dlclose` か終了のときに外す)。init と shutdown と `dlclose` を同じスレッドで
  呼ぶホストでは、そのスレッドが登録するので、ライブラリは終了まで外れない (安全側)。glibc がメモリ不足で登録できなければ、そのスレッドは
  フリーリストと統計を残したまま終わる (フックがなかったときと同じ)。`cfg(all(cirka_lib, target_os = "linux"))` だけにあり、
  実行ファイルのランタイムは変えない。
- **ライブラリのリンクの前提** (ADR-285): glibc 2.18 以降 (`__cxa_thread_atexit_impl`)。`__dso_handle` はどのリンクでも C コンパイラの
  `crtbegin*.o` が定義する (共有ライブラリでは `.so` のもの、静的なリンクでは実行ファイルのもの) ので、ホストは C コンパイラの
  ドライバ (`cc`・`clang`) でリンクする。`-nostartfiles` や `ld` の直接の呼び出しで `staticlib`・`obj` をリンクすると、`__dso_handle` が
  未定義でリンクに失敗する。
- **周回ごとの統計** (ADR-285): 最後の shutdown の報告 (`CIRKA_STATS=1`) は、前の報告からの周回の分を出す (`alloc::take_stats`)。
  合計と shutdown を呼んだスレッドの数を取り出して 0 に戻すので、数は前の報告の合計を引いたものになり、最大値 (`max_live`) は合計と
  shutdown を呼んだスレッドの分を報告で数え直す (動いているホストのスレッドは、自分の最大値と数を報告の前から持ち越す)。前の周回で
  確保したオブジェクトをこの周回で解放できるので、ある周回の解放の数が確保の数を超えることがある (報告は数をそのまま出し、生きている
  オブジェクトの数は引き算の折り返しで数える)。報告に入るのは、その間に終わったスレッド (ホストのスレッドはフックで、ランタイムのスレッドは `thread_exit` で)・
  スレッドプールの仕事・shutdown を呼んだスレッドの分。shutdown のときにまだ動いているホストのスレッドの分はその報告に入らず、
  そのスレッドが終わった後の報告に入る。実行ファイルは 1 度だけ報告するので変わらない (`total_stats`)。周回の数は CAF が持つ
  オブジェクトの数と比べられないので、ライブラリの報告には `caf_held` の欄がない (§8)。
- **シグナルとスタック**: シグナルハンドラ (スタックあふれの報告) を入れず、大きなスタックのスレッドも作らない。Cirka のコードは
  呼び出し側のスレッドのスタックで動く。スタックの大きさはホストが決める。
- **致命的な経路**: `io::fatal`・ランタイムのパニック・捕まらなかった Cirka の例外は、実行ファイルと同じくプロセスを終える。
  書き出した関数 (`export "C" fn`、08-ffi.md §10.2、ADR-248) の中では、TLS ブロックの `export` (実行中の書き出し関数の記号。入れ子は
  入口が前の値に戻す) を見て、`cirka: uncaught exception in exported function <sym>: <text>` を出して `abort` する。C へは戻らない。
- **書き出した関数とスレッド** (ADR-249): ライブラリでは、最初の init の準備の終わりに準備の旗を立て、最後の shutdown の後始末の
  始めに下ろす。入口 (`cirka_export_enter`) は、ランタイムが起動したスレッドか旗が立っているときだけ Cirka のコードを動かし、
  そうでなければ `cirka: <sym> was called before cirka_rt_init` で中止する。ホストのスレッドに特別な準備はしない (TLS ブロックは
  最初の使用で 0 から)。ただしスタックの境界も代替シグナルスタックもないので、そこでのスタックあふれはランタイムの報告ではなく
  ホストのクラッシュになる。実行ファイルでは旗を立てない。C が起動したスレッドからの呼び出しは
  `cirka: <sym> was called on a thread that the Cirka runtime did not start (…)` で中止する (そのスレッドではランタイムが MT でなく、
  途中から MT にするのは主スレッドの原子的でない操作と競合するので健全でない)。

## 8. debug ランタイムの検査

- 各オブジェクトに確保番号とマジック値を付ける(ヘッダの前に 16 バイトの追加領域)。
- 解放済みオブジェクトはポイズン値で埋め、即座に再利用しない(検疫リスト)。
- dup/drop のたびに RC 値の妥当性 (`rc > 0`) を確認。
- 終了時に生存オブジェクトを kind・tag・確保箇所(コード生成時に埋め込んだ ID)別に集計して表示。

**CAF が持つオブジェクトの数 (`caf_held`、BUG-0345、ADR-423)**: 統計の行 (`CIRKA_STATS=1`) の最後の欄
` caf_held=N` は、終了のときに CAF の根 (`start::caf_roots`) から届く、別々のヒープのオブジェクトの数である。debug・release・
ThreadSanitizer のどのランタイムでも、どちらのアロケータでも出す。テストのためのもので (10-testing.md §2 の「インタプリタが
動かせないプログラムの残るオブジェクト」)、どの実行も同じプロセスの中で `allocs − frees == caf_held` を確かめられる。

- **出す条件**: リーク検査が動ける終わり方 (`main` が返った・`exit`・中止の様式の例外の報告・シグナルによる終了。`exit_unchecked` は
  ほかのスレッドがオブジェクトを持ちうるので除く) で、動いているスレッドがない (`thread::running() == 0`) とき。そうでなければ欄を
  出さない。合計 (`alloc::total_stats`) を読んだ後に数えるが、歩き方はオブジェクトを確保しないので、どちらにしても統計は変わらない。
- **歩き方** (`held::caf_held`): debug の `mark` と同じ辺をたどる (`object::ptr_fields` の欄と、同期オブジェクトの `sync::for_each_value`
  の値)。`rc` が 0 のオブジェクト (静的・不死) はたどるが数えない。オブジェクトには何も書かない (静的なオブジェクトは読み出し専用でありうる。
  ThreadSanitizer にも書き込みを見せない)。訪れた集合 (開番地法のハッシュ表、半分まで埋まると倍にする) と作業のスタック (64 個を
  内に持ち、あふれたら倍にする。再帰しない) は、数えるアロケータの外 (`sys::calloc`・`sys::malloc`) に置く。表の初めの大きさは
  生きている数 (`allocs − frees`) から決める。
- **費用**: 生きているオブジェクトの数に比例する時間と、その 2〜4 倍の語の一時的な表。終了のときに 1 度だけで、`CIRKA_STATS=1` の
  ときだけ動く (普段の実行には費用がない)。
- **debug の自己検査**: リーク検査 (`CIRKA_LEAK_CHECK=1`) がリークを見つけなかったときは、生きているブロックはすべて CAF から届くので、
  歩き方の数は生きているブロックの数に等しいはずである。違えば `cirka: caf_held mismatch: walk N, live objects M` を出し、テストの
  ハーネスはこの行で失敗にする。歩き方は全構成で同じコードなので、debug のどの実行も release と ThreadSanitizer の数え方を確かめる。
- **ライブラリの形** (§7.1): 最後の shutdown の統計の行には `caf_held` を出さない。その行の数は周回の分 (`alloc::take_stats`) で、
  まだ動いているホストのスレッドの分は後の報告に入るが、CAF は前の周回までに確保したオブジェクトも持つので、`caf_held` と
  `allocs − frees` は同じものを数えない。ライブラリのテスト (tests/driver.rs) は今までどおり、周回ごとのリーク検査と `allocs` を見る
  (残る数は比べていなかったので、弱めた検査はない)。debug の自己検査は shutdown のリーク検査の後にも行う (リークがなければ同じく成り立つ)。

## 9. 並行性 (FEAT-0045)

OS のスレッド (pthread) を 1 対 1 で使う。グリーンスレッドは持たない (多数の接続は FEAT-0046 のイベントループで扱う)。

### 9.1 スレッドの生成と終了

- `cirka_thread_spawn(f)`: `f` は IO の動作 (トークンを 1 つ取るクロージャ。借用)。`f` を dup して共有マークし (§9.3)、
  `CIRKA_THREAD_STACK_SIZE` (既定 64M) のスタックを持つ切り離された (detached) スレッドを作る。新しいスレッドは生成コードの C ABI の入口
  `cirka_call_1(f, token)` で `f` を適用し、結果を共有マークしてハンドルに置く。ランタイムからクロージャを呼ぶ唯一の入口で、
  生成コードは `tailcc` の `cirka_apply_1` を包んで常に出力する。トークンは静的な不死のオブジェクト 1 つ (CON、語 1 つ、
  `rc` 0。FEAT-1014、ADR-118): スレッドの開始やイベントループのコールバックの呼び出しごとに確保せず、動作がそれを `drop` しても
  何もしない (静的な空文字列と同じく、再利用もされない)。ランタイムの不死のオブジェクト (トークンと空文字列) は読み取り専用の
  1 本のキャッシュラインにまとめて置く (FEAT-1026)。
- ハンドルは同期オブジェクト (§9.4、`MVAR` の tag 2)。`cirka_thread_join(h)` は結果が置かれるまで待ち、結果を dup して返す (何度でも)。
- スレッド番号: `main` を走らせるスレッドが 1、`spawn` が作るスレッドは 2 から順に。ランタイムが作っていないスレッド
  (C から呼ばれた外部のスレッド・単体テスト) は最初に番号を使うときに割り当てる。
- 最初の `spawn` でプロセスはマルチスレッド (MT) の状態になる。この時点で評価済みの CAF の値と、評価が例外を投げた CAF の例外 (§6.4) を
  共有マークし (`thread::share_caf`)、以後に評価された CAF の値もマークする。
- `main` が終わるとプロセスは終了する (Haskell と同じ。ほかのスレッドを待たない)。ただし結果を置き終えたスレッドの後始末
  (ハンドルの解放・統計の合算、数命令) は待つので、join したスレッドの確保と解放は `CIRKA_STATS` に数えられる。
  まだ走っているスレッドがあれば、循環回収の終了処理とリークの検査は行わない (リークの検査を求められていれば
  `cirka: leak check skipped: N threads still running` と知らせる。テストはこれを失敗にする)。
- 各スレッドは自分の代替シグナルスタックを持ち、スタックの範囲を TLS に置く。スタックあふれはどのスレッドでも `stack overflow` と報告する。
- スレッドの中で捕まらなかった例外 (`error`・パニック) は、プロセス全体を終了する (§6.3。アンワインドの様式ではスレッドの入口の
  `cirka_call_1` で止まり、`<prog>: <msg>` を表示する。BYTES でない値の表示と終了コードはフック: §6.5)。ハンドルに結果を置かないまま
  終わって join が永久に待つことはない。

### 9.2 スレッドごとの状態

- ランタイムのスレッドごとの状態 (アロケータのフリーリスト・統計・スレッド番号・スタックの範囲) は 1 つの TLS ブロックに置く。
  安定版の Rust の `no_std` には `#[thread_local]` がないので、`global_asm!` で `.tbss` にブロックを定義し、`asm!` で
  `fs:0` + `@tpoff` (local-exec) の番地を得る。ランタイムは実行ファイルに静的にリンクされるので local-exec でよい。
- ライブラリ (ADR-237): local-exec は共有ライブラリにリンクできない。ライブラリ様式の生成コードは、ブロックを local-dynamic で
  宣言し、その番地を返す `define hidden ptr @cirka_tls_addr()` を定義する。ライブラリ用のランタイム (`--cfg cirka_lib`) は
  `tls::tls()` を `cirka_tls_addr()` の呼び出しにし、`%fs` 相対の命令列を使わない。ブロックの定義と大きさ・各フィールドの
  オフセット (`tls::tests::generated_code_offsets`) は同じで、ELF の `.tbss` に残る。生成コードのインラインの確保も同じブロックを
  local-dynamic で読む。契約は「モジュールが `cirka_tls_addr` を定義し、ランタイムはそれでブロックを読む」だけで、P2C-2 は Mach-O・COFF で
  同じ契約を使う (そこではブロックをモジュールが定義する)。
- ライブラリの費用: ライブラリ用のランタイムの `tls()` は、毎回の関数の呼び出し (`cirka_tls_addr`) になる。`.so` では
  さらに `__tls_get_addr` を通る (local-dynamic)。`heap()`・`thread_id()`・`errno_ptr()`・`call_1()`・評価中のサンクの持ち主の印が
  これを使う。第 2 ラウンドで Cirka のコードを呼べるようになったら測る。`cdylib` のモジュールを `-mtls-dialect=gnu2` (TLSDESC) で
  コンパイルするのが、測る候補 (今は足さない)。
- Linux 以外 (macOS、のちに Windows。ADR-260): 生成コードのモジュールがブロックを定義する
  (`@cirka_tls_block = hidden thread_local global [624 x i8] zeroinitializer, align 64`、ターゲットの既定の TLS のモデル:
  Mach-O の TLV、COFF の TLS) と `cirka_tls_addr` も定義し、ランタイムはブロックをそれだけで読む
  (`cfg(any(cirka_lib, not(target_os = "linux")))`)。大きさ 624 はコード生成の `TLS_BLOCK_SIZE` とランタイムの単体テスト
  `tls::tests::block_size` が同じ数を持つ (64 ビットのどのターゲットでも同じ)。費用: Darwin の TLV の参照は毎回の関数の呼び出し
  (TLV の記述子の関数) になり、その上に `cirka_tls_addr` の呼び出しが載る。macOS の単体テストでは、標準ライブラリの
  `thread_local!` が代わりを務める。`align 64` は Linux 以外では願いにすぎない: dyld は TLV の領域を `malloc` の 16 バイトの整列で
  取りうる。ランタイムが要るのは `align_of::<Tls>()` (16) だけなので、単体テストも Linux 以外ではそれを確かめる。
- フリーリストはスレッドごと。別のスレッドが解放したオブジェクトは解放したスレッドのフリーリストに入る。スレッドの終了時に
  フリーリストを大域のプールへ返し、ページを切り出す前にプールから取る。ページの切り出しは大域のスピンロックの中で行う。
  確保の高速経路 (フリーリストから 1 つ取る) はレジスタを退避しない葉の関数で、初期化・補充・大きなオブジェクトは別の関数に置く
  (遅い経路をインライン展開すると、退避するレジスタが増えて高速経路が遅くなる)。生成コードは同じ高速経路をインラインで行い、
  リストが空のときだけこの関数を呼ぶ (FEAT-1027)。
- 確保と解放は TLS ブロックの番地を `fs:0` から 1 回読んで求め、MT かどうかを見ない。単一スレッドの間だけフリーリストを大域に置き、
  最初の `spawn` でスレッドへ移す方式も試したが、高速経路に MT の判定の分岐が入り binary-trees で 13% 遅くなった
  (TLS だけの方式と大域だけの方式の差は 1% 未満。FEAT-0045)。
- 統計 (`CIRKA_STATS`) はスレッドごとに数え、スレッドの終了時に大域の合計に足す (`max_live` はスレッドごとの最大の和で、目安)。
- `errno` は C ライブラリのもの (libc の関数とシステムコールの直接の呼び出し (FEAT-1007) が同じ値を読み書きする) で、そのアドレスはスレッドの間は変わらないので、スレッドごとに最初の使用で 1 度だけ `__errno_location` に聞いて TLS ブロックに置く。以後の読み書き (`cirka_errno`・空の受信の `EAGAIN` など) はブロックからの読み込みだけで、C ライブラリの関数 (別のページのコード) を呼ばない (FEAT-1021)。受信のバッファ・実行中のループ・`errno` のアドレスは、受信が 1 つのキャッシュラインで読めるようにブロックの中で並べる。
- 標準入出力のバッファと debug ランタイムの生存表は、MT のときだけロックを取る。単一スレッドのプログラムはロックの費用を払わない。
- 循環回収 (`--cycles=collect`) は MT になった後は候補を記録せず、回収もしない (共有された循環はリークになる)。

### 9.3 共有マークとアトミック RC

- `cirka_mark_shared(o)`: `o` から到達できる、RC が正のオブジェクトすべての RC を負にする (04-memory-model.md §2.4)。
  作業スタックは `malloc` で伸ばし、深い構造でも C のスタックを使わない。RC が 0 (不死) と負 (共有済み) のオブジェクトの先は辿らない。
  同期オブジェクトは中身も辿る。
- マークする時点は、値がほかのスレッドから見えるようになる直前: `spawn` の引数、共有された同期オブジェクトに入れる値、
  共有されたサンクの評価結果、共有された `MUTVAR` に書く値、MT のときの CAF の値、スレッドの結果。
  マークするのはまだ誰とも共有していない値なので、マーク自体は非アトミックでよい。
- 共有されたオブジェクトの dup はアトミックな加算 (Relaxed)、drop はアトミックな減算 (AcqRel) で、0 にしたスレッドが解放する。
  生成コードの高速経路は RC の符号を見て、負ならランタイムを呼ぶ。
- 共有されたオブジェクトは一意 (`rc == 1`) にならないので、再利用と配列のその場の更新はコピーになる (Lean 4 と同じ)。
- 生成コードとランタイムがヘッダ (RC と kind) を読むロードはアトミックロードにする (生成コードは `unordered`、ランタイムは Relaxed)。
  x86-64 では普通の `mov` で、共有されたヘッダをほかのスレッドが書き換えている間の読み込みをデータ競合にしない。
  `unordered` は LLVM がロードを読み直さない (分岐の判断と値が食い違わない) ことだけを保証し、重複の除去やループ外への移動は妨げない。
- 生成コードは正の RC への書き込みとヘッダの初期化も `unordered` のアトミックストアにする。共有されていないオブジェクトに触れるのは
  1 スレッドだけなので順序の保証は要らず、命令も同じ `mov` だが、LLVM は普通のストアの値を後のアトミックロードへ渡さない
  (store-to-load forwarding をしない) ので、ロードだけをアトミックにすると、書いたばかりの RC やヘッダを読み直す命令が残る。
  ランタイムの中の正の RC への書き込みは非アトミックのまま。
- 不変条件: 共有されたオブジェクトから到達できるオブジェクトは共有か不死。値をオブジェクトに書き込む操作は、書き込み先が共有なら値を共有マークする
  (同期オブジェクト・`MUTVAR`・サンクの更新に加え、可変の借用を通した配列への格納 `array_set_shared` も生成コードで RC の符号を見る。
  ほかのスレッドから受け取った一意な配列は RC が負のまま)。

### 9.4 同期オブジェクト (`MVAR`)

- kind `MVAR` のオブジェクトの語 0 は、`malloc` した同期構造 (pthread の mutex と条件変数、中身) を指す。
  tag 0 は `MVar` (空か値 1 つ)、tag 1 はチャネル (上限のない FIFO)、tag 2 はスレッドのハンドル。
- `MVar`: `cirka_mvar_new(v)`・`cirka_mvar_new_empty()`、`take` (空なら待つ)、`put` (値があれば待つ)、`read` (待って dup)、
  `try_take(m, d)` (空なら `d` を dup して返す)、`try_put` (値があれば 0)。チャネル: `cirka_chan_new`・`send` (待たない)・`recv` (空なら待つ)・
  `try_recv(c, d)` (空なら `d`)・`chan_len`。MIR と Core は null を扱わないので、「なし」は呼び出し側が渡した既定値とのポインタ比較 (`ptr_eq`) で表す。
- 同期構造の mutex と条件変数は pthread のもの。同期オブジェクトが解放されると中身を drop する。
- 待つスレッドは、mutex を放して同期構造の **変化の回数** (原子的な値。起こす側が mutex の下で増やす) をしばらく見張ってから眠る
  (FEAT-0099): 初めの 5 µs は pause の合図で回り、20 µs まではプロセッサを譲りながら見る。変わったら mutex を取り直して条件を
  確かめ直し、変わらなければ mutex の下で回数を確かめてから条件変数で眠る (最後に見てから眠るまで mutex を持つので、変化を
  見落とさない)。起こす側は mutex を放してから `pthread_cond_broadcast` する (起きたスレッドがすぐ mutex で待たされない)。
  別のプロセッサで動く相手の応答は数 µs で来るので、往復する 2 つのスレッドは眠らずに済む。
- 排他制御 (`Mutex a`) は `MVar a` で表す (取り出して施錠、戻して解錠。Haskell の慣用)。言語の API は FEAT-0240 (CirkaLang)・FEAT-0162 (aCHC)。
- 外部関数のポインタ引数は借用なので、`put`・`send` は値を dup してから入れる。同期オブジェクトが共有されていれば値を共有マークする。

### 9.5 サンクの評価

- 共有されたサンク (RC が負) と MT のときの CAF は、kind を CAS で `THUNK` → `BLACKHOLE` にしたスレッドだけが評価する。
  共有されていないサンクは今までどおり普通の書き込みで `BLACKHOLE` にする (アトミックな読み書きの命令は x86-64 では普通の `mov`)。
- 評価するスレッドは、コードのポインタを読んだ直後に語 0 を持ち主の印 (最上位ビット + そのスレッドの TLS ブロックの番地) に書き換える。
  TLS ブロックの番地は走っているスレッドの間で一意で、MT になる前後で変わらず、すでに手元にある (統計の更新に使う) ので、書き込みは 3 命令で済む。
  評価の後、サンクが共有されていれば (評価中に共有されたものも) 結果を共有マークし、語 0 に置き、kind を `IND` にする (Release)。
  `IND` を読むスレッドは kind を Acquire で読む。
- `BLACKHOLE` に出会ったスレッドは、MT でなければ `<<loop>>`。MT なら、印が自分のものなら `<<loop>>`、
  ほかのスレッドのもの (または印がまだない) なら `IND` になるまで待つ (スピンの後 `sched_yield`)。
  スレッドをまたぐ循環は待ち続ける (GHC は GC で検出するが、GC がないので検出しない)。
- 単一スレッドの性能を保つため、`cirka_force` 自身はレジスタを退避しない。RC が正のサンクは種別を書き換えて評価の関数へ跳び、
  生き残る間接参照 (RC が 2 以上か 0) は呼び出しなしで値を返す。RC が 0 か負のサンク・`BLACKHOLE`・死ぬか共有された間接参照は別の関数で扱う。

### 9.6 `MUTVAR` (`IORef`)

- 共有された `MUTVAR` の読み書きは、語 0 を「使用中」の印 (奇数の番地 1) と CAS で交換して取り、操作の後に書き戻す (語 0 自体をスピンロックにする)。
  読むスレッドが dup する前に、書くスレッドが古い値を解放することがない。共有されていなければこれまでどおり。
- `cirka_mutvar_cas(r, old, new)`: 値が `old` と同じオブジェクトなら `new` に置き換えて 1、違えば 0。
  `atomicModifyIORef` はライブラリで読み出しと CAS の繰り返しとして書く (GHC の `atomicModifyIORef'` と同じ。FEAT-0162・FEAT-0240)。

### 9.7 ThreadSanitizer と MIR インタプリタ

- `--runtime=tsan`: ランタイムを `-Zsanitizer=thread` で、生成コードを `sanitize_thread` 属性付きでコンパイルし、`clang -fsanitize=thread` でリンクする。
  安定版の Rust には sanitizer がないので、この版のランタイム (`target/rt-tsan`) のビルドだけ `RUSTC_BOOTSTRAP=1` と
  `-Cunsafe-allow-abi-mismatch=sanitizer` (`core` は計装されない) を使う。
- テストのヘッダ `tsan: 1` の MIR 実行テストは、debug・release に加えて TSan 版 (既定のアロケータと `CIRKA_ALLOC=system`) でも実行し、
  TSan の報告があれば失敗にする (10-testing.md)。
- ランタイムの単体テストのうちスレッドをまたぐものは、`runtime` のジョブの `scripts/ci.sh runtime-tsan` で TSan でも動かす (BUG-0322・FEAT-1048)。
  検査する同期の部分は、`MVar`・チャネル・スレッドのハンドル (§9.4)、共有のサンクの評価 (§9.5)、共有の `MUTVAR` の比較交換 (§9.6)、
  別のスレッドが解放したオブジェクトと、スレッドの終わりのフリーリスト・統計 (§9.2)、イベントループの遠隔の投入と `blocking` のスレッドプール (§10.1)、
  最初のスレッドで呼ぶ待ち行列と、同じ頼みの中で文字列を写す関数 (Linux では受け持つスレッドを試験のスレッドが演じる)、
  ライブラリの init・shutdown とホストのスレッドの終わり (§7.1)、スレッドごとの TLS のブロックと errno、数値カーネルの CPU の検出 (19-dense-simd.md §8.4)。
  `os::` のシグナルのテストは、fork した子でスレッドを動かすので外す (10-testing.md)。`-Zbuild-std` で `core`・std・libtest も同じ旗で
  建て直すので、`-Cunsafe-allow-abi-mismatch` は要らない。
- 高エントロピーの ASLR (`vm.mmap_rnd_bits=32`、Ubuntu 24.04 の既定) では、TSan (LLVM 18) は `personality(2)` で ASLR を切って
  自分を再実行する。Docker の既定の seccomp プロファイルはこれを禁じるので、開発用コンテナは既定のプロファイルに
  `personality(ADDR_NO_RANDOMIZE)` を許す規則を 1 つだけ足したプロファイル (`docker/seccomp.json`) で動かす (FEAT-0084)。
  ASLR を切るのは TSan で計装したプロセスだけ。テストは TSan が動くか試し、動かない環境では TSan の構成を飛ばすが、
  `scripts/ci.sh` は TSan が動かなければ失敗する。
- MIR インタプリタはスレッドを扱わない (`spawn` は実行時エラー)。`MVar`・チャネルは単一スレッドの意味で実装し、
  待つことになれば `thread blocked indefinitely in an MVar operation` で終了する (GHC と同じ文言)。

## 10. 非同期 I/O (FEAT-0046)

多数の接続は、スレッドごとのイベントループ (epoll) とコールバックで扱う (ADR-087)。グリーンスレッドも言語の `async` も持たず、
ライブラリがコールバックの上に継続渡しの API を作る (CirkaLang は FEAT-0241)。コールバックは IO の動作 (トークンを 1 つ取るクロージャ) で、
結果は捨てる。ポインタ引数は借用で、ループが dup して持ち、呼ぶときに手放す。

### 10.1 イベントループ

- `cirka_loop_new()`: ループ (kind `FOREIGN`。語 0 は `malloc` した状態、語 1 は後始末の関数)。作ったスレッドが持ち主で、
  `watch`・`unwatch`・`events`・`timer`・`cancel`・`blocking`・`run`・`stop`・`remote` は持ち主のスレッドだけが呼べる (ほかのスレッドから呼ぶと
  プログラムを終了する)。ループに入れたコールバックは共有マークしない (単一スレッドのサーバが RC のアトミック操作と再利用の喪失を払わない)。
  そのためループのオブジェクト自体をほかのスレッドへ渡してはならない (CirkaLang では `Send` でない型にする。FEAT-0240)。
- `cirka_loop_current()`: このスレッドで `cirka_loop_run` が動いているループ (入れ子なら内側。新しい参照)。なければプログラムを終了する。
  コールバックはループを捕捉せずにこれで得る: ループはコールバックを持つので、捕捉すると参照の循環になり、ループを捨てても解放されない。
- `cirka_loop_watch(l, fd, events, cb)`: `fd` が `events` (1 読める、2 書ける) になったら 1 度だけ `cb` を呼ぶ。
  続けて待つならコールバックの中でまた `watch` する。待ちは fd ごとに 1 つで、2 度目は前の待ちを置き換える (前のコールバックは呼ばずに解放)。
  起きた事象はコールバックの中で `cirka_loop_events(l)` で読む (1 読める、2 書ける、4 エラーか切断)。エラーと切断は待っていた事象も
  立てて知らせる (読み書きが失敗か終わりを返すので、コールバックはふだんどおり読み書きすればよい。libuv と同じ)。0 か `-errno`。
- **登録 (FEAT-1001、ADR-111).** 待った fd は、閉じるか `unwatch` するまで epoll に入れたままにする (読み書きの両方向・
  エッジトリガー・`EPOLLRDHUP`・`EPOLLPRI`)。カーネルは状態が変わるたびに 1 度知らせ、ループは fd ごとに「準備ができているかもしれない」
  向き (`ready`) を覚える。知らせた事象を待つコールバックがなければ覚えるだけで、待ちが来たときに使う。
- epoll のデータには fd と登録の番号を入れる。番号は、記述子オブジェクト (§10.3) の待ちならオブジェクトの通し番号、fd の番号での
  待ち (`cirka_loop_watch`) なら待つたびに新しい番号。1 回の `epoll_wait` で得た事象のうち、番号が今の登録と合わないもの
  (コールバックが先に閉じて同じ番号が再利用された fd の古い事象) は捨てる。
- 待ちがシステムコールを使うのは、fd がまだその番号で登録されていないとき (`EPOLL_CTL_ADD`。閉じて番号が再利用された fd は
  `EPOLL_CTL_MOD` が `ENOENT` で失敗するので `ADD` でやり直す) と、登録済みでも待つ向きが `ready` のとき (`EPOLL_CTL_MOD`。
  どちらもその時点の状態を次の `epoll_wait` で知らせる) だけ。`ready` は、§10.3 のソケットの操作が「準備ができていない」と分かったときに
  落とす (`drain`): `EAGAIN` を受けたとき、ストリームの読み込みが求めたより少なかったとき (受信バッファを空にした。ただし
  終わり・エラー・切断・緊急データを知らされた後は信用しない: 読み込みはそこで止まる)。落ちていれば待ちはシステムコールなしで次の
  エッジを待つ。それ以外の操作 (signalfd など) の後の待ちは、`MOD` でカーネルに聞き直す (前の 1 度だけの待ちと同じ数のシステムコール)。
  登録済みで `ready` でない記述子オブジェクトを、コールバックも時限もない枠で時限なしに待つ場合 (コールバックが同じ記述子をまた待つ。
  最も多い) は、枠に書くだけの短い経路にし、ほかは関数の外に出す (FEAT-1014)。
- `cirka_loop_unwatch(l, fd)`: 待ちを取り消す (コールバックは呼ばずに解放、epoll から外す)。待っている fd を閉じる前に呼ぶ:
  閉じた fd は epoll から黙って消え、待ちが残るとループが終わらない。待っていない fd は閉じてよい (登録はカーネルが消す)。
- `cirka_loop_timer(l, ms, cb)`: `ms` ミリ秒後に `cb` を呼ぶ。番号 (正) を返し、`cirka_loop_cancel(l, id)` で取り消せる (取り消したら 1)。
  時刻は `CLOCK_MONOTONIC`。タイマーは番号の表 (スラブ。番号に世代を含むので、使い回した要素を古い番号で取り消すことはない) と
  期限の二分ヒープで持ち、取り消しは O(1) (ヒープに残った要素は取り出すときに飛ばす)。期限が同じなら作った順に呼ぶ。
- `cirka_loop_blocking(l, work, done)`: ブロックする処理 `work` (IO の動作) をランタイムのスレッドプールで実行し、結果 `r` について
  `done r` (IO の動作) をループのスレッドで呼ぶ。`work`・`done`・`r` はスレッドを越えるので共有マークする。
  プールは最初の `blocking` で作る (`CIRKA_POOL_THREADS`、既定は CPU 数。プロセスはここで MT になる)。
  待ち行列に入った仕事から終わるまでを「動いているスレッド」に数える (終了時のリーク検査は、動いているスレッドがあれば行わない)。
  結果を受け口に入れた後の仕事は §9.1 の終わりかけのスレッドと同じに数え、プロセスの終了はそれを待つ。
  プールのスレッドは終わらないので、仕事を 1 つ終えるたびに確保の統計を合計に足す。
- `cirka_loop_remote(l)`: ループの受け口 (kind `FOREIGN`)。`cirka_remote_post(rm, cb)` はどのスレッドからでも呼べ、`cb` を共有マークして
  受け口の待ち行列 (pthread の mutex) に入れ、eventfd でループを起こす。ループがもうなければ `-EPIPE`。受け口の状態はループと別に数え
  (アトミックな参照数)、ループ・受け口のオブジェクト・実行中の `blocking` の仕事が持つ。
  受け口のオブジェクトが 1 つでも生きている間は、まだ post が来うるのでループは終わらない (チャネルの送り手と同じ。libuv の async
  ハンドルにあたる)。最後の受け口が解放されるとループを起こし、ループは待ち行列を実行してから終わりを判断する
  (受け口の数を待ち行列より先に読むので、解放の前の post を取りこぼさない)。ループのスレッド自身が受け口を持ち続けると
  ループは終わらないので、受け口はほかのスレッドへ渡して手放す。
- `cirka_loop_run(l)`: 1 回の繰り返し (ターン) で、受け口の待ち行列 (post と `blocking` の完了)、期限の来たタイマー (その時点のもの。
  コールバックが足したタイマーは期限が来ていても次のターン)、epoll の事象 (最大 256) の順にコールバックを呼ぶ。待ち・タイマー・
  待ち行列・実行中の `blocking`・受け口がなくなると 0 を、`cirka_loop_stop(l)` が呼ばれたらそのターンの終わりで 1 を返す
  (残った待ちとタイマーは次の `run` に引き継ぐ)。同じループの入れ子の `run` はプログラムを終了する。
  待ち行列の動作と実行中の `blocking` の数の和は、ロックの中で変わるたびに原子的な値 (`pending`) にも書き、ループのスレッドは
  それをロックを取らずに読んで、0 ならそのターンの待ち行列の処理を飛ばす。タイマーがなければ時計を読まない
  (待ち行列もタイマーも使わないプログラムのターンは、C ライブラリのロック・解放・時計を呼ばない。FEAT-1024。
  0 を読んだ後に積まれた動作は、ロックを取るときと同じく eventfd がループを起こす)。
- **稀な経路 (FEAT-1028、ADR-122).** ターンの稀な処理 (空でない受け箱の実行と、その状態をロックの中で読むこと、受け箱の eventfd の
  事象、タイムアウト付きの待ちに事象が来たときのタイマーの解放、タイマーがあるときの待ち時間の計算、`epoll_wait` の失敗) は
  `#[cold] #[inline(never)]` の関数に置き、ターンの本体には事象を取り出してコールバックを呼ぶ熱い経路だけを残す。待ちの登録
  (`cirka_async_watch`) も、枠に書くだけで済む速い経路 (FEAT-1014) を本体にし、それ以外 (閉じた記述子・登録・`MOD`・タイマー付き・
  失敗) は関数の外に置く。送信は、閉じたハンドル・予算切れ・満杯とわかっている記述子と、失敗した送信 (中断のやり直しと `EAGAIN` の記録) を
  関数の外に置く。
- ループのオブジェクトが解放されると、待ちとタイマーのコールバックを呼ばずに解放し (持ち主以外のスレッドで解放されたときは、
  データ競合を避けるため解放せずリークさせる)、受け口を閉じて待ち行列の動作 (共有済み) を解放し、epoll を閉じる。

### 10.2 ソケットと記述子

- TCP (IPv4・IPv6 の数値アドレス。空のホストは IPv4 の任意のアドレス): `cirka_net_listen(host, port, backlog)`・`cirka_net_accept(fd)`・
  `cirka_net_connect(host, port)`・`cirka_net_connect_result(fd)`・`cirka_net_local_port(fd)`・`cirka_net_set_nodelay(fd, on)`・
  `cirka_net_shutdown(fd, how)`。作るソケットは非ブロッキングで close-on-exec、待ち受けは `SO_REUSEADDR` (`backlog` が 0 以下なら 4096。
  カーネルの `somaxconn` で切り詰められる)。失敗は `-errno` (Std の規約、FEAT-0213)。`accept` は待っている接続がなければ `-EAGAIN`。
  `connect` は完了を待たずに fd を返し (`EINPROGRESS`)、書けるようになったら `connect_result` で結果 (0 か `-errno`) を読む。
- 名前解決 `cirka_net_resolve(host)` (`getaddrinfo` の最初のアドレスの文字列。分からなければ空で `errno` が `ENOENT`) はブロックするので
  `blocking` の中で呼ぶ。
- 読み書き: `cirka_fd_read(fd, max)` は非ブロッキングの記述子でデータがなければ空を返し `errno` が `EAGAIN` (11)、終わりなら空で `errno` が 0。
  `cirka_fd_write_from(fd, data, off)` は `data` の `off` バイト目から 1 回の `write` で書けるだけ書き、書いたバイト数か `-errno` を返す。
  ソケットには `cirka_net_send(fd, data, off)` (同じ意味の `send(MSG_NOSIGNAL)`) を使う: 相手が閉じた接続への書き込みは `SIGPIPE` で
  プロセスを終わらせず `-EPIPE` か `-ECONNRESET` を返す。ランタイムは `SIGPIPE` の扱いを変えない (閉じたパイプへ書いた CLI は C の
  プログラムと同じく黙って終わる)。ソケットかどうかは型で分かるので、`write` で試して `ENOTSOCK` なら `send` するような余分な
  システムコールは払わない。`cirka_fd_set_nonblocking(fd, on)`。`cirka_strerror` はネットワークの errno の文言も返す。
- `cirka_fd_limit_raise()`: `RLIMIT_NOFILE` の soft を hard (最大 2^20) まで上げ、新しい soft を返す (Docker のコンテナの既定は soft 1024)。

### 10.3 継続渡しの API (FEAT-0241)

ライブラリ (CirkaLang の `Std.Async`・`Std.Net`、spec-v0.0.5.md §2) は、待つ操作に一度だけ実行される継続を渡す (ADR-089)。
そのためのランタイムの関数は、ループを引数に取らず、このスレッドで動いているループに働く。

- `cirka_async_run(cb)`: このスレッドに新しいループを作り、`cb` を最初のコールバックとして実行してから `cirka_loop_run` で回し、
  終わったらループを解放する (残った待ちとタイマーのコールバックは呼ばずに解放)。動いているループ (入れ子なら内側) はスレッドの状態に持つ。
- `cirka_async_watch(h, events, ms, cb)`・`cirka_async_timer(ms, cb)`・`cirka_async_cancel(id)`・`cirka_async_stop()`・
  `cirka_async_remote()`・`cirka_async_blocking(work, done)`: 動いているループに対する `cirka_loop_*`。ループが動いていなければ
  プログラムを終了する (`no event loop is running on this thread (run the program in Std.Async.runLoop)`)。
  `watch` は記述子オブジェクト `h` (下記) を取る。
- `cirka_async_events()`: 実行中のコールバックの事象。1 読める、2 書ける、4 エラーか切断 (待っていた事象も立つ)、8 タイムアウト
  (`EV_TIMEOUT`)、待ちを設定できなかったときは `-errno`、タイマーなら 0。
- **待ちのタイムアウト.** `ms` が 0 以上なら待ちにタイマーを付ける (タイマーの要素は fd を持ち、コールバックは fd の待ちの側にある)。
  期限が来ると待ちを終え (fd は登録したままで、その後の事象は覚えるだけ)、コールバックを `EV_TIMEOUT` で呼ぶ。事象が先に来たとき、待ちを置き換えたとき、
  取り消したときは付いているタイマーを取り消す。`cirka_loop_cancel` はふつうのタイマーだけを取り消す。
- **一度だけの保証.** 待ちを設定できないとき (閉じた記述子オブジェクトは `-EBADF`、epoll の失敗) は、コールバックを 0 ミリ秒の
  タイマーにして、次のターンで `-errno` を事象として呼ぶ。継続は、完了・失敗・タイムアウトのどれでもちょうど 1 回実行される。
  例外はループを止めて解放するときで、コールバックは呼ばずに解放する。
- **予算.** コールバックごとに、すぐに完了したソケットの操作 (`cirka_sock_*`) を数え、64 回 (`BUDGET`) を超えるとデータがあっても
  `EAGAIN` を返す (ライブラリは待ちに入り、ほかのコールバックが先に動く)。数はコールバックを始めるたびに 0 に戻し、ループの外では数えない。
  予算で返す `EAGAIN` は `ready` を落とさないので、続く待ちは `MOD` で聞き直し、データが残っていれば次のターンで呼ばれる。
- **準備の状態を使う操作 (FEAT-1001).** `cirka_sock_recv`・`cirka_sock_recvfrom`・`cirka_sock_accept` (読む向き) と `cirka_sock_send`・
  `cirka_sock_sendto` (書く向き) は、動いているループがその記述子オブジェクトの登録について準備ができていないと知っていれば、
  システムコールなしで `EAGAIN` を返す。`EAGAIN` を受けたとき、`cirka_sock_recv` が求めたより少なく読んだとき (ストリーム。
  データグラムは 1 つずつ届くので数えない) にループへ知らせる。HTTP のように 1 つ読んで答える接続は、要求ごとに読み込み・書き込み・
  `epoll_wait` (の一部) だけで済む (1 度だけの待ちでは、空振りの読み込みと再登録の `epoll_ctl` が加わった)。
  空とわかっている受信と予算切れの検査は関数の先頭で行う (応答を送った後に次の要求を読もうとする受信は空とわかっていて、
  サーバの受信の半分を占める。FEAT-1016)。その後の読み込みから受け取ったバイトの BYTES の作成とコピーまでは同じ関数の中に
  展開し、何も読めなかったときの後始末 (終わり・エラー・`EAGAIN`・中断) だけを `#[cold]` の関数に置く (FEAT-1028: 前は
  `cirka_sock_recv` → 読み込み → `cirka_bytes_from` の 3 つの関数で、それぞれの入口と戻りが別の行にあった)。
  記述子のスロットは検査で 1 度だけ引き、読み込みの後の記録にも使う。
  このため `EAGAIN` は「ループの知る限りまだない」の意味になる (登録した直後や、最後の `epoll_wait` の後に届いたデータ。続く待ちは次のターンで呼ばれる)。`cirka_sock_recv` はストリーム (TCP) 用で、データグラムは `cirka_sock_recvfrom` で読む (1 つずつ届くので、少ない読み込みは空の印にならない)。記述子オブジェクトを閉じると (`cirka_handle_close`・解放)、動いているループはその登録を忘れる (カーネルも記述子と一緒に登録を消す。通し番号が一周しても古い登録と混ざらない)。
- **記述子オブジェクト.** `cirka_fd_handle(fd)` は記述子を持つオブジェクト (kind `FOREIGN`。語 0 の下位 32 ビットが fd、上位 32 ビットが
  通し番号) を作り、解放されると後始末の関数が記述子を閉じる。通し番号は epoll の登録を見分ける (番号が再利用された fd の古い登録と
  混ざらない)。`cirka_handle_fd(h)` は記述子 (閉じていれば -1)、`cirka_handle_close(h)` は今閉じる (語 0 を閉じた印にするので
  解放のときに閉じ直さない。2 度目は `-EBADF`)。ソケットの操作 `cirka_sock_accept(h)`・`cirka_sock_recv(h, max)` (64 KiB までを
  スレッドごとの受信バッファに `recv` で読み (FEAT-1013。ソケットの `read` はファイルの読み込みとしての検査を通る)、`cirka_fd_read` と同じ規約で返す。ただし受け取ったバイトを返すときは `errno` を書かない (空の結果のときだけ `errno` が意味を持つ: 0 はストリームの終わりか空のデータグラム、`EAGAIN`、エラー。ライブラリは空のときだけ `cirka_errno` を読む。FEAT-1016)。バッファは最初の読み込みで確保し、ランタイムが始めたスレッドは終わりに解放する (C のライブラリのスレッドは、割り当ての空きリストと同じく持ったまま終わる)。
  スタックの 64 KiB の配列はページごとのスタックプローブを読み込みのたびに払った。FEAT-1002)・`cirka_sock_send(h, data, off)` は記述子オブジェクトを取る。
  ライブラリは記述子オブジェクトを線形な値で包むので、待ちの間はソケットを継続が持ち、待っている記述子が閉じられることはない
  (§10.1 の `unwatch` は要らない)。ループと一緒に捨てられた継続が持つソケットも、解放のときに閉じる。
- **UDP.** `cirka_net_udp_bind(host, port)`・`cirka_sock_sendto(h, data, host, port)`・`cirka_sock_recvfrom(h, max)`
  (データグラムの最初の `max` バイト。送り手はスレッドの状態に残し、`cirka_net_peer_host()`・`cirka_net_peer_port()` で読む)。
- **I/O のシステムコール (FEAT-1007).** 記述子の I/O (`read`・`write`・`send`・`sendto`・`recvfrom`・`accept4`・`epoll_wait`・`epoll_ctl`) は
  `syscall` 命令で直接呼ぶ (結果は libc と同じく失敗で -1 と `errno`)。glibc の関数は取り消しの点で、マルチスレッドのプロセス
  (プログラムは専用のスレッドで動くので常にそう。§7) では呼ぶたびに非同期の取り消しを 2 回のアトミックな操作で入れて切る。
  ランタイムはスレッドを取り消さない。ThreadSanitizer のランタイム (`--cfg cirka_tsan`) は libc の関数を呼ぶ: その横取りが、
  記述子を通してデータを渡すスレッドの間の happens-before を作る。

### 10.4 テストと計測

- ランタイムの単体テスト (`evloop.rs`・`net.rs`): タイマーの順序と取り消し、停止と再開、パイプの待ちと切断の知らせ、閉じて再利用された
  記述子、別スレッドからの post、スレッドプール、ループバックのエコー、アドレスとエラー。
- `tests/mir/run/evloop.mir` (`tsan: 1`): タイマー・停止と再開・別スレッドからの post (受け口が生きている間ループが待つ)・
  プールの仕事を、TSan の構成でも実行する。
- `tests/mir/run/echo_10k.mir`: 1 つのスレッドの 1 つのループで、エコーサーバと 1 万のクライアントが 1 万ずつのソケットを同時に開く
  (FEAT-0046 の受け入れ条件)。接続中のクライアントは 256 まで (待ち受けのキューは `somaxconn` = 4096)。最後のクライアントがエコーを
  受け取るとサーバが待ちを取り消してソケットを閉じ、クライアントは終わりを見て閉じる。サーバが先に閉じるので TIME_WAIT はサーバ側の
  4 つ組に残り、続けて実行してもクライアントのエフェメラルポート (既定 28232 個) を使い切らない。
  i5-3320M で 1 回約 1.1 秒 (接続・エコー・切断が 1 万ずつ、確保 110085 回)、最大 RSS 約 3 MB。
- ランタイムの単体テスト (FEAT-0241): タイムアウト付きの待ち、設定できない待ちのコールバック、予算 (64 回で待ちに入り、残りは
  ほかのコールバックの後)、記述子オブジェクトの後始末、データグラムと送り手。
- ランタイムの単体テスト (FEAT-1001): 少なく読んで空にしたソケットの次の読み込みと待ちはシステムコールを使わず (`epoll_ctl` は
  最初の登録の 1 回)、データと終わりを 1 つの事象で知らされても両方を読む。
- CirkaLang の実行テスト `tests/cirkalang/run/v005/` の `async.cirka` (`tsan: 1`)・`async_task.cirka`・`net_tcp.cirka` (1 つのループで 100 の
  クライアント、1 MB の送受信、タイムアウト、エラー、名前解決、`stopLoop` で閉じるソケット)・`net_udp.cirka`・`http_echo.cirka`。
- MIR インタプリタはイベントループとソケットを扱わない (MIR のテストは `skip-backend: interp`)。

## 11. OS 層 (FEAT-0242)

CirkaLang の `Std.Os`・`Std.Process`・`Std.Fs`・`Std.Env` (spec-v0.0.5.md §3) が `extern "cirka"` で呼ぶ関数 (`os.rs`)。
libc の関数を包み、ライブラリが `Result` にしやすい形で返す。

### 11.1 規約

- 失敗は `-errno` で返すか、文字列・オブジェクトを返す関数なら空の値を返して `errno` を設定する (`stdio.rs` と同じ。成功では `errno` を 0 にする)。
- 戻り値 1 つに収まらない結果 (子のパイプ、終了の状態、ファイルの属性、出力の長さ) はスレッドの状態の `os` (6 語) に置き、
  ライブラリはすぐに `cirka_os_result(i)` で読む。次の `os.rs` の呼び出しで上書きされる。
- 文字列とオブジェクトの引数は借用。パスに NUL を含むと `-EINVAL`。

### 11.2 子プロセス

- `cirka_os_spawn(argv, flags)`: `argv` はプログラム名と引数をそれぞれ NUL で終えて並べた文字列。`posix_spawnp` で `PATH` から探して
  起動し、プロセス id か `-errno` (見つからなければ `-ENOENT`) を返す。`flags` は標準入力・出力・エラーごとに 2 ビット
  (0 継承、1 パイプ、2 `/dev/null`) と、エラーを出力へ向ける 64 (`2>&1`)。パイプの親の側は close-on-exec で作り
  (ほかの子へ漏れない)、結果 0〜2 に置く (パイプでなければ -1)。子の側は起動後に閉じる。
- 子は **空のシグナルマスクと既定の `SIGPIPE`** で始める (`POSIX_SPAWN_SETSIGMASK`・`POSIX_SPAWN_SETSIGDEF`)。親がシグナルを
  受け取るためにブロックしていても、`SIGPIPE` を無視していても、シェルから起動したのと同じ状態になる (Rust・Python と同じ)。
- `cirka_os_wait(pid, nohang)`: `waitpid` (EINTR はやり直す)。終わっていれば 0 で、終了コード (シグナルで終われば -1) を結果 0、
  シグナル (なければ 0) を結果 1 に置く。`nohang` でまだ動いていれば 1。`cirka_os_kill(pid, sig)`。
- `cirka_os_communicate(in, out, err, input)`: 子の標準入力へ `input` を書いて閉じながら、出力とエラーを終わりまで読む
  (-1 の記述子は使わない)。記述子を非ブロッキングにして `poll` で回すので、子が入力を読み切る前に多く書いても止まらない。
  書き込みの間は `SIGPIPE` をブロックし、入力を読まずに終わった子への書き込み (`EPIPE`) は残りを捨てるだけにする
  (発生した `SIGPIPE` は、もともとブロックしていなければ `sigtimedwait` で取り除いてからマスクを戻す)。
  出力とエラーをつないだ文字列を返し、出力の長さを結果 0 に置く。記述子はすべて閉じる。

### 11.3 シグナルとスレッドのマスク

- ランタイムはシグナルハンドラを持たない (スタック溢れの報告に使う `SIGSEGV`・`SIGBUS` を除く、§9.1)。プログラムはシグナルを
  **ブロックして待つ** (`cirka_os_signal_wait` = `sigtimedwait`) か、**signalfd で読む** (`cirka_os_signalfd(mask)` はこのスレッドで
  `mask` をブロックし、非ブロッキングで close-on-exec の signalfd を返す。`cirka_os_signalfd_read(h)` は記述子オブジェクトから 1 つ読み、
  なければ `-EAGAIN`。予算 (§10.3) を数える)。非同期のハンドラの中で動かしてよい処理の制約を言語に持ち込まない。
- `cirka_os_signal_action(sig, action)`: 既定 (0) か無視 (1)。`SIGSEGV`・`SIGBUS` は `-EINVAL`。`cirka_os_raise(sig)` (このスレッドへ)、
  `cirka_os_signal_mask(how, mask)` (0 ブロック、1 解除)。マスクはシグナル `s` をビット `s - 1` で表す 1〜63 番 (`SIGSEGV`・`SIGBUS` は除く)。
- **プロセスへ送られたシグナルは、それをブロックしていないスレッドのどれかに届く。** 届いたスレッドに既定の動作 (終了) が働くと、
  プログラムがそのシグナルを signalfd で待っていてもプロセスが終わる。そこでランタイムのスレッドはシグナルを受けない:
  - 最初のスレッド (`main` を動かすスレッドを待つだけ) は、すべてのシグナルをブロックしてから `main` のスレッドを作る。
    `main` のスレッドは起動時のマスクに戻してから始める (§7)。
    macOS で頼みの待ち行列を受け持つ間 (§7、プロセスが終わるまで) も、マスクは変えずに、すべてのシグナルをブロックしたまま条件変数で待つ。
    頼みの関数もそのマスクのまま動く。
  - スレッドプール (§10.1) のスレッドは、作る間だけ作る側で非同期のシグナル (障害で起きる `SIGILL`・`SIGTRAP`・`SIGBUS`・`SIGFPE`・
    `SIGSEGV`・`SIGSYS` 以外のすべて) をブロックして作る。新しいスレッドはマスクを継承するので、始まった時点からブロックしている
    (始まってからブロックすると、その前に届いたシグナルで終わる)。
  - 利用者のスレッド (`Std.Thread`) は作ったスレッドのマスクを継承する。シグナルを受け取るプログラムは、スレッドを作る前に
    ブロックする (spec-v0.0.5.md §3.3)。

### 11.4 メモリマップ

- `cirka_os_map_file(path)`: ファイルを読み取り専用 (`MAP_PRIVATE`) で写像し、写像オブジェクト (kind `FOREIGN`。語 0 が `{ptr, len}` の
  状態、後始末の関数が `munmap` する) を返す。空のファイルは空の写像。失敗しても空の写像を返して `errno` を設定する。
- `cirka_os_map_len(m)`・`cirka_os_map_slice(m, off, n)` (写像に切り詰めたコピー)・`cirka_os_map_byte(m, i)` (外なら -1)・
  `cirka_os_map_count(m, byte, from, to)`・`cirka_os_map_find(m, byte, from)` (なければ -1)。範囲は写像に切り詰めるので、
  ライブラリの誤りでも写像の外は読まない。
- ほかのプロセスが写像中のファイルを短くすると、失われた部分を読んだときに `SIGBUS` が起き、ランタイムのハンドラ (§9.1) が
  `segmentation fault` と報告してプログラムを終える (終了コード 139。C のプログラムもシグナルで終わる)。

### 11.5 ディレクトリ・属性・作業ディレクトリ

- `cirka_fs_list(path)`: `.`・`..` を除く名前をそれぞれ NUL で終えて並べた文字列 (ディレクトリの順。並べ替えはライブラリ)。
- `cirka_fs_stat(path, follow)`: `stat` (`follow` が 0 なら `lstat`)。大きさ・種類 (1 ファイル、2 ディレクトリ、3 シンボリックリンク、
  0 そのほか)・許可のビット (`mode & 0o7777`)・更新時刻 (秒) を結果 0〜3 に置く。
- `cirka_fs_mkdir(path, mode)`・`cirka_fs_rmdir(path)`・`cirka_fs_rename(from, to)`・`cirka_os_getcwd()`・`cirka_os_chdir(path)`・
  `cirka_os_hostname()`。

### 11.6 テスト

- ランタイムの単体テスト (`os.rs`): パイプでつないだ子とその終了コード、シグナルで終えた子、ないプログラム、入力を読まない子への
  1 MB の書き込み (止まらず、`SIGPIPE` で終わらない)、シグナルの待ちと signalfd、写像・一覧・属性・改名・削除、作業ディレクトリと
  ホスト名。ヘッダ `cirka_rt.h` がライブラリ用のモジュールの公開する関数をすべて宣言していることも調べる。
- CirkaLang の実行テスト `tests/cirkalang/run/v005/os_tool.cirka` (spec-v0.0.5.md §3.6) は、プロセスへ送ったシグナルをループで受ける前に
  スレッドプールを起動しておく。最初のスレッドかプールのスレッドがシグナルをブロックしていなければ、`SIGUSR2` でプロセスが終わる。

## 12. プラットフォーム層 (FEAT-0053・FEAT-0054、ADR-258〜262・ADR-268〜270・ADR-273〜280・ADR-282)

ランタイムのうち OS を知るのは `src/sys/` だけにする (ADR-258)。ランタイムは C ライブラリにだけ依存する。

- `sys/mod.rs`: 移植できる面。ほかのモジュールは、意味がどの OS でも同じ `sys::` の名前を使う。Linux にしかない呼び出しの代わりに、
  ランタイムが要るものを名指す関数を置き、OS ごとのモジュールが実装する: `errno_location` (`__errno_location`・`__error`)、
  `linux_errno`/`os_errno` (下記)、`random_bytes` (`getrandom`・256 バイトずつの `getentropy`)、`pipe_cloexec` (`pipe2`・`pipe` と `fcntl`)、
  `socket_nonblock`・`accept_nonblock` (`SOCK_NONBLOCK|SOCK_CLOEXEC`・`fcntl` と `SO_NOSIGPIPE`)、`advise_hugepage`
  (`madvise(MADV_HUGEPAGE)`・何もしない)、`environ_ptr` (`environ`・`_NSGetEnviron()`)、`stack_size` (glibc はそのまま、macOS は 16 KiB の倍数)、
  シグナルの集合 (`sigset_t::{EMPTY, FULL, from_mask, add, remove, contains}`) と動作 (`sigaction_t::new`)、時計・`open`・`MSG_*` の定数。
  まだ移植していないものは `sys::unsupported` で「… is not supported on macOS yet」と終える (未定義の動作にしない)。
- `sys/posix.rs`: Linux と macOS が同じ ABI で持つ関数の宣言。型と定数は OS ごとのモジュールのもの。
- `sys/linux.rs`: glibc の x86-64 の定数と構造体、Linux だけの関数、I/O の生のシステムコール (`raw`)。前と同じ。
- `sys/macos.rs`: x86-64 と arm64 の macOS (どちらも LP64 で値は同じ)。値は SDK のヘッダ (xnu の `bsd/sys/*.h`、Libc、libpthread) から取り、
  構造体の大きさとオフセットを `const` の検査で固定する。違いの主なもの: `O_*`・`MAP_ANON` (0x1000)・`SA_*`・シグナルの番号、32 ビットの
  `sigset_t` と 16 バイトの `sigaction`、`si_addr` が 24 バイト目の `siginfo_t`、`SOL_SOCKET` (0xffff) と `SO_*`、`AF_INET6` (30)、
  ソケットのアドレスの `sa_len`、`addrinfo` の `ai_canonname` が `ai_addr` の前、`pthread_mutex_t` (64)・`pthread_cond_t` (48、
  初期値に署名がある)・`pthread_attr_t` (64)、ポインタの `posix_spawn*_t`、64 ビットの inode の `stat`・`dirent`
  (x86-64 では `stat$INODE64` などの記号)、`MSG_NOSIGNAL` の代わりにソケットの `SO_NOSIGPIPE`。`sigtimedwait` はないので、
  集合のシグナルを `EVFILT_SIGNAL` で見る kqueue を作り、呼んだスレッドに保留のもの (`raise`・`pthread_kill`) があれば `sigwait` で取り、
  なければ残りの時間だけ kqueue で待って、報告されたシグナルを下の「シグナル」の規則で取る (ADR-269・ADR-273。時間 0 も同じ)。`communicate` は入力のパイプに
  `F_SETNOSIGPIPE` を付ける。子プロセスは `POSIX_SPAWN_CLOEXEC_DEFAULT` で起こし、渡す記述子だけを名指す (`pipe` などの後の `fcntl` までに
  別のスレッドが起こした子へ記述子が漏れないように。ADR-268)。`cirka_fd_limit_raise` は `OPEN_MAX` (10240) まで。
- errno の番号 (ADR-259): ランタイムとプログラムが見る errno は、どの OS でも Linux の番号にする。`tls::errno()`・`set_errno` と、
  errno を値で返す呼び出し (`SO_ERROR`、`posix_spawnp`) で `linux_errno`/`os_errno` を通す。macOS の 1〜34 は 11 (EDEADLK) を除いて同じで、
  11 と 35 (EAGAIN) を入れ替え、36〜106 は表で写す。Linux にない errno は `1000 + n`。写しはすべての値の置換 (`sys/darwin_errno.rs`、ADR-273) で、
  `set_errno(v)` の後の `errno()` はどの値でも `v` になる (OS にない値や 9999 のような番兵も)。一対一にするため、Linux の 95 は macOS の
  `ENOTSUP` (45。ファイルの API が返すもの。ADR-277)、61 は `ENODATA` (96) に当て、`EOPNOTSUPP` (102)・`ENOATTR` (93) は `1102`・`1093` になる。`errno_text.rs` (Linux の文) とライブラリの
  errno の定数はそのまま使える。生成コードが `cirka_errno` を `TLS_ERRNO_AT` から直接読むのは Linux だけで、ほかの OS では呼ぶ (ADR-268)。
  だからプログラムが `cirka_errno` で見る errno は、C の関数 (FFI) を呼んだ後でもどの OS でも Linux の番号になる。OS の番号のままなのは、
  C のコードが自分で読む `errno` だけ。
- シグナルの番号は OS のもの (macOS の SIGUSR1 は 30、SIGCHLD は 20)。プログラムが Linux の番号を書いていると macOS では別のシグナルになる
  (BUG-0160)。`ends_process` は OS ごとの既定の動作の表を持つ。
- スレッドのブロック: §9.2 (ADR-260)。コールバックのスタブ (ADR-261): x86-64 の macOS は同じスタブを Mach-O の指示で置く (C の記号の先頭の `_`)。
  AArch64 ではコンパイラがコールバックを拒む (ADR-244) ので、スタブの表を置かず、`cirka_callback_new` は誤りで終える。
  `call_on_stack` は AArch64 の形を持つ (古いスタックポインタを callee-saved の x20 に。x19 は LLVM のもの)。
- 例外: macOS の libSystem は Itanium の `_Unwind_*` を持つので、アンワインドの様式はそのまま使える。例外のレジスタ 0・1 は
  x86-64 の rax・rdx、arm64 の x0・x1 で、DWARF の番号は同じ。
- `.text.hot.*` の `link_section` は ELF の名前なので Linux だけに付ける (Mach-O の節は `segment,section`)。
- イベントループのバックエンド (ADR-270): `poller.rs` が OS を知る唯一の部分で、記述子の登録・状態の問い直し・待ち・ほかのスレッドからの
  起こしを持つ。`evloop` は論理を持ち、イベントをどの OS でも epoll のビット (`poller::IN`・`OUT`・`PRI`・`ERR`・`HUP`・`RDHUP`) で読む。
  Linux は epoll・eventfd・生のシステムコールのまま (同じ呼び出しを同じ順に、インラインで)。macOS はループごとに kqueue を 1 つ持ち、
  記述子ごとに `EVFILT_READ` と `EVFILT_WRITE` を `EV_ADD | EV_CLEAR` で登録する (エッジトリガで、`EV_ADD` は登録済みのものを
  問い直して今の状態を報告する: `EPOLL_CTL_MOD` と同じ)。登録は `EV_RECEIPT` で 1 つずつ結果を受け取り、待っているイベントを取らない。
  記述子にないフィルタ (kqueue の `EVFILT_WRITE`、パイプの逆の端) はそれだけ失敗する: 待つ向きなら待ちを errno で失敗させ、
  そうでなければその向きを準備済みとして扱う (後でその向きを待つと問い直して失敗する)。起こしは同じ kqueue の `EVFILT_USER`
  (`EV_CLEAR`、`NOTE_TRIGGER` で起こす) で、kqueue は受け箱が持ち、最後の参照で閉じる (リモートが残っていても起こせる)。
  イベントの写し (`poller::kevent_bits`、ADR-275): macOS は同じ場面で Linux の epoll が出すものを出す。kqueue は終わりをどの記述子でも
  `EV_EOF` で出すので、登録のときに `fstat` で記述子の種類 (`poller::Kind`) を調べて `Slot::kind` に持ち、それで写す。
  `EVFILT_READ` は `IN`、`EVFILT_WRITE` は `OUT`、読みの `EV_OOBAND` は `PRI`、`EV_ERROR` (`data` が errno) は `ERR`。
  パイプ・FIFO・端末 (`S_IFIFO`・`S_IFCHR`、`pipe_poll`): 書き手がいなくなった読む端は `HUP` (読める)、読み手がいなくなった書く端は `ERR`。
  ソケット (`S_IFSOCK`、`tcp_poll`): 相手の FIN は `RDHUP` (読める)、自分の `shutdown(SHUT_WR)` は何も変えない (epoll は `OUT` を出し続ける)、
  両方の向きが終わったら `HUP` (フィルタは自分の向きしか出さないので、見た終わりを `kind` に覚える。書きのフィルタを先に登録するのは、
  登録の時点で両方が終わっていれば書きの終わりが先に報告されるようにするため)、`EV_EOF` の `fflags` (`so_error`: リセット・接続の拒否) は `ERR`。
  通常のファイル・ディレクトリ・ブロック装置は epoll と同じく `EPERM` で断る (`poll` がない)。XNU の kqueue は自分のフィルタのない文字装置
  (`/dev/null`・`/dev/zero`) を `EINVAL` で断るので、それも epoll と同じ `EPERM` にする (Linux の epoll も `/dev/null` を `EPERM` で断る。
  テスト `dev_null_is_refused_as_by_epoll`)。XNU の `fstat` は kqueue を `S_IFIFO` と報告するので、kqueue はパイプとして読む (読めるになるだけなので害はない)。`dispatch` の不変条件 (`ERR`・`HUP` は両方の向きを準備済みにして `EV_ERROR` を報告、
  `RDHUP`・`PRI` は `sticky` だけ) はそのまま。起こしの `NOTE_TRIGGER` は受け箱の `data` を載せる (`EV_ADD` なしの変更も `udata` を書くため)。kqueue は記述子を閉じるとそのフィルタを消す (epoll と同じ)。番号の再利用は
  登録の番号 (`Slot::ident`) が見分ける (前のまま)。
- シグナル (ADR-269): `cirka_os_signalfd` は集合のシグナルを `EVFILT_SIGNAL` で報告する kqueue を返す (`sys::signalfd`)。シグナルは
  Linux と同じくブロックしたままで、動作 (disposition) は変えない。だから子は既定のマスクと動作で始まる (`POSIX_SPAWN_SETSIGMASK`)。
  `EVFILT_SIGNAL` はブロックされたシグナルの送信も記録する。読み (`sys::signalfd_read`) は報告を 1 つ待たずに取り (なければ EAGAIN)、
  その保留を取る (Linux の読みが保留を取るのと同じ。外さないとブロックを外したときに動く)。XNU は保留のシグナルをスレッドごとに持ち、
  `sigpending` は呼んだスレッドのものしか見せない (BUG-0181) ので、`sigpending` では決めない。報告されたシグナル `s` は、動作を一度
  無視するものにしてすぐ戻して取る (ADR-276): XNU は動作が無視するものになったシグナルの保留をすべてのスレッドから消す (bsd/kern/kern_sig.c の
  `setsigvec` と `clear_procsiglist`。POSIX の求めるとおり)。既定で無視するシグナル (SIGURG・SIGCHLD・SIGIO・SIGWINCH・SIGINFO) と
  SIGCONT は `SIG_DFL` にし、ほかは `SIG_IGN` にする (`SIG_DFL` では既定で終わるシグナルがプロセスを終わらせる)。SIGCHLD を `SIG_IGN` に
  すると XNU は `P_NOCLDWAIT` を立て、その間に終わった子をシステムが刈り取り (`kern_exit.c`)、`waitpid` が ECHILD になって終わりの状態が
  失われるため (2a-5)。SIGCHLD の旗 (`SA_NOCLDSTOP`・`SA_NOCLDWAIT`) は元の動作のままにし、もう `SIG_IGN` のものは取るものがないので触らない。取るのは待たないので、保留がなくても (別の待ちが取った、送ったときに無視していた)
  止まらない。間に送られたものは捨てられて kqueue が報告するので、取る前に送られたのと同じになる。動作の変更はランタイムの中で 1 つの錠で順に行う
  (`cirka_os_signal_action` も。取りの戻しが新しい動作の上に古いものを戻さない)。
  作る前から呼んだスレッドに保留のシグナルは、kqueue を作った後に `sigpending` で見つけ、その場で取って、一度だけの `EVFILT_USER` の事象で
  報告させる (送り直すと別のスレッドに 2 つ目が保留になりうる。kqueue が先なので、間に送られたものも失わない)。この報告の読みも
  シグナルを取る (開始の後の送信が 2 つ目を保留にしているかもしれない。取りは待たない。2a-5)。シグナルの `EVFILT_SIGNAL` の
  knote は消さない (消すと、その間の送信の報告が失われる)。送信の報告を読んだときは、同じシグナルのまだ読んでいない開始時の報告を消す
  (Linux では開始時の保留と読みまでの送信は 1 つ)。読みまでの何回かの送信は 1 つの報告になる (`EV_CLEAR`。Linux と同じ)。
  既定で無視する SIGURG・SIGCHLD・SIGIO・SIGWINCH・SIGINFO を `SIG_DFL` のまま送ると、XNU はブロックしていても捨てる (`p_sigignore`)。
  Linux はブロックしたものを保留に残すので、ランタイムが見ている間 (待ちの間と、記述子を閉じるまで) は何もしないハンドラ (`SA_RESTART`) を
  `SIG_DFL` の代わりに入れ、最後の見張りが終わったら、まだそのハンドラなら `SIG_DFL` に戻す (記述子を閉じるところで `sys::fd_closing` を呼ぶ。
  Linux では何もしない)。だから `SIG_DFL` のシグナルの素の `sigwait` も止まらない。見ている間にプログラムが `SIG_DFL` にしても、このハンドラを
  入れる。見張りの前からあるスレッドはそのシグナルをブロックしていないことがあり、そこでハンドラが動くと、`SA_RESTART` でも kevent・poll・
  nanosleep は EINTR で戻る。ランタイムの待ちはどれもやり直す: ループの kevent はその回をやり直して時間を計り直し、時間付きのシグナルの待ちは
  残りを計り直す。`sigwait` は Darwin の libc が EINTR をシグナルなしの 0 にするので、それもやり直す。`communicate` の poll・`waitpid`・
  読み書きもやり直す (読み書きは `SA_RESTART` で再開される)。
  限界 (Linux と違うところ): (1) 待ちや記述子を始める前にプロセスへ送られ、別のスレッドに保留のシグナルは見えない (呼んだスレッドのものだけを見る)。
  XNU の `sigpending` が呼んだスレッドのものしか見せないため。(2) 開始時の報告を読んだ後に届いた、それより前の送信の報告は、もう一度の読みに
  なる (Linux では 2 つが 1 つにまとまる。2 つ目の読みは、1 つ目が取った後なので取るものがない。報告は減らないし、止まらない)。(3) 見張りが始まる前に送られた、既定で無視するシグナルは XNU が捨てている。
  (4) 読みの取りは、別のスレッドへ `raise`・`pthread_kill` で送られて保留のもの (kqueue は報告しない) も消す。たとえばスレッド B が SIGUSR2 を
  ブロックして `pthread_kill(B, SIGUSR2)` を受けた後に読みが取ると、B の後の `sigwait` はそれを見ない。Linux の読みは呼んだスレッドと
  プロセスの保留だけを取り、B のものは残る。開始時の報告の読みも送信の報告の読みも同じ (2a-6)。(5) もう `SIG_IGN` でブロックされた
  SIGCONT は、XNU では保留に残ることがある (取りは `SIG_IGN` のものに触らない)。Linux の読みはそれを取る。ブロックを外すと捨てられるので
  害はない (2a-6)。
  前の版の限界 (別のスレッドの `sigwait` が間に取ると読みが止まる、送ったときだけ無視していたものの読みが止まる) は、待たずに取るのでなくなった。
  専用のシグナルのスレッドで (1) は消せるが、プロセスへのシグナルは XNU がブロックしていない最初のスレッドへ配るので、すべてのスレッドが同じマスクを持つことが要る。ループはこの kqueue の記述子をほかの記述子と同じく読みで待つ。
  違い: kqueue はプロセスへ送られたシグナルだけを報告する (スレッドへの `raise`・`pthread_kill` は報告しない)。子の待ちは `waitpid` のまま
  (`cirka_os_wait`。kqueue は要らない)。
- macOS のソケット: `MSG_NOSIGNAL` がないので、ランタイムが作るソケットに `SO_NOSIGPIPE` を付け、`cirka_fd_handle` もソケットに付ける
  (受け継いだもの・`socketpair`・C から来たもの)。`accept` したソケットは BSD では `O_NONBLOCK` を受け継ぐが `FD_CLOEXEC` は受け継がない
  ので、`accept_nonblock` が両方を付ける。`connect` の EINPROGRESS (36) は errno の表で Linux の 115 になる。
- ビルド (ADR-262): `scripts/build-runtime.sh` は Linux 以外では release と debug の 2 つの様式だけを作り (tsan とライブラリの様式は Linux だけ)、
  `--target <triple>` で別のターゲット向けにコンパイルだけする (`target/rt-<triple>/`・`target/rt-debug-<triple>/`。MSVC では
  `cirka_rt.lib`)。CI は clippy のジョブで 2 つの macOS のターゲットと `x86_64-pc-windows-msvc` に clippy と両方の様式のビルドをかける
  (`scripts/ci.sh runtime-targets`)。ランタイムにビルドスクリプトはなく、C やアセンブリを別にコンパイルしない (`global_asm!` だけ)。

### 12.1 Windows (FEAT-0054 第 2 段の 1、ADR-278〜280・ADR-282)

x86-64 の Windows (`x86_64-pc-windows-msvc`) では、`sys/windows.rs` が Universal CRT (UCRT) と文書化された Win32 の関数 (kernel32・bcrypt)
を手で宣言し、ランタイムの使う `sys::` の名前と型を POSIX の形で出す (ADR-278)。クレートは足さない。移植したものはプログラムに見える
動作を Linux に合わせる: errno は Linux の番号、出力のバイト、終了コード。リンク (lld-link と MSVC の CRT・SDK) は第 2 段の 2 で、
CRT のライブラリ・kernel32.lib・bcrypt.lib はドライバが渡す (静的な CRT だけ、07-backend.md §4.2、ADR-283)。

- 移植したもの:
  - メモリ: 匿名の `mmap` は `VirtualAlloc(MEM_RESERVE|MEM_COMMIT)` (保護は `PROT_*` から。`PROT_NONE` は `PAGE_NOACCESS`)、`mprotect` は
    `VirtualProtect`、`munmap` は `VirtualFree(MEM_RELEASE)` (ファイルのビューは `UnmapViewOfFile`)。割り当ての粒度は 64 KiB。Windows は
    過剰コミットしないので、`MAP_NORESERVE` で 256 MiB (`NORESERVE_LIMIT`) を超えるものは `ENOMEM` で断る。使っているところ:
    割り当て器の領域 (`alloc.rs`、64 GiB から半分ずつ 1 GiB まで: すべて断られ、`malloc` の様式 2 になる。性能の限界:
    大きさのクラスと 1 回の比較の領域の判定が使えない。予約して伸びるにつれてコミットする形は FEAT-1044)、ファイルの写像 (`os.rs`、ファイルの大きさ、読むだけ: `CreateFileMappingW`・`MapViewOfFile`)。一部だけを外す呼び出しはない。
    遅延コミットは設計していない (FEAT-1043 の先の課題)。`advise_hugepage` は何もしない。
  - スレッド: `CreateThread` (スタックの大きさは `STACK_SIZE_PARAM_IS_A_RESERVATION`、64 KiB に切り上げ)。小さな箱の入口が
    `SetThreadStackGuarantee(64 KiB)` を呼んでから関数を呼び、結果を `pthread_join` (`WaitForSingleObject`・`CloseHandle`) まで持つ。
    切り離したスレッドのハンドルはすぐ閉じる。ガードの大きさは OS のもの。ロックは `SRWLOCK`、条件変数は `CONDITION_VARIABLE`
    (`SleepConditionVariableSRW`)。どちらも 0 で初期化され、破棄は何もしない。`sched_yield` は `SwitchToThread`、プロセッサの数は
    プロセスのアフィニティのマスク (`GetProcessAffinityMask`) のビットの数で、読めなければ (スレッドが複数のプロセッサグループに
    あるときは 0) `GetSystemInfo` の今のグループの数。Windows 11 より前のプロセスは 1 つのグループで走るので、すべてのグループを
    数えるとプールが詰め込みすぎになる。シグナルのスタック (`install_alt_stack`) は Windows では取らない (スタックの保証が代わる)。`setrlimit` は何もしない (`getrlimit` は UCRT の上限 8192)。
  - ファイル: UCRT の記述子 (`_read`・`_write`・`_close`・`_fstat64`・`_wstat64`・`_wunlink`・`_wmkdir`・`_wrmdir`・`_pipe`)。
    `open` は `CreateFileW` で開いて `_open_osfhandle` で記述子にし、いつもバイナリで継承しない。共有は読み・書き・削除
    (`FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`) なので、開いているファイルや `map_file` で写したファイルの
    `unlink`・`rename` は Linux と同じく成功する。`O_CREAT|O_EXCL` は `CREATE_NEW`、`O_CREAT|O_TRUNC` は `CREATE_ALWAYS`、`O_CREAT` は
    `OPEN_ALWAYS`、`O_TRUNC` は `TRUNCATE_EXISTING`、ほかは `OPEN_EXISTING`。`O_APPEND` は `_open_osfhandle` に渡し、ディレクトリも開ける
    (`FILE_FLAG_BACKUP_SEMANTICS`)。エラーは Win32 の表で写す。限界: 消した開いているファイルの名前は、最後のハンドルが閉じるまで残る
    (同じ名前で作り直せないことがある)。`O_*` と `S_IF*` は UCRT の値を持つので、呼び手は訳さない。`stat_t` は `struct _stat64`
    (56 バイト)。`lstat` は `stat` と同じ (UCRT はシンボリックリンクを見分けない)。`write` は 1 GiB ずつ書き、`read` は `i32::MAX` までで
    短く読む。`rename` は POSIX と同じく置き換える (`MoveFileExW(MOVEFILE_REPLACE_EXISTING)`)。`readdir` は `FindFirstFileW`・`FindNextFileW`
    で `.` と `..` も返し (Linux と同じ、`os.rs` が除く)、ファイルには `ENOTDIR`。`getcwd`・`chdir`・`gethostname` は
    `GetCurrentDirectoryW`・`SetCurrentDirectoryW`・`GetComputerNameExW(ComputerNameDnsHostname)`。起動で 0・1・2 を `_setmode(_O_BINARY)` にし、
    UCRT の不正な引数のハンドラを何もしないものにする (閉じた記述子への `_close` などは、プロセスを終えずに `EBADF` を返す)。
  - 時計: `CLOCK_MONOTONIC` は `QueryPerformanceCounter`/`QueryPerformanceFrequency` (秒と余りに分けて桁あふれしない)、`CLOCK_REALTIME` は
    `GetSystemTimePreciseAsFileTime` (1601 年から 1970 年へ)。乱数は `BCryptGenRandom(NULL, …, BCRYPT_USE_SYSTEM_PREFERRED_RNG)` を 1 GiB ずつ。
  - 終了: `_exit` は UCRT の `_exit`。CRT の `abort` は呼ばない (3 で終わり、Windows Error Reporting を起こしうる)。ランタイムの中断
    (`sys::abort`: 領域・循環の回収の記憶不足) は文を書いた後 Linux の SIGABRT と同じ 134 で終える。内部の誤り (パニック) は Linux と
    同じ 3。シグナルによる終了 (`cirka_exit_signal`) は、シェルが示す `128 + sig` で終える。起動で
    `SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX)` を呼び、落ちたときにダイアログで遠隔のテストを止めない。
  - スタックあふれ: 起動で `AddVectoredExceptionHandler(1, …)` を置き、`EXCEPTION_STACK_OVERFLOW` と、ランタイムのスタックのガード
    (`stack_lo` の下の 64 KiB) の中のアクセス違反を、Linux の SIGSEGV のハンドラと同じ「stack overflow」と終了コード 2 で報告する
    (巻き戻さない)。それ以外のアクセス違反は、ほかに誰も扱わなければ未処理の例外のフィルタが「segmentation fault」と 139 で終える。
    メインを含むすべてのランタイムのスレッドが `SetThreadStackGuarantee` を持つので、ハンドラは溢れたスタックの上で走れる。
  - 例外のフックの新しいスタック (ADR-282): スタックの半分より深いところで捕まらなかった例外のフック (`call_hook`、§6.5) は、
    Linux と macOS の写像と `call_on_stack` の代わりに、ファイバーで走る (`sys::run_on_fiber`)。スレッドを
    `ConvertThreadToFiberEx(FIBER_FLAG_FLOAT_SWITCH)` でファイバーにし (`IsThreadAFiber` がすでにそうだと言えば `GetCurrentFiber`)、
    `CreateFiberEx` (コミット 64 KiB、予約はスレッドのスタックの大きさ + 64 KiB。メインは 512 MiB + 64 KiB) で作ったファイバーに
    `SwitchToFiber` で移る。ファイバーは `SetThreadStackGuarantee` を呼んでからフックを呼び、戻ったら元のファイバーに移る。元の側が
    `DeleteFiber` し、自分でファイバーにしたときだけ `ConvertFiberToThread` で戻す。Win64 の予約はアドレス空間だけで、OS がファイバー
    自身のガードページで少しずつコミットし、TEB のスタックの欄とスタックの保証をファイバーと一緒に切り替えるので、ファイバーの上の
    あふれは普通の `EXCEPTION_STACK_OVERFLOW` (「stack overflow」、2) になる。ファイバーの境界を越えて巻き戻すものはない。ファイバーを
    作れなければフックはその場で走る。
  - コールバックのスタブ: 同じ命令を COFF の指示で置く (`.section .text$cirka_callback_stubs,"xr"`、最後に `.text` へ戻る。`.hidden` なし)。
    `r10` は Microsoft x64 でも `nest` (ADR-261)。
  - スレッドのブロック (ADR-260): Linux 以外と同じく生成コードのモジュールがブロック (`@cirka_tls_block`) と `cirka_tls_addr` を定義し、
    LLVM が COFF の TLS (`.tls$` の節と `_tls_index`) で出す。ランタイムはブロックを定義しない。TLS のディレクトリ (`_tls_used`) は
    MSVC の CRT (`tlssup`) が与えるので、リンクに CRT が要る。
- UTF-8 と UTF-16 (ADR-280): 境界は UTF-8、その下は UTF-16。
  - 引数: CRT の `main(argc, argv)` は入口のままで、`argv` は使わず `GetCommandLineW` を Microsoft の C ランタイムの規則で分ける
    (shell32 なし、Rust の標準ライブラリと同じ: プログラム名は引用符で始まれば次の引用符まで、`2n` 個の `\` の後の `"` は `n` 個と引用の
    切り替え、`2n + 1` 個は `n` 個と文字の `"`、引用の中の `""` は 1 つの `"`)。プログラム名は `\` でも区切り、末尾の `.exe` を落とす
    (メッセージが Linux と同じ `prog: …` になる)。
  - 環境: `GetEnvironmentStringsW` を最初の使用 (起動) で一度だけ UTF-8 の `environ` の形の表にする (`environ_ptr`・`getenv`)。
    `=` で始まるもの (ドライブの作業ディレクトリ) は除く。`getenv` は Windows と同じく名前の ASCII の大文字小文字を区別しない。
  - パス: UTF-8 を UTF-16 にして `_w*`・`*W` の関数に渡す。不正な UTF-8 のパスは `EILSEQ`。
  - OS からの不正な UTF-16 (対のないサロゲート) は U+FFFD にする。
  - コンソール: 標準出力・標準エラーがコンソールのとき (`_get_osfhandle` の `GetConsoleMode` が成功する)、UTF-8 を UTF-16 にして
    `WriteConsoleW` で書く。不正な列は U+FFFD、書き込みの終わりで切れた列は次の書き込みに持ち越す (同時に別のスレッドが同じ
    コンソールに書いているときは、その書き込みは自分のバイトだけを訳す)。`isatty` はコンソールかどうか (UCRT の `_isatty` は
    `NUL` も端末とする)。標準出力・標準エラーがコンソールかどうかは最初の使用で一度だけ決めて atomic に持つ (書くたびの
    `_get_osfhandle`・`GetConsoleMode` をなくす)。プログラムがその後で自分で記述子 1・2 を差し替えても気づかない。パイプとファイルは Linux と同じくバイト。限界: コンソールからの入力は `_read` のまま (コンソールの
    入力のコードページのバイト)。標準入力はバイナリのモードなので、コンソールの行は `\r\n` で終わる。どちらも FEAT-1043 で
    `ReadConsoleW` にして直す。
  - 純粋な部分 (UTF-8/16 の変換、コマンドラインの分割、時計の算術、errno の表) は `sys/windows_util.rs`・`sys/windows_errno.rs` に置き、
    どの OS でもコンパイルして単体テストを Linux で回す (`darwin_errno.rs` と同じ)。
- errno (ADR-279): UCRT の番号 (1〜42 と POSIX の補遺 100〜140) と Linux の番号のすべての値の置換 (`sys/windows_errno.rs`)。0〜34 は 26 を
  除いて同じ (UCRT の `ETXTBSY` は 139)、36〜42 と 100〜140 は表で写す。Linux の 95 は `EOPNOTSUPP` (130)、11 は `EAGAIN` (11) に当て、
  `ENOTSUP` (129)・`EWOULDBLOCK` (140)・`STRUNCATE` (80) は `1000 + n`。Win32 の関数で作った代わりの関数は `GetLastError` を表で Linux の
  errno に写し (知らないものは `EIO`)、UCRT の番号で持つ (macOS が Darwin の番号で持つのと同じ)。`BCryptGenRandom` の NTSTATUS も同じ。
  strerror の文は glibc のまま (`errno_text.rs`)。
- まだ移植していないもの (FEAT-1043): ソケット (`net.rs`)、イベントループ (`poller.rs` の Windows の裏方、`evloop.rs`)、プロセスの起動と
  待ち (`os.rs`)、シグナルの待ちと signalfd、`fcntl`、アンワインドのモードの捕捉 (`cirka_personality`。コード生成が Windows での捕捉を
  拒む、ADR-244)。`sys/windows.rs` が POSIX の名前と型の代わりの関数を持ち、呼ばれると「… is not supported on Windows yet」と
  終了コード 2 で終える。シグナルの動作 (`sigaction`)・マスク (`pthread_sigmask`)・`sigaltstack` は受け付けて何もしない (起動とスレッドが
  どのプログラムでも呼ぶ)。`raise`・`kill` は終える。
- 単体テスト: Unix の API (パイプ・ソケット・epoll と kqueue・プロセス・シグナル・`dup2`) を使うモジュールのテスト (`tests.rs` と
  `guard`、`io`・`os`・`poller`・`net`・`evloop`) は `cfg(all(test, unix))` で Windows 向けのテストのビルドから外す (Linux と macOS の
  テストは減らない)。CI は Windows のターゲットに `--tests` を付けた clippy も回す。テストのハーネスの下では `start::main` が走らない
  ので、`windows_*` のテストは最初にプロセスの設定 (`sys::process_setup`、一度だけ: 不正な引数のハンドラ・バイナリのモード・
  エラーモード) を呼び、記述子を開け閉めするものは `test_lock` を取る。`sys/windows.rs` と `exception.rs` の `windows_*` のテスト
  (スレッドと結果、ロックと条件変数、ファイル、共有して消せる開いたファイルと写したファイル、置き換える `rename`、`readdir`、時計、
  乱数、メモリ、環境と errno、スタックの終わり近くの例外のフック) は Windows の遠隔ホストで初めて走る。

