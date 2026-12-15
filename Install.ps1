# Extract the whole release first. Run .\Install.ps1 -WhatIf to preview.
# For a portable installation use .\Install.ps1 -VodkaDir 'D:\VODKA'.
[CmdletBinding(SupportsShouldProcess)]
param(
    [ValidateNotNullOrEmpty()]
    [string]$VodkaDir = (Join-Path $env:LOCALAPPDATA 'VODKA')
)

$ErrorActionPreference = 'Stop'
# Keep the script ASCII for Windows PowerShell 5.1.
$displayName = "Spoti$([char]0x03DD)y"

function Get-PlexifyDigest([string]$Path) {
    $hash = [Security.Cryptography.SHA256]::Create()
    try {
        $stream = [IO.File]::OpenRead($Path)
        try { [Convert]::ToBase64String($hash.ComputeHash($stream)) }
        finally { $stream.Dispose() }
    } finally { $hash.Dispose() }
}

function Test-PlexifyPath([string]$Path, [bool]$Directory) {
    if (!(Test-Path -LiteralPath $Path)) { return $false }
    $item = Get-Item -LiteralPath $Path -Force
    if ($item.PSProvider.Name -ne 'FileSystem' -or $item.PSIsContainer -ne $Directory -or
        ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Unexpected file type or link at $Path. Check the folder before installing."
    }
    return $true
}

if (!(Test-PlexifyPath $VodkaDir $true) -or
    !(Test-PlexifyPath (Join-Path $VodkaDir 'vodka.exe') $false)) {
    throw "Could not find vodka.exe in $VodkaDir. Use -VodkaDir with the folder containing vodka.exe."
}
$root = (Get-Item -LiteralPath $VodkaDir).FullName
if ($root -eq $PSScriptRoot -or $PSScriptRoot.StartsWith(
        $root.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase)) {
    throw 'Extract the ZIP to a separate folder outside VODKA and run Install.ps1 there.'
}
if (Get-Process -Name 'vodka','larp','game_scarlett_master','GTAVI','GTA6' -ErrorAction SilentlyContinue) {
    throw "Close VODKA and the game before installing $displayName."
}

$folders = @('mods', 'mods\Plexify')
$missing = @()
foreach ($folder in $folders) {
    if (!(Test-PlexifyPath (Join-Path $PSScriptRoot $folder) $true)) {
        throw "Missing $folder in the release. Extract the entire ZIP before installing."
    }
    $destination = Join-Path $root $folder
    if (!(Test-PlexifyPath $destination $true)) { $missing += $destination }
}

# Exactly one phone renderer. Keep the Digamma entry point and both players'
# data. Legacy Plexify/Digamma hosts are backed up outside mods.
$package = @('mods\Plexify\Player.dll','mods\Plexify\plex.txt.example','mods\Plexify\Spotify.exe','mods\Digamma.dll')
$conflicts = @('mods\Plexify\Plexify.exe','mods\Plexify.dll','mods\Digamma.asi')
if (Test-Path -LiteralPath (Join-Path $root 'mods\Spotify.dll')) {
    throw "Another phone renderer (Spotify.dll) is installed. Disable it outside mods before installing $displayName."
}
$backup = Join-Path $root ('Plexify-backup-' + (Get-Date -Format 'yyyyMMdd-HHmmss-fff'))
if (Test-Path -LiteralPath $backup) { throw "Backup already exists at $backup. Try again." }
$changes = @()
foreach ($name in ($package + $conflicts)) {
    $target = Join-Path $root $name
    $exists = Test-PlexifyPath $target $false
    $source = $null
    if ($name -in $package) {
        $source = Join-Path $PSScriptRoot $name
        if (!(Test-PlexifyPath $source $false)) { throw "Missing $name. Extract the entire ZIP again." }
        if ($exists -and (Get-PlexifyDigest $source) -ceq (Get-PlexifyDigest $target)) {
            continue
        }
    } elseif (!$exists) { continue }
    $changes += [pscustomobject]@{
        Name = $name; Source = $source; Target = $target; Exists = $exists
        Original = Join-Path $backup $name
        Stage = Join-Path $backup ('new-' + [IO.Path]::GetFileName($name))
        Saved = $false; Installed = $false
    }
}

if ($changes.Count) {
    $previous = @($changes | Where-Object Exists)
    $incoming = @($changes | Where-Object Source)
    if ($previous.Count) { Write-Output "Back up $($previous.Name -join ', ') to $backup." }
    if ($incoming.Count) { Write-Output "Install $($incoming.Name -join ', ')." }
    if (!$PSCmdlet.ShouldProcess($root, "Install $displayName with a shared phone renderer")) { return }
    $created = @()
    $staged = $false
    try {
        # Stage on the same volume so each move is atomic and refuses to overwrite.
        [void](New-Item -ItemType Directory -Path $backup)
        $staged = $true
        foreach ($file in $incoming) { [IO.File]::Copy($file.Source, $file.Stage, $false) }
        foreach ($folder in $missing) {
            [void][IO.Directory]::CreateDirectory($folder)
            $created = @($folder) + $created
        }
        foreach ($file in $previous) {
            [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($file.Original))
            [IO.File]::Move($file.Target, $file.Original)
            $file.Saved = $true
        }
        foreach ($file in $incoming) {
            [IO.File]::Move($file.Stage, $file.Target)
            $file.Installed = $true
        }
        if ($previous.Count) {
            $restore = @(
                'Close VODKA and the game.'
                foreach ($file in $incoming) { "Move $($file.Target) out of the mods folder." }
                "Copy this backup's mods folder into $root, keeping the same subfolders."
                'Leave plex.txt, preferences, saves and the Digamma folder in place.'
            )
            Set-Content -LiteralPath (Join-Path $backup 'Restore.txt') -Value $restore -Encoding UTF8
        }
    } catch {
        $cause = $_.Exception.Message
        $incomplete = $false
        foreach ($file in $changes) {
            try {
                if ($file.Installed) { [IO.File]::Move($file.Target, $file.Stage) }
                if ($file.Saved) { [IO.File]::Move($file.Original, $file.Target) }
            } catch {
                $incomplete = $true
                Write-Warning "Could not restore $($file.Target). $($_.Exception.Message)"
            }
        }
        if ($incomplete) {
            throw "Install failed. $cause Close the game and restore the remaining originals from $backup\mods."
        }
        foreach ($folder in $created) {
            try { [IO.Directory]::Delete($folder) } catch { Write-Warning "Kept folder $folder." }
        }
        if ($staged) {
            try {
                foreach ($file in $incoming) { [IO.File]::Delete($file.Stage) }
                [IO.File]::Delete((Join-Path $backup 'Restore.txt'))
                foreach ($folder in @("$backup\mods\Plexify", "$backup\mods", $backup)) {
                    if ([IO.Directory]::Exists($folder)) { [IO.Directory]::Delete($folder) }
                }
            } catch { Write-Warning "Some staging files remain in $backup." }
        }
        throw "Install failed. $cause Previous files are intact. Check permissions and try again."
    }
    if ($previous.Count) { Write-Output "For manual rollback, follow $backup\Restore.txt." }
    else { [IO.Directory]::Delete($backup) } # Empty staging folder only.
}
Write-Output "$displayName is installed in $root\mods. Existing app settings and Digamma data are unchanged."
if (!(Test-Path -LiteralPath (Join-Path $root 'mods\Plexify\plex.txt') -PathType Leaf) -and
    !(Test-Path -LiteralPath (Join-Path $root 'mods\Spotify\plex.txt') -PathType Leaf)) {
    Write-Output 'Copy mods\Plexify\plex.txt.example to mods\Plexify\plex.txt and set your Plex URL and token.'
}
Write-Output "Enable Digamma.dll in VODKA. Open $displayName from its sunset icon. Music plays through Windows."
