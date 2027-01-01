# 07. LLVM バックエンド

## 1. 方針

- MIR から **LLVM IR をテキスト (`.ll`) で生成** し、`clang` (`$CIRKA_CLANG`) で最適化・コンパイル・リンクする (ADR-009)。
- 対象 LLVM は 23 (apt.llvm.org の Ubuntu 24.04 向けパッケージ)。比較の相手の Rust (rust-toolchain.toml の rustc) が使う LLVM と同じメジャー版にし、
  Rust の版を上げたら合わせて上げる (ADR-110、FEAT-1000)。版は `CIRKA_LLVM_VERSION` で選び、Docker イメージは LLVM を最後の層で入れる。
  生成する IR は LLVM 15 以降の **opaque pointer** 形式のみを使い、バージョン依存の構文を避ける (同じ IR を LLVM 18 と 23 がそのまま読む)。
- ターゲット: `x86_64-unknown-linux-gnu`。

## 2. 変換規則

| MIR | LLVM IR |
|-----|---------|
| 関数 | `define tailcc <ret> @<mangled>(...)` |
| `tailcall` | `musttail call tailcc ...` + `ret` (末尾呼び出し保証) |
| 自己末尾呼び出し (`tailcall f` を `f` の中で) | 引数を phi に持つループの先頭 `tailrec` への `br` (入口 `entry` → `tailrec` → `bb0`、引数は `%vN.in`)。LLVM のループ最適化が効く (FEAT-0066)。呼び出しが 2 つ以上なら、どれも 1 つのラッチ `tailrec.latch` (引数を phi で合わせて `tailrec` へ) に飛ぶ (FEAT-1005): C や Rust のループの本体の終わりと同じ形。呼び出しごとに後ろ向きの辺があると、LLVM のループの正規化は引数を変えずに渡す呼び出しを内側のループとして切り出し、1 反復に分岐が 2 回成立する配置になる (bench/array-sort の分割のループ) |
| `call` (非末尾) | `call tailcc` |
| 複数の結果を返す関数 (`-> (ptr, i64)`、FEAT-0065) | 構造体を返す `define tailcc { ptr, i64 }`。`ret (a, b)` は `insertvalue`、`let (a, b) = call` は `call` と `extractvalue`。結果が返却のレジスタに入りきらない関数 (x86-64 では整数とポインタが 4 個以上か浮動小数点が 3 個以上、AArch64 ではどちらかが 9 個以上) は、明示の `sret` の引数で返す (BUG-0213、ADR-320): `define tailcc void @f(ptr noalias sret({ … }) %sret, …)`。`ret (a, …)` は `%sret` の各欄への `store` と `ret void`。`let (a, …) = call` は入口のブロックの `alloca` (型ごとに 1 つを呼び出しで共有) を渡して呼び、直後に欄を `load` する。同じ結果の関数への末尾呼び出しは `musttail call tailcc void @g(ptr sret({ … }) %sret, …)` + `ret void` で、呼び出し元の `%sret` をそのまま渡す |
| `extern f(...)` | `call ccc` (C ABI。構造体の値渡しは `clang` の ABI 規則に従って展開)。C シグネチャ付きなら引数を C の型へ (`trunc`/`inttoptr`/`fptrunc`)、結果を `i64`/`double` へ (`sext`/`zext`/`ptrtoint`/`fpext`) 変換する |
| `dup x` | インライン: `rc = load i32`、`rc == 0 → 何もしない` (不死の静的なオブジェクト)、`rc > 0 → store rc+1`、`rc < 0 → call @cirka_dup` (共有。冷たいブロック)。RC 0 は速い経路の前に調べ、同じ線の中で前へ飛ぶだけにする (FEAT-1017。速い経路の後に調べると、引数やランタイムの結果として届く静的なオブジェクト (空文字列・IO トークン・`noTimeout` のような静的な構築子) は関数の末尾の冷たいブロックへ飛んで戻り、使わないキャッシュラインに触れる)。RC 0 の検査には分岐の重みを付けない (FEAT-1031: 静的なオブジェクトは珍しくなく、起こりにくい重みを付けると LLVM はその後のコードを静的なオブジェクトの場合のために複製して離れた所に置き、HTTP サーバでは 1 要求で実行するコードのキャッシュラインが 1 割増えた) |
| `drop x` | インライン: `rc == 0 → 何もしない` (同上。重みなし)、`rc > 1 → store rc-1`、`rc == 1 → call @cirka_free_object`、`rc < 0 → call @cirka_dec_ref_slow` (後の 2 つは冷たいブロック) |
| `dup y₁..yₖ; drop x` / `dup y₁..yₖ; let t = drop_reuse x` (yᵢ は x のフィールドの射影) | **drop 特殊化**: `rc(x) == 1` なら dup と対応するフィールドの drop を打ち消し、残りのポインタフィールドだけ drop して `x` のセルを解放 (または再利用トークンにする)。そうでなければ yᵢ を dup して x を drop。yᵢ が x のフィールド z (dup していないもの) のフィールドの射影なら (欄の欄、BUG-0346)、x が一意な経路で z の drop の代わりに z にも同じ検査をかける: `rc(z) == 1` なら z の残りのポインタフィールドを drop して z のセルを解放し、そうでなければ z のフィールドの yᵢ を dup して z を drop。z 自身も dup していれば、z のフィールドの yᵢ は検査の前にそのまま dup する。セルの解放 (と一意な環境のクロージャの呼び出しでの環境の解放) は大きさがわかるので、スレッドの状態の `free_fast` が 1 ならそのクラスのフリーリストに積んで `frees` と `max_live` を更新し、0 なら `call @cirka_free_raw` (FEAT-1027、05-runtime.md §3) |
| `alloc` | インライン (FEAT-1027): 256 バイト以下なら、スレッドの状態 (`@cirka_tls_block`、local-exec の TLS) のそのクラスのフリーリストから先頭を外し、`allocs` を 1 つ増やす。リストが空なら `call @cirka_alloc` (起こりにくい重み)。大きなオブジェクトと検査付きのランタイム (`debug_rt`) は `call @cirka_alloc`。ヘッダを store |
| `switch` | `switch i16 tag` (ヘッダの tag を load)。既定の腕がなければ既定の行き先は `panic`。ただし腕が型のすべての構成子を覆うとき (Core → MIR は網羅的でない照合に明示の `panic` の腕を付ける) は最後の腕を既定の行き先にし、腕が 1 つなら tag を読まず無条件に分岐する。検査付きのランタイム (`debug_rt`) では `panic` を残す (FEAT-0093) |
| `extern cirka_errno` | インライン (FEAT-1027): スレッドの状態に `errno` のアドレス (FEAT-1021) があればそこから読み、なければ `call @cirka_errno` |
| `force` | `kind == THUNK/IND` の判定をインライン、評価が必要な場合のみ `call @cirka_force` |
| `global g = f` | CAF: `@"g.g" = internal global { i64, ptr }` (サンクのヘッダと `f` を呼ぶスタブ)。`@cirka_caf_roots` に並べる。静的な大域変数 (FEAT-1006): `@"g.g" = internal constant { i64, … }` (構築子のヘッダ (RC 0) と、スロットの順のフィールド: 整数・`double`・文字列や大域変数や引数のない構築子の静的なオブジェクトへの `ptr`)。CAF の根にもスタブにも入れない。文字列リテラル (`@str.N = private constant { i64, i64, [n x i8] }`: ヘッダ・長さ・バイト) と引数のない構築子 (`@con.T.C = private constant i64`: ヘッダだけ) も定数で、LLVM は読み出し (リテラルの長さ・探す文字列のバイト・構築子のタグ) を畳み込める。CAF は評価で書き換えるので `global` のまま (FEAT-1020)。文字列リテラルと静的な大域変数は大きさを収める最小の 2 の冪 (8〜64 バイト) に、CAF は 16 バイトに揃える (64 バイト以下のオブジェクトがどこに置かれても 1 本のキャッシュラインに収まる。FEAT-1030) |
| `extern cirka_bytes_copy` / `cirka_bytes_eq` / `cirka_bytes_index` (バイト列のコピー・範囲の比較・バイトの探索、FEAT-0095) | 呼び出さずにインラインで生成する (FEAT-0097): 長さ 0 以下の判定、範囲の検査 (失敗は `panic`)、`llvm.memmove` / `memcmp(..) == 0` / バイトの探索。ランタイムの関数と同じ意味で、長さが定数なら LLVM がロード・ストアと比較に展開する。バイトの探索 (FEAT-1019) は 16 バイトのベクトルの比較 (`<16 x i8>` の `icmp eq` を `i16` のマスクにして `cttz`) で範囲の先頭から 64 バイトまでを調べ、16 バイトに満たない端は範囲の終わりで終わる 16 バイトを読み直す。残りが 64 バイトを超えるときだけ `memchr` を呼ぶ。16 バイトずつの比較は展開しないループのまま残し (`llvm.loop.unroll.disable`)、16 バイトより短い範囲の経路と `memchr` の経路には起こりにくい重みを付けて、比較の経路の外に置く (FEAT-1025: 展開した 4 つの比較とその出口が並ぶと、探索の熱い経路が多くのキャッシュラインに散らばる)。範囲が 16 バイトより短いときは文字列の中の 16 バイトの窓を読んで範囲の外のレーンをマスクで捨て、文字列が 16 バイトより短いときはバイトのループで調べる。読むのはどれも文字列の `[0, len)` の中だけで、範囲の外のバイトは結果に影響しない |

- 属性・メタデータ (FEAT-0058、16-performance.md §3): 投げない関数 (中止の様式ではすべての関数) に `nounwind`。オブジェクトのヘッダ (RC・タグ) と
  フィールドの load/store に別々の `!tbaa` を付ける (生きているオブジェクトの中で重ならない)。`cirka_alloc` の結果は `noalias nonnull`、`cirka_panic` は `cold`。 MIR の `cold fn` (FEAT-0070、一意な配列のループの元の本体) は `cold noinline`。 プログラムは 1 つの LLVM モジュールで、外から呼ばれるのは `cirka_main` だけなので、それ以外の関数はすべて `internal` にする (FEAT-0072。LLVM が呼び出しの定数を伝え、1 か所からの関数を丸ごとインライン化できる)。
- LLVM の末尾再帰の除去 (TailCallElim。LLVM 18 で確認) は、自分自身の呼び出しの結果に足す関数を累積引数のループにするとき、別の関数への `musttail` の後の `ret` も書き換えて
  モジュールを壊す。そのような関数 (自分自身の非末尾呼び出しと、他の関数への `musttail` を両方含むもの) には `"disable-tail-calls"="true"` を付けて除外する
  (`musttail` は保証されたまま。FEAT-0065: unboxed の結果でこの形が増えた)。
- 構造体の結果が返却のレジスタ (x86-64 の C の規約と `tailcc` では RAX・RDX・RCX と XMM0・XMM1、AArch64 では X0–7 と V0–7) に入りきらないと、
  LLVM はバックエンドでその結果を隠れたポインタ (sret) に降格する。降格した呼び出しは末尾呼び出しにできず、`musttail` の呼び出しでは
  「failed to perform tail call elimination on a call site marked musttail」で止まる (LangRef: musttail の戻り値の型は sret への自動の変換を受けてはならない)。
  そこで、そのような関数はコード生成が明示の `sret` の引数で返す (BUG-0213、ADR-320)。`tailcc` の `musttail` は `sret` の属性を許すので、
  同じ結果の関数どうしの末尾呼び出しは呼び出し元の結果のポインタを渡して保証されたままになる。非末尾の呼び出しでは、LLVM が自分で降格したときと同じく
  呼び出し元のスタックの領域に書かれる。クロージャ・サンク・C の入口は複数の結果の関数を呼ばない (MIR の検証器が禁じる) ので変わらない。
- 名前マングリング: `_C<モジュール長><モジュール名><名前長><名前>`(Rust v0 風。`achc` / `cirka` の両方で `--demangle` を用意)。
- 呼び出し規約 `tailcc` はすべて x86_64 で `musttail` を保証する。aCHC / CirkaLang から生成した関数どうしの呼び出しはすべて `tailcc`。
- 例外 (FEAT-0040、05-runtime.md §6、06-ir.md §2.5): 中止の様式 (`catch apply` のないプログラム) では段階1と同じコードを作る
  (`raise x` は `cirka_raise_abort(x)`、`panic` は `cirka_panic`)。アンワインドの様式では次のとおり。
  - 投げうる関数 (`unwind::may_raise`) から `nounwind` を外し、`uwtable` を付ける (属性の組 `#4`〜`#7`。LLVM が `.eh_frame` の
    CFI を出す)。landing pad を持つ関数に
    `personality ptr @cirka_personality`。投げない関数・ランタイムの関数の呼び出しは今と同じ。
  - 投げうる関数の `call`・`apply` は、後始末の集合 (`unwind::cleanups`) が空でなければ `invoke` にし、landing pad
    (`landingpad { ptr, i32 } cleanup`) で集合の参照を drop し (トークンは `cirka_free_raw`)、`resume` する。集合が同じ位置は
    landing pad を共有する。空なら `call` のまま (アンワインドはフレームを素通りする)。`musttail` の呼び出しは持っているものがないので変わらない。
  - `force` の遅い経路 (`cirka_force`) の結果が null なら、`raising_extern` の呼び出しの後に保留の枠 (`cirka_exception_pending()`) が
    空でなければ、検査付きの演算の検査に落ちたら、冷たいブロックでその位置の後始末の集合を drop してから投げる
    (`cirka.raise_pending()` / `cirka.raise(@静的な文字列)`)。landing pad は要らない。
  - `raise x` は `cirka.raise(x)`、`panic "msg"` は静的な文字列の `cirka.raise`。内部エラー (`no matching switch arm` など) は `cirka_panic` のまま。
  - `let (st, v) = catch apply c(args)` は `invoke` で、landing pad は `catch ptr null` (自分の例外だけを止める) の後に
    `cirka_exception_take(ue)` で値を受け取り、`st` を 1 にして合流する。
  - 入口 (05-runtime.md §6.3): `cirka_main` は最初に `cirka_exception_enable()` を呼び、`main` を `invoke` して捕まえた例外を
    `cirka_uncaught` に渡す。投げうるサンクのスタブは捕まえた例外を `cirka_exception_pend` で保留の枠に置いて null を返す。
    `cirka_call_1` と C からのコールバックの入口は捕まえた例外を `cirka_uncaught_exit` に渡す。`apply` の汎用の関数
    (`cirka_apply_N_slow`) は、過剰適用の残りの引数を後始末し、サンクの評価が投げれば引数を drop して投げる。借用の捕捉を持つ
    クロージャのスタブは、呼び出しの間に持っている環境を後始末する。
  - 捕捉のないサンクと CAF の静的なサンクは 24 バイトにする (投げたサンクが例外の値を語 1 に置く。05-runtime.md §6.4)。
  - スタックに引数を渡さない (BUG-0065、ADR-148): `tailcc` では呼ばれた側がスタックの引数を片付けるので、スタックの引数の量が違う
    関数への `musttail` は戻り番地をずらして飛び、アンワインダが呼び出し元のフレームを読み違える。そこでレジスタに入りきらない
    引数 (整数 6 個・浮動小数点 8 個の後。結果を構造体でメモリに返す関数は整数レジスタを 1 つ少なく数える) は、スレッドごとの
    あふれ領域 `@cirka.xargs` (`internal thread_local(localexec) global [N x i64]`、N は使う語数の最大で、使わなければ定義しない)
    の語に置く。呼ぶ側は呼び出しの直前に store し、呼ばれる側は入口の最初の命令で load する。生成するすべての `tailcc` の
    定義と呼び出し (関数・クロージャとサンクのスタブ・`cirka_apply_N`・C からのコールバックの入口) が同じ規約に従う。
    そのまま渡す引数 (`cirka_apply_N` の速い経路) の load と store は同じ語なので LLVM が消す。
    Microsoft x64 と AArch64 では、アンワインドのモードでなくても同じ規約を使う (ADR-243、ADR-389、§6)。
  - `--unwind` (`Options::unwind`) は `catch` がなくてもアンワインドの様式にする (費用の計測と試験のため)。
- 捕まらなかった例外のフック (FEAT-0145、05-runtime.md §6.5、06-ir.md §1.8): MIR の `Module.uncaught_hook` があるときだけ (どちらの様式でも)、
  フックを呼ぶ C の呼び出し規約の入口 `define internal i64 @cirka.uncaught_hook(ptr %v)` を作り、`cirka_main` が最初に
  `cirka_exception_hook(@cirka.uncaught_hook)` で登録する。アンワインドの様式では入口がフックを `invoke` で呼び、landing pad は
  フックの中で投げられた例外を `cirka_uncaught_nested` に渡す (ランタイムの Rust のフレームへ例外を伝えない)。フックがなければ
  記号も登録も作らない。入口は `cold noinline nounwind` (`#2`) で、フックが値を借用する (Perceus の借用の推論) なら呼んだ後に
  (landing pad でも) drop する。`invoke` にするのはフックが投げうる (`unwind::may_raise`) ときだけで、`cirka_exception_hook`・
  `cirka_uncaught_nested` の宣言も使うときだけ出す。

## 3. 最適化レベル

| フラグ | Core/MIR 側 (共通) | LLVM 側 |
|--------|---------|---------|
| `-O0` | Core 最適化なし、Perceus の最小限のみ | `-O0` |
| `-O1` | 簡約・インライン・借用推論 (aCHC は正格性解析も) | `-O1` |
| `-O2` (release 既定) | 全パス (特殊化・worker/wrapper・再利用解析・エスケープ解析) | `-O3` (Rust の release の `opt-level=3` と同じ強さで比べる。FEAT-0072) |

- `-O2` では、浮動小数点の **順序を保つ縮約** のベクトル化を有効にする (`-mllvm -force-ordered-reductions`、FEAT-1010、ADR-115)。
  和を累積するループの加算はレーンの順に 1 つずつ行い、ほかの演算 (割り算・掛け算・整数からの変換) を SIMD でまとめる。
  加算の順序は元のループと同じなので結果は変わらない (浮動小数点の加算は結合則が成り立たないので、順序を変える縮約は使わない)。
  x86-64 では LLVM の既定で無効 (Rust も無効)。ベクトル化するかは LLVM の費用のモデルが決める。

## 4. リンク

```
$CIRKA_CLANG -O3 --target=$CIRKA_TARGET -Wno-override-module out.ll -lm <runtime>/libcirka_rt.a -lm -lpthread -Wl,--gc-sections -o a.out
```

(最適化の引数は §3。リンカはシステムの既定の GNU ld。)

- `libcirka_rt.a` は `cargo build -p cirka-runtime` で作り、`achc` 実行ファイルからの相対パス、または `CIRKA_RUNTIME_DIR` で探す。
- `-lm` はランタイムより前にも置く。`libcirka_rt.a` には Rust の compiler-builtins の数学関数 (`cbrt`・`fma`・`floor` など) が
  弱いシンボルとして入っており、後ろに置くとプログラムの呼び出しがそちらに解決されて C ライブラリの関数と結果や性能が変わる (BUG-0028)。
- FFI で指定されたライブラリ (`extern` の `link` 属性、`achc.toml` の `[link]`) を追加する。
- コードの配置 (FEAT-1023): プログラムの演算ごとに動くランタイムの関数 (確保と解放・RC の遅い経路・`force`・部分適用・イベントループとそれが動かすソケットの I/O・`errno`) は `.text.hot.<名前>` の節に置き、生成コードのクロージャの呼び出し (`cirka_apply_N`・`cirka_call_1`) には `hot` 属性を付ける (LLVM は `.text.hot.` の節に置く)。GNU ld の既定のリンカスクリプトは `.text.hot.*` をテキストの先頭にまとめるので、プログラムが実行するランタイムのコードは数ページに収まる (ランタイムの 40 KiB ほどのコードに散らばると、システムコールの後に冷えた TLB とキャッシュをページごとに引き直す)。初期化・遅い経路・エラーの処理は既定の節のまま。
- ランタイムの作り方 (FEAT-1026、ADR-120): `libcirka_rt.a` は実行ファイルの位置独立コード (`-C relocation-model=pie`) として、
  1 つのコード生成単位 (`[profile.release.package.cirka-runtime] codegen-units = 1`) で作り、staticlib だけを出力する。ランタイム
  自身の関数と静的な変数は PC 相対で直接参照される。rustc の既定 (共有ライブラリ向けの PIC、複数の単位、rlib も出力) では、
  別の単位の関数の呼び出しと外から見える静的な変数の読み出しが GOT の項を通り (再配置できない `GOTPCREL` なのでリンカも直さない)、
  GOT は専用のページにある。`scripts/build-runtime.sh` とドライバ (`native.rs`) は同じ `RUSTFLAGS` で作る (違うと cargo が
  たがいに作り直す)。生成コードの関数 (`cirka_call_1`) はランタイムからは外部の名前なので GOT を通る: イベントループは
  そのアドレスをスレッドの状態に一度だけ置いて呼ぶ。
- 将来: LTO で `libcirka_rt` の高速経路も含めてインライン化(ランタイムを LLVM bitcode でも出力)。2026-11-26 の評価 (FEAT-0060 のメモ) では
  効果が小さく混在し (n-body -3 %、array-sort +2 %、HTTP サーバは変わらない)、`-O2` のリンクが数倍かかるので既定にしない。
  確保・大きさのわかる解放・`errno` の熱い経路は生成コードで行う (FEAT-1027)。

### 4.1 ライブラリの出力 (FEAT-1040、ADR-236・ADR-237)

`build --emit=obj|staticlib|cdylib` は C などから呼ぶライブラリを作る (`cirka`・`achc`)。`run`・`test`・`check` はこれらを拒否する。
`-o` がなければ、名前は `<stem>.o`・`lib<stem>.a`・`lib<stem>.so`。ランタイムは release か debug で、`--runtime=tsan` は拒否する。
ライブラリは既定のターゲット (x86_64-unknown-linux-gnu) だけで作る。`--target` でほかのターゲットを選んだ `--emit=obj` は
ライブラリ様式にせず、プログラムの IR をそのターゲット向けにコンパイルしたオブジェクトになる (§6、`pipeline::library_mode`)。

コード生成はライブラリ様式 (`cirka_codegen_llvm::Options::library`) で行う。

- `cirka_main` を作らない。プログラムに `main` があっても、ほかと同じ内部の関数になる。
- `cirka_main` が `main` の前にすること (捕まらなかった例外のフックの登録・アンワインドの様式・循環回収) は
  `define hidden void @cirka_module_init()` に置き、ランタイムの最初の `cirka_rt_init` が呼ぶ (05-runtime.md §7.1)。
- ランタイムが参照する `cirka_call_1`・`cirka_caf_roots`・`cirka_caf_count` は hidden にする。
- スレッドローカルな領域は local-exec にしない。ランタイムのブロックは local-dynamic で宣言し、その番地を返す
  `define hidden ptr @cirka_tls_addr()` を定義する。ランタイムはこの関数でブロックを読む (ADR-237、05-runtime.md §9.2)。
  `@cirka.xargs` も local-dynamic にする。
- 実行ファイル (`--emit=exe`) の IR は変えない。単体テスト (`executable_ir_keeps_the_lines_library_mode_changes`) が、
  ライブラリ様式で変わる行の実行ファイルでの文字列を固定する (残りは P2C-2 の実行ファイルの IR の基準のファイルが固定する)。

ライブラリはランタイムのライブラリ用の様式 (`target/rt-pic`・`target/rt-pic-debug`。`CIRKA_RUNTIME_DIR` なら `pic/`・`pic-debug/`) と組み合わせる。
この様式は `-C relocation-model=pic --cfg cirka_lib` で作り、C の `main` を持たない (`scripts/build-runtime.sh`)。

```
# obj: モジュールだけ。利用者がランタイムのライブラリ用の様式とリンクする
$CIRKA_CLANG -O3 --target=$CIRKA_TARGET -Wno-override-module -fPIC -c out.ll -o <stem>.o
# staticlib: モジュールとランタイムを 1 つのオブジェクトにまとめ、C API と書き出した関数だけを大域にする (ADR-289)
$CIRKA_CLANG -O3 --target=$CIRKA_TARGET -Wno-override-module -fPIC -c out.ll -o <work>/lib<stem>.module.o
$CIRKA_NM --defined-only --extern-only <runtime-pic>/libcirka_rt.a      # 弱い定義のうち C の数学関数の名前を拾う (floor・fma ...)
$CIRKA_OBJCOPY --localize-symbols=<work>/lib<stem>.weak.txt <runtime-pic>/libcirka_rt.a <work>/lib<stem>.runtime-local.a
$CIRKA_CLANG --target=$CIRKA_TARGET -Wno-override-module -nostdlib -r -Wl,--force-group-allocation \
    -Wl,--undefined=cirka_rt_init -Wl,--undefined=cirka_rt_shutdown \
    <work>/lib<stem>.module.o <work>/lib<stem>.runtime-local.a -o <work>/lib<stem>.combined.o
$CIRKA_OBJCOPY --keep-global-symbols=<work>/lib<stem>.keep.txt --remove-section=.llvm_addrsig \
    <work>/lib<stem>.combined.o <work>/lib<stem>.final/lib<stem>.o
$CIRKA_AR qs lib<stem>.a <work>/lib<stem>.final/lib<stem>.o
# cdylib: ランタイムの C API だけを動的な記号にする
$CIRKA_CLANG -O3 --target=$CIRKA_TARGET -Wno-override-module -fPIC -shared out.ll -lm <runtime-pic>/libcirka_rt.a \
    -lm -lpthread -Wl,--gc-sections -Wl,--version-script=<work>/exports.map \
    -Wl,--undefined=cirka_rt_init -Wl,--undefined=cirka_rt_shutdown -Wl,-soname,lib<stem>.so -o lib<stem>.so
```

- `staticlib` は `cc main.c -lm lib<stem>.a -lm -lpthread` でリンクできる。Rust のホストもリンクできる (`examples/ffi/rust_to_cirka`)。
  `obj` は `cc main.c -lm <stem>.o <runtime-pic>/libcirka_rt.a -lm -lpthread`。どちらも `-lm` を Cirka のオブジェクト・アーカイブの
  前にも置く (BUG-0154)。
- `staticlib` のアーカイブは、オブジェクト 1 つ (メンバの名前は `lib<stem>.o`) だけを持つ。その大域の定義は `cirka_rt_init`・`cirka_rt_shutdown` と
  書き出した関数だけ (ADR-289、BUG-0195)。ランタイムの記号 (`rust_begin_unwind`・`rust_eh_personality`・`_ZN...`、`cirka_alloc` など) は
  局所になるので、Rust の std の記号と二重にならず、C のホストはランタイムの内部の関数を呼べない (C API と書き出した関数で足りる)。
  - 道具は `CIRKA_AR`・`CIRKA_NM`・`CIRKA_OBJCOPY` (`llvm-ar`・`llvm-nm`・`llvm-objcopy`) と `CIRKA_CLANG`。`clang -r` が使うリンカは
    clang の既定 (GNU ld か lld)。`-r`・`--undefined`・`--force-group-allocation` は両方が受ける (GNU ld 2.31 以降、lld 18 以降)。
  - 未定義の参照 (libc・libm・pthread・`__dso_handle`・`__cxa_thread_atexit_impl`) は未定義のまま残り、ホストのリンクが解決する。
    `.init_array`・TLS (local-dynamic)・`.eh_frame` は同じオブジェクトの中の参照なので、記号が局所になっても変わらない。
  - セクショングループ (COMDAT) は `--force-group-allocation` で残さない。残すと、ホストのリンカが同じ署名のグループ
    (Rust のホストの `DW.ref.rust_eh_personality`) と 1 つにまとめ、こちらの参照が捨てられたセクションを指す。
  - 弱い大域の定義のうち C の数学関数の名前 (C11 §7.12 と、compiler-builtins が定義し glibc にもある C23 の関数。接尾辞なし・`f`・`l`・`f128`:
    compiler-builtins の `floor`・`fma`・`fmodf` ...) は、`-r` の前にランタイムの写しで局所にする。モジュールとランタイムの呼び出しは
    未定義のまま残り、ホストの `-lm` が解決する (BUG-0154)。libm が必ず定義する名前だけを局所にするので、ホストのリンクで未定義のまま
    残ることはない。ほかの弱い名前は残す: `__udivti3` など (libgcc にないものがある) と、C ライブラリにない `f16` の関数。
  - `.llvm_addrsig` は削る。`-r` のあとでは記号の番号が合わず、残るとホストの lld が、番地を取った関数を畳み込む。
- `obj` と `staticlib` は、プログラムの C のライブラリ (`extern` の `link`・`achc.toml` の `[link]`) と、コマンド行の `-l`・`-L`・`-Wl,`
  をリンクしない (ホストのリンクで渡す)。`build` は、ホストのリンクに要る引数を注意 (`note: link the host with: ...`) として出す
  (`pipeline::host_link_note`)。`cdylib` はこれらをリンクする。
- `cdylib` のバージョンスクリプトは `{ global: cirka_rt_init; cirka_rt_shutdown; local: *; };`。ランタイムとモジュールの
  ほかの記号は局所的になるので、1 つのプロセスに 2 つの Cirka の共有ライブラリを読み込んでも衝突しない。
  `--undefined` は、モジュールが API を参照しなくてもアーカイブから取り出させ、`--gc-sections` から守る。
  第 2 ラウンドで書き出した関数 (export) も動的な記号に加える。
- 1 つの実行ファイルにリンクできる Cirka の静的なライブラリ (`obj`・`staticlib`) は 1 つまで (`cirka_rt_init` などの C API が重なる)。
- `obj` では、モジュールとホストの数学関数の呼び出しが、ランタイムのアーカイブの compiler-builtins の弱い記号に
  解決されうる (BUG-0028 と同じ問題。[BUG-0154](../tasks/bugs/BUG-0154-staticlib-math-from-compiler-builtins.md))。`-lm` を前に置けば避けられる。
  `staticlib` はこれらの記号を持たない (ADR-289)。
- 共有ライブラリの `dlclose` はまだ扱わない (止めたスレッドプールのスレッドが、最後の数命令を実行中かもしれない)。

### 4.2 Windows へのリンク (FEAT-0054、ADR-283、ADR-426)

**リンクの形は 2 つある (ADR-426)。** ターゲットはどちらも `x86_64-pc-windows-msvc` で、IR もオブジェクトも変わらない。
`CIRKA_WINDOWS_SDK_DIR` があれば、下の **msvc の形** (利用者が自分の SDK を持つとき。コマンド行は今までどおり)。
なければ **mingw の形**: 同梱の clang の 3 回の呼び出しで、msvc の IR から作ったオブジェクトを mingw-w64 (UCRT) の
ライブラリと起動のコードでリンクする (Microsoft のファイルは要らない。コマンド行・shim・sysroot は
[23-distribution.md](23-distribution.md) §4.2・§4.3、実装は `native::mingw_link_commands`)。mingw の形の sysroot は配置の
`lib/cirka/sysroot/x86_64-w64-mingw32` で、ない部品は §7 の誤りで名指す。mingw の形のリンクの行は、FFI の引数の前に
`-Wl,--disable-runtime-pseudo-reloc` を置く (疑似再配置が要る自動 import はリンクの誤りで、利用者は FFI の引数の
`-Wl,--enable-runtime-pseudo-reloc` で許せる)。Windows のリンクの clang の実行が成功したときの標準エラーは、1 行ごとに
警告の診断として出す (どちらの形も。BUG-0352、ADR-429)。`pipeline::linkable` は、変数か sysroot のどちらかが
あればこのターゲットをリンクできるとする。**Windows のホストでも同じ:** 以前は `CIRKA_WINDOWS_SDK_DIR` なしで msvc の形 (clang が Visual Studio を自分で探す) でリンクしたが、今は mingw の形になり、msvc の形には Windows のホストでも `CIRKA_WINDOWS_SDK_DIR` が要る (ADR-426 の決まりで、フォールバックはない)。以下は msvc の形。

`x86_64-pc-windows-msvc` の実行ファイルは、Linux の上で clang と lld-link でリンクする (Windows のホストには MSVC も LLVM もない)。
`CIRKA_WINDOWS_SDK_DIR` が MSVC の CRT と Windows SDK のライブラリ (xwin の配置: `crt/lib/x86_64`・`sdk/lib/um/x86_64`・`sdk/lib/ucrt/x86_64`。
`x86_64` がなく `x64` だけあればそれ) を指すときは、この msvc の形でリンクする (変数が空で、配置に mingw の sysroot もなければ、
これまでどおりターゲットを名指す誤りで、誤りは変数の名前と sysroot を言う)。ライブラリ (`staticlib`・`cdylib`) は Linux だけのまま (`check_emit`)。

```
$CIRKA_CLANG -O3 -mllvm -force-ordered-reductions --target=x86_64-pc-windows-msvc -Wno-override-module -fuse-ld=lld out.ll \
    -llibucrt -llibvcruntime -llibcmt <rt>/x86_64-pc-windows-msvc/cirka_rt.lib -lkernel32 -lbcrypt <FFI の引数> \
    -Xlinker /libpath:<sdk>/crt/lib/x86_64 -Xlinker /libpath:<sdk>/sdk/lib/um/x86_64 -Xlinker /libpath:<sdk>/sdk/lib/ucrt/x86_64 \
    -Xlinker /subsystem:console -Xlinker /opt:ref -Xlinker /nodefaultlib:msvcrt.lib … -o <exe>
```

- clang は `-fuse-ld=lld` で lld-link を動かす。`-l<名前>` は lld-link の `<名前>.lib` に、`-L<dir>` は `-libpath:<dir>` になる。
  clang は自分で `-defaultlib:libcmt`・`-defaultlib:oldnames` も足す。
- ランタイム: `$CIRKA_RUNTIME_DIR/x86_64-pc-windows-msvc/cirka_rt.lib` (release) と `…/debug/cirka_rt.lib` (debug)。
  `scripts/build-cross.sh windows --runtime` の `rt/` の配置。ホストのランタイムの探し方は変えない。`--runtime=tsan` は診断にする。
  既定の場所はない (`CIRKA_RUNTIME_DIR` が要る)。
- CRT (ADR-283): 静的な CRT (`/MT`: libcmt・libvcruntime・libucrt) だけを使う。プログラムは Visual C++ の再頒布パッケージのない
  素の Windows 10・11 で動く (cirka.exe の `+crt-static` と同じ)。ランタイムのアーカイブは no_std なので、rustc は
  `+crt-static` のあるなしにかかわらず CRT の `/DEFAULTLIB` を書かない (CRT を選ぶのは std の `libc` クレートで、core と
  compiler-builtins は名指さない)。リンクの行が CRT を名指し、ほかの CRT (DLL 版の msvcrt・vcruntime・ucrt と、デバッグ版の
  `*d.lib`) は `/nodefaultlib:` で断るので、LNK4098 (defaultlib の衝突) も 2 つ目の CRT も起きない。ランタイムは Docker の
  イメージの `+crt-static` で作り、`cfg(target_feature = "crt-static")` も実行ファイルと合わせる。
- ライブラリの順序: lld-link は、未定義の記号を、コマンド行で先にあるライブラリのうちそれを定義するものから取る (GNU ld のように
  後ろ向きの参照を断らないが、順序は効く)。`cirka_rt.lib` には Rust の compiler-builtins が入っているので、CRT (UCRT) を
  ランタイムより前に置き、プログラムの数学関数を UCRT のものにする (Linux で `-lm` を前に置くのと同じ、BUG-0028)。
- システムのライブラリ: `sys/windows.rs` の `#[link]` の kernel32・bcrypt。UCRT の関数はリンクの行の CRT が与える。
  `-lm`・`-lpthread` は渡さない (UCRT が数学関数を持つ)。
- `/subsystem:console` (入口は CRT の `mainCRTStartup`、ランタイムの C の `main` を呼ぶ)、`/opt:ref` (`--gc-sections` の代わり)。
- スタック: PE のスタックの予約 (`/stack:`) は既定 (1 MiB) のまま。プログラムはランタイムが `CreateThread` で作る自分のスレッド
  (`CIRKA_STACK_SIZE`、既定 512 MiB の予約) で走り、最初のスレッドは起動して待つだけ (05-runtime.md §12.1)。例外のフックの
  ファイバー (ADR-282) もスレッドのスタックの大きさから予約する。
- 出力の名前: `-o` がなければ `<stem>.exe` (表の `exe_suffix`)。`-o` の名前はそのまま使う (`.exe` を足さない)。
- `run`・`test` は、この機械で動かないターゲット (Linux の上の Windows) では誤りにする (`pipeline::check_runnable`)。`build` で作り、
  Windows のホストで動かす ([15-gpu-and-remote.md](15-gpu-and-remote.md) §3.3)。
- FFI の引数: `-l`・`-L`・`-Wl,` とプログラムの C のライブラリはそのまま clang に渡す (clang が lld-link の形にする。`-Wl,` には
  lld-link のオプションを書く)。Linux の C ライブラリの `-lm`・`-lpthread`・`-ldl`・`-lc` は Windows にはないので落とす。
  Linux の行は変えない。
- 確かめ方: `tests/targets.rs` の `windows_executables_link_on_linux` が、変数とランタイムがあるとき `fib` を release と debug で
  リンクし、PE のヘッダ (`MZ`・`PE\0\0`・機械 0x8664・PE32+・コンソール) を見る。なければ飛ばす (CI のテストのイメージには
  どちらもない)。CI のクロスビルドのジョブ (`docker/Dockerfile.windows` の `tests` のステージ) が、xwin の CRT と SDK で
  テストのプログラムをリンクする。

## 5. デバッグ情報

第一段階後半で DWARF の行情報を出力する (`-g`)。MIR の各命令は Core/ソースの `Span` を保持しているため、それを `!dbg` に変換する。

## 6. ターゲット (FEAT-0053、FEAT-0054、ADR-242〜244)

コード生成が知るターゲットは、`cirka-codegen-llvm` の `target.rs` の表 1 か所にまとめる。ドライバ (`--target`・`CIRKA_TARGET`)、
コード生成、テストはこの表を読む。

| トリプル | オブジェクト | OS / CPU | C の呼び出し規約 | 実行ファイル / 静的 / 動的ライブラリの名前 |
|----------|--------------|----------|------------------|--------------------------------------------|
| `x86_64-unknown-linux-gnu` (既定) | ELF | Linux / x86-64 | x86-64 System V | `a` / `liba.a` / `liba.so` |
| `x86_64-apple-darwin` | Mach-O | macOS / x86-64 | x86-64 System V | `a` / `liba.a` / `liba.dylib` |
| `aarch64-apple-darwin` | Mach-O | macOS / AArch64 | Apple の AArch64 (AAPCS64 の変形) | `a` / `liba.a` / `liba.dylib` |
| `x86_64-pc-windows-msvc` | COFF | Windows / x86-64 | Microsoft x64 | `a.exe` / `a.lib` / `a.dll` |

- 選び方: `--target=<triple>` (または `--target <triple>`) が `CIRKA_TARGET` より優先し、どちらもなければ既定のトリプル。表にない
  トリプルは、使えるトリプルを並べた誤りにする (`CIRKA_TARGET` の誤りも同じ)。既定のトリプルの別の綴り (`x86_64-pc-linux-gnu`・
  `x86_64-linux-gnu`・`x86_64-unknown-linux`) は既定のトリプルとして受け付ける。`--interp` (この機械で実行する) とは併用できない。ターゲットは `pipeline::Options::target` に持ち、
  コンパイルのキャッシュのキー (`cache.rs::key_text`) にも入れる (IR がターゲットを名指すため)。
- IR の先頭: 既定のターゲットは、これまでどおり `target triple` の 1 行だけを出す (データレイアウトは clang が与える)。生成する
  テキストはターゲットの導入の前とバイト単位で同じで、単体テストと見本のモジュールの IR のファイル
  (`crates/cirka-codegen-llvm/tests/golden/*.ll`、`CIRKA_BLESS=1` で書く) が確かめる。ほかのターゲットは `target datalayout` と
  `target triple` を出す (IR だけを渡されても対象が分かる)。clang は IR の入力ではモジュールのデータレイアウトを対象のもので
  上書きするので、表の誤りはコンパイルでは分からない。`tests/targets.rs` の比較 (次項) だけが見つける。
- データレイアウトは LLVM の `llvm/lib/TargetParser/TargetDataLayout.cpp` (`computeX86DataLayout`・`computeAArch64DataLayout`)
  のもの。`tests/targets.rs` が `clang --target=<triple> -S -emit-llvm -x c /dev/null -o -` の出力と比べる。
- 確かめた点:
  - 節の名前: 生成コードは節を名指さない。`hot` 属性の置き場所 (ELF の `.text.hot.`) は LLVM がオブジェクトの形式ごとに決める。
  - `hidden`: 宣言は `@cirka_tls_block` だけ。COFF には可視性がなく、LLVM は無視する。TLS の宣言 (`localexec`) は変えない。
    Mach-O と COFF でもオブジェクトにはなる (Mach-O は TLV、COFF は `_tls_index` の方式に LLVM が下ろす) が、リンクには移植した
    ランタイムが要る。
  - `tailcc` の引数のレジスタ (レジスタに乗らない引数をスレッドの領域 `@cirka.xargs` に置く、BUG-0065): ターゲットごとに数える
    (ADR-243)。System V は整数 6・浮動小数点 8、AArch64 は 8・8、Microsoft x64 は型によらず位置で 4 つ。メモリに返す結果の
    アドレスは 1 つ数える (AArch64 では X8 に渡るので、数え過ぎで安全側)。領域を使うのはアンワインドのモードと、Microsoft x64 と
    AArch64 ではいつも。Microsoft x64 の LLVM は、戻りアドレスを動かす保証付きの末尾呼び出し (呼び出し元より多くのスタック引数を取る関数への
    `musttail`) を生成できない (`Can't handle guaranteed tail call under win64 yet`)。領域を使えば、どの `tailcc` 関数もスタック引数を
    取らない (32 バイトのシャドウ領域だけ)。AArch64 の LLVM は、スタック引数を取る `tailcc` 関数から C の関数 (`free`・ランタイム・FFI) への
    `tail` 呼び出しを、スタックを調整しない兄弟呼び出しに下ろす。C の関数はスタック引数を片付けず、呼び出し元は片付けられたものとして
    `sp` を戻すので、呼び出し元の `sp` がその分ずれる (BUG-0329、ADR-389)。x86 の LLVM はそのような兄弟呼び出しをしない。代わりに
    macOS の arm64 では、レジスタに乗らない引数をスタックではなくスレッドの領域 (Mach-O の TLV のアクセス) から読む。
    x86-64 System V (Linux・Intel macOS) の IR は変わらない。
  - 関数の属性: Apple の AArch64 では、ABI が X29 のフレームレコードを求めるので `"frame-pointer"="non-leaf"` を付ける (clang と同じ)。
    Microsoft x64 では葉でない関数にアンワインドの表 (.pdata・.xdata) が要るが、当面 `uwtable` を付けない (BUG-0159): 付けると clang-23 が
    一部のサンクの入口 (`f$thk`) で `Missing .seh_endepilogue` と止まる。付けないと `nounwind` の関数には SEH のアンワインドの情報がなく、
    デバッガとクラッシュダンプはそのフレームをたどれず、SEH の例外 (アクセス違反・スタックのガードページ) はそこを越えてハンドラに届かない
    (プロセスはハンドラなしで終わる)。Windows のランタイム (FEAT-0054 の第 2 段) で戻す。ほかのターゲットには付けない。
  - C の小さな整数 (`i8`・`i16`): System V と Apple の AArch64 は `signext`/`zeroext` を付ける。Microsoft x64 では付けない
    (呼ばれた側の結果の上位ビットは不定。結果は生成コードが自分で拡張する)。
- まだ正しく生成できない機能は、誤ったコードにせずに、ターゲットと機能を名指す診断で止める (`check_target`、ADR-244):
  - System V 以外 (Microsoft x64・Apple の AArch64) での、C の構造体・共用体の値渡しと値返し。FFI は System V の分類
    (レジスタに分ける・`byval`・`sret`) で下ろしており、Microsoft x64 (8 バイトを超えるものは参照渡し) と AAPCS64 (HFA・16 バイトを
    超えるものは参照渡し・`sret` は X8) では違う。
  - AArch64 での C のコールバック。ランタイムのコールバックのスタブは環境を R10 (x86-64 の `nest` のレジスタ) で渡す。AArch64 の
    `nest` のレジスタは X18 で、Apple のプラットフォームが予約している。
  - Windows での例外の捕捉 (アンワインドのモード: `catch`、または `--unwind`)。ランタイムは Itanium の ABI
    (`_Unwind_RaiseException`) で巻き戻し、SEH には対応していない。捕捉しない例外 (中断) はそのまま使える。
  - C の `long` が 32 ビットのターゲット (表の `data_model` が `Llp64`。LLP64 の Windows) での C の `long` (BUG-0200)。C の `long`・
    `unsigned long` は LP64 (Linux・macOS) で 64 ビット、LLP64 で 32 ビットだが、`CLong`・`CULong` は CirkaLang でも aCHC でも 64 ビットで
    下ろす (`I64`・`U64`、`Storable` は 8 バイト)。aCHC の `CWchar` (符号付き 32 ビット) も Windows の `wchar_t` (符号なし 16 ビット) と
    合わない。これらを型のどこか (引数・結果・ポインタの先・構造体と共用体の欄・関数ポインタの型) に使う宣言 (extern・コールバック・
    書き出す関数・構造体・共用体) をフロントエンドが `Program::c_long_uses` (MIR の `Module::c_long_uses`。テキスト形式には含めない) に
    記録し、宣言ごとに 1 つの診断で拒む (08-ffi.md §7.5)。LP64 のターゲットの IR は変わらない。32 ビットで下ろす対応は FEAT-1045。
- リンク: 既定のターゲット以外のリンクは、ランタイムが移植されるまで、ターゲットを名指す誤りにする (`pipeline::check_linkable`)。
  Windows は `CIRKA_WINDOWS_SDK_DIR` があればリンクする (§4.2、ADR-283)。
  `--emit=llvm` は IR を書き、`--emit=obj` はそれを `clang --target=<triple> -c` でオブジェクトにする (ランタイムもリンクもなし。
  ライブラリ様式にはせず、既定の名前は表の接尾辞、Windows では `.obj`)。ライブラリ (`staticlib`・`cdylib`、ADR-236) は Phase 2C では
  既定のターゲットだけで、ほかのターゲットでは専用の誤りにする (`pipeline::check_emit`)。CI (`tests/targets.rs`) は、`tests/cirkalang/run`・
  `tests/achc/run`・`tests/core/run` のプログラムを各ターゲットの IR にし、オブジェクトにして、ヘッダの形式と CPU を確かめる。
- 既定のターゲットとリンク (ADR-262): `--target` も `CIRKA_TARGET` もなければ、コンパイラの動くマシンのターゲット
  (`target::host_target`、表の OS と CPU が `cfg!` と合うもの) を使う。リンクできるのはそのターゲットだけで、ほかへのリンク (クロスリンク) は
  誤りのまま。**ただし、Windows は `CIRKA_WINDOWS_SDK_DIR` があるとき (ADR-283)、macOS は macOS の SDK があるとき、どのホストからもリンクできる (FEAT-0352、下)。**
  macOS のリンク行は `clang -O<n> --target=<t> -Wno-override-module out.ll -lm <libcirka_rt.a> <リンクの引数> -lm -lpthread
  -Wl,-dead_strip -o <exe>` (ld64 の `-dead_strip` が GNU ld の `--gc-sections` にあたる。`-lm`・`-lpthread` は libSystem)。Linux の行は変えない。
  macOS の `<t>` とモジュールの `target triple` は `Target::llvm_triple` (`arm64-apple-macosx11.0.0`・`x86_64-apple-macosx11.0.0`: 展開先 macOS 11.0
  を含む clang の計算するトリプル) で、clang がモジュールのトリプルを上書きしない。C コンパイラが Apple の clang なら
  `-Xclang -fno-split-cold-code` を足す (Apple の clang だけが既定で行う hot/cold の分割が `musttail` を壊すため。ADR-274、BUG-0172)。
- **macOS のクロスリンクと SDK (ADR-262 の改訂、ADR-404、23-distribution.md §5、FEAT-0352):** リンクに使う SDK は、環境変数 `SDKROOT` (空は未設定)、
  なければ配置の Open SDK (`<bin>/../lib/cirka/sysroot/macos/MacOSX11.3.sdk`) で、`Config::macos_sdk` が持つ。macOS のターゲットは、この SDK があれば **ホストによらず**
  リンクできる (`pipeline::linkable`)。リンク行は SDK があるとき、ターゲットの部分のあと IR の前に
  `-isysroot <SDK>` を足し、`-fuse-ld=lld` を Mac でないホストではいつも、Mac では配置の clang (`Config::clang_in_layout`: `CIRKA_CLANG` がなく、
  `libexec/llvm/bin/clang` を使うとき。アーカイブはその隣に `ld64.lld` を入れる) のときだけ足す (`native::macos_uses_lld`。clang は `ld64.lld` を、自分と同じ場所か `PATH` から探す。
  Mac で `CIRKA_CLANG` や `PATH` から来た clang (Xcode・Homebrew のもの) はシステムのリンカのまま: Homebrew の LLVM は lld を別に入れるので、隣にあるとは限らない):
  `clang -O<n> --no-default-config --target=<t> -Wno-override-module [-fuse-ld=lld] -isysroot <SDK> out.ll -lm <libcirka_rt.a> <リンクの引数> -lm -lpthread -Wl,-dead_strip -o <exe>`
  (`native::cfg_link_args`・`macos_sdk_args`)。**ホストごとの規則:** (1) Linux など Mac でないホスト: SDK がなければ `cannot link for target `…` without a macOS SDK`
  (`SDKROOT` と配置の部品を名指す) で、リンクの前に止まる。SDK が `SDKROOT` でディレクトリでなければ、`check_target_parts` がそれを名指す。ランタイムは `CIRKA_RUNTIME_DIR`
  か配置の `lib/cirka/rt/<triple>` から取る (なければ同じ誤りの部品になる)。(2) Mac で、そのホストのターゲット: `SDKROOT` も同梱の SDK もなければ今までのまま
  (clang の既定の SDK とリンカ)。あれば `-isysroot` を足し、配置の clang なら lld を使う (Xcode のない Mac で、アーカイブの clang・lld・Open SDK で動く)。
  `CIRKA_CLANG` や `PATH` の clang は、`SDKROOT` があってもシステムのリンカのまま (Homebrew の clang で `SDKROOT` を設定した Mac が、lld なしでも今までどおりリンクできる)。
  (3) Mac で、もう一つの CPU: SDK が要る (Linux と同じ。リンカは (2) と同じ規則で決める)。(4) `SDKROOT` は常に配置の SDK より先。署名: arm64 の出力には、lld が既定でアドホックの署名 (`LC_CODE_SIGNATURE`) を付ける。
  hot/cold の分割の回避策 (ADR-274) は上流の clang 23 には要らない (回避策は Apple の clang だけに足される。上流の clang は、この分割を Apple のように既定では行わない見込み (**CI で確かめる**: `tests/macos_link.rs` が 6 つのプログラムを 2 つの CPU 向けにリンクする。`musttail` を使う例題を含む)。
  `default_target` (x86_64-unknown-linux-gnu) は IR の基準の文 (データレイアウトの行を出さない) とライブラリの対象のままで、ホストによらない。
- Linux 以外では、モジュールがランタイムのスレッドのブロックと `cirka_tls_addr` を定義する (ADR-260、05-runtime.md §9.2)。
  モジュール自身の `@cirka.xargs` もターゲットの既定の TLS のモデルにする。
- 移植は 3 段階で進める ([15-gpu-and-remote.md](15-gpu-and-remote.md) §3.2): (1) Linux 上でのオブジェクトのクロスコンパイル (本節)、
  (2) ランタイムの OS 層 (`sys/{linux,macos,windows}`) と Docker でのツールチェーンのクロスビルド、(3) 遠隔ホストでの実行の確認。
