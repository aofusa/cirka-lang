CirkaLang @VERSION@ for Linux x86_64

This archive holds:

  bin/cirka            the CirkaLang compiler
  lib/cirkalang/       the standard library
  lib/cirka/rt/        the runtimes for Linux x86_64, Windows x86_64, and macOS
                       arm64 and x86_64
  lib/cirka/sysroot/   the mingw-w64 files that Windows programs link with, and
                       the Open SDK 11.3 that macOS programs link with
  libexec/llvm/        clang and lld (from llvm-mingw), which cirka runs
  libexec/z3           z3, which checks the proofs of a program
  share/examples/      example programs, each with its expected output (.stdout)
  share/licenses/      the licence texts of everything in this archive

It runs on Linux x86_64. The runtimes and the sysroots of Windows and macOS
are for --target=TRIPLE: the usage text of bin/cirka names the triples and
what each target can do in this version.

Requirements

  - glibc 2.34 or later, and a libstdc++ with GLIBCXX_3.4.30 and CXXABI_1.3.13
    (GCC 12 or later): Ubuntu 22.04, Debian 12, Fedora 36 or later. RHEL 9 is
    not enough (its libstdc++ is GCC 11's).
  - The system's libz.so.1 and libzstd.so.1, which the LLVM tools load (on
    Debian and Ubuntu: the packages zlib1g and libzstd1).
  - To link Linux programs: the C library's development files and GCC's start
    files and libgcc, which clang looks for (on Debian and Ubuntu:
    apt install build-essential).

Getting started

  No environment variable is needed: cirka finds everything in this directory.

    cd cirka-@VERSION@-linux-x86_64
    bin/cirka --version
    bin/cirka run share/examples/hello.cirka
    bin/cirka build share/examples/hello.cirka -o hello
    ./hello

  A build writes its intermediate files to _build/ in the current directory.
  share/examples/words.cirka uses the standard library, and
  share/examples/proof.cirka has proofs that the z3 of libexec/ checks.

Licences and sources

  CirkaLang is under the MIT licence or the Apache License 2.0, at your option
  (share/licenses/cirka/). The texts of the other parts are in share/licenses/:
  rust/ (the Rust standard library in cirka and the runtimes), llvm-project/,
  mingw-w64/, z3/ and open-sdk/.
  The Open SDK's files keep the licences of the projects they come from, most
  of them the Apple Public Source License 2.0. Their source code can be
  obtained as share/licenses/open-sdk/SOURCE-OFFER.txt says.
