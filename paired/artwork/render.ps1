# Optional. The committed PNGs are ready for normal offline builds.
# Regenerating them needs the sibling Digamma PC source and LLVM-MinGW.
$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..\..')
try {
    New-Item -ItemType Directory -Force -Path 'build','paired/assets/intro','docs' | Out-Null
    & ..\Digamma\build\toolchain\bin\x86_64-w64-mingw32-clang.exe -std=gnu11 -O2 -ffunction-sections -fdata-sections -I..\Digamma\pc -I..\Digamma -DDIGAMMA_HAVE_GBA -DDIGAMMA_HAVE_NES -DDIGAMMA_HAVE_SNES -DDIGAMMA_HAVE_GENESIS .\paired\artwork\render.c '-Wl,--gc-sections' -o .\build\intro-render.exe -lgdi32 -lgdiplus
    if ($LASTEXITCODE -ne 0) {throw 'Artwork compilation failed'}
    & .\build\intro-render.exe
    if ($LASTEXITCODE -ne 0) {throw 'Artwork render failed'}

    Add-Type -AssemblyName System.Drawing
    $names = 'iPhone','iPhone Dark','Liquid Glass','Liquid Glass Dark','Golden Hour','Golden Hour Dark','Vice Pink','Vice Pink Dark'
    $sheet = [Drawing.Bitmap]::new(1260,1194)
    $g = [Drawing.Graphics]::FromImage($sheet)
    $g.Clear([Drawing.Color]::FromArgb(18,19,25))
    $g.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.PixelOffsetMode = [Drawing.Drawing2D.PixelOffsetMode]::Half
    $font = [Drawing.Font]::new('Segoe UI Semibold',20,[Drawing.GraphicsUnit]::Pixel)
    $format = [Drawing.StringFormat]::new()
    $format.Alignment = [Drawing.StringAlignment]::Center
    try {
        for ($i=0; $i -lt $names.Count; $i++) {
            $path = 'paired/assets/intro/' + $names[$i].ToLowerInvariant().Replace(' ','-') + '.png'
            $frame = [Drawing.Image]::FromFile((Resolve-Path -LiteralPath $path).Path)
            try {
                if ($frame.Width -ne 864 -or $frame.Height -ne 1536) { throw "Unexpected frame size for $path" }
                $x = 24 + 308 * ($i % 4)
                $y = 24 + 580 * [Math]::Floor($i / 4)
                $g.DrawImage($frame,[Drawing.Rectangle]::new($x,$y,288,512))
                $g.DrawString($names[$i],$font,[Drawing.Brushes]::White,[Drawing.PointF]::new($x+144,$y+527),$format)
            } finally { $frame.Dispose() }
        }
        $sheet.Save((Join-Path (Get-Location).Path 'docs/pc-splashes.png'),[Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $format.Dispose()
        $font.Dispose()
        $g.Dispose()
        $sheet.Dispose()
    }
} finally {
    Pop-Location
}
