# Convert the source artwork to the shared renderer's 256px RGBA tile format.
# Run only when the artwork changes. The normal build embeds the prepared files.
param(
    [ValidateSet('digamma','spotify','plex')][string]$App = 'digamma',
    [string]$DigammaHeader
)
$ErrorActionPreference = 'Stop'
$sub = if ($App -eq 'digamma') {''} else {"\$App"}
Add-Type -AssemblyName System.Drawing
$root = Split-Path -Parent $PSScriptRoot
$dest = [IO.Directory]::CreateDirectory((Join-Path $root "assets\icons$sub")).FullName
$docs = [IO.Directory]::CreateDirectory((Join-Path $root '..\docs')).FullName
# Keep the decorative rim, excluding transparent padding outside each disc.
$tiles = @(
    @('iphone',            'iPhone',           17,22,1210),
    @('iphone-dark',       'iPhone Dark',      21,21,1210),
    @('liquid-glass',      'Liquid Glass',     19,22,1210),
    @('liquid-glass-dark', 'Liquid Glass Dark',22,22,1210),
    @('golden-hour',       'Golden Hour',      21,22,1210),
    @('golden-hour-dark',  'Golden Hour Dark', 22,23,1208),
    @('vice-pink',         'Vice Pink',        36,36,1976),
    @('vice-pink-dark',    'Vice Pink Dark',   22,24,1208)
)
$headers = @{}
$sheet = [Drawing.Bitmap]::new(960,522)
$grid = [Drawing.Graphics]::FromImage($sheet)
$font = [Drawing.Font]::new('Segoe UI',18,[Drawing.FontStyle]::Bold,[Drawing.GraphicsUnit]::Pixel)
$format = [Drawing.StringFormat]::new()
try {
    $grid.Clear([Drawing.Color]::FromArgb(15,16,24))
    $grid.TextRenderingHint = [Drawing.Text.TextRenderingHint]::AntiAliasGridFit
    $grid.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $grid.PixelOffsetMode = [Drawing.Drawing2D.PixelOffsetMode]::Half
    $format.Alignment = [Drawing.StringAlignment]::Center
    for ($n=0; $n -lt $tiles.Count; ++$n) {
        $key,$label,$left,$top,$diameter = $tiles[$n]
        $art = [Drawing.Bitmap]::new((Join-Path $PSScriptRoot "icons$sub\$key.png"))
        $tile = [Drawing.Bitmap]::new(256,256)
        $graphics = [Drawing.Graphics]::FromImage($tile)
        try {
            # The two original Vice Pink discs share the existing 2048px framing.
            # Find the opaque rim of each new transparent media variant on both axes.
            if ($App -ne 'digamma' -and $key -ne 'vice-pink') {
                $w=$art.Width
                $h=$art.Height
                $cx=[int]($w/2)
                $cy=[int]($h/2)
                $l=$r=$t=$b=0
                while ($l -lt $cx -and $art.GetPixel($l,$cy).A -lt 235) { $l++ }
                while ($r -lt $cx -and $art.GetPixel(($w-1-$r),$cy).A -lt 235) { $r++ }
                while ($t -lt $cy -and $art.GetPixel($cx,$t).A -lt 235) { $t++ }
                while ($b -lt $cy -and $art.GetPixel($cx,($h-1-$b)).A -lt 235) { $b++ }
                $diameter = [Math]::Min(($w-$l-$r),($h-$t-$b))-6
                if ($diameter -lt 0.9*$w) { throw "Expected a full disc in $key" }
                $left=[int](($w+$l-$r-$diameter)/2)
                $top=[int](($h+$t-$b-$diameter)/2)
            }
            $graphics.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
            $graphics.PixelOffsetMode = [Drawing.Drawing2D.PixelOffsetMode]::Half
            $graphics.DrawImage($art,[Drawing.Rectangle]::new(0,0,256,256),$left,$top,$diameter,$diameter,[Drawing.GraphicsUnit]::Pixel)
            $pixels = [byte[]]::new(256*256*4)
            $i=0
            for ($y=0; $y -lt 256; $y++) {
                for ($x=0; $x -lt 256; $x++) {
                    $pixel = $tile.GetPixel($x,$y)
                    $radius = [Math]::Sqrt(($x-127.5)*($x-127.5)+($y-127.5)*($y-127.5))
                    $alpha = [byte]($pixel.A*[Math]::Max(0.0,[Math]::Min(1.0,128.25-$radius)))
                    $pixels[$i++]=$pixel.R
                    $pixels[$i++]=$pixel.G
                    $pixels[$i++]=$pixel.B
                    $pixels[$i++]=$alpha
                    if ($alpha -ne $pixel.A) { $tile.SetPixel($x,$y,[Drawing.Color]::FromArgb($alpha,$pixel)) }
                }
            }
            if ($pixels[3] -ne 0 -or $tile.GetPixel(128,128).A -lt 245) { throw "Unexpected alpha for $key" }
            [IO.File]::WriteAllBytes((Join-Path $dest "$key.rgba"),$pixels)
            if ($App -eq 'spotify' -or ($App -eq 'digamma' -and $DigammaHeader)) {
                # Prepare native 72px tiles for the two Settings pickers.
                $header = [Drawing.Bitmap]::new(72,72)
                $g = [Drawing.Graphics]::FromImage($header)
                try {
                    $g.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
                    $g.PixelOffsetMode = [Drawing.Drawing2D.PixelOffsetMode]::Half
                    $g.DrawImage($tile,[Drawing.Rectangle]::new(0,0,72,72))
                    $data = $header.LockBits([Drawing.Rectangle]::new(0,0,72,72),[Drawing.Imaging.ImageLockMode]::ReadOnly,$header.PixelFormat)
                    $bytes = [byte[]]::new(72*72*4)
                    [Runtime.InteropServices.Marshal]::Copy($data.Scan0,$bytes,0,$bytes.Length)
                    $header.UnlockBits($data)
                    if ($App -eq 'spotify') {
                        $headerDir = [IO.Directory]::CreateDirectory((Join-Path $root 'assets\headers\spotify')).FullName
                        [IO.File]::WriteAllBytes((Join-Path $headerDir "$key.bgra"),$bytes)
                    } else {
                        $headers[$key] = $bytes
                    }
                } finally { $g.Dispose(); $header.Dispose() }
            }
            $cx=120+240*($n%4)
            $y=28+246*[int][Math]::Floor($n/4)
            $grid.DrawImage($tile,[Drawing.Rectangle]::new(($cx-90),$y,180,180))
            $grid.DrawString($label,$font,[Drawing.Brushes]::White,[Drawing.PointF]::new($cx,($y+192)),$format)
        } finally { $graphics.Dispose(); $art.Dispose(); $tile.Dispose() }
    }
    $sheet.Save((Join-Path $docs "pc-$App-icons.png"),[Drawing.Imaging.ImageFormat]::Png)
    if ($App -eq 'digamma' -and $DigammaHeader) {
        $out = [Text.StringBuilder]::new()
        [void]$out.AppendLine('/* Generated by paired/artwork/icons.ps1 -DigammaHeader. Order matches enum menu_style. */')
        [void]$out.AppendLine('#pragma once')
        [void]$out.AppendLine('#include <stdint.h>')
        [void]$out.AppendLine('static const uint32_t icon_tiles[8][72][72] = {')
        foreach ($key in 'iphone','iphone-dark','liquid-glass','liquid-glass-dark','golden-hour','vice-pink','golden-hour-dark','vice-pink-dark') {
            [void]$out.AppendLine("    { /* $key */")
            for ($y=0; $y -lt 72; $y++) {
                $line = for ($x=0; $x -lt 72; $x++) {
                    '0x{0:x8}' -f [BitConverter]::ToUInt32($headers[$key],4*($y*72+$x))
                }
                [void]$out.AppendLine('        {' + ($line -join ',') + '},')
            }
            [void]$out.AppendLine('    },')
        }
        [void]$out.AppendLine('};')
        $path = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($DigammaHeader)
        [IO.File]::WriteAllText($path,$out.ToString().Replace("`r`n","`n"),[Text.Encoding]::ASCII)
    }
} finally { $grid.Dispose(); $sheet.Dispose(); $font.Dispose(); $format.Dispose() }
