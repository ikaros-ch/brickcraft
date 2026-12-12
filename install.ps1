# Builds the release program and copies it to %LOCALAPPDATA%\BrickCraft\brickcraft.exe.
# Register that copy with MCP clients, never target\debug or target\release: a running MCP
# server locks its exe, and a locked exe in target\ breaks the next build.
Set-Location -LiteralPath $PSScriptRoot
cargo build --release --target-dir target/rel
if ($LASTEXITCODE -ne 0) { Write-Output 'Build failed; nothing installed.'; exit $LASTEXITCODE }
$dir = Join-Path $env:LOCALAPPDATA 'BrickCraft'
New-Item -ItemType Directory -Force $dir | Out-Null
$dest = Join-Path $dir 'brickcraft.exe'
if (Test-Path $dest) {
    # A running copy (an MCP server, an open window) can't be overwritten, but it can be renamed.
    try { Remove-Item $dest -ErrorAction Stop }
    catch { Rename-Item $dest ("brickcraft-old-{0:yyyyMMdd-HHmmss}.exe" -f (Get-Date)) }
}
Copy-Item 'target/rel/release/brickcraft.exe' $dest
Get-ChildItem $dir -Filter 'brickcraft-old-*.exe' | ForEach-Object { try { Remove-Item $_.FullName -ErrorAction Stop } catch {} }
Write-Output "Installed $dest"
