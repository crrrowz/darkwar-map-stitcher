<#
.SYNOPSIS
    Publishes the latest finished L1/L2 deep-zoom maps onto a single-commit orphan gh-pages branch.

.DESCRIPTION
    Supports two modes:
      1. Auto mode (default, no -OutputDir): scans `output\` for capture folders named
         `YYYYMMDD-HHMMSS_L<n>` that have a finished stitched map (`manifest.json`, `map.dzi`,
         `viewer.json`, and JPEG tiles in `map_files/`). Picks the newest per level, compares
         against `maps/index.json` on `gh-pages`, and publishes any newer levels together in
         one orphan commit on `gh-pages`.
      2. Manual mode (-OutputDir <path>): publishes the specified capture folder.

    In both modes:
      - Previously published maps for updated levels move to local `backups\maps\<level>\<old_capture_id>\`
        (git-ignored), and backups older than `-KeepDays` (default 3) are safely deleted.
      - Copies only `map.dzi`, `viewer.json`, and `map_files/**/*.jpg` (never BMP keyframes).
      - Supports `-WhatIf` to preview every step without touching files, git, or remotes.
      - Runs `git push -f origin gh-pages` only when `-Push` is passed; otherwise prints the push command.

.EXAMPLE
    .\scripts\publish-map.ps1
    .\scripts\publish-map.ps1 -Push
    .\scripts\publish-map.ps1 -WhatIf
    .\scripts\publish-map.ps1 -OutputDir "output\20261205-004313_L2" -Push
#>
[CmdletBinding(SupportsShouldProcess = $true)]
param(
    [string]$OutputDir,

    [ValidateSet("L1", "L2")]
    [string]$Level,

    [string]$Date,

    [int]$KeepDays = 3,

    [string]$Branch = "gh-pages",

    [string]$OutputRoot,

    [string]$RepoRoot,

    [string]$TempWorktreeRoot,

    [switch]$Push
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$SiteUrl = "https://crrrowz.github.io/darkwar-map-stitcher/"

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

function Parse-CaptureStamp {
    param([string]$Name)
    if ($Name -match '^(\d{8})-(\d{6})_(L[1-9]\d*)$') {
        $stampStr = "$($Matches[1])-$($Matches[2])"
        $dt = [datetime]::MinValue
        $ok = [datetime]::TryParseExact(
            $stampStr,
            "yyyyMMdd-HHmmss",
            [System.Globalization.CultureInfo]::InvariantCulture,
            [System.Globalization.DateTimeStyles]::None,
            [ref]$dt
        )
        if ($ok) {
            return [pscustomobject]@{
                Stamp = $stampStr
                Date  = $dt
                Level = $Matches[3]
            }
        }
    }
    return $null
}

function Get-PublishedStamp {
    param($Entry)
    if (-not $Entry) { return $null }
    if ($Entry.PSObject.Properties.Name -contains "captureId" -and $Entry.captureId) {
        $parsed = Parse-CaptureStamp -Name ([string]$Entry.captureId)
        if ($parsed) { return $parsed.Stamp }
    }
    if ($Entry.PSObject.Properties.Name -contains "date" -and $Entry.date) {
        $raw = ([string]$Entry.date).Trim()
        if ($raw -match '^(\d{8})-(\d{6})') {
            return "$($Matches[1])-$($Matches[2])"
        }
        if ($raw -match '^(\d{4})-(\d{2})-(\d{2})') {
            return "$($Matches[1])$($Matches[2])$($Matches[3])-000000"
        }
    }
    return $null
}

function Read-CaptureSpec {
    param(
        [string]$DirPath,
        [string]$ExplicitLevel,
        [string]$ExplicitDate,
        [switch]$RequireManifest
    )
    $resolved = (Resolve-Path -LiteralPath $DirPath).Path
    if (-not (Test-Path -LiteralPath $resolved -PathType Container)) {
        return $null
    }

    $captureId = Split-Path -Leaf $resolved
    $dziPath = Join-Path $resolved "map.dzi"
    $mapFilesPath = Join-Path $resolved "map_files"
    $viewerJsonPath = Join-Path $resolved "viewer.json"
    $manifestJsonPath = Join-Path $resolved "manifest.json"

    if (-not (Test-Path -LiteralPath $dziPath -PathType Leaf)) { return $null }
    if (-not (Test-Path -LiteralPath $mapFilesPath -PathType Container)) { return $null }
    if ($RequireManifest) {
        if (-not (Test-Path -LiteralPath $manifestJsonPath -PathType Leaf)) { return $null }
        if (-not (Test-Path -LiteralPath $viewerJsonPath -PathType Leaf)) { return $null }
    }

    $jpgFiles = @(Get-ChildItem -LiteralPath $mapFilesPath -Recurse -File -Filter "*.jpg")
    if ($jpgFiles.Count -eq 0) { return $null }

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

    $lvl = $ExplicitLevel
    if (-not $lvl) {
        $parsedName = Parse-CaptureStamp -Name $captureId
        if ($manifestData -and ($manifestData.PSObject.Properties.Name -contains "level") -and $manifestData.level) {
            $lvl = ([string]$manifestData.level).ToUpperInvariant()
        } elseif ($viewerData -and $viewerData.layers -and @($viewerData.layers).Count -eq 1 -and @($viewerData.layers)[0].level) {
            $lvl = ([string]@($viewerData.layers)[0].level).ToUpperInvariant()
        } elseif ($parsedName) {
            $lvl = $parsedName.Level
        } elseif ($captureId -match "(?i)(L[1-9]\d*)$") {
            $lvl = $Matches[1].ToUpperInvariant()
        } else {
            throw "Could not determine zoom level for $resolved. Pass -Level L1 or -Level L2."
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

    $capDate = $ExplicitDate
    if (-not $capDate) {
        if ($viewerData -and $viewerData.date) {
            $capDate = [string]$viewerData.date
        } elseif ($manifestData -and $manifestData.date) {
            $capDate = [string]$manifestData.date
        } else {
            $capDate = (Get-Item -LiteralPath $resolved).LastWriteTimeUtc.ToString("yyyy-MM-dd")
        }
    }

    $parsedStamp = Parse-CaptureStamp -Name $captureId
    return [pscustomobject]@{
        CaptureId      = $captureId
        Stamp          = if ($parsedStamp) { $parsedStamp.Stamp } else { $null }
        Level          = $lvl
        Date           = $capDate
        Width          = $width
        Height         = $height
        TileSize       = $tileSize
        Overlap        = $overlap
        Format         = $format
        TileCount      = $jpgFiles.Count
        JpgFiles       = $jpgFiles
        DziPath        = $dziPath
        MapFilesPath   = $mapFilesPath
        ViewerJsonPath = $viewerJsonPath
    }
}

# Resolve repository, temp worktree parent, and site source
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

if (-not $OutputRoot) {
    $OutputRoot = Join-Path $RepoRoot "output"
}

$siteSourceDir = Join-Path $RepoRoot "site"
if (-not (Test-Path -LiteralPath $siteSourceDir -PathType Container)) {
    throw "Missing site/ directory in $RepoRoot"
}

# Inspect existing gh-pages branch + maps/index.json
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

# Collect publish candidates
$toPublish = [System.Collections.Generic.List[object]]::new()
$summaryRows = [ordered]@{}

if ($OutputDir) {
    # Manual pick mode
    if (-not (Test-Path -LiteralPath $OutputDir -PathType Container)) {
        throw "Output folder not found: $OutputDir"
    }
    $spec = Read-CaptureSpec -DirPath $OutputDir -ExplicitLevel $Level -ExplicitDate $Date
    if (-not $spec) {
        throw "Output folder has no finished DZI pyramid (need map.dzi and map_files/*.jpg): $OutputDir"
    }
    $toPublish.Add($spec)
    $summaryRows[$spec.Level] = "published ($($spec.CaptureId), $($spec.Width)x$($spec.Height), $($spec.TileCount) tiles)"
} else {
    # Auto scan mode: output\YYYYMMDD-HHMMSS_L<n>
    $bestByLevel = @{}
    if (Test-Path -LiteralPath $OutputRoot -PathType Container) {
        $dirs = @(Get-ChildItem -LiteralPath $OutputRoot -Directory | Sort-Object Name)
        foreach ($dir in $dirs) {
            $parsed = Parse-CaptureStamp -Name $dir.Name
            if (-not $parsed) {
                continue
            }
            $spec = Read-CaptureSpec -DirPath $dir.FullName -ExplicitLevel $parsed.Level -RequireManifest
            if (-not $spec) {
                continue
            }
            $lvl = $spec.Level
            if (-not $bestByLevel.ContainsKey($lvl) -or $spec.Stamp -gt $bestByLevel[$lvl].Stamp) {
                $bestByLevel[$lvl] = $spec
            }
        }
    }

    $allLevels = [System.Collections.Generic.SortedSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    $allLevels.Add("L1") | Out-Null
    $allLevels.Add("L2") | Out-Null
    foreach ($k in $bestByLevel.Keys) { $allLevels.Add($k) | Out-Null }
    if ($existingIndex -and $existingIndex.levels) {
        foreach ($prop in $existingIndex.levels.PSObject.Properties) {
            $allLevels.Add($prop.Name) | Out-Null
        }
    }

    foreach ($lvl in $allLevels) {
        $pubEntry = if ($existingIndex -and $existingIndex.levels -and ($existingIndex.levels.PSObject.Properties.Name -contains $lvl)) {
            $existingIndex.levels.$lvl
        } else {
            $null
        }
        $pubId = if ($pubEntry -and ($pubEntry.PSObject.Properties.Name -contains "captureId") -and $pubEntry.captureId) {
            [string]$pubEntry.captureId
        } elseif ($pubEntry -and $pubEntry.date) {
            [string]$pubEntry.date
        } else {
            $null
        }
        $pubStamp = Get-PublishedStamp -Entry $pubEntry

        if (-not $bestByLevel.ContainsKey($lvl)) {
            if ($pubId) {
                $summaryRows[$lvl] = "already up to date ($pubId; no newer local output)"
            } else {
                $summaryRows[$lvl] = "no finished map"
            }
            continue
        }

        $cand = $bestByLevel[$lvl]
        $isNewer = (-not $pubEntry) -or (-not $pubStamp) -or ($cand.Stamp -gt $pubStamp)
        if ($isNewer) {
            $toPublish.Add($cand)
            $summaryRows[$lvl] = "published ($($cand.CaptureId), $($cand.Width)x$($cand.Height), $($cand.TileCount) tiles)"
        } else {
            Write-Host "${lvl}: already up to date ($pubId)"
            $summaryRows[$lvl] = "already up to date ($pubId)"
        }
    }
}

$backupsRoot = Join-Path $RepoRoot "backups\maps"
$resolvedBackupsRoot = if (Test-Path -LiteralPath $backupsRoot) {
    (Resolve-Path -LiteralPath $backupsRoot).Path
} else {
    $backupsRoot
}

$didPublish = $false

if ($toPublish.Count -gt 0) {
    # Archive previous maps for each level being replaced
    $archiveTargets = [System.Collections.Generic.List[object]]::new()
    foreach ($spec in $toPublish) {
        $oldEntry = if ($existingIndex -and $existingIndex.levels -and ($existingIndex.levels.PSObject.Properties.Name -contains $spec.Level)) {
            $existingIndex.levels.($spec.Level)
        } else {
            $null
        }
        if ($oldEntry) {
            $rawOldId = if ($oldEntry.PSObject.Properties.Name -contains "captureId" -and $oldEntry.captureId) {
                [string]$oldEntry.captureId
            } elseif ($oldEntry.date) {
                [string]$oldEntry.date
            } else {
                "previous"
            }
            $oldCaptureId = Sanitize-Segment -Value $rawOldId
            $plannedBackupDir = Join-Path (Join-Path $resolvedBackupsRoot $spec.Level) $oldCaptureId
            $archiveTargets.Add([pscustomobject]@{
                Level            = $spec.Level
                PlannedBackupDir = $plannedBackupDir
                OldCaptureId     = $oldCaptureId
            })
        }
    }

    if ($archiveTargets.Count -gt 0) {
        $needArchiveWorktree = $false
        $approvedArchives = [System.Collections.Generic.List[object]]::new()
        foreach ($arch in $archiveTargets) {
            if ($PSCmdlet.ShouldProcess($arch.PlannedBackupDir, "Archive previous published $($arch.Level) map from $Branch")) {
                $approvedArchives.Add($arch)
                $needArchiveWorktree = $true
            }
        }
        if ($needArchiveWorktree) {
            if (-not (Test-Path -LiteralPath $resolvedBackupsRoot)) {
                New-Item -ItemType Directory -Force -Path $resolvedBackupsRoot | Out-Null
                $resolvedBackupsRoot = (Resolve-Path -LiteralPath $backupsRoot).Path
            }
            $archiveStage = Join-Path $TempWorktreeRoot ("gh-pages-archive-" + [Guid]::NewGuid().ToString("N").Substring(0, 8))
            New-Item -ItemType Directory -Force -Path $TempWorktreeRoot | Out-Null
            Invoke-Git -GitArgs @("-C", $RepoRoot, "worktree", "add", "--no-checkout", "--detach", $archiveStage) | Out-Null
            try {
                Invoke-Git -GitArgs @("-C", $archiveStage, "read-tree", "--empty") | Out-Null
                foreach ($arch in $approvedArchives) {
                    $levelBackupParent = Join-Path $resolvedBackupsRoot $arch.Level
                    New-Item -ItemType Directory -Force -Path $levelBackupParent | Out-Null
                    $destDir = Join-Path $levelBackupParent $arch.OldCaptureId
                    if (Test-Path -LiteralPath $destDir) {
                        $destDir = Join-Path $levelBackupParent ($arch.OldCaptureId + "-" + (Get-Date -Format "yyyyMMdd-HHmmss"))
                    }
                    Invoke-Git -GitArgs @("-C", $archiveStage, "checkout", $existingRef, "--", "maps/$($arch.Level)") -IgnoreError | Out-Null
                    $archivedLevelSrc = Join-Path $archiveStage "maps\$($arch.Level)"
                    if (Test-Path -LiteralPath $archivedLevelSrc -PathType Container) {
                        Move-Item -LiteralPath $archivedLevelSrc -Destination $destDir
                        Write-Host "Backed up previous $($arch.Level) map to: $destDir"
                    }
                }
            } finally {
                Invoke-Git -GitArgs @("-C", $RepoRoot, "worktree", "remove", "--force", $archiveStage) -IgnoreError | Out-Null
            }
        }
    }

    # Rebuild orphan gh-pages commit in one temporary worktree
    $descList = ($toPublish | ForEach-Object { "$($_.Level)=$($_.CaptureId)" }) -join ", "
    $publishAction = "Rebuild orphan branch '$Branch' (1 commit) with $descList"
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

            # Restore existing maps/ from previous gh-pages (preserving untouched levels)
            $stageMapsDir = Join-Path $stageDir "maps"
            New-Item -ItemType Directory -Force -Path $stageMapsDir | Out-Null
            if ($existingRef) {
                $hasMaps = Invoke-Git -GitArgs @("-C", $RepoRoot, "ls-tree", $existingRef, "maps") -IgnoreError
                if ($hasMaps.ExitCode -eq 0 -and $hasMaps.Output.Count -gt 0) {
                    Invoke-Git -GitArgs @("-C", $stageDir, "checkout", $existingRef, "--", "maps") | Out-Null
                }
            }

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

            foreach ($spec in $toPublish) {
                $stageLevelDir = Join-Path $stageMapsDir $spec.Level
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
                Copy-Item -LiteralPath $spec.DziPath -Destination (Join-Path $stageLevelDir "map.dzi") -Force
                if (Test-Path -LiteralPath $spec.ViewerJsonPath -PathType Leaf) {
                    Copy-Item -LiteralPath $spec.ViewerJsonPath -Destination (Join-Path $stageLevelDir "viewer.json") -Force
                }

                foreach ($file in $spec.JpgFiles) {
                    $rel = $file.FullName.Substring($spec.MapFilesPath.Length).TrimStart('\', '/')
                    $dest = Join-Path $stageLevelMapFiles $rel
                    $destParent = Split-Path -Parent $dest
                    if (-not (Test-Path -LiteralPath $destParent)) {
                        New-Item -ItemType Directory -Force -Path $destParent | Out-Null
                    }
                    Copy-Item -LiteralPath $file.FullName -Destination $dest -Force
                }

                $entry = [pscustomobject]@{
                    level     = $spec.Level
                    captureId = $spec.CaptureId
                    date      = $spec.Date
                    size      = [pscustomobject]@{
                        width  = $spec.Width
                        height = $spec.Height
                    }
                    tiles     = $spec.TileCount
                    tileSize  = $spec.TileSize
                    overlap   = $spec.Overlap
                    format    = $spec.Format
                    tilesUrl  = "maps/$($spec.Level)/map_files/"
                }

                if (-not ($indexObj.levels.PSObject.Properties.Name -contains $spec.Level)) {
                    $indexObj.levels | Add-Member -NotePropertyName $spec.Level -NotePropertyValue $entry
                } else {
                    $indexObj.levels.($spec.Level) = $entry
                }
            }

            $indexObj.updatedAt = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
            $jsonOut = ($indexObj | ConvertTo-Json -Depth 6) + "`n"
            [System.IO.File]::WriteAllText($indexPath, $jsonOut, (New-Object System.Text.UTF8Encoding($false)))

            Invoke-Git -GitArgs @("-C", $stageDir, "add", "-A") | Out-Null
            $commitMsg = "Publish maps: $descList"
            Invoke-Git -GitArgs @("-C", $stageDir, "commit", "-m", $commitMsg) | Out-Null

            $newCommit = (Invoke-Git -GitArgs @("-C", $stageDir, "rev-parse", "HEAD")).Output[-1].Trim()
            Invoke-Git -GitArgs @("-C", $RepoRoot, "branch", "-f", $Branch, $newCommit) | Out-Null

            $didPublish = $true
            Write-Host "Committed single orphan commit on '$Branch' ($($newCommit.Substring(0, 7))): $descList"
        } finally {
            Invoke-Git -GitArgs @("-C", $RepoRoot, "worktree", "remove", "--force", $stageDir) -IgnoreError | Out-Null
            Invoke-Git -GitArgs @("-C", $RepoRoot, "branch", "-D", $tmpBranch) -IgnoreError | Out-Null
        }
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

# Short summary
Write-Host ""
Write-Host "=== Publish Summary ==="
foreach ($lvl in $summaryRows.Keys) {
    Write-Host "  ${lvl}: $($summaryRows[$lvl])"
}
Write-Host "  Site: $SiteUrl"

if ($didPublish) {
    if ($Push) {
        if ($PSCmdlet.ShouldProcess("origin/$Branch", "git push -f origin $Branch")) {
            Write-Host "Pushing '$Branch' to origin (force-replacing single orphan commit)..."
            $pushRes = Invoke-Git -GitArgs @("-C", $RepoRoot, "push", "-f", "origin", $Branch)
            foreach ($line in $pushRes.Output) {
                if ($line.Trim()) { Write-Host "  $line" }
            }
            Write-Host "Pushed '$Branch' to origin."
        }
    } else {
        Write-Host ""
        Write-Host "Next (run when ready to publish live):"
        Write-Host "  git push -f origin $Branch"
    }
} elseif ($Push -and $WhatIfPreference -and $toPublish.Count -gt 0) {
    $PSCmdlet.ShouldProcess("origin/$Branch", "git push -f origin $Branch") | Out-Null
}
