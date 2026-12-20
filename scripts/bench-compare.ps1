<#
.SYNOPSIS
    Run the same small kernels in Rust, C++, Go, Python and Node and print a
    Markdown comparison table.

.DESCRIPTION
    This complements the Criterion suite (which covers the Titrate bytecode VM,
    the Titrate native backend and a Rust baseline). It answers the remaining
    question: how does the Rust reference compare with other mainstream
    runtimes on identical integer workloads?

    Each language is a single program that dispatches on the kernel name, so a
    kernel is measured the same way everywhere: one process invocation. Process
    startup is therefore included in every number, which matters most for the
    interpreted runtimes (Python, Node) on the smaller kernels.

    Workloads are fixed and small enough that every value fits exactly in a
    float64 (so Node's Number arithmetic is exact):
      sum_squares  n = 100000   sum of i*i
      fib_iter     n = 70       iterative Fibonacci
      grid_acc     n = 300      sum of i*j over an n x n grid

    Every implementation's output is checked against the Rust reference before
    any timing is shown. A language whose toolchain is not installed is printed
    as "not measured" - never estimated. Nothing is written to the repository.

.PARAMETER Runs
    Timed repetitions per kernel/language; the median is reported (default 5).

.PARAMETER Kernel
    Restrict to one kernel (default: all).

.PARAMETER KeepSources
    Keep the generated sources and binaries in the temp directory.

.EXAMPLE
    .\scripts\bench-compare.ps1
    .\scripts\bench-compare.ps1 -Runs 9 -Kernel grid_acc
#>
[CmdletBinding()]
param(
    [int]$Runs = 5,
    [ValidateSet('all', 'sum_squares', 'fib_iter', 'grid_acc')]
    [string]$Kernel = 'all',
    [switch]$KeepSources
)

$ErrorActionPreference = 'Stop'

$work = Join-Path $env:TEMP 'titrate-bench-compare'
if (Test-Path $work) { Remove-Item -Recurse -Force $work }
New-Item -ItemType Directory -Force $work | Out-Null

$sumN = 100000
$fibN = 70
$gridN = 300
$kernelArgs = [ordered]@{
    sum_squares = $sumN
    fib_iter    = $fibN
    grid_acc    = $gridN
}
$selected = if ($Kernel -eq 'all') { @($kernelArgs.Keys) } else { @($Kernel) }

# ---------------------------------------------------------------------------
# Sources. One program per language, dispatching on argv: <kernel> <n>.
# ---------------------------------------------------------------------------
$sources = [ordered]@{
    rust   = @'
use std::env;
fn main() {
    let a: Vec<String> = env::args().collect();
    let n: i64 = a[2].parse().unwrap();
    match a[1].as_str() {
        "sum_squares" => { let mut s: i64 = 0; for i in 0..n { s += i * i; } println!("{}", s); }
        "fib_iter" => { let (mut x, mut y) = (0i64, 1i64); for _ in 0..n { let t = x + y; x = y; y = t; } println!("{}", x); }
        _ => { let mut acc: i64 = 0; for i in 0..n { for j in 0..n { acc += i * j; } } println!("{}", acc); }
    }
}
'@
    cpp    = @'
#include <cstdio>
#include <cstdlib>
#include <cstring>
int main(int argc, char** argv) {
    const char* k = argv[1];
    long long n = argc > 2 ? atoll(argv[2]) : 0;
    if (!strcmp(k, "sum_squares")) { long long s = 0; for (long long i = 0; i < n; i++) s += i * i; printf("%lld\n", s); }
    else if (!strcmp(k, "fib_iter")) { long long a = 0, b = 1; for (long long i = 0; i < n; i++) { long long t = a + b; a = b; b = t; } printf("%lld\n", a); }
    else { long long acc = 0; for (long long i = 0; i < n; i++) for (long long j = 0; j < n; j++) acc += i * j; printf("%lld\n", acc); }
    return 0;
}
'@
    go     = @'
package main

import (
	"fmt"
	"os"
	"strconv"
)

func main() {
	k := os.Args[1]
	n, _ := strconv.ParseInt(os.Args[2], 10, 64)
	switch k {
	case "sum_squares":
		var s int64
		for i := int64(0); i < n; i++ { s += i * i }
		fmt.Println(s)
	case "fib_iter":
		a, b := int64(0), int64(1)
		for i := int64(0); i < n; i++ { a, b = b, a+b }
		fmt.Println(a)
	default:
		var acc int64
		for i := int64(0); i < n; i++ { for j := int64(0); j < n; j++ { acc += i * j } }
		fmt.Println(acc)
	}
}
'@
    python = @'
import sys
k = sys.argv[1]
n = int(sys.argv[2])
if k == 'sum_squares':
    s = 0
    for i in range(n):
        s += i * i
    print(s)
elif k == 'fib_iter':
    a, b = 0, 1
    for _ in range(n):
        a, b = b, a + b
    print(a)
else:
    acc = 0
    for i in range(n):
        for j in range(n):
            acc += i * j
    print(acc)
'@
    node   = @'
const k = process.argv[2];
const n = Number(process.argv[3]);
if (k === 'sum_squares') { let s = 0; for (let i = 0; i < n; i++) s += i * i; console.log(s); }
else if (k === 'fib_iter') { let a = 0, b = 1; for (let i = 0; i < n; i++) { const t = a + b; a = b; b = t; } console.log(a); }
else { let acc = 0; for (let i = 0; i < n; i++) for (let j = 0; j < n; j++) acc += i * j; console.log(acc); }
'@
}

$toolchain = [ordered]@{
    rust   = 'rustc'
    cpp    = 'g++'
    go     = 'go'
    python = 'python'
    node   = 'node'
}

$extension = @{ rust = 'rs'; cpp = 'cpp'; go = 'go'; python = 'py'; node = 'js' }

$available = @{}
foreach ($lang in $toolchain.Keys) {
    $available[$lang] = $null -ne (Get-Command $toolchain[$lang] -ErrorAction SilentlyContinue)
}

# ---------------------------------------------------------------------------
# Compile (or stage) everything that is available.
# ---------------------------------------------------------------------------
$commands = @{}
foreach ($lang in $sources.Keys) {
    if (-not $available[$lang]) { continue }
    $src = Join-Path $work "kernel.$($extension[$lang])"
    Set-Content -LiteralPath $src -Value $sources[$lang] -Encoding utf8
    $exe = Join-Path $work "kernel_$lang.exe"
    switch ($lang) {
        'rust' {
            & rustc -O $src -o $exe
            if ($LASTEXITCODE -ne 0) { throw 'rustc failed' }
            $commands[$lang] = @($exe)
        }
        'cpp' {
            & g++ -O2 $src -o $exe
            if ($LASTEXITCODE -ne 0) { throw 'g++ failed' }
            $commands[$lang] = @($exe)
        }
        'go' {
            & go build -o $exe $src
            if ($LASTEXITCODE -ne 0) { throw 'go build failed' }
            $commands[$lang] = @($exe)
        }
        'python' { $commands[$lang] = @((Get-Command python).Source, $src) }
        'node'   { $commands[$lang] = @((Get-Command node).Source, $src) }
    }
}

function Invoke-Kernel([string]$lang, [string]$kernelName, [int]$n) {
    $cmd = $commands[$lang]
    $exe = $cmd[0]
    $rest = @(if ($cmd.Count -gt 1) { $cmd[1..($cmd.Count - 1)] } else { @() })
    $kernelArgs = @($rest) + @($kernelName, "$n")
    $out = & $exe @kernelArgs 2>&1
    if ($LASTEXITCODE -ne 0) {
        throw "$lang $kernelName failed: $out"
    }
    return (($out | Out-String).Trim())
}

function Measure-Kernel([string]$lang, [string]$kernelName, [int]$n) {
    # Untimed warm-up: the first run of a fresh binary pays file/AV/loader cost.
    Invoke-Kernel $lang $kernelName $n | Out-Null
    $samples = for ($r = 0; $r -lt $Runs; $r++) {
        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        Invoke-Kernel $lang $kernelName $n | Out-Null
        $sw.Stop()
        $sw.Elapsed.TotalMilliseconds
    }
    $sorted = @($samples | Sort-Object)
    return $sorted[[int]($sorted.Count / 2)]
}

# ---------------------------------------------------------------------------
# Verify first, then time. The Rust reference is the expected value when it
# is available; otherwise every available language must agree with each other.
# ---------------------------------------------------------------------------
$langs = @($sources.Keys | Where-Object { $available[$_] })
$rows = @()
foreach ($name in $selected) {
    $n = [int]$kernelArgs[$name]
    $outputs = @{}
    foreach ($lang in $langs) { $outputs[$lang] = Invoke-Kernel $lang $name $n }
    $expected = if ($outputs.ContainsKey('rust')) { $outputs['rust'] } else { $outputs[$langs[0]] }
    foreach ($lang in $langs) {
        if ($outputs[$lang] -ne $expected) {
            throw "$name mismatch: $lang printed '$($outputs[$lang])', expected '$expected'"
        }
    }
    $row = [ordered]@{ Kernel = $name; N = $n }
    foreach ($lang in $langs) { $row[$lang] = Measure-Kernel $lang $name $n }
    $rows += [pscustomobject]$row
}

# ---------------------------------------------------------------------------
# Report (Markdown, paste-ready).
# ---------------------------------------------------------------------------
$headerCells = @('Kernel', 'N', 'Rust ms') + @($langs | Where-Object { $_ -ne 'rust' } | ForEach-Object { "$(if($_ -eq 'cpp'){'C++'}elseif($_ -eq 'go'){'Go'}elseif($_ -eq 'python'){'Python'}elseif($_ -eq 'node'){'Node'}else{$_}) ms (ratio)" })

Write-Output ''
Write-Output "| $($headerCells -join ' | ') |"
Write-Output "|---|$('---:|' * ($headerCells.Count - 1))"
foreach ($row in $rows) {
    $cells = @($row.Kernel, $row.N)
    $rust = if ($langs -contains 'rust') { $row.rust } else { $null }
    $cells += if ($null -ne $rust) { '{0:F2}' -f $rust } else { 'n/a' }
    foreach ($lang in $langs) {
        if ($lang -eq 'rust') { continue }
        $ms = $row.$lang
        if ($null -ne $rust -and $rust -gt 0) {
            $cells += ('{0:F2} ({1:F2}x)' -f $ms, ($ms / $rust))
        }
        else {
            $cells += ('{0:F2}' -f $ms)
        }
    }
    Write-Output "| $($cells -join ' | ') |"
}

Write-Output ''
Write-Output "Median of $Runs process invocations per cell; startup is included."
$missing = @($sources.Keys | Where-Object { -not $available[$_] })
if ($missing.Count -gt 0) {
    Write-Output "Not measured (toolchain not installed): $($missing -join ', ')."
}
Write-Output "Ratio = language median / Rust median (lower is faster; 1.00x is parity)."
Write-Output "Rust: $(rustc --version); OS: $([System.Environment]::OSVersion.VersionString); CPU: $env:PROCESSOR_IDENTIFIER"

if (-not $KeepSources) {
    Remove-Item -Recurse -Force $work
}
