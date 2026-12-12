# Build the program; when the build succeeds, sync it to GitHub.
param([string]$Message)
Set-Location -LiteralPath $PSScriptRoot
cargo build @args
if ($LASTEXITCODE -ne 0) { Write-Output 'Build failed; nothing synced.'; exit $LASTEXITCODE }
# The copy MCP clients run (see README, Control over MCP).
& "$PSScriptRoot/install.ps1"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
if ($Message) { & "$PSScriptRoot/sync.ps1" -Message $Message } else { & "$PSScriptRoot/sync.ps1" }
