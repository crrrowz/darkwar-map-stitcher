<#
.SYNOPSIS
    Publishes the latest L1 or L2 deep-zoom map onto a single-commit orphan gh-pages branch.

.DESCRIPTION
    Rebuilds the orphan `gh-pages` branch from scratch with one commit containing:
      - the static viewer files from `site/`
      - any already-published maps for other zoom levels from the previous `gh-pages`
      - the newly published level's JPEG pyramid (`map.dzi`, `viewer.json`, `map_files/**/*.jpg` — no BMPs)
      - an updated `maps/index.json` (level, captureId, date, size, tiles)

    The previously published map for the same level is moved into local `backups\maps\<level>\<old_capture_id>\`
    (git-ignored) and backups older than `-KeepDays` (default 3) are deleted safely.
    Supports `-WhatIf` to preview every change without touching files or git branches.
    Never pushes automatically; prints the exact force-push command for the owner.

.EXAMPLE
    .\scripts\publish-map.ps1 -OutputDir "output\20261205-013000_L2"
    .\scripts\publish-map.ps1 -OutputDir "output\20261205-010000_L1" -KeepDays 3 -WhatIf
#>
[CmdletBinding(SupportsShouldProcess = $true)]
param(
    [Parameter(Mandatory = $true)]
    [string]$OutputDir,

    [ValidateSet("L1", "L2")]
    [string]$Level,

    [string]$Date,

    [int]$KeepDays = 3,

    [string]$Branch = "gh-pages",

    [string]$RepoRoot,

    [string]$TempWorktreeRoot
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

if (-not $RepoRoot) {
    $RepoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
} else {
    $RepoRoot = (Resolve-Path -LiteralPath $RepoRoot).Path
}

if (-not $TempWorktreeRoot) {
    $parent = Split-Path -Parent $RepoRoot
    if ((Split-Path -Leaf $parent) -like "*-wt") {
        $TempWorktreeRoot = $parent
    } else {
        $TempWorktreeRoot = Join-Path $parent ((Split-Path -Leaf $RepoRoot) + "-wt")
    }
}

$siteSourceDir = Join-Path $RepoRoot "site"
if (-not (Test-Path -LiteralPath $siteSourceDir -PathType Container)) {
    throw "Missing site/ directory in $RepoRoot"
}

$resolvedOutput = (Resolve-Path -LiteralPath $OutputDir).Path
if (-not (Test-Path -LiteralPath $resolvedOutput -PathType Container)) {
    throw "Output folder not found: $OutputDir"
}

$captureId = Split-Path -Leaf $resolvedOutput
$dziPath = Join-Path $resolvedOutput "map.dzi"
$mapFilesPath = Join-Path $resolvedOutput "map_files"
$viewerJsonPath = Join-Path $resolvedOutput "viewer.json"
$manifestJsonPath = Join-Path $resolvedOutput "manifest.json"

if (-not (Test-Path -LiteralPath $dziPath -PathType Leaf)) {
    throw "Missing map.dzi in $resolvedOutput"
}
if (-not (Test-Path -LiteralPath $mapFilesPath -PathType Container)) {
    throw "Missing map_files directory in $resolvedOutput"
}

$viewerData = if (Test-Path -LiteralPath $viewerJsonPath -PathType Leaf) {
    Get-Content -LiteralPath $viewerJsonPath -Raw -Encoding UTF8 | ConvertFrom-Json
} else {
    $null
}
$manifestData = if (Test-Path -LiteralPath $manifestJsonPath -PathType Leaf) {
    Get-Content -LiteralPath $manifestJsonPath -Raw -Encoding UTF8 | ConvertFrom-Json
} else {
    $null
}

if (-not $Level) {
    if ($manifestData -and $manifestData.level -in @("L1", "L2")) {
        $Level = [string]$manifestData.level
    } elseif ($viewerData -and $viewerData.layers -and @($viewerData.layers).Count -eq 1 -and @($viewerData.layers)[0].level -in @("L1", "L2")) {
        $Level = [string]@($viewerData.layers)[0].level
    } elseif ($captureId -match "(?i)(L1|L2)$") {
        $Level = $Matches[1].ToUpperInvariant()
    } else {
        throw "Could not determine zoom level (L1 or L2). Pass -Level L1 or -Level L2."
    }
}

[xml]$dziXml = Get-Content -LiteralPath $dziPath -Raw -Encoding UTF8
$imgNode = $dziXml.Image
if (-not $imgNode -or -not $imgNode.Size) {
    throw "Invalid DZI XML in $dziPath"
}
$width = [int]$imgNode.Size.Width
$height = [int]$imgNode.Size.Height
$tileSize = if ($imgNode.TileSize) { [int]$imgNode.TileSize } else { 256 }
$overlap = if ($imgNode.Overlap) { [int]$imgNode.Overlap } else { 0 }
$format = if ($imgNode.Format) { [string]$imgNode.Format } else { "jpg" }

if (-not $Date) {
    if ($viewerData -and $viewerData.date) {
        $Date = [string]$viewerData.date
    } elseif ($manifestData -and $manifestData.date) {
        $Date = [string]$manifestData.date
    } else {
        $Date = (Get-Item -LiteralPath $resolvedOutput).LastWriteTimeUtc.ToString("yyyy-MM-dd")
    }
}

$jpgFiles = @(Get-ChildItem -LiteralPath $mapFilesPath -Recurse -File -Filter "*.jpg")
if ($jpgFiles.Count -eq 0) {
    throw "No .jpg pyramid tiles found in $mapFilesPath"
}
$tileCount = $jpgFiles.Count

function Invoke-Git {
    param(
        [string[]]$GitArgs,
        [switch]$IgnoreError
    )
    $prev = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        $out = & git @GitArgs 2>&1
        $code = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prev
    }
    if (-not $IgnoreError -and $code -ne 0) {
        $msg = ($out | Out-String).Trim()
        throw "git $($GitArgs -join ' ') failed ($code): $msg"
    }
    return [pscustomobject]@{
        ExitCode = $code
        Output   = @($out | ForEach-Object { $_.ToString() })
    }
}

function Get-GitRefIfExists {
    param([string]$Repo, [string]$RefName)
    $res = Invoke-Git -GitArgs @("-C", $Repo, "rev-parse", "--verify", "--quiet", $RefName) -IgnoreError
    if ($res.ExitCode -eq 0 -and $res.Output.Count -gt 0) {
        return $RefName
    }
    return $null
}

function Sanitize-Segment {
    param([string]$Value)
    $clean = ($Value -replace '[<>:"/\\|?*\s]+', '-').Trim('-')
    if (-not $clean) {
        return "capture-" + (Get-Date -Format "yyyyMMdd-HHmmss")
    }
    return $clean
}

$existingRef = Get-GitRefIfExists -Repo $RepoRoot -RefName "refs/heads/$Branch"
if (-not $existingRef) {
    $existingRef = Get-GitRefIfExists -Repo $RepoRoot -RefName "refs/remotes/origin/$Branch"
}

$existingIndex = $null
if ($existingRef) {
    $rawRes = Invoke-Git -GitArgs @("-C", $RepoRoot, "show", "${existingRef}:maps/index.json") -IgnoreError
    if ($rawRes.ExitCode -eq 0 -and $rawRes.Output.Count -gt 0) {
        $existingIndex = ($rawRes.Output -join "`n") | ConvertFrom-Json
    }
}

$backupsRoot = Join-Path $RepoRoot "backups\maps"
$resolvedBackupsRoot = if (Test-Path -LiteralPath $backupsRoot) {
    (Resolve-Path -LiteralPath $backupsRoot).Path
} else {
    $backupsRoot
}

$oldEntry = if ($existingIndex -and $existingIndex.levels -and ($existingIndex.levels.PSObject.Properties.Name -contains $Level)) {
    $existingIndex.levels.$Level
} else {
    $null
}

$oldCaptureId = $null
if ($oldEntry) {
    $rawOldId = if ($oldEntry.PSObject.Properties.Name -contains "captureId" -and $oldEntry.captureId) {
        [string]$oldEntry.captureId
    } elseif ($oldEntry.date) {
        [string]$oldEntry.date
    } else {
        "previous"
    }
    $oldCaptureId = Sanitize-Segment -Value $rawOldId
}

# Report or perform moving previous map to local backup
if ($oldEntry) {
    $plannedBackupDir = Join-Path (Join-Path $resolvedBackupsRoot $Level) $oldCaptureId
    if ($PSCmdlet.ShouldProcess($plannedBackupDir, "Archive previous published $Level map from $Branch")) {
        if (-not (Test-Path -LiteralPath $resolvedBackupsRoot)) {
            New-Item -ItemType Directory -Force -Path $resolvedBackupsRoot | Out-Null
            $resolvedBackupsRoot = (Resolve-Path -LiteralPath $backupsRoot).Path
        }
        $levelBackupParent = Join-Path $resolvedBackupsRoot $Level
        New-Item -ItemType Directory -Force -Path $levelBackupParent | Out-Null
        if (Test-Path -LiteralPath $plannedBackupDir) {
            $plannedBackupDir = Join-Path $levelBackupParent ($oldCaptureId + "-" + (Get-Date -Format "yyyyMMdd-HHmmss"))
        }
        $archiveStage = Join-Path $TempWorktreeRoot ("gh-pages-archive-" + [Guid]::NewGuid().ToString("N").Substring(0, 8))
        New-Item -ItemType Directory -Force -Path $TempWorktreeRoot | Out-Null
        Invoke-Git -GitArgs @("-C", $RepoRoot, "worktree", "add", "--no-checkout", "--detach", $archiveStage) | Out-Null
        try {
            Invoke-Git -GitArgs @("-C", $archiveStage, "read-tree", "--empty") | Out-Null
            Invoke-Git -GitArgs @("-C", $archiveStage, "checkout", $existingRef, "--", "maps/$Level") -IgnoreError | Out-Null
            $archivedLevelSrc = Join-Path $archiveStage "maps\$Level"
            if (Test-Path -LiteralPath $archivedLevelSrc -PathType Container) {
                Move-Item -LiteralPath $archivedLevelSrc -Destination $plannedBackupDir
                Write-Host "Backed up previous $Level map to: $plannedBackupDir"
            }
        } finally {
            Invoke-Git -GitArgs @("-C", $RepoRoot, "worktree", "remove", "--force", $archiveStage) -IgnoreError | Out-Null
        }
    }
}

# Rebuild orphan gh-pages commit in a temporary worktree
$publishAction = "Rebuild orphan branch '$Branch' (1 commit) with $Level ($captureId, ${width}x${height}, $tileCount JPG tiles)"
if ($PSCmdlet.ShouldProcess($Branch, $publishAction)) {
    New-Item -ItemType Directory -Force -Path $TempWorktreeRoot | Out-Null
    $suffix = [Guid]::NewGuid().ToString("N").Substring(0, 8)
    $stageDir = Join-Path $TempWorktreeRoot "gh-pages-stage-$suffix"
    $tmpBranch = "gh-pages-tmp-$suffix"

    Invoke-Git -GitArgs @("-C", $RepoRoot, "worktree", "add", "--no-checkout", "--detach", $stageDir) | Out-Null

    try {
        Invoke-Git -GitArgs @("-C", $stageDir, "checkout", "--orphan", $tmpBranch) | Out-Null
        Invoke-Git -GitArgs @("-C", $stageDir, "read-tree", "--empty") | Out-Null

        # Copy site UI files (everything in site/ except maps/)
        Get-ChildItem -LiteralPath $siteSourceDir -Force | Where-Object { $_.Name -ne "maps" } | ForEach-Object {
            Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $stageDir $_.Name) -Recurse -Force
        }

        # Restore existing maps/ from previous gh-pages (preserving other levels)
        $stageMapsDir = Join-Path $stageDir "maps"
        New-Item -ItemType Directory -Force -Path $stageMapsDir | Out-Null
        if ($existingRef) {
            $hasMaps = Invoke-Git -GitArgs @("-C", $RepoRoot, "ls-tree", $existingRef, "maps") -IgnoreError
            if ($hasMaps.ExitCode -eq 0 -and $hasMaps.Output.Count -gt 0) {
                Invoke-Git -GitArgs @("-C", $stageDir, "checkout", $existingRef, "--", "maps") | Out-Null
            }
        }

        # Replace target level in stageDir with the new capture (JPEG tiles + .dzi + viewer.json only)
        $stageLevelDir = Join-Path $stageMapsDir $Level
        if (Test-Path -LiteralPath $stageLevelDir) {
            $resolvedStageLevel = (Resolve-Path -LiteralPath $stageLevelDir).Path
            $resolvedStageRoot = (Resolve-Path -LiteralPath $stageDir).Path
            if (-not $resolvedStageLevel.StartsWith($resolvedStageRoot + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
                throw "Unsafe staging path: $resolvedStageLevel"
            }
            Remove-Item -LiteralPath $resolvedStageLevel -Recurse -Force
        }

        $stageLevelMapFiles = Join-Path $stageLevelDir "map_files"
        New-Item -ItemType Directory -Force -Path $stageLevelMapFiles | Out-Null
        Copy-Item -LiteralPath $dziPath -Destination (Join-Path $stageLevelDir "map.dzi") -Force
        if (Test-Path -LiteralPath $viewerJsonPath -PathType Leaf) {
            Copy-Item -LiteralPath $viewerJsonPath -Destination (Join-Path $stageLevelDir "viewer.json") -Force
        }

        foreach ($file in $jpgFiles) {
            $rel = $file.FullName.Substring($mapFilesPath.Length).TrimStart('\', '/')
            $dest = Join-Path $stageLevelMapFiles $rel
            $destParent = Split-Path -Parent $dest
            if (-not (Test-Path -LiteralPath $destParent)) {
                New-Item -ItemType Directory -Force -Path $destParent | Out-Null
            }
            Copy-Item -LiteralPath $file.FullName -Destination $dest -Force
        }

        # Build updated maps/index.json
        $indexPath = Join-Path $stageMapsDir "index.json"
        $indexObj = if ($existingIndex) {
            $existingIndex
        } else {
            [pscustomobject]@{
                updatedAt = $null
                levels    = [pscustomobject]@{
                    L1 = $null
                    L2 = $null
                }
            }
        }

        $entry = [pscustomobject]@{
            level     = $Level
            captureId = $captureId
            date      = $Date
            size      = [pscustomobject]@{
                width  = $width
                height = $height
            }
            tiles     = $tileCount
            tileSize  = $tileSize
            overlap   = $overlap
            format    = $format
            tilesUrl  = "maps/$Level/map_files/"
        }

        $indexObj.updatedAt = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
        if (-not ($indexObj.levels.PSObject.Properties.Name -contains $Level)) {
            $indexObj.levels | Add-Member -NotePropertyName $Level -NotePropertyValue $entry
        } else {
            $indexObj.levels.$Level = $entry
        }

        $jsonOut = ($indexObj | ConvertTo-Json -Depth 6) + "`n"
        [System.IO.File]::WriteAllText($indexPath, $jsonOut, (New-Object System.Text.UTF8Encoding($false)))

        Invoke-Git -GitArgs @("-C", $stageDir, "add", "-A") | Out-Null
        $commitMsg = "Publish $Level map ($Date, ${width}x${height}, $tileCount tiles)"
        Invoke-Git -GitArgs @("-C", $stageDir, "commit", "-m", $commitMsg) | Out-Null

        $newCommit = (Invoke-Git -GitArgs @("-C", $stageDir, "rev-parse", "HEAD")).Output[-1].Trim()
        Invoke-Git -GitArgs @("-C", $RepoRoot, "branch", "-f", $Branch, $newCommit) | Out-Null

        Write-Host "Published $Level ($captureId): ${width}x${height} px, $tileCount JPEG tiles -> single-commit branch '$Branch' ($($newCommit.Substring(0, 7)))."
    } finally {
        Invoke-Git -GitArgs @("-C", $RepoRoot, "worktree", "remove", "--force", $stageDir) -IgnoreError | Out-Null
        Invoke-Git -GitArgs @("-C", $RepoRoot, "branch", "-D", $tmpBranch) -IgnoreError | Out-Null
    }
}

# Prune local backups older than KeepDays (AGENTS.md rule 7 safe delete)
if (Test-Path -LiteralPath $resolvedBackupsRoot -PathType Container) {
    $resolvedBackupsRoot = (Resolve-Path -LiteralPath $resolvedBackupsRoot).Path
    $homeRoot = (Resolve-Path -LiteralPath $HOME).Path
    $driveRoot = [IO.Path]::GetPathRoot($resolvedBackupsRoot)
    $cutoff = (Get-Date).AddDays(-$KeepDays)

    $levelDirs = @(Get-ChildItem -LiteralPath $resolvedBackupsRoot -Directory)
    foreach ($lvlDir in $levelDirs) {
        $backupDirs = @(Get-ChildItem -LiteralPath $lvlDir.FullName -Directory)
        foreach ($bDir in $backupDirs) {
            if ($bDir.LastWriteTime -lt $cutoff) {
                $p = (Resolve-Path -LiteralPath $bDir.FullName).Path
                if (
                    $p -eq $driveRoot -or
                    $p -eq $homeRoot -or
                    $p -eq $RepoRoot -or
                    $p -eq $resolvedBackupsRoot -or
                    -not $p.StartsWith($resolvedBackupsRoot + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)
                ) {
                    throw "Refusing to delete unsafe backup path: $p"
                }
                if ($PSCmdlet.ShouldProcess($p, "Delete expired backup older than $KeepDays days")) {
                    Write-Host "Deleting expired backup ($KeepDays+ days old): $p"
                    Remove-Item -LiteralPath $p -Recurse -Force
                }
            }
        }
    }
}

Write-Host ""
Write-Host "Next (owner pushes when ready):"
Write-Host "  git push -f origin $Branch"
