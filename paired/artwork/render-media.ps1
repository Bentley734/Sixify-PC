# Regenerate both apps' eight native first frames and the two contact sheets.
# Use the sibling Digamma PC checkout and its LLVM-MinGW. Windows PowerShell 5.1.
param([string]$AssetRoot = (Join-Path $PSScriptRoot '..\..'))
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
$compiler = Join-Path $root '..\Digamma\build\toolchain\bin\x86_64-w64-mingw32-clang.exe'
$program = Join-Path $root 'build\media-intro.exe'
[void][IO.Directory]::CreateDirectory((Split-Path -Parent $program))
& $compiler -std=gnu11 -O2 -ffunction-sections -fdata-sections "-I$root\..\Digamma\pc" "-I$root\..\Digamma" -DDIGAMMA_HAVE_GBA -DDIGAMMA_HAVE_NES -DDIGAMMA_HAVE_SNES -DDIGAMMA_HAVE_GENESIS (Join-Path $PSScriptRoot 'render-media.c') '-Wl,--gc-sections' -o $program -lgdi32 -lgdiplus
if ($LASTEXITCODE) {throw 'Media intro compilation failed'}

Push-Location -LiteralPath $AssetRoot
try {
    $names = 'iPhone','iPhone Dark','Liquid Glass','Liquid Glass Dark','Golden Hour','Golden Hour Dark','Vice Pink','Vice Pink Dark'
    foreach ($app in 'spotify','plex') {
        foreach ($name in $names) {
            $slug = $name.ToLowerInvariant().Replace(' ','-')
            $file = Get-Item -LiteralPath "paired\assets\icons\$app\$slug.rgba"
            if ($file.Length -ne 256*256*4) {throw "Invalid tile size for $app $name"}
        }
        New-Item -ItemType Directory -Force -Path "paired\assets\intro\$app" | Out-Null
    }
    & $program
    if ($LASTEXITCODE) {throw 'Media intro render failed'}
    New-Item -ItemType Directory -Force -Path 'docs' | Out-Null
    Add-Type -AssemblyName System.Drawing
    foreach ($app in 'spotify','plex') {
        $sheet = [Drawing.Bitmap]::new(1260,1194)
        $g = [Drawing.Graphics]::FromImage($sheet)
        $font = [Drawing.Font]::new('Segoe UI Semibold',20,[Drawing.GraphicsUnit]::Pixel)
        $format = [Drawing.StringFormat]::new()
        try {
            $g.Clear([Drawing.Color]::FromArgb(18,19,25))
            $g.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
            $g.PixelOffsetMode = [Drawing.Drawing2D.PixelOffsetMode]::Half
            $format.Alignment = [Drawing.StringAlignment]::Center
            for ($i=0; $i -lt $names.Count; $i++) {
                $slug = $names[$i].ToLowerInvariant().Replace(' ','-')
                $path = "paired\assets\intro\$app\$slug.png"
                $frame = [Drawing.Image]::FromFile((Resolve-Path -LiteralPath $path).Path)
                try {
                    if ($frame.Width -ne 864 -or $frame.Height -ne 1536) { throw "Unexpected frame size for $path" }
                    $x = 24 + 308 * ($i % 4)
                    $y = 24 + 580 * [Math]::Floor($i / 4)
                    $g.DrawImage($frame,[Drawing.Rectangle]::new($x,$y,288,512))
                    $g.DrawString($names[$i],$font,[Drawing.Brushes]::White,[Drawing.PointF]::new($x+144,$y+527),$format)
                } finally { $frame.Dispose() }
            }
            $sheet.Save((Join-Path (Get-Location).Path "docs\pc-$app-splashes.png"),[Drawing.Imaging.ImageFormat]::Png)
        } finally {
            $format.Dispose()
            $font.Dispose()
            $g.Dispose()
            $sheet.Dispose()
        }
    }
} finally { Pop-Location }
