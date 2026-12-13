$envLines = Get-Content ".env"

$containerUrl = (
    $envLines |
    Where-Object { $_ -match '^AZURE_BLOB_CONTAINER_URL=' } |
    Select-Object -First 1
) -replace '^AZURE_BLOB_CONTAINER_URL=', ''

$sas = (
    $envLines |
    Where-Object { $_ -match '^AZURE_BLOB_SAS_TOKEN=' } |
    Select-Object -First 1
) -replace '^AZURE_BLOB_SAS_TOKEN=', ''

$containerUrl = $containerUrl.Trim().Trim('"')
$sas = $sas.Trim().Trim('"').TrimStart('?')

if (-not $containerUrl -or -not $sas -or $sas -eq 'TEMPEL_SAS_TOKEN_DI_SINI') {
    Write-Host "URL atau SAS belum diisi dengan benar."
    exit 1
}

$url = "$($containerUrl.TrimEnd('/'))/checkpoint-test.json?$sas"

$body = '{"sequence_number":123}'
$tempFile = Join-Path $env:TEMP 'checkpoint-test.json'
[System.IO.File]::WriteAllText(
    $tempFile,
    $body,
    [System.Text.UTF8Encoding]::new($false)
)

try {
    $put = Invoke-WebRequest `
        -Uri $url `
        -Method Put `
        -Headers @{
            'x-ms-blob-type' = 'BlockBlob'
            'x-ms-version' = '2023-11-03'
        } `
        -ContentType 'application/json' `
        -InFile $tempFile `
        -UseBasicParsing

    Write-Host "Upload HTTP:" $put.StatusCode

    $get = Invoke-WebRequest `
        -Uri $url `
        -Method Get `
        -Headers @{ 'x-ms-version' = '2023-11-03' } `
        -UseBasicParsing

    Write-Host "Download HTTP:" $get.StatusCode
    Write-Host "Isi checkpoint:" $get.Content
}
catch {
    Write-Host "Tes gagal."
    Write-Host "HTTP status: $([int]$_.Exception.Response.StatusCode)"

    if ($_.ErrorDetails.Message) {
        Write-Host "Detail Azure:"
        Write-Host $_.ErrorDetails.Message
    }
}
finally {
    Remove-Item $tempFile -ErrorAction SilentlyContinue
}