# Avvia l'app compilata su una cartella di prova e controlla che legga le foto e crei le miniature.
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing, System.Windows.Forms

$photos = Join-Path $env:RUNNER_TEMP "Foto"
foreach ($album in "Viaggi\2023-05 Camogli", "Natale 2022") {
    $dir = New-Item -ItemType Directory -Force (Join-Path $photos $album)
    foreach ($i in 1..6) {
        $bmp = New-Object Drawing.Bitmap 1600, 1200
        $g = [Drawing.Graphics]::FromImage($bmp)
        $g.Clear([Drawing.Color]::FromArgb(40 * $i, 120, 255 - 40 * $i))
        $g.Dispose()
        $bmp.Save("$dir\IMG_2023051${i}_101010.jpg", [Drawing.Imaging.ImageFormat]::Jpeg)
        $bmp.Dispose()
    }
}

$app = Start-Process "target\release\demess.exe" -ArgumentList "`"$photos`"" -PassThru
$data = Join-Path $env:LOCALAPPDATA "com.nyryus.demess"
$thumbs = 0
foreach ($i in 1..60) {
    Start-Sleep 1
    if ($app.HasExited) { throw "L'app si è chiusa con codice $($app.ExitCode)" }
    $thumbs = @(Get-ChildItem "$data\thumbs" -Recurse -Filter *.jpg -ErrorAction SilentlyContinue).Count
    if ($thumbs -ge 12) { break }
}
Start-Sleep 5
$b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
$shot = New-Object Drawing.Bitmap $b.Width, $b.Height
[Drawing.Graphics]::FromImage($shot).CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size)
$shot.Save((Join-Path (Get-Location) "smoke.png"))
Stop-Process -Id $app.Id
if ($thumbs -lt 12) { throw "Miniature create: $thumbs su 12" }
"Miniature create: $thumbs"
