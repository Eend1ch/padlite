# Draws icon.ico (own artwork: matte black circular disc with transparent background,
# white rounded d-pad and four white buttons, anti-aliased via GDI+).
#   powershell -ExecutionPolicy Bypass -File crates\ui\icons\make-icon.ps1
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

function New-RoundedRectPath([float]$x, [float]$y, [float]$w, [float]$h, [float]$r) {
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = [math]::Min($r * 2.0, [math]::Min($w, $h))
    if ($d -le 0.5) {
        $path.AddRectangle([System.Drawing.RectangleF]::new($x, $y, $w, $h))
        return $path
    }
    $path.AddArc($x, $y, $d, $d, 180, 90)
    $path.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $path.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90)
    $path.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $path.CloseFigure()
    return $path
}

function Render-IconBitmap([int]$size) {
    $bmp = New-Object System.Drawing.Bitmap($size, $size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.Clear([System.Drawing.Color]::Transparent)
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality

    $s = [float]$size
    # Matte black circular disc (#0D0D0F) with transparent outside
    $pad = $s * 0.02
    $discBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 13, 13, 15))
    $g.FillEllipse($discBrush, $pad, $pad, $s - 2.0 * $pad, $s - 2.0 * $pad)

    # White rounded D-pad on the left
    $whiteBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 248, 248, 248))
    $cx = $s * 0.315
    $cy = $s * 0.50
    $armW = $s * 0.112
    $armL = $s * 0.310
    $rad = $s * 0.022
    $vPath = New-RoundedRectPath ($cx - $armW / 2.0) ($cy - $armL / 2.0) $armW $armL $rad
    $hPath = New-RoundedRectPath ($cx - $armL / 2.0) ($cy - $armW / 2.0) $armL $armW $rad
    $g.FillPath($whiteBrush, $vPath)
    $g.FillPath($whiteBrush, $hPath)
    $vPath.Dispose(); $hPath.Dispose()

    # Four white circular buttons on the right
    $dotR = $s * 0.058
    foreach ($dot in @(@(0.685, 0.37), @(0.685, 0.63), @(0.565, 0.50), @(0.805, 0.50))) {
        $px = $s * $dot[0] - $dotR
        $py = $s * $dot[1] - $dotR
        $g.FillEllipse($whiteBrush, $px, $py, $dotR * 2.0, $dotR * 2.0)
    }

    $discBrush.Dispose()
    $whiteBrush.Dispose()
    $g.Dispose()
    return $bmp
}

function Convert-BitmapToDib([System.Drawing.Bitmap]$bmp) {
    $size = $bmp.Width
    $stream = New-Object System.IO.MemoryStream
    $writer = New-Object System.IO.BinaryWriter($stream)
    # BITMAPINFOHEADER; doubled height (XOR + 1-bit AND mask)
    $writer.Write([int]40); $writer.Write([int]$size); $writer.Write([int]($size * 2))
    $writer.Write([int16]1); $writer.Write([int16]32)
    foreach ($i in 1..6) { $writer.Write([int]0) }

    # Bottom-up 32-bit BGRA pixels
    for ($row = $size - 1; $row -ge 0; $row--) {
        for ($col = 0; $col -lt $size; $col++) {
            $c = $bmp.GetPixel($col, $row)
            $writer.Write([byte]$c.B)
            $writer.Write([byte]$c.G)
            $writer.Write([byte]$c.R)
            $writer.Write([byte]$c.A)
        }
    }

    # 1-bit AND mask (1 = transparent where alpha == 0, padded to 4-byte rows)
    $maskStride = [int]([math]::Floor(($size + 31) / 32) * 4)
    $maskRow = New-Object byte[] $maskStride
    for ($row = $size - 1; $row -ge 0; $row--) {
        [Array]::Clear($maskRow, 0, $maskStride)
        for ($col = 0; $col -lt $size; $col++) {
            if ($bmp.GetPixel($col, $row).A -eq 0) {
                $maskRow[[int]([math]::Floor($col / 8))] = $maskRow[[int]([math]::Floor($col / 8))] -bor (0x80 -shr ($col % 8))
            }
        }
        $writer.Write($maskRow)
    }

    $writer.Flush()
    return $stream.ToArray()
}

$sizes = 256, 64, 48, 32, 24, 16
$images = foreach ($size in $sizes) {
    $bmp = Render-IconBitmap $size
    try {
        if ($size -ge 256) {
            # PNG-compressed 256x256 entry (standard Windows Vista+ ICO format)
            $ms = New-Object System.IO.MemoryStream
            $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
            , $ms.ToArray()
        } else {
            , (Convert-BitmapToDib $bmp)
        }
    } finally {
        $bmp.Dispose()
    }
}

$file = New-Object System.IO.MemoryStream
$writer = New-Object System.IO.BinaryWriter($file)
$writer.Write([int16]0); $writer.Write([int16]1); $writer.Write([int16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $dim = if ($sizes[$i] -ge 256) { 0 } else { $sizes[$i] }
    $writer.Write([byte]$dim); $writer.Write([byte]$dim)
    $writer.Write([byte]0); $writer.Write([byte]0)
    $writer.Write([int16]1); $writer.Write([int16]32)
    $writer.Write([int]$images[$i].Length); $writer.Write([int]$offset)
    $offset += $images[$i].Length
}
foreach ($image in $images) { $writer.Write([byte[]]$image) }
$writer.Flush()
[System.IO.File]::WriteAllBytes((Join-Path $PSScriptRoot 'icon.ico'), $file.ToArray())
