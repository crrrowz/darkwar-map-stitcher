<#
.SYNOPSIS
    Publishes the latest L1 or L2 deep-zoom JPEG pyramid from an output folder to site/maps/.

.DESCRIPTION
    Copies only map.dzi and JPEG pyramid tiles (map_files/**/*.jpg) from a Map Stitcher
    output folder into site/maps/<level>/, updates site/maps/index.json with level, date,
    dimensions, and tile count, and creates a local git commit (without pushing).
    Raw BMP keyframes are never copied. Per D24, maps are published as-is.

.EXAMPLE
    .\scripts\publish-map.ps1 -OutputDir "output\20261205-013000_L2"
    .\scripts\publish-map.ps1 -OutputDir "output\20261205-010000_L1" -Level L1 -NoCommit
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$OutputDir,

    [ValidateSet("L1", "L2")]
    [string]$Level,

    [string]$Date,

    [string]$SiteMapsDir,

    [string]$CommitMessage,

    [switch]$NoCommit
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
if (-not $SiteMapsDir) {
    $SiteMapsDir = Join-Path $repoRoot "site\maps"
}

$resolvedOutput = (Resolve-Path -LiteralPath $OutputDir).Path
if (-not (Test-Path -LiteralPath $resolvedOutput -PathType Container)) {
    throw "Output folder not found: $OutputDir"
}

$dziPath = Join-Path $resolvedOutput "map.dzi"
$mapFilesPath = Join-Path $resolvedOutput "map_files"
if (-not (Test-Path -LiteralPath $dziPath -PathType Leaf)) {
    throw "Missing map.dzi in $resolvedOutput"
}
if (-not (Test-Path -LiteralPath $mapFilesPath -PathType Container)) {
    throw "Missing map_files directory in $resolvedOutput"
}

$viewerJsonPath = Join-Path $resolvedOutput "viewer.json"
$manifestJsonPath = Join-Path $resolvedOutput "manifest.json"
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

# Resolve level (L1 or L2)
if (-not $Level) {
    if ($manifestData -and $manifestData.level -in @("L1", "L2")) {
        $Level = [string]$manifestData.level
    } elseif ($viewerData -and $viewerData.layers -and @($viewerData.layers).Count -eq 1 -and @($viewerData.layers)[0].level -in @("L1", "L2")) {
        $Level = [string]@($viewerData.layers)[0].level
    } elseif ((Split-Path -Leaf $resolvedOutput) -match "(?i)(L1|L2)$") {
        $Level = $Matches[1].ToUpperInvariant()
    } else {
        throw "Could not determine zoom level (L1 or L2). Pass -Level L1 or -Level L2."
    }
}

# Parse DZI XML for exact dimensions, tileSize, overlap, format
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

# Resolve capture date
if (-not $Date) {
    if ($viewerData -and $viewerData.date) {
        $Date = [string]$viewerData.date
    } elseif ($manifestData -and $manifestData.date) {
        $Date = [string]$manifestData.date
    } else {
        $Date = (Get-Item -LiteralPath $resolvedOutput).LastWriteTimeUtc.ToString("yyyy-MM-dd")
    }
}

# Ensure SiteMapsDir exists and safely clear target level folder
New-Item -ItemType Directory -Force -Path $SiteMapsDir | Out-Null
$resolvedMapsRoot = (Resolve-Path -LiteralPath $SiteMapsDir).Path
$targetLevelDir = Join-Path $resolvedMapsRoot $Level

if (Test-Path -LiteralPath $targetLevelDir) {
    $resolvedTarget = (Resolve-Path -LiteralPath $targetLevelDir).Path
    if (-not $resolvedTarget.StartsWith($resolvedMapsRoot, [System.StringComparison]::OrdinalIgnoreCase) -or $resolvedTarget -eq $resolvedMapsRoot) {
        throw "Refusing to delete unsafe target path: $resolvedTarget"
    }
    Remove-Item -LiteralPath $resolvedTarget -Recurse -Force
}

$targetMapFilesDir = Join-Path $targetLevelDir "map_files"
New-Item -ItemType Directory -Force -Path $targetMapFilesDir | Out-Null

# Copy map.dzi and JPEG pyramid tiles only (never BMP keyframes)
Copy-Item -LiteralPath $dziPath -Destination (Join-Path $targetLevelDir "map.dzi") -Force

$jpgFiles = @(Get-ChildItem -LiteralPath $mapFilesPath -Recurse -File -Filter "*.jpg")
if ($jpgFiles.Count -eq 0) {
    throw "No .jpg pyramid tiles found in $mapFilesPath"
}

foreach ($file in $jpgFiles) {
    $rel = $file.FullName.Substring($mapFilesPath.Length).TrimStart('\', '/')
    $dest = Join-Path $targetMapFilesDir $rel
    $destParent = Split-Path -Parent $dest
    if (-not (Test-Path -LiteralPath $destParent)) {
        New-Item -ItemType Directory -Force -Path $destParent | Out-Null
    }
    Copy-Item -LiteralPath $file.FullName -Destination $dest -Force
}

$tileCount = $jpgFiles.Count

# Update site/maps/index.json
$indexPath = Join-Path $resolvedMapsRoot "index.json"
$indexObj = if (Test-Path -LiteralPath $indexPath -PathType Leaf) {
    Get-Content -LiteralPath $indexPath -Raw -Encoding UTF8 | ConvertFrom-Json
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
    level    = $Level
    date     = $Date
    size     = [pscustomobject]@{
        width  = $width
        height = $height
    }
    tiles    = $tileCount
    tileSize = $tileSize
    overlap  = $overlap
    format   = $format
    tilesUrl = "maps/$Level/map_files/"
}

$indexObj.updatedAt = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
if (-not ($indexObj.levels.PSObject.Properties.Name -contains $Level)) {
    $indexObj.levels | Add-Member -NotePropertyName $Level -NotePropertyValue $entry
} else {
    $indexObj.levels.$Level = $entry
}

$jsonOut = ($indexObj | ConvertTo-Json -Depth 6) + "`n"
[System.IO.File]::WriteAllText($indexPath, $jsonOut, (New-Object System.Text.UTF8Encoding($false)))

Write-Host "Published $Level map: $width x $height px, $tileCount JPEG tiles (date: $Date)"
Write-Host "Updated $indexPath"

if (-not $NoCommit) {
    Push-Location $repoRoot
    try {
        $relLevel = "site/maps/$Level"
        $relIndex = "site/maps/index.json"
        git add -A -- $relLevel $relIndex
        if ($LASTEXITCODE -ne 0) {
            throw "git add failed with exit code $LASTEXITCODE"
        }
        $msg = if ($CommitMessage) {
            $CommitMessage
        } else {
            "Publish $Level map ($Date, ${width}x${height}, $tileCount tiles)"
        }
        git commit -m $msg
        if ($LASTEXITCODE -ne 0) {
            throw "git commit failed with exit code $LASTEXITCODE"
        }
        Write-Host "Committed locally on branch $(git rev-parse --abbrev-ref HEAD). Run 'git push' when ready."
    } finally {
        Pop-Location
    }
}
