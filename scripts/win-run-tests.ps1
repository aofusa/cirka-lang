#Requires -Version 7
<#
.SYNOPSIS
Runs the Windows test binaries of `scripts/build-cross.sh windows --tests`
on a Windows host (FEAT-0054, ADR-284, docs/design/15-gpu-and-remote.md
section 3.3). CI does not run it.

.DESCRIPTION
    pwsh -NoProfile -File scripts/win-run-tests.ps1 -Dir <tests-win>
        [-TimeoutSec 60] [-UnitTimeoutSec 600] [-Filter <substring>]
        [-BinDir <name>] [-Manifest <file>]

-BinDir and -Manifest are for the mingw-w64 trial (FEAT-0351, D2;
scripts/build-mingw-trial.sh), whose directory holds the same programs
linked in two forms, bin-i/ and bin-ii/, with one manifest per form
(manifest-i.tsv and manifest-ii.tsv list only what linked in that form):
    -BinDir bin-i  -Manifest manifest-i.tsv
    -BinDir bin-ii -Manifest manifest-ii.tsv
    -BinDir bin-i  -Manifest manifest-units-i.tsv
With -BinDir bin-i an executable `bin/<file>` of the manifest is taken from
`bin-i/<file>` (a single directory name inside <tests-win>; default bin,
which changes nothing). -Manifest names another manifest file in
<tests-win> (default manifest.tsv), such as manifest-units-i.tsv. When
either is given, results/, runs/ and tmp/ get the suffix
`-<BinDir>[-<manifest name without .tsv>]` (results-bin-i/ ...), so that
the runs of the two forms do not overwrite each other.

For each line of <tests-win>/manifest.tsv (name, executable, expected
stdout file, expected exit code, stdin file, arguments; `-` for none) it
runs the executable:

- in a fresh working directory <tests-win>/runs/<name>, with TEMP, TMP and
  TMPDIR set to a fresh <tests-win>/tmp/<name>; the CirkaLang programs also
  get CIRKA_LEAK_CHECK=1 and CIRKA_STATS=1 as the run harness sets them, but
  the `runtime-*` executables do not (a plain `cargo test` does not set them);
- with stdin from the stdin file (else an empty file), and stdout and
  stderr redirected by the process to files, so they are raw bytes
  (PowerShell's pipeline would decode them with the console's code page,
  CP932 on the host);
- with a time limit (TimeoutSec; UnitTimeoutSec for the runtime's test
  executables, whose names start with `runtime-`).

It writes <tests-win>/results/<name>.stdout, .stderr and .exit, and
<tests-win>/results/summary.tsv (name, exit code, pass/fail/skip, reason).
A program passes when its stdout is byte for byte the expected file and
its exit code is the expected one. A program that ends with the runtime's
"... is not supported on Windows yet" (exit code 2, FEAT-1043) is a skip.
A runtime test executable passes with exit code 0; its `test result:`
line is the reason. The totals are printed last; the exit code is 1 when
something failed, else 0.

The arguments column is split at spaces and passed to Start-Process
-ArgumentList without quoting, so the manifest must not hold an argument
with a space or a quote; a line with a quote or other whitespace in its
arguments is a failure, with the reason. Only the games' CUI cases have arguments.

The runner compares only the standard output and the exit code:
the standard error is not compared. The cases of the games' CUI apps
(`<game>_cui-<case>` and `<game>_cui-debug-<case>`) may have a `.stderr`
on Linux; it is written to results/ for a later comparison. The one thing
it reads from the standard error of those cases
is the apps harness's leak rule: a line with `objects leaked`, `leak check
skipped` or `caf_held mismatch` fails the case. Only the debug runtime prints such a line (the release
runtime has no leak check), so only the `<game>_cui-debug-<case>` cases can
fail by it; the rule is the same text for both names (`_cui-`), and the release
cases only check the output. The other programs, whose results must not change,
are not checked for it.

A crash's exit code is written in decimal; when it is negative or above 255
it is also written as 8 hex digits (0xC0000005) in the summary's reason.

It reads and writes only inside <tests-win>, and installs nothing.
#>
param(
    [Parameter(Mandatory = $true)][string]$Dir,
    [int]$TimeoutSec = 60,
    [int]$UnitTimeoutSec = 600,
    [string]$Filter = '',
    [string]$BinDir = 'bin',
    [string]$Manifest = 'manifest.tsv'
)

Set-StrictMode -Version 3
$ErrorActionPreference = 'Stop'

$root = (Resolve-Path -LiteralPath $Dir).Path.TrimEnd('\', '/')
$sep = [System.IO.Path]::DirectorySeparatorChar

# The trial's options (FEAT-0351): plain names inside the directory.
if ($BinDir -notmatch '^[A-Za-z0-9_][A-Za-z0-9_.-]*$') {
    Write-Host "win-run-tests: -BinDir must be a directory name inside $root, got: $BinDir"
    exit 2
}
if ($Manifest -notmatch '^[A-Za-z0-9_][A-Za-z0-9_.-]*\.tsv$') {
    Write-Host "win-run-tests: -Manifest must be a .tsv file name inside $root, got: $Manifest"
    exit 2
}
$suffix = ''
if ($BinDir -ne 'bin' -or $Manifest -ne 'manifest.tsv') {
    $suffix = "-$BinDir"
    if ($Manifest -ne 'manifest.tsv') {
        $suffix += '-' + [System.IO.Path]::GetFileNameWithoutExtension($Manifest)
    }
}

# A path of the manifest, resolved inside the directory (never outside).
function Inside([string]$rel) {
    $full = [System.IO.Path]::GetFullPath((Join-Path $root ($rel -replace '/', $sep)))
    if (-not $full.StartsWith($root + $sep, [System.StringComparison]::OrdinalIgnoreCase)) {
        throw "manifest path outside ${root}: $rel"
    }
    return $full
}

# A fresh directory inside the given one.
function Fresh([string]$path) {
    if (Test-Path -LiteralPath $path) {
        Remove-Item -LiteralPath $path -Recurse -Force
    }
    New-Item -ItemType Directory -Path $path | Out-Null
    return $path
}

function SameBytes([string]$a, [string]$b) {
    $x = [System.IO.File]::ReadAllBytes($a)
    $y = [System.IO.File]::ReadAllBytes($b)
    return [System.Linq.Enumerable]::SequenceEqual([byte[]]$x, [byte[]]$y)
}

$manifest = Join-Path $root $Manifest
if (-not (Test-Path -LiteralPath $manifest -PathType Leaf)) {
    Write-Host "win-run-tests: no $Manifest in $root"
    exit 2
}
$results = Fresh (Join-Path $root "results$suffix")
$runs = Fresh (Join-Path $root "runs$suffix")
$tmp = Fresh (Join-Path $root "tmp$suffix")
$empty = Join-Path $tmp 'empty.stdin'
[System.IO.File]::WriteAllBytes($empty, [byte[]]@())

# The environment of the programs: this process's, which they inherit, for
# this run only.
$saved = @{}
foreach ($k in 'TEMP', 'TMP', 'TMPDIR', 'CIRKA_LEAK_CHECK', 'CIRKA_STATS') {
    $saved[$k] = [System.Environment]::GetEnvironmentVariable($k)
}

$summary = [System.Collections.Generic.List[string]]::new()
$summary.Add("name`texit`tresult`treason")
$counts = @{ pass = 0; fail = 0; skip = 0 }

try {
    $lines = [System.IO.File]::ReadAllLines($manifest)
    foreach ($line in $lines) {
        if ($line.Trim() -eq '' -or $line.StartsWith('#')) { continue }
        $cols = $line.Split("`t")
        if ($cols.Count -ne 6) {
            throw "manifest line with $($cols.Count) columns: $line"
        }
        $name, $exeRel, $stdoutRel, $codeText, $stdinRel, $argText = $cols
        if ($name -notmatch '^[A-Za-z0-9_.-]+$') { throw "bad test name: $name" }
        if ($Filter -ne '' -and -not $name.Contains($Filter)) { continue }
        $unit = $name.StartsWith('runtime-')
        if ($BinDir -ne 'bin' -and $exeRel.StartsWith('bin/')) {
            $exeRel = "$BinDir/" + $exeRel.Substring(4)
        }
        $exe = Inside $exeRel
        $stdin = if ($stdinRel -eq '-') { $empty } else { Inside $stdinRel }
        $out = Join-Path $results "$name.stdout"
        $err = Join-Path $results "$name.stderr"
        $work = Fresh (Join-Path $runs $name)
        $temp = Fresh (Join-Path $tmp $name)
        $env:TEMP = $temp
        $env:TMP = $temp
        $env:TMPDIR = $temp
        # Only the CirkaLang programs get the harness's variables.
        if ($unit) {
            Remove-Item Env:CIRKA_LEAK_CHECK -ErrorAction SilentlyContinue
            Remove-Item Env:CIRKA_STATS -ErrorAction SilentlyContinue
        } else {
            $env:CIRKA_LEAK_CHECK = '1'
            $env:CIRKA_STATS = '1'
        }
        $start = @{
            FilePath               = $exe
            WorkingDirectory       = $work
            RedirectStandardInput  = $stdin
            RedirectStandardOutput = $out
            RedirectStandardError  = $err
            NoNewWindow            = $true
            PassThru               = $true
        }
        $badArgs = $false
        if ($argText -ne '-' -and $argText.Trim() -ne '') {
            if ($argText -match "[`"'`t]") {
                $badArgs = $true
            } else {
                $start.ArgumentList = $argText.Split(' ', [System.StringSplitOptions]::RemoveEmptyEntries)
            }
        }
        $limit = if ($unit) { $UnitTimeoutSec } else { $TimeoutSec }
        $code = ''
        $crashHex = ''
        $result = 'fail'
        $reason = ''
        try {
            if ($badArgs) {
                throw 'the arguments hold a quote or a tab (they are passed without quoting)'
            }
            $p = Start-Process @start
            # The handle is kept, so that ExitCode is there after the wait.
            $null = $p.Handle
            if (-not $p.WaitForExit($limit * 1000)) {
                $p.Kill($true)
                $p.WaitForExit()
                $reason = "timed out after $limit s"
                $code = 'timeout'
            } else {
                $p.WaitForExit()
                $code = [string]$p.ExitCode
                if ($p.ExitCode -lt 0 -or $p.ExitCode -gt 255) {
                    $crashHex = '0x{0:X8}' -f [System.BitConverter]::ToUInt32([System.BitConverter]::GetBytes([int]$p.ExitCode), 0)
                }
            }
        } catch {
            $reason = "cannot run: $($_.Exception.Message)"
            $code = 'none'
        }
        [System.IO.File]::WriteAllText((Join-Path $results "$name.exit"), "$code`n")
        if ($reason -eq '') {
            $stderrText = ''
            if (Test-Path -LiteralPath $err) {
                $stderrText = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($err))
            }
            $stdoutText = ''
            if (Test-Path -LiteralPath $out) {
                $stdoutText = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($out))
            }
            if ($unit) {
                $m = [regex]::Matches($stdoutText, '(?m)^test result: .*$')
                $tally = if ($m.Count -gt 0) { $m[$m.Count - 1].Value.Trim() } else { 'no test result line' }
                if ($code -eq '0') { $result = 'pass' }
                $reason = $tally
            } elseif ($code -eq '2' -and $stderrText -match 'is not supported on Windows yet') {
                $result = 'skip'
                $first = ($stderrText -split "`r?`n" | Where-Object { $_ -match 'is not supported on Windows yet' } | Select-Object -First 1)
                $reason = "unsupported (FEAT-1043): $first".Trim()
            } else {
                $want = 0
                if (-not [int]::TryParse($codeText, [ref]$want)) { throw "bad exit code for ${name}: $codeText" }
                $expected = Inside $stdoutRel
                $sameOut = (Test-Path -LiteralPath $out) -and (SameBytes $out $expected)
                if (-not $sameOut) {
                    $reason = 'stdout differs from ' + $stdoutRel
                }
                if ($code -ne [string]$want) {
                    $why = "exit code $code (expected $want)"
                    $reason = if ($reason -eq '') { $why } else { "$reason; $why" }
                }
                # The apps harness fails a case whose standard error has a leak
                # report. Only the debug runtime writes one, so only the
                # `_cui-debug-` cases can fail here; the rule is for the games'
                # CUI cases (`_cui-`, release and debug), and only for them.
                if ($name -match '_cui-' -and $stderrText -match '(?m)objects leaked|leak check skipped|caf_held mismatch') {
                    $why = 'the standard error has a leak report'
                    $reason = if ($reason -eq '') { $why } else { "$reason; $why" }
                }
                if ($reason -eq '') { $result = 'pass' }
            }
        }
        if ($crashHex -ne '') {
            $reason = if ($reason -eq '') { "exit code $crashHex" } else { "$reason; exit code $crashHex" }
        }
        $counts[$result]++
        $reason = $reason -replace "[`t`r`n]", ' '
        $summary.Add("$name`t$code`t$result`t$reason")
        Write-Host ("{0,-5} {1} ({2}){3}" -f $result, $name, $code, $(if ($reason) { ": $reason" } else { '' }))
    }
} finally {
    foreach ($k in $saved.Keys) {
        [System.Environment]::SetEnvironmentVariable($k, $saved[$k])
    }
    [System.IO.File]::WriteAllLines((Join-Path $results 'summary.tsv'), $summary)
}

$total = $counts.pass + $counts.fail + $counts.skip
Write-Host "win-run-tests: $total run: $($counts.pass) passed, $($counts.fail) failed, $($counts.skip) skipped (results in $results)"
if ($counts.fail -gt 0) { exit 1 }
exit 0
