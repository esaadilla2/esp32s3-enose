param(
    [string]$Label = 'seluruh-data',
    [string]$Awal = '',
    [string]$Akhir = '',
    [string]$Base = 'http://localhost:3000',
    [switch]$Unggah,
    [string]$AlamatUnggah = 'https://iot5c-backend.mangoriver-1c297a6f.eastasia.azurecontainerapps.io',
    [int]$BatasWaktuLatex = 120,
    [string]$Gnuplot = 'C:\Program Files\gnuplot\bin\gnuplot.exe',
    [string]$Pdflatex = 'C:\Users\User\AppData\Local\Programs\MiKTeX\miktex\bin\x64\pdflatex.exe'
)

# jalankan.ps1 - satu perintah: Cosmos -> agregasi -> stat.json -> nilai.tex -> GNUPlot -> pdflatex -> PDF + hash
# Pemakaian: powershell -ExecutionPolicy Bypass -File .\jalankan.ps1 -Label desember-2026

$ErrorActionPreference = 'Stop'
$Akar = Split-Path -Parent $MyInvocation.MyCommand.Path

function Gagal($pesan) { Write-Host ("GAGAL: " + $pesan) -ForegroundColor Red; exit 1 }
function Langkah($nama) { Write-Host ("== " + $nama) -ForegroundColor Cyan }
function Pastikan-Ada($jalur, $keterangan) {
    if (-not (Test-Path -LiteralPath $jalur)) { Gagal ($keterangan + " tidak ditemukan: " + $jalur) }
}
function Jalankan-Python($skrip, $argumen) {
    & $script:Py $skrip @argumen
    if ($LASTEXITCODE -ne 0) { Gagal ($skrip + " keluar dengan kode " + $LASTEXITCODE) }
}

# --- 1. validasi parameter (mencegah penyuntikan lewat nama berkas / alamat)
if ($Label -notmatch '^[A-Za-z0-9._-]{1,40}$') { Gagal "Label hanya boleh huruf, angka, titik, garis bawah, atau strip (maks 40 karakter)." }
if ($Base -notmatch '^https?://[A-Za-z0-9.-]+(:[0-9]{1,5})?$') { Gagal "Alamat -Base tidak valid." }
if ($AlamatUnggah -notmatch '^(https://[A-Za-z0-9.-]+|http://localhost)(:[0-9]{1,5})?$') { Gagal "Alamat -AlamatUnggah harus https:// (atau http://localhost untuk uji lokal)." }
if ($Awal -ne '' -or $Akhir -ne '') {
    Gagal "Filter periode (-Awal/-Akhir) belum tersedia di backend. Jalankan tanpa kedua parameter itu; Label hanya menamai eksekusi."
}

# --- 2. alat yang dibutuhkan
$Py = $null
foreach ($kandidat in 'python', 'py') {
    $cmd = Get-Command $kandidat -ErrorAction SilentlyContinue
    if ($cmd) { $Py = $cmd.Source; break }
}
if (-not $Py) { Gagal "Python tidak ditemukan di PATH." }
Pastikan-Ada $Gnuplot "gnuplot.exe"
Pastikan-Ada $Pdflatex "pdflatex.exe"

# --- 3. backend harus hidup
$uri = [Uri]$Base
$klien = New-Object System.Net.Sockets.TcpClient
$hidup = $false
try { $hidup = $klien.ConnectAsync($uri.Host, $uri.Port).Wait(3000) } catch { $hidup = $false } finally { $klien.Close() }
if (-not $hidup) { Gagal ("Backend tidak menjawab di " + $Base + ". Jalankan backend (cargo run) dulu.") }

Set-Location $Akar
foreach ($d in 'hasil\mentah', 'hasil\dat', 'hasil\gbr', 'hasil\tex', 'hasil\jalan') {
    New-Item -ItemType Directory -Force -Path $d | Out-Null
}
Get-ChildItem 'hasil\gbr' -Filter *.pdf -ErrorAction SilentlyContinue | Remove-Item -Force

# --- 4. data -> statistik -> berkas .dat
Langkah "Mengambil data dari backend"
Jalankan-Python 'tools\agregasi.py' @('--base', $Base)
Pastikan-Ada 'hasil\mentah\manifest.json' "manifest hasil agregasi"

Langkah "Menghitung statistik (stat.json)"
Jalankan-Python 'tools\statistik.py' @()
Pastikan-Ada 'hasil\stat.json' "stat.json"

Langkah "Membangkitkan berkas .dat"
Jalankan-Python 'tools\bangkit_dat.py' @()

# --- 5. gambar GNUPlot (satu .gp per gambar, hanya bila .dat-nya ada)
Langkah "Membuat gambar GNUPlot"
foreach ($nama in 'inferensi', 'ota_timeline', 'latensi_cdf') {
    $dat = "hasil\dat\$nama.dat"
    if (-not (Test-Path -LiteralPath $dat)) {
        Write-Host ("   dilewati: " + $nama + " (tidak ada " + $dat + "); laporan memakai catatan pengganti")
        continue
    }
    & $Gnuplot "gnuplot\$nama.gp"
    if ($LASTEXITCODE -ne 0) { Gagal ("gnuplot " + $nama + " keluar dengan kode " + $LASTEXITCODE) }
    Pastikan-Ada "hasil\gbr\$nama.pdf" ("gambar " + $nama)
    Write-Host ("   ok: hasil\gbr\" + $nama + ".pdf")
}

# --- 6. nilai.tex dan potongan tabel (hanya dari stat.json)
Langkah "Membangkitkan nilai.tex dan tabel"
Jalankan-Python 'tools\bangkit_nilai.py' @()
Pastikan-Ada 'hasil\nilai.tex' "nilai.tex"
Jalankan-Python 'tools\bangkit_tabel.py' @()
Pastikan-Ada 'hasil\tex\penerimaan_alasan.tex' "potongan tabel penerimaan"

# --- 7. folder eksekusi terpisah: simpan semua berkas antara
$Stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$Run = Join-Path $Akar ("hasil\jalan\" + $Label + "_" + $Stamp)
$Build = Join-Path $Run 'build'
New-Item -ItemType Directory -Force -Path $Run, $Build | Out-Null

Copy-Item 'hasil\stat.json', 'hasil\nilai.tex' -Destination $Run
if (Test-Path 'hasil\stat.json.sha256') { Copy-Item 'hasil\stat.json.sha256' -Destination $Run }
foreach ($d in 'mentah', 'dat', 'gbr', 'tex') { Copy-Item ("hasil\" + $d) -Destination (Join-Path $Run $d) -Recurse }

Copy-Item 'templat\laporan.tex', 'templat\nilai_contoh.tex', 'hasil\nilai.tex' -Destination $Build
Copy-Item 'hasil\tex' -Destination (Join-Path $Build 'tex') -Recurse
Copy-Item 'hasil\gbr' -Destination (Join-Path $Build 'gbr') -Recurse

# --- 8. pdflatex terisolasi: tanpa shell escape, dengan batas waktu, dua kali jalan
function Kompilasi($pass) {
    $argumen = @('-interaction=nonstopmode', '-halt-on-error', '-no-shell-escape', 'laporan.tex')
    $p = Start-Process -FilePath $Pdflatex -ArgumentList $argumen -WorkingDirectory $Build -NoNewWindow -PassThru `
        -RedirectStandardOutput (Join-Path $Build ("pdflatex_" + $pass + ".out")) `
        -RedirectStandardError (Join-Path $Build ("pdflatex_" + $pass + ".err"))
    $null = $p.Handle
    if (-not $p.WaitForExit($BatasWaktuLatex * 1000)) {
        try { $p.Kill() } catch { }
        Gagal ("pdflatex pass " + $pass + " melewati batas waktu " + $BatasWaktuLatex + " detik")
    }
    $p.WaitForExit()
    if ($p.ExitCode -ne 0) { Gagal ("pdflatex pass " + $pass + " gagal (kode " + $p.ExitCode + "); lihat " + (Join-Path $Build 'laporan.log')) }
}
Langkah "Mengompilasi PDF (2 kali)"
Kompilasi 1
Kompilasi 2
$PdfBuild = Join-Path $Build 'laporan.pdf'
Pastikan-Ada $PdfBuild "laporan.pdf"

# --- 9. hasil akhir + hash
$PdfAkhir = Join-Path $Run ("laporan_" + $Label + ".pdf")
Copy-Item $PdfBuild $PdfAkhir
$hashPdf = (Get-FileHash -Algorithm SHA256 -LiteralPath $PdfAkhir).Hash.ToLower()
$hashStat = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $Run 'stat.json')).Hash.ToLower()
Set-Content -LiteralPath (Join-Path $Run 'laporan.sha256') -Value ($hashPdf + "  " + (Split-Path $PdfAkhir -Leaf)) -Encoding ASCII

$log = Join-Path $Build 'laporan.log'
$jumlahBox = @(Select-String -LiteralPath $log -Pattern 'Overfull|Underfull').Count
$jumlahRef = @(Select-String -LiteralPath $log -Pattern 'undefined').Count
$ukuran = (Get-Item -LiteralPath $PdfAkhir).Length

$ringkas = @(
    ("label        : " + $Label),
    ("dijalankan   : " + $Stamp),
    ("pdf          : " + $PdfAkhir + " (" + $ukuran + " byte)"),
    ("sha256 pdf   : " + $hashPdf),
    ("sha256 stat  : " + $hashStat),
    ("overfull/underfull: " + $jumlahBox),
    ("referensi/undefined: " + $jumlahRef)
)
Set-Content -LiteralPath (Join-Path $Run 'ringkasan.txt') -Value $ringkas -Encoding ASCII

if ($Unggah) {
    Langkah ("Mengunggah PDF ke " + $AlamatUnggah)
    $ukuranPdf = (Get-Item -LiteralPath $PdfAkhir).Length
    if ($ukuranPdf -gt 1048576) { Gagal "PDF melebihi batas unggah 1 MB." }
    $tokenAman = Read-Host "Token upload (tidak ditampilkan)" -AsSecureString
    $bstr = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($tokenAman)
    try {
        $token = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($bstr)
        if ($token -match '["\\\r\n]') { Gagal "Token mengandung karakter yang tidak didukung (tanda kutip atau garis miring terbalik)." }
        $curl = Get-Command curl.exe -ErrorAction SilentlyContinue
        if (-not $curl) { Gagal "curl.exe tidak ditemukan di Windows ini." }
        $berkasRespons = Join-Path $Build 'respons_unggah.txt'
        if (Test-Path -LiteralPath $berkasRespons) { Remove-Item -LiteralPath $berkasRespons }
        $pdfCurl = $PdfAkhir -replace '\\', '/'
        $outCurl = $berkasRespons -replace '\\', '/'
        $konfig = @(
            'silent',
            'max-time = 120',
            ('header = "X-Upload-Token: ' + $token + '"'),
            ('url = "' + $AlamatUnggah + '/reports/latex"'),
            ('form = "label=' + $Label + '"'),
            ('form = "pdf=@\"' + $pdfCurl + '\";type=application/pdf"'),
            ('output = "' + $outCurl + '"'),
            'write-out = "%{http_code}"'
        ) -join "`n"
        $kode = ($konfig | & $curl.Source -K -)
        $teksRespons = ''
        if (Test-Path -LiteralPath $berkasRespons) { $teksRespons = (Get-Content -LiteralPath $berkasRespons -Raw) }
        if ("$kode".Trim() -ne '200') {
            Gagal ("PDF sudah jadi di " + $PdfAkhir + " tetapi unggah gagal: HTTP " + "$kode".Trim() + " " + $teksRespons)
        }
        Write-Host ("Unggah berhasil: " + $teksRespons) -ForegroundColor Green
    } finally {
        $token = $null
        [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($bstr)
    }
}

Write-Host ""
Write-Host "SELESAI" -ForegroundColor Green
$ringkas | ForEach-Object { Write-Host $_ }
exit 0