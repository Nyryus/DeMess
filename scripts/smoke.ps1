# Avvia l'app compilata su una cartella di prova e controlla che legga le foto,
# crei le miniature e le mostri davvero nella finestra.
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing, System.Windows.Forms

# Ogni foto ha un colore suo: le miniature sono indicizzate per contenuto, due uguali conterebbero una volta.
$photos = Join-Path $env:RUNNER_TEMP "Foto"
$colors = @()
$green = 60
foreach ($album in "Viaggi\2023-05 Camogli", "Natale 2022") {
    $dir = New-Item -ItemType Directory -Force (Join-Path $photos $album)
    foreach ($i in 1..6) {
        $color = [Drawing.Color]::FromArgb(40 * $i, $green, 255 - 40 * $i)
        $colors += $color
        $bmp = New-Object Drawing.Bitmap 1600, 1200
        $g = [Drawing.Graphics]::FromImage($bmp)
        $g.Clear($color)
        $g.Dispose()
        $bmp.Save("$dir\IMG_2023051${i}_101010.jpg", [Drawing.Imaging.ImageFormat]::Jpeg)
        $bmp.Dispose()
    }
    $green += 80
}

function Find-Colors {
    $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $shot = New-Object Drawing.Bitmap $b.Width, $b.Height
    [Drawing.Graphics]::FromImage($shot).CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size)
    $shot.Save((Join-Path (Get-Location) "smoke.png"))
    $hits = @(0) * $colors.Count
    for ($y = 0; $y -lt $b.Height; $y += 12) {
        for ($x = 0; $x -lt $b.Width; $x += 12) {
            $p = $shot.GetPixel($x, $y)
            for ($k = 0; $k -lt $colors.Count; $k++) {
                $c = $colors[$k]
                if ([Math]::Abs($p.R - $c.R) -lt 10 -and [Math]::Abs($p.G - $c.G) -lt 10 -and [Math]::Abs($p.B - $c.B) -lt 10) { $hits[$k]++ }
            }
        }
    }
    $shot.Dispose()
    @($hits | Where-Object { $_ -ge 20 }).Count
}

$app = Start-Process "target\release\demess.exe" -ArgumentList "`"$photos`"" -PassThru
$data = Join-Path $env:LOCALAPPDATA "com.nyryus.demess"
$thumbs = 0
$visible = 0
foreach ($i in 1..40) {
    Start-Sleep 1
    if ($app.HasExited) { throw "L'app si è chiusa con codice $($app.ExitCode)" }
    $thumbs = @(Get-ChildItem "$data\thumbs" -Recurse -Filter *.jpg -ErrorAction SilentlyContinue).Count
    if ($thumbs -ge 12) { $visible = Find-Colors }
    # Lo schermo del runner è piccolo: basta vedere le prime righe della griglia.
    if ($visible -ge 4) { break }
}
if ($thumbs -lt 12) { Find-Colors | Out-Null }
Stop-Process -Id $app.Id
"Miniature create: $thumbs su 12, visibili nella finestra: $visible"
if ($thumbs -lt 12) { throw "Mancano miniature" }
if ($visible -lt 4) { throw "Le foto non si vedono nella finestra" }
