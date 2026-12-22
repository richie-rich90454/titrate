<#
.SYNOPSIS
    Generate docs/reference/c-coverage.json: a curated C17/C23 and POSIX
    reference-vs-lib/tt report.

.DESCRIPTION
    GENERATED REPORT - never hand-edit docs/reference/c-coverage.json.

    Scans lib/tt/**/*.tr for public declarations (functions, classes,
    interfaces, enums, and public consts), then resolves every entry of the
    curated C/POSIX reference table below against that index. A target is
    written as "<file-stem>.<declaration>" so same-named declarations in
    different files stay distinct.

    Statuses: implemented, partial, missing. "implemented" and "partial" are
    asserted only for entries that were actually compared; a target that no
    longer resolves is downgraded to "missing" instead of being claimed.
    This is a source-presence report with per-entry semantic notes, not proof
    of behavioral parity or tests.

    Only APIs that were actually compared are listed. To compare another API,
    add it to the table and rerun.

.EXAMPLE
    pwsh scripts/gen-c-coverage.ps1
#>
[CmdletBinding()]
param()

$ErrorActionPreference = "Stop"

$workspaceRoot = Split-Path -Parent $PSScriptRoot
$sourceRoot = Join-Path $workspaceRoot "lib/tt"
$outputPath = Join-Path $workspaceRoot "docs/reference/c-coverage.json"

if (-not (Test-Path -LiteralPath $sourceRoot -PathType Container)) {
    throw "Standard library source root not found: $sourceRoot"
}

# ---------------------------------------------------------------------------
# Declaration index: "<file-stem>.<name>" -> "lib/tt/<relative path>"
# ---------------------------------------------------------------------------

$relativePaths = [System.Collections.Generic.List[string]]::new()
foreach ($file in Get-ChildItem -LiteralPath $sourceRoot -Filter "*.tr" -File -Recurse) {
    $relativePaths.Add($file.FullName.Substring($sourceRoot.Length + 1).Replace("\", "/"))
}
$relativePaths.Sort([System.StringComparer]::Ordinal)

$declarations = [System.Collections.Generic.Dictionary[string, string]]::new([System.StringComparer]::Ordinal)
$containerDeclaration = [regex]'^\s*(?:public\s+)?(?<kind>interface|class|enum)\s+(?<name>[A-Za-z_][A-Za-z0-9_]*)'
$fnDeclaration = [regex]'^\s*(?<access>public\s+|private\s+)?fn\s+(?<name>[A-Za-z_][A-Za-z0-9_]*)'
$constDeclaration = [regex]'^\s*public\s+const\s+(?<name>[A-Za-z_][A-Za-z0-9_]*)'

foreach ($relative in $relativePaths) {
    $stem = [System.IO.Path]::GetFileNameWithoutExtension($relative)
    $stack = [System.Collections.Generic.List[object]]::new()
    $depth = 0
    foreach ($rawLine in [System.IO.File]::ReadLines((Join-Path $sourceRoot $relative))) {
        # Strip comments and string/char literals before brace counting.
        $line = $rawLine -replace '//.*$', ''
        $line = $line -replace '"(?:\\.|[^"\\])*"', '""'
        $line = $line -replace "'(?:\\.|[^'\\])*'", "''"

        $container = $containerDeclaration.Match($line)
        if ($container.Success) {
            $stack.Add([ordered]@{ kind = $container.Groups["kind"].Value; depth = $depth })
            $key = "$stem.$($container.Groups["name"].Value)"
            if (-not $declarations.ContainsKey($key)) { $declarations[$key] = "lib/tt/$relative" }
        }

        $fn = $fnDeclaration.Match($line)
        if ($fn.Success) {
            $inInterface = $stack.Count -gt 0 -and $stack[$stack.Count - 1].kind -eq "interface"
            $isPublic = $fn.Groups["access"].Value.Trim() -eq "public"
            if ($isPublic -or $inInterface) {
                $key = "$stem.$($fn.Groups["name"].Value)"
                if (-not $declarations.ContainsKey($key)) { $declarations[$key] = "lib/tt/$relative" }
            }
        }

        $const = $constDeclaration.Match($line)
        if ($const.Success) {
            $key = "$stem.$($const.Groups["name"].Value)"
            if (-not $declarations.ContainsKey($key)) { $declarations[$key] = "lib/tt/$relative" }
        }

        $depth += ($line.ToCharArray() | Where-Object { $_ -eq '{' }).Count
        $depth -= ($line.ToCharArray() | Where-Object { $_ -eq '}' }).Count
        while ($stack.Count -gt 0 -and $depth -le $stack[$stack.Count - 1].depth) {
            $stack.RemoveAt($stack.Count - 1)
        }
    }
}

# ---------------------------------------------------------------------------
# Curated C17/C23 + POSIX reference table
# ---------------------------------------------------------------------------
# category, reference, target ("<file-stem>.<declaration>" or ""), status, reason.
# An empty target is always reported as missing, with `reason` explaining why.
$cEntries = [System.Collections.Generic.List[object]]::new()
function E([string]$category, [string]$reference, [string]$target, [string]$status, [string]$reason) {
    $script:cEntries.Add([ordered]@{
        category = $category; reference = $reference; target = $target; status = $status; reason = $reason
    })
}

# --- assert.h --------------------------------------------------------------
E "assert.h" "assert.h:assert" "Assert.assertTrue" "partial" "runtime assertion helper; no NDEBUG compile-time removal"
E "assert.h" "assert.h:static_assert" "" "missing" "no compile-time assertion declaration"

# --- complex.h -------------------------------------------------------------
E "complex.h" "complex.h:complex" "Complex.Complex" "implemented" "complex number class with real/imag fields"
E "complex.h" "complex.h:creal" "Complex.Complex" "partial" "real/imag are public fields on Complex, not accessor functions"
E "complex.h" "complex.h:cimag" "Complex.Complex" "partial" "real/imag are public fields on Complex, not accessor functions"
E "complex.h" "complex.h:cabs" "Complex.abs" "implemented" "same operation"
E "complex.h" "complex.h:carg" "Complex.arg" "implemented" "same operation"
E "complex.h" "complex.h:conj" "Complex.conj" "implemented" "same operation"
E "complex.h" "complex.h:cproj" "" "missing" "no Riemann-sphere projection"
E "complex.h" "complex.h:cexp" "Complex.exp" "implemented" "same operation"
E "complex.h" "complex.h:clog" "Complex.log" "implemented" "principal log"
E "complex.h" "complex.h:csqrt" "Complex.sqrt" "implemented" "same operation"
E "complex.h" "complex.h:cpow" "Complex.pow" "implemented" "same operation"
E "complex.h" "complex.h:csin" "Complex.sin" "implemented" "same operation"
E "complex.h" "complex.h:ccos" "Complex.cos" "implemented" "same operation"
E "complex.h" "complex.h:ctan" "Complex.tan" "implemented" "same operation"
E "complex.h" "complex.h:csinh" "Complex.sinh" "implemented" "same operation"
E "complex.h" "complex.h:ccosh" "Complex.cosh" "implemented" "same operation"
E "complex.h" "complex.h:ctanh" "Complex.tanh" "implemented" "same operation"
E "complex.h" "complex.h:casin" "Complex.asin" "implemented" "same operation"
E "complex.h" "complex.h:cacos" "Complex.acos" "implemented" "same operation"
E "complex.h" "complex.h:catan" "Complex.atan" "implemented" "same operation"
E "complex.h" "complex.h:casinh" "Complex.asinh" "implemented" "same operation"
E "complex.h" "complex.h:cacosh" "Complex.acosh" "implemented" "same operation"
E "complex.h" "complex.h:catanh" "Complex.atanh" "implemented" "same operation"
E "complex.h" "complex.h:CMPLX" "Complex.Complex" "partial" "constructed with new Complex(real, imag) instead of a macro"

# --- ctype.h ---------------------------------------------------------------
E "ctype.h" "ctype.h:isalnum" "String.isAlnum" "implemented" "whole-string predicate over every character"
E "ctype.h" "ctype.h:isalpha" "String.isAlpha" "implemented" "whole-string predicate over every character"
E "ctype.h" "ctype.h:isblank" "String.isBlank" "partial" "isBlank accepts any whitespace; C isblank is only space and tab"
E "ctype.h" "ctype.h:iscntrl" "String.isCntrl" "implemented" "C0 controls and DEL"
E "ctype.h" "ctype.h:isdigit" "String.isDigit" "implemented" "ASCII digits"
E "ctype.h" "ctype.h:isgraph" "String.isGraph" "implemented" "ASCII printable, excluding space"
E "ctype.h" "ctype.h:islower" "String.isLower" "implemented" "whole-string predicate"
E "ctype.h" "ctype.h:isprint" "String.isPrintable" "implemented" "printable characters"
E "ctype.h" "ctype.h:ispunct" "String.isPunct" "implemented" "ASCII printable, non-alnum, non-space"
E "ctype.h" "ctype.h:isspace" "String.isSpace" "implemented" "same whitespace set"
E "ctype.h" "ctype.h:isupper" "String.isUpper" "implemented" "whole-string predicate"
E "ctype.h" "ctype.h:isxdigit" "String.isXdigit" "implemented" "ASCII hexadecimal digits"
E "ctype.h" "ctype.h:tolower" "Character.toLowerCase" "implemented" "single char conversion"
E "ctype.h" "ctype.h:toupper" "Character.toUpperCase" "implemented" "single char conversion"
E "ctype.h" "ctype.h:isascii" "String.isAscii" "implemented" "ASCII range test"

# --- errno.h ---------------------------------------------------------------
E "errno.h" "errno.h:errno" "Errno.errno" "implemented" "module-level errno read; setErrno is the write side"
E "errno.h" "errno.h:strerror" "Errno.strerror" "implemented" "same operation"
E "errno.h" "errno.h:perror" "Errno.perror" "implemented" "prints prefix plus strerror(errno)"
E "errno.h" "errno.h:EDOM" "Errno.EDOM" "implemented" "constant loaded from data/lang/errno.json"
E "errno.h" "errno.h:ERANGE" "Errno.ERANGE" "implemented" "constant"
E "errno.h" "errno.h:EINVAL" "Errno.EINVAL" "implemented" "constant"
E "errno.h" "errno.h:ENOENT" "Errno.ENOENT" "implemented" "constant"
E "errno.h" "errno.h:EEXIST" "Errno.EEXIST" "implemented" "constant"

# --- fenv.h ----------------------------------------------------------------
E "fenv.h" "fenv.h:feclearexcept" "" "missing" "no floating-point exception-flag control"
E "fenv.h" "fenv.h:fetestexcept" "" "missing" "no floating-point exception-flag control"
E "fenv.h" "fenv.h:fegetexceptflag" "" "missing" "no floating-point exception-flag control"
E "fenv.h" "fenv.h:feraiseexcept" "" "missing" "no floating-point exception-flag control"
E "fenv.h" "fenv.h:fesetexceptflag" "" "missing" "no floating-point exception-flag control"
E "fenv.h" "fenv.h:fegetround" "" "missing" "no rounding-mode access"
E "fenv.h" "fenv.h:fesetround" "" "missing" "no rounding-mode access"
E "fenv.h" "fenv.h:fegetenv" "" "missing" "no floating-point environment object"
E "fenv.h" "fenv.h:fesetenv" "" "missing" "no floating-point environment object"
E "fenv.h" "fenv.h:feholdexcept" "" "missing" "no floating-point environment object"
E "fenv.h" "fenv.h:feupdateenv" "" "missing" "no floating-point environment object"
E "fenv.h" "fenv.h:FE_INVALID" "" "missing" "no exception-flag constants"
E "fenv.h" "fenv.h:FE_DIVBYZERO" "" "missing" "no exception-flag constants"
E "fenv.h" "fenv.h:FE_OVERFLOW" "" "missing" "no exception-flag constants"
E "fenv.h" "fenv.h:FE_UNDERFLOW" "" "missing" "no exception-flag constants"
E "fenv.h" "fenv.h:FE_INEXACT" "" "missing" "no exception-flag constants"
E "fenv.h" "fenv.h:FE_TONEAREST" "" "missing" "no rounding-mode constants"

# --- float.h ---------------------------------------------------------------
E "float.h" "float.h:FLT_MAX" "NumericLimits.FLOAT_MAX" "implemented" "largest float"
E "float.h" "float.h:FLT_MIN" "NumericLimits.FLOAT_MIN" "implemented" "smallest normalized float"
E "float.h" "float.h:FLT_EPSILON" "NumericLimits.FLOAT_EPSILON" "implemented" "float epsilon"
E "float.h" "float.h:DBL_MAX" "NumericLimits.DOUBLE_MAX" "implemented" "largest double"
E "float.h" "float.h:DBL_MIN" "NumericLimits.DOUBLE_MIN" "implemented" "smallest normalized double"
E "float.h" "float.h:DBL_EPSILON" "NumericLimits.DOUBLE_EPSILON" "implemented" "double epsilon"
E "float.h" "float.h:LDBL_MAX" "NumericLimits.QUAD_MAX" "partial" "quad is the 128-bit float; long double is not a distinct type"
E "float.h" "float.h:LDBL_MIN" "NumericLimits.QUAD_MIN" "partial" "quad is the 128-bit float; long double is not a distinct type"
E "float.h" "float.h:LDBL_EPSILON" "NumericLimits.QUAD_EPSILON" "partial" "quad is the 128-bit float; long double is not a distinct type"
E "float.h" "float.h:FLT_RADIX" "" "missing" "no radix constant (binary floating point is implicit)"
E "float.h" "float.h:FLT_MANT_DIG" "" "missing" "no mantissa-width constant"
E "float.h" "float.h:DBL_MANT_DIG" "" "missing" "no mantissa-width constant"
E "float.h" "float.h:FLT_DIG" "" "missing" "no decimal-precision constant"
E "float.h" "float.h:DBL_DIG" "" "missing" "no decimal-precision constant"
E "float.h" "float.h:FLT_MIN_EXP" "" "missing" "no exponent-range constants"
E "float.h" "float.h:DBL_MIN_EXP" "" "missing" "no exponent-range constants"

# --- inttypes.h ------------------------------------------------------------
E "inttypes.h" "inttypes.h:intmax_t" "Ctypes.c_long" "partial" "no intmax_t alias; Ctypes exposes a 64-bit CType descriptor and long is 64-bit"
E "inttypes.h" "inttypes.h:uintmax_t" "Ctypes.c_ulong" "partial" "no uintmax_t alias; Ctypes exposes a 64-bit CType descriptor"
E "inttypes.h" "inttypes.h:imaxabs" "Math.absInt" "partial" "int argument only; no intmax_t type"
E "inttypes.h" "inttypes.h:imaxdiv" "" "missing" "no imaxdiv_t result type"
E "inttypes.h" "inttypes.h:strtoimax" "StdLib.strtol" "partial" "long result; no intmax_t alias"
E "inttypes.h" "inttypes.h:strtoumax" "StdLib.strtoul" "partial" "long result; no uintmax_t alias"
E "inttypes.h" "inttypes.h:PRId64" "" "missing" "format macros are not needed; Format.sprintf takes a %d-style spec"

# --- limits.h --------------------------------------------------------------
E "limits.h" "limits.h:CHAR_BIT" "" "missing" "no constant; a Titrate byte is 8 bits by construction"
E "limits.h" "limits.h:SCHAR_MAX" "NumericLimits.BYTE_MAX" "implemented" "byte is the 8-bit signed type"
E "limits.h" "limits.h:SCHAR_MIN" "NumericLimits.BYTE_MIN" "implemented" "byte is the 8-bit signed type"
E "limits.h" "limits.h:UCHAR_MAX" "NumericLimits.U8_MAX" "implemented" "u8 is the 8-bit unsigned type"
E "limits.h" "limits.h:SHRT_MAX" "NumericLimits.SHORT_MAX" "implemented" "short is 16-bit"
E "limits.h" "limits.h:SHRT_MIN" "NumericLimits.SHORT_MIN" "implemented" "short is 16-bit"
E "limits.h" "limits.h:USHRT_MAX" "NumericLimits.U16_MAX" "implemented" "u16 is 16-bit"
E "limits.h" "limits.h:INT_MAX" "NumericLimits.INT_MAX" "implemented" "int is 32-bit"
E "limits.h" "limits.h:INT_MIN" "NumericLimits.INT_MIN" "implemented" "int is 32-bit"
E "limits.h" "limits.h:UINT_MAX" "NumericLimits.U32_MAX" "partial" "u32 max is exposed as a long-typed constant"
E "limits.h" "limits.h:LONG_MAX" "NumericLimits.LONG_MAX" "implemented" "long is 64-bit"
E "limits.h" "limits.h:LONG_MIN" "NumericLimits.LONG_MIN" "implemented" "long is 64-bit"
E "limits.h" "limits.h:ULONG_MAX" "NumericLimits.U64_MAX" "partial" "u64 max is exposed as a long-typed constant"
E "limits.h" "limits.h:LLONG_MAX" "NumericLimits.LONG_MAX" "partial" "long is already 64-bit, so longlong is not a distinct type"
E "limits.h" "limits.h:LLONG_MIN" "NumericLimits.LONG_MIN" "partial" "long is already 64-bit, so longlong is not a distinct type"
E "limits.h" "limits.h:CHAR_MAX" "" "missing" "char is a string of one code point; no narrow integer limit"
E "limits.h" "limits.h:CHAR_MIN" "" "missing" "char is a string of one code point; no narrow integer limit"
E "limits.h" "limits.h:PATH_MAX" "" "missing" "no path-length constant"
E "limits.h" "limits.h:NAME_MAX" "" "missing" "no filename-length constant"
E "limits.h" "limits.h:MB_LEN_MAX" "" "missing" "no multibyte-length constant"

# --- locale.h --------------------------------------------------------------
E "locale.h" "locale.h:setlocale" "Locale.global" "partial" "Locale exposes process locale facets but does not mutate the C runtime locale"
E "locale.h" "locale.h:localeconv" "" "missing" "no localeconv struct; Locale has per-facet getters (NumGet, MoneyGet)"
E "locale.h" "locale.h:LC_ALL" "" "missing" "no LC_* category constants"
E "locale.h" "locale.h:LC_NUMERIC" "" "missing" "no LC_* category constants"
E "locale.h" "locale.h:lconv" "" "missing" "no lconv struct"

# --- math.h ----------------------------------------------------------------
E "math.h" "math.h:acos" "MathTrig.acos" "implemented" "same operation"
E "math.h" "math.h:asin" "MathTrig.asin" "implemented" "same operation"
E "math.h" "math.h:atan" "MathTrig.atan" "implemented" "same operation"
E "math.h" "math.h:atan2" "MathTrig.atan2" "implemented" "same operation"
E "math.h" "math.h:cos" "MathTrig.cos" "implemented" "same operation"
E "math.h" "math.h:sin" "MathTrig.sin" "implemented" "same operation"
E "math.h" "math.h:tan" "MathTrig.tan" "implemented" "same operation"
E "math.h" "math.h:acosh" "MathTrig.acosh" "implemented" "same operation"
E "math.h" "math.h:asinh" "MathTrig.asinh" "implemented" "same operation"
E "math.h" "math.h:atanh" "MathTrig.atanh" "implemented" "same operation"
E "math.h" "math.h:cosh" "MathTrig.cosh" "implemented" "same operation"
E "math.h" "math.h:sinh" "MathTrig.sinh" "implemented" "same operation"
E "math.h" "math.h:tanh" "MathTrig.tanh" "implemented" "same operation"
E "math.h" "math.h:exp" "MathAdvanced.exp" "implemented" "same operation"
E "math.h" "math.h:exp2" "Math.exp2" "implemented" "same operation"
E "math.h" "math.h:expm1" "Math.expm1" "implemented" "same operation"
E "math.h" "math.h:frexp" "Math.frexp" "implemented" "same operation"
E "math.h" "math.h:ldexp" "Math.ldexp" "implemented" "same operation"
E "math.h" "math.h:log" "MathAdvanced.ln" "implemented" "natural log"
E "math.h" "math.h:log10" "MathAdvanced.log10" "implemented" "same operation"
E "math.h" "math.h:log1p" "Math.log1p" "implemented" "same operation"
E "math.h" "math.h:log2" "MathAdvanced.log2" "implemented" "same operation"
E "math.h" "math.h:logb" "Math.logb" "implemented" "exponent of |x| as a double"
E "math.h" "math.h:ilogb" "Math.ilogb" "implemented" "exponent of |x| as an int"
E "math.h" "math.h:modf" "Math.modf" "implemented" "returns a Pair of fractional and integral parts"
E "math.h" "math.h:scalbn" "Math.scalb" "partial" "scalb scales by a power of two with an int exponent"
E "math.h" "math.h:scalbln" "Math.scalb" "partial" "scalb scales by a power of two with an int exponent"
E "math.h" "math.h:cbrt" "MathAdvanced.cbrt" "implemented" "same operation"
E "math.h" "math.h:fabs" "Math.fabs" "implemented" "same operation"
E "math.h" "math.h:hypot" "MathAdvanced.hypot" "implemented" "same operation"
E "math.h" "math.h:pow" "MathAdvanced.pow" "implemented" "same operation"
E "math.h" "math.h:sqrt" "MathAdvanced.sqrt" "implemented" "same operation"
E "math.h" "math.h:erf" "Math.erf" "implemented" "same operation"
E "math.h" "math.h:erfc" "Math.erfc" "implemented" "same operation"
E "math.h" "math.h:lgamma" "Math.lgamma" "implemented" "same operation"
E "math.h" "math.h:tgamma" "Math.gamma" "partial" "gamma is a Lanczos approximation; pole and negative-argument handling differs from tgamma"
E "math.h" "math.h:ceil" "Math.ceil" "implemented" "same operation"
E "math.h" "math.h:floor" "Math.floor" "implemented" "same operation"
E "math.h" "math.h:nearbyint" "Math.round" "partial" "round returns long and always rounds half up; nearbyint honors the rounding mode"
E "math.h" "math.h:rint" "Math.round" "partial" "round returns long and always rounds half up; rint honors the rounding mode"
E "math.h" "math.h:lrint" "Math.lround" "partial" "lround rounds half away from zero; lrint honors the rounding mode"
E "math.h" "math.h:llrint" "Math.llround" "partial" "llround rounds half away from zero; llrint honors the rounding mode"
E "math.h" "math.h:round" "Math.round" "partial" "returns long; C round returns double with halfway away from zero"
E "math.h" "math.h:lround" "Math.lround" "implemented" "halfway cases away from zero"
E "math.h" "math.h:llround" "Math.llround" "implemented" "long is 64-bit"
E "math.h" "math.h:trunc" "Math.trunc" "implemented" "same operation"
E "math.h" "math.h:fmod" "Math.fmod" "implemented" "same operation"
E "math.h" "math.h:remainder" "Math.remainder" "implemented" "IEEE 754 remainder"
E "math.h" "math.h:remquo" "" "missing" "no function returning the remainder plus quotient bits"
E "math.h" "math.h:copysign" "Math.copysign" "implemented" "same operation"
E "math.h" "math.h:nan" "Math.nan" "implemented" "quiet NaN; the tag is accepted but not encoded in the payload"
E "math.h" "math.h:nextafter" "Math.nextafter" "implemented" "same operation"
E "math.h" "math.h:nexttoward" "Math.nextafter" "partial" "nextafter takes a double direction, not a long-double target"
E "math.h" "math.h:fdim" "Math.fdim" "implemented" "positive difference"
E "math.h" "math.h:fmax" "Math.fmax" "implemented" "same operation"
E "math.h" "math.h:fmin" "Math.fmin" "implemented" "same operation"
E "math.h" "math.h:fma" "MathAdvanced.fma" "implemented" "same operation"
E "math.h" "math.h:fpclassify" "NumericLimits.isFinite" "partial" "classification is split across isFinite/isNaN/isInfinite/isSubnormal instead of one FP_* result"
E "math.h" "math.h:isfinite" "Math.isfinite" "implemented" "same operation"
E "math.h" "math.h:isinf" "Math.isinf" "implemented" "same operation"
E "math.h" "math.h:isnan" "Math.isnan" "implemented" "same operation"
E "math.h" "math.h:isnormal" "NumericLimits.isSubnormal" "partial" "inverse test only; no isnormal"
E "math.h" "math.h:signbit" "NumericLimits.signbit" "implemented" "same operation"
E "math.h" "math.h:isgreater" "" "missing" "the > operator covers ordered values; there is no macro form"
E "math.h" "math.h:isgreaterequal" "" "missing" "the >= operator covers ordered values; there is no macro form"
E "math.h" "math.h:isless" "" "missing" "the < operator covers ordered values; there is no macro form"
E "math.h" "math.h:islessequal" "" "missing" "the <= operator covers ordered values; there is no macro form"
E "math.h" "math.h:islessgreater" "" "missing" "no macro form"
E "math.h" "math.h:isunordered" "" "missing" "no isnan-ordered macro form"
E "math.h" "math.h:INFINITY" "Math.INF" "implemented" "infinity constant"
E "math.h" "math.h:NAN" "Math.NAN" "implemented" "quiet NaN constant"
E "math.h" "math.h:HUGE_VAL" "Math.INF" "implemented" "positive infinity"
E "math.h" "math.h:M_PI" "Math.PI" "implemented" "pi constant"
E "math.h" "math.h:M_E" "Math.E" "implemented" "e constant"

# --- setjmp.h --------------------------------------------------------------
E "setjmp.h" "setjmp.h:jmp_buf" "SetJmp.SetJmpBuffer" "implemented" "buffer object"
E "setjmp.h" "setjmp.h:setjmp" "SetJmp.setjmp" "implemented" "marks the buffer"
E "setjmp.h" "setjmp.h:longjmp" "SetJmp.longjmp" "implemented" "throws a tagged exception the buffer recognizes"
E "setjmp.h" "setjmp.h:sigsetjmp" "" "missing" "no signal-mask-aware jump buffer"
E "setjmp.h" "setjmp.h:siglongjmp" "" "missing" "no signal-mask-aware jump buffer"

# --- signal.h --------------------------------------------------------------
E "signal.h" "signal.h:signal" "Signal.signal" "implemented" "registers a handler"
E "signal.h" "signal.h:raise" "Signal.raise" "implemented" "dispatches to the registered handler"
E "signal.h" "signal.h:kill" "Os.kill" "implemented" "sends a signal to a pid"
E "signal.h" "signal.h:SIG_DFL" "Signal.SIG_DFL" "implemented" "default handler"
E "signal.h" "signal.h:SIG_IGN" "Signal.SIG_IGN" "implemented" "ignore handler"
E "signal.h" "signal.h:SIG_ERR" "Signal.SIG_ERR" "implemented" "error handler sentinel"
E "signal.h" "signal.h:SIGINT" "Signal.SIGINT" "implemented" "constant"
E "signal.h" "signal.h:SIGTERM" "Signal.SIGTERM" "implemented" "constant"
E "signal.h" "signal.h:SIGKILL" "Signal.SIGKILL" "implemented" "constant"
E "signal.h" "signal.h:SIGSEGV" "Signal.SIGSEGV" "implemented" "constant"
E "signal.h" "signal.h:SIGABRT" "Signal.SIGABRT" "implemented" "constant"
E "signal.h" "signal.h:SIGFPE" "Signal.SIGFPE" "implemented" "constant"
E "signal.h" "signal.h:SIGILL" "Signal.SIGILL" "implemented" "constant"
E "signal.h" "signal.h:SIGALRM" "Signal.SIGALRM" "implemented" "constant"
E "signal.h" "signal.h:SIGCHLD" "Signal.SIGCHLD" "implemented" "constant"
E "signal.h" "signal.h:SIGPIPE" "Signal.SIGPIPE" "implemented" "constant"
E "signal.h" "signal.h:SIGSTOP" "Signal.SIGSTOP" "implemented" "constant"
E "signal.h" "signal.h:sig_atomic_t" "Signal.sig_atomic_t" "partial" "returns an int; there is no distinct type alias"
E "signal.h" "signal.h:sigaction" "" "missing" "no sigaction struct or syscall wrapper"
E "signal.h" "signal.h:sigemptyset" "" "missing" "no signal-set type"
E "signal.h" "signal.h:sigaddset" "" "missing" "no signal-set type"
E "signal.h" "signal.h:sigprocmask" "" "missing" "no signal mask control"

# --- stdalign.h ------------------------------------------------------------
E "stdalign.h" "stdalign.h:alignof" "CStdDef.alignof" "partial" "runtime layout registry keyed by type name, not a compile-time operator"
E "stdalign.h" "stdalign.h:alignas" "" "missing" "no alignment specifier"
E "stdalign.h" "stdalign.h:max_align_t" "CStdDef.max_align_t_alignment" "partial" "alignment value only; no max_align_t type"

# --- stdarg.h --------------------------------------------------------------
E "stdarg.h" "stdarg.h:va_list" "StdArg.VaList" "implemented" "argument cursor over an ArrayList of values"
E "stdarg.h" "stdarg.h:va_start" "StdArg.va_start" "implemented" "same operation"
E "stdarg.h" "stdarg.h:va_arg" "StdArg.va_arg" "implemented" "takes a type-name string"
E "stdarg.h" "stdarg.h:va_end" "StdArg.va_end" "implemented" "same operation"
E "stdarg.h" "stdarg.h:va_copy" "StdArg.va_copy" "implemented" "same operation"

# --- stdatomic.h -----------------------------------------------------------
E "stdatomic.h" "stdatomic.h:atomic_int" "Atomic.AtomicInt" "implemented" "atomic integer class"
E "stdatomic.h" "stdatomic.h:atomic_long" "Atomic.AtomicLong" "implemented" "atomic long class"
E "stdatomic.h" "stdatomic.h:atomic_load" "Atomic.get" "implemented" "same operation"
E "stdatomic.h" "stdatomic.h:atomic_store" "Atomic.set" "implemented" "same operation"
E "stdatomic.h" "stdatomic.h:atomic_fetch_add" "Atomic.fetchAdd" "implemented" "returns the previous value"
E "stdatomic.h" "stdatomic.h:atomic_fetch_sub" "Atomic.fetchSub" "implemented" "returns the previous value"
E "stdatomic.h" "stdatomic.h:atomic_exchange" "Atomic.exchange" "implemented" "returns the previous value"
E "stdatomic.h" "stdatomic.h:atomic_compare_exchange_strong" "Atomic.compareAndSwap" "partial" "returns bool instead of writing the old value into expected"
E "stdatomic.h" "stdatomic.h:atomic_flag" "AtomicBool.AtomicBool" "partial" "AtomicBool has get/set/compareAndSwap; no atomic_flag_test_and_set/clear pair"
E "stdatomic.h" "stdatomic.h:memory_order" "" "missing" "no memory-order enum; atomics expose no ordering parameter"

# --- stdbit.h (C23) --------------------------------------------------------
E "stdbit.h" "stdbit.h:stdc_count_ones" "Integer.bitCount" "implemented" "population count"
E "stdbit.h" "stdbit.h:stdc_leading_zeros" "Integer.numberOfLeadingZeros" "implemented" "same operation"
E "stdbit.h" "stdbit.h:stdc_trailing_zeros" "Integer.numberOfTrailingZeros" "implemented" "same operation"
E "stdbit.h" "stdbit.h:stdc_bit_floor" "Integer.highestOneBit" "implemented" "largest power of two not above the value"
E "stdbit.h" "stdbit.h:stdc_bit_ceil" "" "missing" "no smallest power of two not below the value"
E "stdbit.h" "stdbit.h:stdc_bit_width" "" "missing" "no bit-width helper"
E "stdbit.h" "stdbit.h:stdc_has_single_bit" "" "missing" "no power-of-two predicate"

# --- stddef.h --------------------------------------------------------------
E "stddef.h" "stddef.h:size_t" "CStdDef.size_t_size" "partial" "reports the size as an int; there is no distinct unsigned size type"
E "stddef.h" "stddef.h:ptrdiff_t" "CStdDef.ptrdiff_t_size" "partial" "reports the size as an int; there is no distinct pointer-difference type"
E "stddef.h" "stddef.h:max_align_t" "CStdDef.max_align_t_alignment" "partial" "alignment value only; no max_align_t type"
E "stddef.h" "stddef.h:offsetof" "CStdDef.offsetof" "partial" "runtime layout registry keyed by type name, not a compile-time operator"
E "stddef.h" "stddef.h:NULL" "CStdDef.nullptr_value" "partial" "the language null literal is the null value; nullptr_value exposes a NullptrT"
E "stddef.h" "stddef.h:nullptr_t" "CStdDef.NullptrT" "implemented" "null pointer type"
E "stddef.h" "stddef.h:wchar_t" "WChar.WChar" "partial" "WChar wraps an int code point; wide values are not a distinct primitive"
E "stddef.h" "stddef.h:SIZE_MAX" "CStdDef.size_t_max" "implemented" "size_t maximum"

# --- stdint.h --------------------------------------------------------------
E "stdint.h" "stdint.h:int8_t" "Ctypes.c_byte" "partial" "CType descriptors expose the width; byte is the actual 8-bit signed primitive"
E "stdint.h" "stdint.h:int16_t" "Ctypes.c_short" "partial" "CType descriptors expose the width; short is the actual 16-bit signed primitive"
E "stdint.h" "stdint.h:int32_t" "Ctypes.c_int" "partial" "CType descriptors expose the width; int is the actual 32-bit signed primitive"
E "stdint.h" "stdint.h:int64_t" "Ctypes.c_long" "partial" "CType descriptors expose the width; long is the actual 64-bit signed primitive"
E "stdint.h" "stdint.h:uint8_t" "Ctypes.c_ubyte" "partial" "CType descriptors expose the width; u8 is the actual 8-bit unsigned primitive"
E "stdint.h" "stdint.h:uint16_t" "Ctypes.c_ushort" "partial" "CType descriptors expose the width; u16 is the actual 16-bit unsigned primitive"
E "stdint.h" "stdint.h:uint32_t" "Ctypes.c_uint" "partial" "CType descriptors expose the width; u32 is the actual 32-bit unsigned primitive"
E "stdint.h" "stdint.h:uint64_t" "Ctypes.c_ulong" "partial" "CType descriptors expose the width; u64 is the actual 64-bit unsigned primitive"
E "stdint.h" "stdint.h:intptr_t" "Ctypes.c_long" "partial" "no intptr_t alias; Ctypes exposes a 64-bit descriptor"
E "stdint.h" "stdint.h:uintptr_t" "Ctypes.c_ulong" "partial" "no uintptr_t alias; Ctypes exposes a 64-bit descriptor"
E "stdint.h" "stdint.h:intmax_t" "Ctypes.c_long" "partial" "no intmax_t alias; long is already 64-bit"
E "stdint.h" "stdint.h:uintmax_t" "Ctypes.c_ulong" "partial" "no uintmax_t alias; Ctypes exposes a 64-bit descriptor"
E "stdint.h" "stdint.h:INT8_MAX" "NumericLimits.BYTE_MAX" "implemented" "8-bit signed maximum"
E "stdint.h" "stdint.h:INT8_MIN" "NumericLimits.BYTE_MIN" "implemented" "8-bit signed minimum"
E "stdint.h" "stdint.h:INT16_MAX" "NumericLimits.SHORT_MAX" "implemented" "16-bit signed maximum"
E "stdint.h" "stdint.h:INT16_MIN" "NumericLimits.SHORT_MIN" "implemented" "16-bit signed minimum"
E "stdint.h" "stdint.h:INT32_MAX" "NumericLimits.INT_MAX" "implemented" "32-bit signed maximum"
E "stdint.h" "stdint.h:INT32_MIN" "NumericLimits.INT_MIN" "implemented" "32-bit signed minimum"
E "stdint.h" "stdint.h:INT64_MAX" "NumericLimits.LONG_MAX" "implemented" "64-bit signed maximum"
E "stdint.h" "stdint.h:INT64_MIN" "NumericLimits.LONG_MIN" "implemented" "64-bit signed minimum"
E "stdint.h" "stdint.h:UINT8_MAX" "NumericLimits.U8_MAX" "implemented" "8-bit unsigned maximum"
E "stdint.h" "stdint.h:UINT16_MAX" "NumericLimits.U16_MAX" "implemented" "16-bit unsigned maximum"
E "stdint.h" "stdint.h:UINT32_MAX" "NumericLimits.U32_MAX" "implemented" "32-bit unsigned maximum"
E "stdint.h" "stdint.h:UINT64_MAX" "NumericLimits.U64_MAX" "implemented" "64-bit unsigned maximum"
E "stdint.h" "stdint.h:SIZE_MAX" "CStdDef.size_t_max" "implemented" "size_t maximum"
E "stdint.h" "stdint.h:PTRDIFF_MAX" "CStdDef.ptrdiff_t_max" "implemented" "ptrdiff_t maximum"
E "stdint.h" "stdint.h:WCHAR_MAX" "WChar.WCHAR_MAX" "implemented" "wide character maximum"
E "stdint.h" "stdint.h:WCHAR_MIN" "WChar.WCHAR_MIN" "implemented" "wide character minimum"
E "stdint.h" "stdint.h:INTMAX_MAX" "NumericLimits.LONG_MAX" "partial" "no intmax_t alias; long is 64-bit"
E "stdint.h" "stdint.h:INT8_C" "" "missing" "no typed-literal macros; integer literals are the language form"

# --- stdio.h ---------------------------------------------------------------
E "stdio.h" "stdio.h:remove" "Os.remove" "implemented" "returns Result instead of an int code"
E "stdio.h" "stdio.h:rename" "Os.rename" "implemented" "returns Result instead of an int code"
E "stdio.h" "stdio.h:tmpfile" "Tempfile.TemporaryFile" "implemented" "anonymous temporary file object"
E "stdio.h" "stdio.h:tmpnam" "Tempfile.createTempFile" "partial" "creates a temporary file instead of only generating a name"
E "stdio.h" "stdio.h:printf" "Format.sprintf" "partial" "formatting exists; io::print writes the result"
E "stdio.h" "stdio.h:fprintf" "Format.sprintf" "partial" "formatting exists; a FILE-target overload does not"
E "stdio.h" "stdio.h:sprintf" "Format.sprintf" "implemented" "same operation"
E "stdio.h" "stdio.h:snprintf" "Format.formatToN" "partial" "writes at most n characters into a StringBuilder"
E "stdio.h" "stdio.h:vprintf" "" "missing" "no va_list-driven formatting"
E "stdio.h" "stdio.h:scanf" "" "missing" "no formatted input parser"
E "stdio.h" "stdio.h:sscanf" "" "missing" "no formatted input parser"
E "stdio.h" "stdio.h:fopen" "File.open" "implemented" "path plus mode string"
E "stdio.h" "stdio.h:fclose" "File.close" "implemented" "same operation"
E "stdio.h" "stdio.h:fflush" "File.flush" "implemented" "same operation"
E "stdio.h" "stdio.h:fread" "File.readBytes" "implemented" "reads a byte string"
E "stdio.h" "stdio.h:fwrite" "File.writeBytes" "implemented" "writes a byte string"
E "stdio.h" "stdio.h:fgetc" "FileReader.read" "partial" "returns a string chunk, not one int code"
E "stdio.h" "stdio.h:fgets" "File.readLine" "implemented" "reads one line"
E "stdio.h" "stdio.h:fputc" "FileWriter.write" "partial" "writes a string, not one int code"
E "stdio.h" "stdio.h:fputs" "File.write" "implemented" "writes a string"
E "stdio.h" "stdio.h:getchar" "IO.readLine" "partial" "line-oriented, not one character"
E "stdio.h" "stdio.h:putchar" "IO.print" "partial" "writes a string, not one int code"
E "stdio.h" "stdio.h:puts" "IO.println" "implemented" "writes a line"
E "stdio.h" "stdio.h:ungetc" "" "missing" "no pushback buffer"
E "stdio.h" "stdio.h:fseek" "File.seek" "implemented" "position plus whence"
E "stdio.h" "stdio.h:ftell" "File.tell" "implemented" "same operation"
E "stdio.h" "stdio.h:rewind" "File.seek" "partial" "seek(0) on an obtained handle; no dedicated rewind"
E "stdio.h" "stdio.h:feof" "" "missing" "no end-of-file indicator"
E "stdio.h" "stdio.h:ferror" "" "missing" "no error indicator"
E "stdio.h" "stdio.h:clearerr" "" "missing" "no error indicator"
E "stdio.h" "stdio.h:perror" "Errno.perror" "implemented" "same operation"
E "stdio.h" "stdio.h:setvbuf" "" "missing" "no buffering-mode control"
E "stdio.h" "stdio.h:fileno" "" "missing" "file descriptors are not exposed"
E "stdio.h" "stdio.h:fdopen" "" "missing" "file descriptors are not exposed"
E "stdio.h" "stdio.h:popen" "Os.popen" "partial" "runs the command and returns its output; no FILE handle or pclose"
E "stdio.h" "stdio.h:pclose" "" "missing" "no popen handle to close"
E "stdio.h" "stdio.h:EOF" "" "missing" "no EOF sentinel; readers return an empty string or a null line"

# --- stdlib.h --------------------------------------------------------------
E "stdlib.h" "stdlib.h:atof" "StdLib.atof" "implemented" "same operation"
E "stdlib.h" "stdlib.h:atoi" "StdLib.atoi" "implemented" "same operation"
E "stdlib.h" "stdlib.h:atol" "StdLib.atol" "implemented" "same operation"
E "stdlib.h" "stdlib.h:strtod" "StdLib.strtod" "implemented" "returns value plus end index"
E "stdlib.h" "stdlib.h:strtol" "StdLib.strtol" "implemented" "returns value plus end index"
E "stdlib.h" "stdlib.h:strtoul" "StdLib.strtoul" "implemented" "returns value plus end index"
E "stdlib.h" "stdlib.h:strtoll" "StdLib.strtol" "partial" "long is already 64-bit; no separate strtoll"
E "stdlib.h" "stdlib.h:strtoull" "StdLib.strtoul" "partial" "long is already 64-bit; no separate strtoull"
E "stdlib.h" "stdlib.h:rand" "StdLib.rand" "implemented" "LCG PRNG"
E "stdlib.h" "stdlib.h:srand" "StdLib.srand" "implemented" "seeds the LCG"
E "stdlib.h" "stdlib.h:RAND_MAX" "StdLib.RAND_MAX" "implemented" "constant"
E "stdlib.h" "stdlib.h:malloc" "StdLib.malloc" "implemented" "GC-backed byte block"
E "stdlib.h" "stdlib.h:calloc" "StdLib.calloc" "implemented" "zero-initialized byte block"
E "stdlib.h" "stdlib.h:realloc" "StdLib.realloc" "implemented" "resizes a block"
E "stdlib.h" "stdlib.h:free" "StdLib.free" "implemented" "marks the block freed"
E "stdlib.h" "stdlib.h:abort" "StdLib.abort" "implemented" "exits with failure"
E "stdlib.h" "stdlib.h:exit" "StdLib.exit" "implemented" "runs atexit handlers then exits"
E "stdlib.h" "stdlib.h:atexit" "StdLib.atexit" "implemented" "LIFO handlers"
E "stdlib.h" "stdlib.h:_Exit" "Os._exit" "implemented" "exits without atexit handlers"
E "stdlib.h" "stdlib.h:quick_exit" "" "missing" "no quick_exit / at_quick_exit pair"
E "stdlib.h" "stdlib.h:getenv" "Os.getEnv" "implemented" "same operation"
E "stdlib.h" "stdlib.h:setenv" "Os.setEnv" "implemented" "same operation"
E "stdlib.h" "stdlib.h:unsetenv" "Os.unsetEnv" "implemented" "same operation"
E "stdlib.h" "stdlib.h:system" "Os.system" "implemented" "spawns a shell command"
E "stdlib.h" "stdlib.h:qsort" "StdLib.qsort" "implemented" "comparator-driven sort"
E "stdlib.h" "stdlib.h:bsearch" "StdLib.bsearch" "implemented" "returns an index or -1"
E "stdlib.h" "stdlib.h:abs" "Math.absInt" "partial" "int only; Math.abs is the double form"
E "stdlib.h" "stdlib.h:labs" "Math.absInt" "partial" "int argument only; no long overload"
E "stdlib.h" "stdlib.h:llabs" "Math.absInt" "partial" "int argument only; no longlong overload"
E "stdlib.h" "stdlib.h:div" "Math.floorDiv" "partial" "quotient only; no div_t struct"
E "stdlib.h" "stdlib.h:ldiv" "Math.floorMod" "partial" "remainder only; no ldiv_t struct"
E "stdlib.h" "stdlib.h:mblen" "Character.mbrtoc32" "partial" "UTF-8 decoding with a byte array and index; no mbstate_t"
E "stdlib.h" "stdlib.h:mbtowc" "Character.mbrtoc32" "partial" "UTF-8 decoding with a byte array and index; no mbstate_t"
E "stdlib.h" "stdlib.h:wctomb" "Character.c32rtomb" "partial" "encodes a Char32 to UTF-8 bytes; no mbstate_t"
E "stdlib.h" "stdlib.h:mbstowcs" "Character.mbrtoc32" "partial" "single-character decode; no whole-string converter"
E "stdlib.h" "stdlib.h:wcstombs" "Character.c32rtomb" "partial" "single-character encode; no whole-string converter"
E "stdlib.h" "stdlib.h:aligned_alloc" "" "missing" "no alignment-parameter allocator"
E "stdlib.h" "stdlib.h:EXIT_SUCCESS" "StdLib.EXIT_SUCCESS" "implemented" "constant 0"
E "stdlib.h" "stdlib.h:EXIT_FAILURE" "StdLib.EXIT_FAILURE" "implemented" "constant 1"

# --- string.h --------------------------------------------------------------
E "string.h" "string.h:memcpy" "Array.frombytes" "partial" "byte string to Array<int>; no overlapping raw memory copy"
E "string.h" "string.h:memmove" "Array.frombytes" "partial" "byte string to Array<int>; no overlapping raw memory copy"
E "string.h" "string.h:memset" "Array.fill" "partial" "typed element fill on Array<T>; no raw byte buffer"
E "string.h" "string.h:memcmp" "String.compareTo" "partial" "lexicographic string compare; no length-bounded byte compare"
E "string.h" "string.h:memchr" "" "missing" "no raw byte search"
E "string.h" "string.h:strlen" "String.length" "implemented" "character count"
E "string.h" "string.h:strcat" "String.concat" "implemented" "concatenation"
E "string.h" "string.h:strncat" "String.concat" "partial" "no length bound"
E "string.h" "string.h:strcmp" "String.compareTo" "implemented" "lexicographic comparison"
E "string.h" "string.h:strncmp" "" "missing" "no length-bounded comparison; substring first"
E "string.h" "string.h:strcpy" "" "missing" "strings are immutable values; assignment copies"
E "string.h" "string.h:strncpy" "" "missing" "strings are immutable values; assignment copies"
E "string.h" "string.h:strchr" "String.indexOfChar" "partial" "takes a char code and returns an index, not a pointer"
E "string.h" "string.h:strrchr" "String.lastIndexOf" "partial" "takes a string and returns an index, not a pointer"
E "string.h" "string.h:strstr" "String.indexOf" "implemented" "substring search returning an index"
E "string.h" "string.h:strtok" "String.split" "partial" "eager split on a delimiter set; no stateful token cursor (WChar.wcstokNext is the wide equivalent)"
E "string.h" "string.h:strerror" "Errno.strerror" "implemented" "same operation"
E "string.h" "string.h:strspn" "" "missing" "no span-of-set search"
E "string.h" "string.h:strcspn" "" "missing" "no span-of-set search"
E "string.h" "string.h:strpbrk" "" "missing" "no any-of-set search"
E "string.h" "string.h:strcoll" "Locale.compare" "partial" "locale-aware comparison through the Locale module, not a C collation function"
E "string.h" "string.h:strxfrm" "" "missing" "no collation transform"
E "string.h" "string.h:strdup" "" "missing" "strings are values; assignment already copies"

# --- time.h ---------------------------------------------------------------
E "time.h" "time.h:time" "Time.epochSeconds" "partial" "returns double seconds, not time_t"
E "time.h" "time.h:clock" "Time.processTime" "implemented" "process CPU time"
E "time.h" "time.h:difftime" "" "missing" "subtract two doubles instead"
E "time.h" "time.h:mktime" "DateTime.timestamp" "partial" "DateTime keeps calendar fields; no struct tm normalization"
E "time.h" "time.h:strftime" "DateTime.strftime" "implemented" "pattern formatting"
E "time.h" "time.h:localtime" "Time.localtime" "implemented" "returns a StructTime"
E "time.h" "time.h:gmtime" "DateTime.utc" "partial" "returns a DateTime, not struct tm"
E "time.h" "time.h:asctime" "" "missing" "no fixed-format struct tm renderer; DateTime.format covers patterns"
E "time.h" "time.h:ctime" "DateTime.toString" "partial" "DateTime rendering, not the fixed C ctime format"
E "time.h" "time.h:clock_gettime" "Time.monotonic" "partial" "monotonic clock only; no clockid selection"
E "time.h" "time.h:clock_settime" "" "missing" "the clock is not settable"
E "time.h" "time.h:nanosleep" "Time.sleepSeconds" "implemented" "sleep for a duration"
E "time.h" "time.h:timespec" "" "missing" "no timespec struct; Duration covers most uses"
E "time.h" "time.h:tm" "Time.StructTime" "implemented" "struct tm-shaped record"
E "time.h" "time.h:CLOCKS_PER_SEC" "" "missing" "process time is already in seconds"
E "time.h" "time.h:CLOCK_MONOTONIC" "" "missing" "no clockid constants"
E "time.h" "time.h:CLOCK_REALTIME" "" "missing" "no clockid constants"

# --- wchar.h --------------------------------------------------------------
E "wchar.h" "wchar.h:wchar_t" "WChar.WChar" "partial" "WChar wraps an int code point; wide values are not a distinct primitive"
E "wchar.h" "wchar.h:wcslen" "WChar.wcslen" "implemented" "same operation"
E "wchar.h" "wchar.h:wcscpy" "WChar.wcscpy" "implemented" "returns the destination string"
E "wchar.h" "wchar.h:wcsncpy" "WChar.wcsncpy" "implemented" "count-bounded copy"
E "wchar.h" "wchar.h:wcscat" "WChar.wcscat" "implemented" "concatenation"
E "wchar.h" "wchar.h:wcsncat" "WChar.wcsncat" "implemented" "count-bounded concatenation"
E "wchar.h" "wchar.h:wcscmp" "WChar.wcscmp" "implemented" "code-point comparison"
E "wchar.h" "wchar.h:wcsncmp" "WChar.wcsncmp" "implemented" "count-bounded comparison"
E "wchar.h" "wchar.h:wcschr" "WChar.wcschr" "implemented" "returns an index"
E "wchar.h" "wchar.h:wcsrchr" "WChar.wcsrchr" "implemented" "returns an index"
E "wchar.h" "wchar.h:wcsstr" "WChar.wcsstr" "implemented" "returns an index"
E "wchar.h" "wchar.h:wcstof" "WChar.wcstof" "implemented" "parses a prefix"
E "wchar.h" "wchar.h:wcstol" "WChar.wcstol" "implemented" "parses a prefix"
E "wchar.h" "wchar.h:wcstoul" "WChar.wcstoul" "implemented" "parses a prefix"
E "wchar.h" "wchar.h:wcstok" "WChar.wcstokNext" "partial" "explicit state object instead of the hidden static cursor"
E "wchar.h" "wchar.h:wprintf" "WChar.wprintf" "implemented" "writes to stdout"
E "wchar.h" "wchar.h:getwchar" "WChar.getwchar" "implemented" "reads stdin"
E "wchar.h" "wchar.h:putwchar" "WChar.putwchar" "implemented" "writes stdout"
E "wchar.h" "wchar.h:fgetwc" "WChar.fgetwc" "implemented" "reads stdin"
E "wchar.h" "wchar.h:fputwc" "WChar.fputwc" "implemented" "writes stdout"
E "wchar.h" "wchar.h:ungetwc" "WChar.ungetwc" "implemented" "pushback helper"
E "wchar.h" "wchar.h:wscanf" "WChar.wscanf" "implemented" "reads a line"
E "wchar.h" "wchar.h:mbrtowc" "Character.mbrtoc32" "partial" "UTF-8 byte decoding; no mbstate_t"
E "wchar.h" "wchar.h:wcrtomb" "Character.c32rtomb" "partial" "UTF-8 encoding; no mbstate_t"
E "wchar.h" "wchar.h:mbstate_t" "" "missing" "no conversion-state type"

# --- threads.h ------------------------------------------------------------
E "threads.h" "threads.h:thrd_t" "Thread.Thread" "implemented" "thread handle class"
E "threads.h" "threads.h:thrd_create" "Thread.startWithRunnable" "partial" "starts an isolated task; a capturing closure is not Send-safe"
E "threads.h" "threads.h:thrd_join" "Thread.join" "implemented" "waits for completion"
E "threads.h" "threads.h:thrd_detach" "Thread.detach" "implemented" "same operation"
E "threads.h" "threads.h:thrd_yield" "Thread.yield" "implemented" "same operation"
E "threads.h" "threads.h:thrd_sleep" "Thread.sleep" "implemented" "sleep for milliseconds"
E "threads.h" "threads.h:thrd_exit" "" "missing" "no thread-local exit"
E "threads.h" "threads.h:mtx_t" "Mutex.Mutex" "implemented" "mutex class"
E "threads.h" "threads.h:mtx_lock" "Mutex.lock" "implemented" "same operation"
E "threads.h" "threads.h:mtx_unlock" "Mutex.unlock" "implemented" "same operation"
E "threads.h" "threads.h:mtx_trylock" "Mutex.tryLock" "implemented" "same operation"
E "threads.h" "threads.h:mtx_timedlock" "Mutex.tryLockFor" "partial" "bounded wait instead of an absolute deadline"
E "threads.h" "threads.h:cnd_t" "ConditionVariable.ConditionVariable" "implemented" "condition variable class"
E "threads.h" "threads.h:cnd_wait" "ConditionVariable.wait" "implemented" "same operation"
E "threads.h" "threads.h:cnd_signal" "ConditionVariable.notifyOne" "implemented" "same operation"
E "threads.h" "threads.h:cnd_broadcast" "ConditionVariable.notifyAll" "implemented" "same operation"
E "threads.h" "threads.h:tss_t" "ThreadLocal.ThreadLocal" "implemented" "thread-local storage"
E "threads.h" "threads.h:tss_get" "ThreadLocal.get" "implemented" "same operation"
E "threads.h" "threads.h:tss_set" "ThreadLocal.set" "implemented" "same operation"
E "threads.h" "threads.h:once_flag" "OnceFlag.OnceFlag" "implemented" "one-time init flag"
E "threads.h" "threads.h:call_once" "OnceFlag.callOnce" "implemented" "same operation"

# --- POSIX: files and descriptors ------------------------------------------
E "POSIX files" "POSIX open" "File.open" "implemented" "path plus mode string"
E "POSIX files" "POSIX close" "File.close" "implemented" "same operation"
E "POSIX files" "POSIX read" "FileReader.read" "partial" "returns a string chunk; descriptors are not exposed"
E "POSIX files" "POSIX write" "FileWriter.write" "partial" "writes a string; descriptors are not exposed"
E "POSIX files" "POSIX lseek" "File.seek" "implemented" "position plus whence"
E "POSIX files" "POSIX stat" "Os.stat" "implemented" "stat_result-shaped map"
E "POSIX files" "POSIX lstat" "Os.lstat" "implemented" "same shape"
E "POSIX files" "POSIX fstat" "Path.fileSize" "partial" "size only; no fd-based stat"
E "POSIX files" "POSIX access" "Os.access" "implemented" "mode bits"
E "POSIX files" "POSIX chmod" "Os.chmod" "implemented" "mode bits"
E "POSIX files" "POSIX mkdir" "Os.mkdir" "implemented" "returns Result"
E "POSIX files" "POSIX rmdir" "Os.rmdir" "implemented" "returns Result"
E "POSIX files" "POSIX unlink" "Path.unlink" "implemented" "removes a file"
E "POSIX files" "POSIX rename" "Os.rename" "implemented" "returns Result"
E "POSIX files" "POSIX opendir" "Directory.Directory" "partial" "directory handle class; listing is the main use"
E "POSIX files" "POSIX readdir" "Directory.list" "implemented" "returns names"
E "POSIX files" "POSIX realpath" "Path.realPath" "implemented" "canonical path"
E "POSIX files" "POSIX umask" "Os.umask" "implemented" "same operation"
E "POSIX files" "POSIX chdir" "Os.chdir" "implemented" "same operation"
E "POSIX files" "POSIX getcwd" "Os.getcwd" "implemented" "same operation"
E "POSIX files" "POSIX symlink" "Os.symlink" "implemented" "returns Result"
E "POSIX files" "POSIX readlink" "Os.readlink" "implemented" "returns Result"
E "POSIX files" "POSIX link" "Os.link" "implemented" "hard link"
E "POSIX files" "POSIX truncate" "File.truncate" "implemented" "same operation"
E "POSIX files" "POSIX fsync" "File.flush" "partial" "flush only; no durability guarantee"
E "POSIX files" "POSIX dup" "" "missing" "file descriptors are not exposed"
E "POSIX files" "POSIX dup2" "" "missing" "file descriptors are not exposed"

# --- POSIX: mmap -----------------------------------------------------------
E "POSIX mmap" "POSIX mmap" "Mmap.Mmap" "partial" "file-backed mapping of a whole file; no address/length/protection args"
E "POSIX mmap" "POSIX munmap" "Mmap.close" "implemented" "releases the mapping"
E "POSIX mmap" "POSIX msync" "Mmap.flush" "implemented" "flushes the mapping"
E "POSIX mmap" "POSIX mprotect" "" "missing" "no protection control"

# --- POSIX: processes ------------------------------------------------------
E "POSIX processes" "POSIX fork" "Os.fork" "implemented" "same operation"
E "POSIX processes" "POSIX execv" "Os.execv" "implemented" "path plus argument list"
E "POSIX processes" "POSIX execve" "Os.execve" "implemented" "path, arguments, environment"
E "POSIX processes" "POSIX waitpid" "Os.waitpid" "partial" "returns a (pid, status) tuple instead of writing status"
E "POSIX processes" "POSIX getpid" "Os.getpid" "implemented" "same operation"
E "POSIX processes" "POSIX getppid" "Os.getppid" "implemented" "same operation"
E "POSIX processes" "POSIX _exit" "Os._exit" "implemented" "same operation"
E "POSIX processes" "POSIX kill" "Os.kill" "implemented" "sends a signal"
E "POSIX processes" "POSIX getuid" "Os.getuid" "implemented" "same operation"
E "POSIX processes" "POSIX getgid" "Os.getgid" "implemented" "same operation"
E "POSIX processes" "POSIX geteuid" "Os.geteuid" "implemented" "same operation"
E "POSIX processes" "POSIX getegid" "Os.getegid" "implemented" "same operation"
E "POSIX processes" "POSIX setuid" "Os.setuid" "implemented" "returns int status"
E "POSIX processes" "POSIX setgid" "Os.setgid" "implemented" "returns int status"
E "POSIX processes" "POSIX nice" "Os.nice" "implemented" "same operation"
E "POSIX processes" "POSIX system" "Os.system" "implemented" "spawns a shell command"
E "POSIX processes" "POSIX popen" "Os.popen" "partial" "runs the command and returns output; no FILE handle"
E "POSIX processes" "POSIX uname" "Os.uname" "implemented" "system identification"
E "POSIX processes" "POSIX getpgrp" "Os.getpgrp" "implemented" "same operation"
E "POSIX processes" "POSIX killpg" "Os.killpg" "implemented" "same operation"
E "POSIX processes" "POSIX chroot" "Os.chroot" "implemented" "same operation"

# --- POSIX: pipes ----------------------------------------------------------
E "POSIX pipes" "POSIX pipe" "Pipe.createPipe" "implemented" "in-process reader/writer pair"
E "POSIX pipes" "POSIX mkfifo" "Pipe.create" "partial" "named pipe addressed by name; platform support varies"
E "POSIX pipes" "POSIX popen" "Os.popen" "partial" "runs the command and returns output; no FILE handle"
E "POSIX pipes" "POSIX pclose" "" "missing" "no popen handle to close"

# --- POSIX: signals --------------------------------------------------------
E "POSIX signals" "POSIX signal" "Signal.signal" "implemented" "registers a handler"
E "POSIX signals" "POSIX raise" "Signal.raise" "implemented" "dispatches to the handler"
E "POSIX signals" "POSIX kill" "Os.kill" "implemented" "sends a signal"
E "POSIX signals" "POSIX sigaction" "" "missing" "no sigaction struct or syscall wrapper"
E "POSIX signals" "POSIX sigprocmask" "" "missing" "no signal mask control"
E "POSIX signals" "POSIX alarm" "" "missing" "no alarm timer"

# --- POSIX: sockets --------------------------------------------------------
E "POSIX sockets" "POSIX socket" "Socket.Socket" "implemented" "socket handle class"
E "POSIX sockets" "POSIX bind" "Socket.bind" "implemented" "host plus port"
E "POSIX sockets" "POSIX listen" "Socket.listen" "implemented" "backlog"
E "POSIX sockets" "POSIX accept" "Socket.accept" "implemented" "returns a connected socket"
E "POSIX sockets" "POSIX connect" "Socket.connect" "implemented" "host plus port"
E "POSIX sockets" "POSIX send" "Socket.send" "implemented" "returns the byte count"
E "POSIX sockets" "POSIX recv" "Socket.recv" "implemented" "reads up to a buffer size"
E "POSIX sockets" "POSIX close" "Socket.close" "implemented" "same operation"
E "POSIX sockets" "POSIX inet_pton" "Socket.inetPton" "implemented" "address conversion"
E "POSIX sockets" "POSIX inet_ntop" "Socket.inetNtop" "implemented" "address conversion"
E "POSIX sockets" "POSIX getaddrinfo" "Socket.getAddrInfo" "implemented" "returns address strings"
E "POSIX sockets" "POSIX gethostbyname" "Socket.getHostByName" "implemented" "returns an address"
E "POSIX sockets" "POSIX setsockopt" "Socket.setNoDelay" "partial" "specific option helpers instead of a generic setsockopt"
E "POSIX sockets" "POSIX shutdown" "" "missing" "no half-close"
E "POSIX sockets" "POSIX select" "Selectors.select" "implemented" "read/write/except lists"

# --- POSIX: termios --------------------------------------------------------
E "POSIX termios" "POSIX tcgetattr" "Termios.tcgetattr" "implemented" "returns a TermiosAttr"
E "POSIX termios" "POSIX tcsetattr" "Termios.tcsetattr" "implemented" "when plus attribute object"
E "POSIX termios" "POSIX tcsendbreak" "Termios.tcsendbreak" "implemented" "same operation"
E "POSIX termios" "POSIX tcdrain" "Termios.tcdrain" "implemented" "same operation"
E "POSIX termios" "POSIX tcflush" "Termios.tcflush" "implemented" "same operation"
E "POSIX termios" "POSIX tcflow" "Termios.tcflow" "implemented" "same operation"
E "POSIX termios" "POSIX tcgetpgrp" "Termios.tcgetpgrp" "implemented" "same operation"
E "POSIX termios" "POSIX tcsetpgrp" "Termios.tcsetpgrp" "implemented" "same operation"
E "POSIX termios" "POSIX cfmakeraw" "Tty.setraw" "implemented" "switches the terminal to raw mode"
E "POSIX termios" "POSIX cfgetispeed" "" "missing" "speed fields are read/written through TermiosAttr"

# --- POSIX: poll/select ----------------------------------------------------
E "POSIX poll" "POSIX poll" "Selectors.poll" "implemented" "registers fds and waits"
E "POSIX poll" "POSIX select" "Selectors.select" "implemented" "read/write/except lists"
E "POSIX poll" "POSIX epoll_create" "Selectors.createEpoll" "implemented" "epoll handle"
E "POSIX poll" "POSIX epoll_ctl" "Selectors.register" "partial" "register/unregister/modify instead of one ctl call"
E "POSIX poll" "POSIX epoll_wait" "Selectors.poll" "implemented" "returns (fd, event) pairs"
E "POSIX poll" "POSIX kqueue" "Selectors.createKqueue" "implemented" "kqueue handle"

# --- POSIX: dlopen ---------------------------------------------------------
E "POSIX dlopen" "POSIX dlopen" "Ctypes.CDLL_load" "implemented" "loads a shared library"
E "POSIX dlopen" "POSIX dlsym" "Ctypes.get" "implemented" "resolves a symbol"
E "POSIX dlopen" "POSIX dlclose" "Ctypes.close" "implemented" "unloads the library"
E "POSIX dlopen" "POSIX dlerror" "" "missing" "failures throw instead of setting a dlerror string"

# --- POSIX: mutexes and threads --------------------------------------------
E "POSIX mutexes" "POSIX pthread_mutex_init" "Mutex.Mutex" "implemented" "mutex class"
E "POSIX mutexes" "POSIX pthread_mutex_lock" "Mutex.lock" "implemented" "same operation"
E "POSIX mutexes" "POSIX pthread_mutex_unlock" "Mutex.unlock" "implemented" "same operation"
E "POSIX mutexes" "POSIX pthread_mutex_trylock" "Mutex.tryLock" "implemented" "same operation"
E "POSIX mutexes" "POSIX pthread_cond_wait" "ConditionVariable.wait" "implemented" "same operation"
E "POSIX mutexes" "POSIX pthread_cond_signal" "ConditionVariable.notifyOne" "implemented" "same operation"
E "POSIX mutexes" "POSIX pthread_cond_broadcast" "ConditionVariable.notifyAll" "implemented" "same operation"
E "POSIX mutexes" "POSIX pthread_create" "Thread.startWithRunnable" "partial" "starts an isolated task; a capturing closure is not Send-safe"
E "POSIX mutexes" "POSIX pthread_join" "Thread.join" "implemented" "same operation"
E "POSIX mutexes" "POSIX pthread_self" "Thread.currentId" "implemented" "current thread id"
E "POSIX mutexes" "POSIX pthread_key_create" "ThreadLocal.ThreadLocal" "implemented" "thread-local storage"
E "POSIX mutexes" "POSIX sem_init" "Semaphore.Semaphore" "implemented" "counting semaphore"
E "POSIX mutexes" "POSIX sem_wait" "Semaphore.acquire" "implemented" "same operation"
E "POSIX mutexes" "POSIX sem_post" "Semaphore.release" "implemented" "same operation"

# --- POSIX: clocks ---------------------------------------------------------
E "POSIX clocks" "POSIX clock_gettime" "Time.monotonic" "partial" "monotonic clock only; no clockid selection"
E "POSIX clocks" "POSIX clock_settime" "" "missing" "the clock is not settable"
E "POSIX clocks" "POSIX gettimeofday" "Time.epochSeconds" "partial" "returns double seconds, not timeval"
E "POSIX clocks" "POSIX nanosleep" "Time.sleepSeconds" "implemented" "sleep for a duration"
E "POSIX clocks" "POSIX sleep" "Time.sleepSeconds" "implemented" "sleep for a duration"
E "POSIX clocks" "POSIX usleep" "Time.sleepSeconds" "partial" "takes seconds as a double, not microseconds"
E "POSIX clocks" "POSIX time" "Time.epochSeconds" "partial" "returns double seconds, not time_t"

# --- POSIX: environment ----------------------------------------------------
E "POSIX environment" "POSIX getenv" "Os.getEnv" "implemented" "same operation"
E "POSIX environment" "POSIX setenv" "Os.setEnv" "implemented" "same operation"
E "POSIX environment" "POSIX unsetenv" "Os.unsetEnv" "implemented" "same operation"
E "POSIX environment" "POSIX environ" "Os.environ" "implemented" "raw environment string"
E "POSIX environment" "POSIX clearenv" "" "missing" "no whole-environment clear"
E "POSIX environment" "POSIX putenv" "" "missing" "setEnv covers the use"

# --- POSIX: resource limits ------------------------------------------------
E "POSIX rlimits" "POSIX getrlimit" "Resource.getrlimit" "implemented" "returns an Rlimit"
E "POSIX rlimits" "POSIX setrlimit" "Resource.setrlimit" "implemented" "soft and hard limits"
E "POSIX rlimits" "POSIX getrusage" "Resource.getrusage" "implemented" "returns a Rusage"
E "POSIX rlimits" "POSIX RLIMIT_NOFILE" "Resource.RLIMIT_NOFILE" "implemented" "constant"

# ---------------------------------------------------------------------------
# Resolve entries
# ---------------------------------------------------------------------------

$categoryOrder = [System.Collections.Generic.List[string]]::new()
$categoryStats = @{}
$statusCounts = [ordered]@{ implemented = 0; partial = 0; missing = 0 }
$resolvedEntries = [System.Collections.Generic.List[object]]::new()

foreach ($entry in $cEntries) {
    $status = $entry.status
    $file = ""
    $reason = $entry.reason
    if ([string]::IsNullOrEmpty($entry.target)) {
        $status = "missing"
    } elseif ($declarations.ContainsKey($entry.target)) {
        $file = $declarations[$entry.target]
    } else {
        $status = "missing"
        $reason = "target '$($entry.target)' has no public declaration under lib/tt"
    }

    $titrate = ""
    if (-not [string]::IsNullOrEmpty($file)) {
        $relative = $file.Substring("lib/tt/".Length)
        $module = "tt::" + $relative.Substring(0, $relative.Length - 3).Replace("/", "::")
        $declName = $entry.target.Substring($entry.target.LastIndexOf('.') + 1)
        $titrate = "$module.$declName"
    }

    if (-not $categoryStats.ContainsKey($entry.category)) {
        $categoryOrder.Add($entry.category)
        $categoryStats[$entry.category] = [ordered]@{
            id = $entry.category; compared = 0; implemented = 0; partial = 0; missing = 0
        }
    }
    $stat = $categoryStats[$entry.category]
    $stat.compared++
    $stat[$status]++
    $statusCounts[$status]++

    $resolvedEntries.Add([ordered]@{
        category  = $entry.category
        reference = $entry.reference
        titrate   = $titrate
        status    = $status
        file      = $file
        reason    = $reason
    })
}

$categories = [System.Collections.Generic.List[object]]::new()
foreach ($id in $categoryOrder) {
    $categories.Add($categoryStats[$id])
}

$report = [ordered]@{
    schemaVersion = 1
    generated     = "scripts/gen-c-coverage.ps1"
    source        = "C17/C23 standard library headers plus the POSIX/system facilities the stdlib claims"
    scope         = "Curated subset: only APIs that were actually compared against lib/tt. Not a full C or POSIX surface audit."
    disclaimer    = "Source-presence comparison with per-entry semantic notes. 'implemented' does not imply tests, backend parity, or byte-for-byte C equivalence; 'partial' and 'missing' name the difference."
    summary       = [ordered]@{
        categories  = $categories.Count
        compared    = $resolvedEntries.Count
        implemented = $statusCounts["implemented"]
        partial     = $statusCounts["partial"]
        missing     = $statusCounts["missing"]
    }
    categories    = $categories
    entries       = $resolvedEntries
}

$json = $report | ConvertTo-Json -Depth 6
[System.IO.File]::WriteAllText($outputPath, $json + "`n", [System.Text.UTF8Encoding]::new($false))

Write-Host "Wrote $outputPath"
Write-Host "  categories:        $($categories.Count)"
Write-Host "  compared entries:  $($resolvedEntries.Count)"
Write-Host "  implemented:       $($statusCounts["implemented"])"
Write-Host "  partial:           $($statusCounts["partial"])"
Write-Host "  missing:           $($statusCounts["missing"])"
foreach ($id in $categoryOrder) {
    $stat = $categoryStats[$id]
    Write-Host ("  {0,-22} compared={1,-4} implemented={2,-4} partial={3,-3} missing={4}" -f $id, $stat.compared, $stat.implemented, $stat.partial, $stat.missing)
}
