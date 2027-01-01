CirkaLang @VERSION@ for macOS (arm64 and x86_64)

This archive holds:

  bin/cirka            the CirkaLang compiler (one program for both CPUs)
  lib/cirkalang/       the standard library
  lib/cirka/rt/        the runtimes for macOS arm64 and x86_64
  lib/cirka/sysroot/   the Open SDK 11.3 that programs link with (no Xcode is
                       needed)
  libexec/llvm/        clang and lld (from llvm-mingw), which cirka runs
  libexec/z3           z3, which checks the proofs of a program
  share/examples/      example programs, each with its expected output (.stdout)
  share/licenses/      the licence texts of everything in this archive

It runs on macOS 11 or later, on Apple silicon and on Intel.

The first start

  A downloaded archive gets the quarantine attribute, and macOS refuses to
  start the programs in it, which are not notarised. Remove the attribute from
  the unpacked directory once:

    xattr -dr com.apple.quarantine cirka-@VERSION@-macos-universal

Getting started

  No environment variable is needed: cirka finds everything in this directory.

    cd cirka-@VERSION@-macos-universal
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
  z3/, zig/ (the compiler runtime of zig, which links bin/cirka) and open-sdk/.
  The Open SDK's files keep the licences of the projects they come from, most
  of them the Apple Public Source License 2.0. Their source code can be
  obtained as share/licenses/open-sdk/SOURCE-OFFER.txt says.
