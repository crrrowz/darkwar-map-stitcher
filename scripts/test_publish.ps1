<#
.SYNOPSIS
    Synthetic end-to-end tests for scripts/publish-map.ps1 (auto mode, -OutputDir, backups, -WhatIf, -Push).
#>
Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
$scriptPath = Join-Path $PSScriptRoot "publish-map.ps1"

$base = Join-Path $env:TEMP ("mapstitch-pubtest-" + [Guid]::NewGuid().ToString("N").Substring(0, 8))
$repo = Join-Path $base "repo"
$bareRemote = Join-Path $base "remote.git"
$wtRoot = Join-Path $base "wt"
$outputRoot = Join-Path $repo "output"
New-Item -ItemType Directory -Force -Path $repo, $wtRoot, $outputRoot | Out-Null

function New-FakeCapture {
    param(
        [string]$FolderName,
        [string]$Level = "L1",
        [string]$Date = "2026-12-05",
        [int]$Size = 512,
        [switch]$NoPyramid,
        [switch]$NoManifest
    )
    $dir = Join-Path $outputRoot $FolderName
    New-Item -ItemType Directory -Force -Path (Join-Path $dir "tiles") | Out-Null
    [byte[]](0x42,0x4D,0x00,0x00) | Set-Content (Join-Path $dir "tiles\r000_c000.bmp") -Encoding Byte

    if (-not $NoManifest) {
        "{`"date`":`"$Date`",`"level`":`"$Level`",`"cropSize`":{`"width`":600,`"height`":800},`"tiles`":[],`"links`":[]}" |
            Set-Content (Join-Path $dir "manifest.json") -Encoding UTF8
    }

    if (-not $NoPyramid) {
        New-Item -ItemType Directory -Force -Path (Join-Path $dir "map_files\0") | Out-Null
        "<?xml version=`"1.0`" encoding=`"UTF-8`"?><Image xmlns=`"http://schemas.microsoft.com/deepzoom/2008`" Format=`"jpg`" Overlap=`"0`" TileSize=`"256`"><Size Width=`"$Size`" Height=`"$Size`"/></Image>" |
            Set-Content (Join-Path $dir "map.dzi") -Encoding UTF8
        "{`"date`":`"$Date`",`"tileCount`":2,`"layers`":[{`"level`":`"$Level`",`"tilesUrl`":`"map_files/`",`"format`":`"jpg`",`"tileSize`":256,`"overlap`":0,`"width`":$Size,`"height`":$Size}]}" |
            Set-Content (Join-Path $dir "viewer.json") -Encoding UTF8
        [byte[]](0xFF,0xD8,0xFF,0xD9) | Set-Content (Join-Path $dir "map_files\0\0_0.jpg") -Encoding Byte
        [byte[]](0xFF,0xD8,0xFF,0xD9) | Set-Content (Join-Path $dir "map_files\0\1_0.jpg") -Encoding Byte
    }
    return $dir
}

function Assert-True {
    param([bool]$Condition, [string]$Message)
    if (-not $Condition) {
        throw "ASSERTION FAILED: $Message"
    }
}

try {
    & git init --bare $bareRemote | Out-Null
    & git init -b main $repo | Out-Null
    & git -C $repo config user.name "Test Runner"
    & git -C $repo config user.email "test@example.com"
    & git -C $repo remote add origin $bareRemote
    Copy-Item -LiteralPath (Join-Path $repoRoot "site") -Destination (Join-Path $repo "site") -Recurse -Force
    & git -C $repo add -A | Out-Null
    & git -C $repo commit -m "Initial site" | Out-Null

    # Noise folders that MUST be ignored
    New-FakeCapture -FolderName "debug" -Level "L1" -Date "2026-12-09" -Size 9999 | Out-Null
    New-FakeCapture -FolderName "real-20261204-153948_L2-20261204-221617" -Level "L2" -Date "2026-12-09" -Size 9999 | Out-Null
    New-FakeCapture -FolderName "synthetic-20261204-135059" -Level "L1" -Date "2026-12-09" -Size 9999 | Out-Null

    # 3 finished L1 folders + 1 unfinished (newer date, no pyramid)
    New-FakeCapture -FolderName "20261201-080000_L1" -Level "L1" -Date "2026-12-01" -Size 400 | Out-Null
    New-FakeCapture -FolderName "20261203-100000_L1" -Level "L1" -Date "2026-12-03" -Size 600 | Out-Null
    New-FakeCapture -FolderName "20261205-004046_L1" -Level "L1" -Date "2026-12-05" -Size 800 | Out-Null
    New-FakeCapture -FolderName "20261206-010000_L1" -Level "L1" -Date "2026-12-06" -NoPyramid | Out-Null

    # 2 finished L2 folders -> both L1 and L2 newer on first publish
    New-FakeCapture -FolderName "20261202-090000_L2" -Level "L2" -Date "2026-12-02" -Size 1200 | Out-Null
    New-FakeCapture -FolderName "20261205-004313_L2" -Level "L2" -Date "2026-12-05" -Size 1600 | Out-Null

    Write-Host "=== Case 1: Auto mode picks newest of 3 L1 + newest L2, skips unfinished/noise -> ONE commit ==="
    & $scriptPath -RepoRoot $repo -OutputRoot $outputRoot -TempWorktreeRoot $wtRoot -Push
    $commitCount1 = [int](& git -C $repo rev-list --count gh-pages)
    $tree1 = & git -C $repo ls-tree -r --name-only gh-pages
    $idx1 = (& git -C $repo show "gh-pages:maps/index.json" | Out-String) | ConvertFrom-Json
    $remoteSha = (& git -C $bareRemote rev-parse gh-pages).Trim()
    $localSha = (& git -C $repo rev-parse gh-pages).Trim()
    Assert-True ($commitCount1 -eq 1) "Expected 1 orphan commit, got $commitCount1"
    Assert-True (-not ($tree1 -match "\.bmp$")) "BMP leaked into gh-pages"
    Assert-True ($idx1.levels.L1.captureId -eq "20261205-004046_L1") "Expected newest L1 20261205-004046_L1, got $($idx1.levels.L1.captureId)"
    Assert-True ($idx1.levels.L2.captureId -eq "20261205-004313_L2") "Expected newest L2 20261205-004313_L2, got $($idx1.levels.L2.captureId)"
    Assert-True ($remoteSha -eq $localSha) "Expected -Push to update remote gh-pages"
    Write-Host "PASS Case 1 (newest L1 & L2 published in 1 commit + pushed, unfinished/debug/real-* ignored)"

    Write-Host "=== Case 2: Older L2 skipped, newer L1 published -> old L1 moved to backup ==="
    # Replace local L2 folders with strictly older L2 (20261201-090000_L2 < published 20261205-004313_L2)
    $l2NewestDir = Join-Path $outputRoot "20261205-004313_L2"
    if ($l2NewestDir.StartsWith($outputRoot, [StringComparison]::OrdinalIgnoreCase)) {
        Remove-Item -LiteralPath $l2NewestDir -Recurse -Force
    }
    New-FakeCapture -FolderName "20261201-090000_L2" -Level "L2" -Date "2026-12-01" -Size 1000 | Out-Null
    New-FakeCapture -FolderName "20261205-120000_L1" -Level "L1" -Date "2026-12-05" -Size 1024 | Out-Null
    & $scriptPath -RepoRoot $repo -OutputRoot $outputRoot -TempWorktreeRoot $wtRoot
    $commitCount2 = [int](& git -C $repo rev-list --count gh-pages)
    $idx2 = (& git -C $repo show "gh-pages:maps/index.json" | Out-String) | ConvertFrom-Json
    $backupL1 = Join-Path $repo "backups\maps\L1\20261205-004046_L1"
    Assert-True ($commitCount2 -eq 1) "Expected 1 orphan commit after update"
    Assert-True ($idx2.levels.L1.captureId -eq "20261205-120000_L1") "Expected L1 updated to 20261205-120000_L1"
    Assert-True ($idx2.levels.L2.captureId -eq "20261205-004313_L2") "Expected published L2 untouched (older local L2 skipped)"
    Assert-True (Test-Path -LiteralPath (Join-Path $backupL1 "map.dzi")) "Expected old L1 backed up"
    Write-Host "PASS Case 2 (older L2 skipped; newer L1 published; old L1 moved to backup)"

    Write-Host "=== Case 3: Re-running auto mode when nothing is newer skips publish ==="
    $shaBeforeNoop = (& git -C $repo rev-parse gh-pages).Trim()
    & $scriptPath -RepoRoot $repo -OutputRoot $outputRoot -TempWorktreeRoot $wtRoot
    $shaAfterNoop = (& git -C $repo rev-parse gh-pages).Trim()
    Assert-True ($shaBeforeNoop -eq $shaAfterNoop) "Expected gh-pages SHA unchanged when up to date"
    Write-Host "PASS Case 3 (already up to date -> no commit)"

    Write-Host "=== Case 4: -WhatIf changes nothing (even with newer capture + expired backup) ==="
    (Get-Item -LiteralPath $backupL1).LastWriteTime = (Get-Date).AddDays(-5)
    New-FakeCapture -FolderName "20261205-150000_L2" -Level "L2" -Date "2026-12-05" -Size 2048 | Out-Null
    $shaBeforeWhatIf = (& git -C $repo rev-parse gh-pages).Trim()
    & $scriptPath -RepoRoot $repo -OutputRoot $outputRoot -TempWorktreeRoot $wtRoot -WhatIf
    $shaAfterWhatIf = (& git -C $repo rev-parse gh-pages).Trim()
    Assert-True ($shaBeforeWhatIf -eq $shaAfterWhatIf) "Expected -WhatIf to leave gh-pages unchanged"
    Assert-True (Test-Path -LiteralPath $backupL1) "Expected -WhatIf NOT to delete expired backup"
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $repo "backups\maps\L2\20261205-004313_L2"))) "Expected -WhatIf NOT to create L2 backup"
    Write-Host "PASS Case 4 (-WhatIf changed nothing)"

    Write-Host "=== Case 5: Expired (>3 days) backup pruned + -OutputDir manual pick works ==="
    $manualDir = New-FakeCapture -FolderName "20261204-200000_L1" -Level "L1" -Date "2026-12-04" -Size 900 -NoManifest
    & $scriptPath -OutputDir $manualDir -RepoRoot $repo -TempWorktreeRoot $wtRoot
    $idx5 = (& git -C $repo show "gh-pages:maps/index.json" | Out-String) | ConvertFrom-Json
    Assert-True ($idx5.levels.L1.captureId -eq "20261204-200000_L1") "Expected manual -OutputDir to publish selected L1"
    Assert-True (-not (Test-Path -LiteralPath $backupL1)) "Expected 5-day-old backup to be deleted"
    Assert-True (Test-Path -LiteralPath (Join-Path $repo "backups\maps\L1\20261205-120000_L1")) "Expected fresh backup kept"
    Write-Host "PASS Case 5 (expired backup deleted + manual -OutputDir works)"

    Write-Host ""
    Write-Host "ALL PUBLISH TESTS PASSED (5/5)"
} finally {
    $resolvedBase = (Resolve-Path -LiteralPath $base).Path
    if ($resolvedBase.StartsWith([IO.Path]::GetFullPath($env:TEMP), [StringComparison]::OrdinalIgnoreCase)) {
        Remove-Item -LiteralPath $resolvedBase -Recurse -Force
    }
}
