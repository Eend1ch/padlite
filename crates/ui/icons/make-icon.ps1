# Draws icon.ico (own artwork: a disc with a d-pad and four dots).
#   powershell -ExecutionPolicy Bypass -File crates\ui\icons\make-icon.ps1
$ErrorActionPreference = 'Stop'

# x, y in 0..1; returns B, G, R, A
function Get-Color([double]$x, [double]$y) {
    $dx = $x - 0.5; $dy = $y - 0.5
    if ($dx * $dx + $dy * $dy -gt 0.2304) { return 0, 0, 0, 0 }
    $cx = [math]::Abs($x - 0.31); $cy = [math]::Abs($y - 0.5)
    if (($cx -le 0.05 -and $cy -le 0.15) -or ($cx -le 0.15 -and $cy -le 0.05)) { return 255, 255, 255, 255 }
    foreach ($dot in @(@(0.69, 0.37), @(0.69, 0.63), @(0.57, 0.5), @(0.81, 0.5))) {
        $px = $x - $dot[0]; $py = $y - $dot[1]
        if ($px * $px + $py * $py -le 0.0036) { return 255, 255, 255, 255 }
    }
    return 214, 108, 44, 255
}

$sizes = 64, 48, 32, 16
$images = foreach ($size in $sizes) {
    $stream = New-Object System.IO.MemoryStream
    $writer = New-Object System.IO.BinaryWriter($stream)
    # BITMAPINFOHEADER; doubled height: pixels plus mask
    $writer.Write([int]40); $writer.Write([int]$size); $writer.Write([int]($size * 2))
    $writer.Write([int16]1); $writer.Write([int16]32)
    foreach ($i in 1..6) { $writer.Write([int]0) }
    # rows bottom-up
    for ($row = $size - 1; $row -ge 0; $row--) {
        for ($column = 0; $column -lt $size; $column++) {
            $color = Get-Color (($column + 0.5) / $size) (($row + 0.5) / $size)
            $writer.Write([byte[]]$color)
        }
    }
    # 1-bit mask is unused with alpha but required by the format
    $mask = [int]([math]::Floor(($size + 31) / 32) * 4 * $size)
    $writer.Write((New-Object byte[] $mask))
    $writer.Flush()
    , $stream.ToArray()
}

$file = New-Object System.IO.MemoryStream
$writer = New-Object System.IO.BinaryWriter($file)
$writer.Write([int16]0); $writer.Write([int16]1); $writer.Write([int16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $writer.Write([byte]$sizes[$i]); $writer.Write([byte]$sizes[$i])
    $writer.Write([byte]0); $writer.Write([byte]0)
    $writer.Write([int16]1); $writer.Write([int16]32)
    $writer.Write([int]$images[$i].Length); $writer.Write([int]$offset)
    $offset += $images[$i].Length
}
foreach ($image in $images) { $writer.Write([byte[]]$image) }
$writer.Flush()
[System.IO.File]::WriteAllBytes((Join-Path $PSScriptRoot 'icon.ico'), $file.ToArray())
