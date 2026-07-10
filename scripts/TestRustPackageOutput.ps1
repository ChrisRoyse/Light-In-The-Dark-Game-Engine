function Get-RustTestExecutionCount {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Path
    )

    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        throw "Rust test stdout log is missing: $Path"
    }
    [long]$count = 0
    foreach ($line in Get-Content -LiteralPath $Path) {
        $match = [regex]::Match($line, '^\s*running\s+(\d+)\s+tests?\s*$')
        if ($match.Success) {
            $count += [long]::Parse($match.Groups[1].Value, [Globalization.CultureInfo]::InvariantCulture)
        }
    }
    return $count
}
