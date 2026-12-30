param([Parameter(Mandatory)][string]$Tag)

$ErrorActionPreference = 'Stop'
if ($Tag -cnotmatch '^v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$') {
    throw "Expected a stable vX.Y.Z tag. Received $Tag"
}
$root = Split-Path -Parent $PSScriptRoot
$manifest = Join-Path $root 'Cargo.toml'
$metadata = cargo metadata --locked --no-deps --format-version 1 --manifest-path $manifest | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'Cargo metadata failed' }
$package = $metadata.packages | Where-Object name -eq 'nginx-tool'
if ($Tag -cne "v$($package.version)") { throw "Tag does not match Cargo.toml ($($package.version))" }
$lock = Get-Content -Raw -LiteralPath (Join-Path $root 'Cargo.lock')
$version = [regex]::Escape($package.version)
if ($lock -cnotmatch "(?m)^name = `"nginx-tool`"\r?\nversion = `"$version`"\r?$") {
    throw 'Update the root package in Cargo.lock'
}
$sections = (Get-Content -Raw -Encoding utf8 -LiteralPath (Join-Path $root 'CHANGELOG.md')) -split '(?m)(?=^## )'
$notes = @($sections | Where-Object { ($_.Split("`n")[0].Trim()) -ceq "## $Tag" })
if ($notes.Count -ne 1) { throw "Expected one CHANGELOG section for $Tag" }
$body = $notes[0].Substring("## $Tag".Length).Trim()
if (-not $body) { throw 'Empty release notes' }
$body
