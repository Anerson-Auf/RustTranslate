param([string]$Destination = "$PSScriptRoot\..\runtime")
$ErrorActionPreference = 'Stop'
$revision = '87416418657359cb625c412a48b6e1d6d41c29bd'
$models = @{
    eng='7D4322BD2A7749724879683FC3912CB542F19906C83BCC1A52132556427170B2'
    jpn='1F5DE9236D2E85F5FDF4B3C500F2D4926F8D9449F28F5394472D9E8D83B91B4D'
    jpn_vert='BF1E2640954691797E2DC14F38533E601B59EE37958698AE0F0B81DC6F09C71B'
    kor='6B85E11D9BBF07863B97B3523B1B112844C43E713DF8B66418A081FD1060B3B2'
}
function Get-VerifiedFile($Url, $Path, $Hash) {
    if ((Test-Path -LiteralPath $Path) -and (Get-FileHash -LiteralPath $Path).Hash -eq $Hash) { return }
    Invoke-WebRequest -Uri $Url -OutFile "$Path.part" -TimeoutSec 60
    if ((Get-FileHash -LiteralPath "$Path.part").Hash -ne $Hash) { throw "Invalid checksum for $Url" }
    Move-Item -LiteralPath "$Path.part" -Destination $Path -Force
}
New-Item -ItemType Directory -Force "$Destination\tessdata" | Out-Null
Get-VerifiedFile 'https://api.nuget.org/v3-flatcontainer/tesseract/5.2.0/tesseract.5.2.0.nupkg' "$Destination\tesseract.zip" '202D82FC7C7D8384DF7DA57206D5E1F456CCDABD648C46E67CDFAA3A911D4795'
$zip = [IO.Compression.ZipFile]::OpenRead((Resolve-Path "$Destination\tesseract.zip"))
try {
    foreach ($dll in 'leptonica-1.82.0.dll','tesseract50.dll') {
        [IO.Compression.ZipFileExtensions]::ExtractToFile($zip.GetEntry("x64/$dll"), "$Destination\$dll", $true)
    }
} finally { $zip.Dispose() }
foreach ($model in $models.Keys) {
    Get-VerifiedFile "https://raw.githubusercontent.com/tesseract-ocr/tessdata_fast/$revision/$model.traineddata" "$Destination\tessdata\$model.traineddata" $models[$model]
}
