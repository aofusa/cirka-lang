CirkaLang @VERSION@ for Windows x86_64

This archive holds:

  bin\cirka.exe        the CirkaLang compiler
  lib\cirkalang\       the standard library
  lib\cirka\rt\        the runtime for Windows x86_64
  lib\cirka\sysroot\   the mingw-w64 files that programs link with (no
                       Microsoft SDK is needed)
  libexec\llvm\        clang and lld (from llvm-mingw), which cirka runs
  share\examples\      example programs, each with its expected output (.stdout)
  share\licenses\      the licence texts of everything in this archive

It runs on Windows x86_64.

The first start

  cirka.exe and the LLVM programs are not signed. When you start one from a
  downloaded archive, Windows SmartScreen may warn that it is an unrecognised
  app; choose "More info" and then "Run anyway" if you trust this download, or
  unblock the .zip (its Properties, "Unblock") before you unpack it.

Getting started

  No environment variable is needed: cirka finds everything in this directory.

    cd cirka-@VERSION@-windows-x86_64
    bin\cirka.exe --version
    bin\cirka.exe run share\examples\hello.cirka
    bin\cirka.exe build share\examples\hello.cirka -o hello.exe
    hello.exe

  A build writes its intermediate files to _build\ in the current directory.
  share\examples\words.cirka uses the standard library. share\examples\
  proof.cirka has proofs that z3 checks: it needs a z3 (libexec\z3.exe when
  this archive has one, or the one that the variable CIRKA_Z3 names).

Licences and sources

  CirkaLang is under the MIT licence or the Apache License 2.0, at your option
  (share\licenses\cirka\). The texts of the other parts are in
  share\licenses\: rust\ (the Rust standard library in cirka and the runtime),
  llvm-project\ and mingw-w64\ (and z3\ when the archive has z3).
