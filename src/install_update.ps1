$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$root = (Get-Location).ProviderPath
$stage = [IO.Path]::GetFullPath($env:CIALLO_STAGE)
if ([IO.Path]::GetDirectoryName($stage) -ne $root -or [IO.Path]::GetFileName($stage) -notmatch '^\.update-\d+-\d+$') { throw 'Invalid staging path' }
$zip = Join-Path $stage 'package.zip'
if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $env:CIALLO_HASH) { throw 'Checksum mismatch' }
Add-Type -AssemblyName System.IO.Compression.FileSystem
$unpacked = Join-Path $stage 'unpacked'
[IO.Compression.ZipFile]::ExtractToDirectory($zip, $unpacked)
$bundle = Join-Path $unpacked 'Ciallo'
$parts = @('runtime', 'builtin-plugins', 'reader_runtime.py', 'Ciallo.exe')
foreach ($name in @('Ciallo.exe','runtime\python.exe','runtime\pythonw.exe','reader_runtime.py','builtin-plugins\codex-quota\app.py')) {
    if (![IO.File]::Exists((Join-Path $bundle $name))) { throw 'Incomplete package' }
}
$backup = New-Item -ItemType Directory -Path (Join-Path $stage 'previous')
$owner = Get-Process -Id ([int]$env:CIALLO_OWNER)
[Console]::WriteLine('READY')
if (!$owner.WaitForExit(60000)) { exit 2 }
$installed = @()
$saved = @()
$exe = Join-Path $root 'Ciallo.exe'
try {
    foreach ($name in $parts) {
        $dest = Join-Path $root $name
        if (Test-Path -LiteralPath $dest) {
            for ($i=0; ; $i++) {
                try { Move-Item -LiteralPath $dest -Destination $backup.FullName; break }
                catch { if ($i -ge 30) { throw }; Start-Sleep -Milliseconds 300 }
            }
            $saved += $name
        }
        Move-Item -LiteralPath (Join-Path $bundle $name) -Destination $root
        $installed += $name
    }
    $app = Start-Process -FilePath $exe -WorkingDirectory $root -PassThru
    if ($app.WaitForExit(2500)) { throw 'New version exited during startup' }
} catch {
    foreach ($name in $installed) { Move-Item -LiteralPath (Join-Path $root $name) -Destination $bundle }
    foreach ($name in $saved) { Move-Item -LiteralPath (Join-Path $backup.FullName $name) -Destination $root }
    Start-Process -FilePath $exe -WorkingDirectory $root
    (New-Object -ComObject WScript.Shell).Popup('Ciallo update failed. Previous version restored.', 15, 'Ciallo', 48) | Out-Null
    exit 1
}
Remove-Item -LiteralPath $stage -Recurse -Force
