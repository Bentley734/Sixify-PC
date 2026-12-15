# Integration test using a disposable ZIP layout and a fake VODKA installation.
$ErrorActionPreference = 'Stop'
$project = Split-Path -Parent $PSScriptRoot
$build = [IO.Directory]::CreateDirectory((Join-Path $project 'build')).FullName
$case = Join-Path $build ('install-test-' + [guid]::NewGuid().ToString('N'))
$zip = Join-Path $case 'release'
$target = Join-Path $case 'Test [VODKA]'
$installer = Join-Path $zip 'Install.ps1'
$player = 'mods\Plexify\Player.dll'
$desktop = 'mods\Plexify\Sixify.exe'
$spotifyDesktop = 'mods\Plexify\Spotify.exe'
$oldDesktop = 'mods\Plexify\Plexify.exe'
$prototype = 'mods\Spotify\Spotify.exe'
$example = 'mods\Plexify\plex.txt.example'
$plugin = 'mods\Digamma.dll'
$settings = 'mods\Plexify\plex.txt'

# Keep the process check independent of any running game, only for this fixture.
function Get-Process {
    if ($VodkaDir -ne $target) { throw 'Expected the disposable VODKA target.' }
}

function Write-PlexifyFixture([string]$Root, [string]$Name, [string]$Value) {
    $path = Join-Path $Root $Name
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path))
    [IO.File]::WriteAllText($path, $Value)
}

function Assert-PlexifyFile([string]$Root, [string]$Name, [string]$Value) {
    $path = Join-Path $Root $Name
    if ([IO.File]::ReadAllText($path) -cne $Value) { throw "Unexpected content at $path." }
}

function Assert-PlexifyFailure([string]$Reason) {
    try { & $installer -VodkaDir $target | Out-Null }
    catch {
        if ($_.Exception.Message -notlike "*$Reason*") { throw }
        return
    }
    throw "Expected failure mentioning $Reason."
}

[void](New-Item -ItemType Directory -Path $case)
try {
    Write-PlexifyFixture $zip $plugin 'first'
    Write-PlexifyFixture $zip $player 'player 1'
    Write-PlexifyFixture $zip $settings 'never copy'
    Write-PlexifyFixture $zip 'mods\other.dll' 'unrelated'
    Copy-Item -LiteralPath (Join-Path $project 'Install.ps1') -Destination $installer
    Assert-PlexifyFailure 'vodka.exe'
    Write-PlexifyFixture $target 'vodka.exe' 'placeholder'
    Assert-PlexifyFailure 'plex.txt.example'
    Write-PlexifyFixture $zip $example 'template 1'
    Assert-PlexifyFailure 'Sixify.exe'
    Write-PlexifyFixture $zip $desktop 'desktop 1'
    & $installer -VodkaDir $target -WhatIf | Out-Null
    if (Test-Path -LiteralPath "$target\mods") { throw 'Preview made changes.' }
    & $installer -VodkaDir $target | Out-Null
    $files = @(Get-ChildItem -LiteralPath "$target\mods" -File -Recurse)
    if ($files.Count -ne 4) { throw 'Unexpected files copied.' }
    Assert-PlexifyFile $target $plugin 'first'
    Assert-PlexifyFile $target $player 'player 1'
    Assert-PlexifyFile $target $desktop 'desktop 1'
    Assert-PlexifyFile $target $example 'template 1'

    Write-PlexifyFixture $target $oldDesktop 'former desktop'
    Write-PlexifyFixture $target $spotifyDesktop 'Spotify desktop'
    Write-PlexifyFixture $target $prototype 'unrelated player'
    Write-PlexifyFixture $target $settings 'local settings'
    Write-PlexifyFixture $target 'mods\Plexify\settings.txt' 'theme and volume'
    Write-PlexifyFixture $target 'mods\Plexify\queue.txt' 'queue'
    Write-PlexifyFixture $target 'mods\Plexify\preferences.bin' 'local preferences'
    Write-PlexifyFixture $target 'mods\Digamma\Player.dll' 'existing emulator'
    Write-PlexifyFixture $target 'mods\PlexVideo\Player.dll' 'existing video'
    Write-PlexifyFixture $target 'mods\PlexVideo\prefs.bin' 'video preferences'
    Write-PlexifyFixture $target 'mods\Plexify.dll' 'old dll'
    Write-PlexifyFixture $target 'mods\Spotify\plex.txt' 'legacy settings'
    Write-PlexifyFixture $target 'plugins\gta6-custom-radio.asi' 'separate station'
    Write-PlexifyFixture $target 'mods\Digamma.asi' 'old asi'
    Write-PlexifyFixture $zip $plugin 'second'
    Write-PlexifyFixture $zip $player 'player 2'
    Write-PlexifyFixture $zip $desktop 'desktop 2'
    Write-PlexifyFixture $zip $example 'template 2'
    # A future or local renderer must block the entire plan before any moves.
    Assert-PlexifyFailure 'Unrecognized shared renderer'
    Assert-PlexifyFile $target $plugin 'first'
    Assert-PlexifyFile $target $player 'player 1'
    Assert-PlexifyFile $target $oldDesktop 'former desktop'
    Assert-PlexifyFile $target $spotifyDesktop 'Spotify desktop'
    # Stand in for a known release only inside the disposable ZIP.
    $old = '1DE10854B435C068F155E8331CC889FFA641CF524F29D2E153AF752A94F43EBB'
    $digest = (Get-FileHash -LiteralPath (Join-Path $target $plugin)).Hash
    [IO.File]::WriteAllText($installer, [IO.File]::ReadAllText($installer).Replace($old, $digest))
    # The last move fails after all other originals have been backed up.
    $lock = [IO.File]::Open("$target\mods\Digamma.asi", 'Open', 'Read', 'None')
    try { Assert-PlexifyFailure 'Previous files are intact' } finally { $lock.Dispose() }
    Assert-PlexifyFile $target $plugin 'first'
    Assert-PlexifyFile $target $player 'player 1'
    Assert-PlexifyFile $target $desktop 'desktop 1'
    Assert-PlexifyFile $target $example 'template 1'
    Assert-PlexifyFile $target 'mods\Plexify.dll' 'old dll'
    Assert-PlexifyFile $target 'mods\Digamma.asi' 'old asi'
    Assert-PlexifyFile $target $oldDesktop 'former desktop'
    Assert-PlexifyFile $target $spotifyDesktop 'Spotify desktop'
    Assert-PlexifyFile $target $prototype 'unrelated player'

    & $installer -VodkaDir $target | Out-Null
    & $installer -VodkaDir $target | Out-Null
    $backups = @(Get-ChildItem -LiteralPath $target -Directory -Filter 'Plexify-backup-*')
    if ($backups.Count -ne 1) { throw 'Expected one backup after install, rollback, update and rerun.' }
    $backup = $backups[0].FullName
    Assert-PlexifyFile $backup $plugin 'first'
    Assert-PlexifyFile $backup $player 'player 1'
    Assert-PlexifyFile $backup $desktop 'desktop 1'
    Assert-PlexifyFile $backup $oldDesktop 'former desktop'
    Assert-PlexifyFile $backup $spotifyDesktop 'Spotify desktop'
    if (Test-Path -LiteralPath (Join-Path $target $spotifyDesktop)) { throw 'Spotify desktop still installed.' }
    if (Test-Path -LiteralPath (Join-Path $target $oldDesktop)) { throw 'Old desktop still installed.' }
    Assert-PlexifyFile $target $prototype 'unrelated player'
    Assert-PlexifyFile $backup $example 'template 1'
    Assert-PlexifyFile $backup 'mods\Plexify.dll' 'old dll'
    Assert-PlexifyFile $backup 'mods\Digamma.asi' 'old asi'
    if (!(Test-Path -LiteralPath "$backup\Restore.txt")) { throw 'Missing rollback instructions.' }
    if (!(Select-String -LiteralPath "$backup\Restore.txt" -SimpleMatch $desktop -Quiet)) { throw 'Missing desktop rollback step.' }
    if (Get-ChildItem -LiteralPath "$target\mods" -Filter 'Plexify.*' -File) { throw 'Duplicate renderer.' }
    Assert-PlexifyFile $target 'mods\Spotify\plex.txt' 'legacy settings'
    Assert-PlexifyFile $target 'plugins\gta6-custom-radio.asi' 'separate station'
    Assert-PlexifyFile $target $plugin 'second'
    Assert-PlexifyFile $target $player 'player 2'
    Assert-PlexifyFile $target $desktop 'desktop 2'
    Assert-PlexifyFile $target $example 'template 2'
    Assert-PlexifyFile $target $settings 'local settings'
    Assert-PlexifyFile $target 'mods\Plexify\settings.txt' 'theme and volume'
    Assert-PlexifyFile $target 'mods\Plexify\queue.txt' 'queue'
    Assert-PlexifyFile $target 'mods\Plexify\preferences.bin' 'local preferences'
    Assert-PlexifyFile $target 'mods\Digamma\Player.dll' 'existing emulator'
    Assert-PlexifyFile $target 'mods\PlexVideo\Player.dll' 'existing video'
    Assert-PlexifyFile $target 'mods\PlexVideo\prefs.bin' 'video preferences'
    Write-Output 'Music player installer passed preview, fresh install, update, rollback and no-op reinstall.'
} finally {
    $scratch = Get-Item -LiteralPath $case
    if ($scratch.Parent.FullName -eq $build -and $scratch.Name -match '^install-test-[0-9a-f]{32}$' -and
        !($scratch.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        Remove-Item -LiteralPath $scratch.FullName -Recurse -Force
    }
}
