# Find classes with multiple init declarations in the same class body.
# Parses .tr files by tracking brace depth to identify class boundaries.
$ErrorActionPreference = 'SilentlyContinue'

function Get-ClassInitCounts {
    param([string]$Path)
    $lines = Get-Content $Path
    $results = @()
    $inClass = $false
    $className = ''
    $classDepth = -1
    $depth = 0
    $initLines = @()
    foreach ($line in $lines) {
        # Detect class declaration
        if ($line -match '^\s*(public\s+|private\s+)?class\s+(\w+)') {
            if (-not $inClass) {
                $className = $Matches[2]
                $inClass = $true
                $initLines = @()
                # Find the brace depth at class declaration
                # The opening brace may be on the same line
            }
        }
        # Count braces
        $opens = ([regex]::Matches($line, '\{')).Count
        $closes = ([regex]::Matches($line, '\}')).Count
        if ($inClass -and $depth -eq -1 -and $line -match '\{') {
            $classDepth = $depth
            $depth = 1
            continue
        }
        $depth += $opens - $closes
        # Track init declarations within the class
        if ($inClass -and $line -match '^\s*public\s+fn\s+init\s*\(') {
            $initLines += $line
        }
        if ($inClass -and $depth -le 0) {
            # Class body ended
            if ($initLines.Count -gt 1) {
                $results += [PSCustomObject]@{
                    File = $Path
                    Class = $className
                    InitCount = $initLines.Count
                }
            }
            $inClass = $false
            $className = ''
            $initLines = @()
            $depth = 0
        }
    }
    return $results
}

# Walk all .tr files
$allResults = @()
Get-ChildItem -Path lib\tt -Recurse -Filter *.tr | ForEach-Object {
    $allResults += Get-ClassInitCounts -Path $_.FullName
}

# Print results
if ($allResults.Count -eq 0) {
    Write-Host "No classes with multiple inits found."
} else {
    Write-Host "Classes with multiple init declarations:"
    $allResults | ForEach-Object {
        Write-Host ("{0} :: {1} ({2} inits)" -f $_.File, $_.Class, $_.InitCount)
    }
    Write-Host ""
    Write-Host ("Total: {0} classes with multiple inits" -f $allResults.Count)
}
