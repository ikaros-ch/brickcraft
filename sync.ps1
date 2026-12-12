# Stage, commit and push this program to GitHub so the repository matches the folder.
# Never force-pushes. Refuses to commit anything that looks like a token or private key.
param([string]$Message = "Sync $(Get-Date -Format 'yyyy-MM-dd HH:mm')")

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location -LiteralPath $PSScriptRoot

git add -A
$staged = git diff --cached --name-only
if ($staged) {
    # Only look at added lines; the patterns below can't match their own text.
    $added = git diff --cached -U0 | Where-Object { $_ -like '+*' -and $_ -notlike '+++*' }
    $secret = $added | Select-String -Pattern @(
        'ghp_[A-Za-z0-9]{20,}', 'gho_[A-Za-z0-9]{20,}', 'ghs_[A-Za-z0-9]{20,}',
        'github_pat_[A-Za-z0-9_]{20,}', 'AKIA[0-9A-Z]{16}', 'sk-[A-Za-z0-9]{20,}',
        'xox[bp]-[A-Za-z0-9-]{10,}', '-----BEGIN [A-Z ]*PRIVATE KEY-----'
    )
    if ($secret) {
        git reset -q
        Write-Error "Possible secret in the changes; nothing was committed:`n$($secret -join "`n")"
    }
    git commit -q -m $Message
    Write-Output "Committed $(@($staged).Count) file(s): $Message"
} else {
    Write-Output 'No changes to commit.'
}
git push -q origin main
Write-Output "Pushed to $(git remote get-url origin)"
