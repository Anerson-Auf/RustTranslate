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
$det = 'https://huggingface.co/PaddlePaddle/PP-OCRv5_mobile_det_onnx/resolve/e6f4fa85f00e168c862bc462aebca69eef9b3d3d'
$rec = 'https://huggingface.co/PaddlePaddle/PP-OCRv5_mobile_rec_onnx/resolve/ed152b8b495f84de93cda5709d768548a9127622'
Get-VerifiedFile "$det/inference.onnx" "$Destination\det.onnx" 'A431985659DC921974177A95ADCFBB90FD9E51989A5E04D70D0B75F597B6E61D'
Get-VerifiedFile "$rec/inference.onnx" "$Destination\rec.onnx" 'DA72DC72CA4DC220DF0DFDE68C1DEDC31C58D3E76A25871122E5056227D50092'
Get-VerifiedFile "$rec/inference.yml" "$Destination\rec.yml" '5DFEB2777F6D0DB8177D8128A8ACFCF6E6276DC4AC73EA3BF0DC06D6A5E85D8E'
$ort = 'onnxruntime-win-x64-1.22.1'
Get-VerifiedFile "https://github.com/microsoft/onnxruntime/releases/download/v1.22.1/$ort.zip" "$Destination\ort.zip" '855276CD4BE3CDA14FE636C69EB038D75BF5BCD552BDA1193A5D79C51F436DFE'
$zip = [IO.Compression.ZipFile]::OpenRead((Resolve-Path "$Destination\ort.zip"))
try {
    $files = @{'lib/onnxruntime.dll'='onnxruntime.dll';'LICENSE'='ONNX-LICENSE.txt';'ThirdPartyNotices.txt'='ONNX-ThirdPartyNotices.txt'}
    foreach ($entry in $files.Keys) {
        [IO.Compression.ZipFileExtensions]::ExtractToFile($zip.GetEntry("$ort/$entry"), "$Destination\$($files[$entry])", $true)
    }
} finally { $zip.Dispose() }
