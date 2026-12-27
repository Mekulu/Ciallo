[CmdletBinding()]
param([string]$PythonZip, [switch]$Offline)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$env:CIALLO_DISTRIBUTION = '1'
$flags = @("--remap-path-prefix=$PSScriptRoot=/ciallo")
if ($env:USERPROFILE) { $flags += "--remap-path-prefix=$env:USERPROFILE=/builder" }
if ($env:CARGO_HOME) { $flags += "--remap-path-prefix=$env:CARGO_HOME=/cargo" }
$env:CARGO_ENCODED_RUSTFLAGS = (@($env:CARGO_ENCODED_RUSTFLAGS) + $flags | Where-Object { $_ }) -join ([char]31)
$target = if ($env:CARGO_TARGET_DIR) { [IO.Path]::GetFullPath($env:CARGO_TARGET_DIR) } else { Join-Path $PSScriptRoot 'target' }
$bundle = Join-Path $target 'Ciallo'
$build = @('build', '--release', '--locked', '--target-dir', $target)
if ($Offline) { $build += '--offline' }
if (!$PythonZip) {
    $PythonZip = Join-Path $target 'python-3.13.13-embed-amd64.zip'
    if (!(Test-Path -LiteralPath $PythonZip)) {
        if ($Offline) { throw 'Specify -PythonZip with the 3.13.13 embeddable x64 archive.' }
        New-Item -ItemType Directory -Force $target | Out-Null
        Invoke-WebRequest -UseBasicParsing 'https://www.python.org/ftp/python/3.13.13/python-3.13.13-embed-amd64.zip' -OutFile $PythonZip
    }
}
if ((Get-FileHash -LiteralPath $PythonZip -Algorithm SHA256).Hash -ne '8766A8775746235E23CF5AEE5027AB1060BB981D93110577ADCF3508AA0CBD55') {
    throw 'Python archive verification failed.'
}
cargo @build --bin Ciallo
if ($LASTEXITCODE) { throw 'Ciallo build failed.' }
foreach ($manifest in 'builtin-plugins/device-battery/bluetooth/Cargo.toml','builtin-plugins/netease-lyrics/reader/Cargo.toml') {
    cargo @build --manifest-path $manifest
    if ($LASTEXITCODE) { throw "Reader build failed ($manifest)" }
}
if (Test-Path -LiteralPath $bundle) { $bundle = Join-Path $target ('Ciallo-' + [guid]::NewGuid().ToString('N')) }
New-Item -ItemType Directory -Path $bundle | Out-Null
Expand-Archive -LiteralPath $PythonZip -DestinationPath "$bundle/runtime"
Copy-Item runtime/python313._pth "$bundle/runtime" -Force
Copy-Item "$target/release/Ciallo.exe", 'reader_runtime.py','LICENSE','README.md','THIRD_PARTY_NOTICES.md','distribution/USER_PLUGINS.md' -Destination $bundle
foreach ($name in 'device-battery','netease-lyrics','qqmusic-lyrics','codex-quota','download-activity') {
    $dest = Join-Path $bundle "builtin-plugins/$name"
    New-Item -ItemType Directory -Path $dest -Force | Out-Null
    Get-ChildItem "builtin-plugins/$name" -File | Where-Object Extension -in '.py','.txt' | Copy-Item -Destination $dest
}
Copy-Item builtin-plugins/qqmusic-lyrics/reader "$bundle/builtin-plugins/qqmusic-lyrics/" -Recurse
Copy-Item builtin-plugins/download-activity/browser-extension "$bundle/builtin-plugins/download-activity/" -Recurse
Copy-Item "$target/release/bluetooth-battery-reader.exe" "$bundle/builtin-plugins/device-battery/"
Copy-Item "$target/release/netease-lyrics-reader.exe" "$bundle/builtin-plugins/netease-lyrics/"
New-Item -ItemType Directory -Path "$bundle/Licenses" | Out-Null
Copy-Item LICENSE-WAKUWAKU $bundle
Copy-Item assets/weather/LICENSE.txt "$bundle/Licenses/ChinaGeoJson.txt"
New-Item -ItemType Directory -Force -Path "$bundle/assets/icons","$bundle/docs" | Out-Null
Copy-Item assets/icons/ciallo.svg "$bundle/assets/icons/" -Force
Copy-Item docs/images "$bundle/docs/images" -Recurse
Copy-Item assets/fonts/*.txt, assets/icons/*.txt "$bundle/Licenses/"
Write-Output "Ready: $bundle"

