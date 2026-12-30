param(
    [Parameter(Mandatory)][string]$Tag,
    [Parameter(Mandatory)][string]$Binary,
    [string]$OutputDirectory = 'dist'
)

$ErrorActionPreference = 'Stop'
if ($Tag -cnotmatch '^v[0-9]+\.[0-9]+\.[0-9]+$') { throw 'Invalid release tag' }
if ((Get-Item -LiteralPath $Binary).Length -le 0) { throw 'Missing executable' }
$folder = New-Item -ItemType Directory -Path $OutputDirectory -Force
$exe = Join-Path $folder.FullName 'nginx-tool.exe'
$zip = Join-Path $folder.FullName "nginx-tool-$Tag-windows-x64.zip"
Copy-Item -LiteralPath $Binary -Destination $exe
$readme = Join-Path (Split-Path -Parent $PSScriptRoot) 'README.md'
Compress-Archive -LiteralPath $exe, $readme -DestinationPath $zip -CompressionLevel Optimal
$checksums = foreach ($file in @($exe, $zip)) {
    $hash = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $(Split-Path -Leaf $file)"
}
[IO.File]::WriteAllText((Join-Path $folder.FullName 'SHA256SUMS.txt'), ($checksums -join "`n") + "`n", [Text.UTF8Encoding]::new($false))
