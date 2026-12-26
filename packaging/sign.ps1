param([switch]$Initialize, [string]$Installer, [string]$Version)
$ErrorActionPreference = 'Stop'
$root = "$env:LOCALAPPDATA\RustTranslate\Signing"
$key = "$root\release.dpapi"
$public = "$PSScriptRoot\update.der"
$rsa = [Security.Cryptography.RSA]::Create(3072)
$scope = [Security.Cryptography.DataProtectionScope]::CurrentUser
if ($Initialize) {
    if ((Test-Path $key) -or (Test-Path $public)) { throw 'Signing identity already exists' }
    New-Item -ItemType Directory -Force $root | Out-Null
    $sealed = [Security.Cryptography.ProtectedData]::Protect($rsa.ExportPkcs8PrivateKey(), $null, $scope)
    [IO.File]::WriteAllBytes($key, $sealed)
    [IO.File]::WriteAllBytes($public, $rsa.ExportRSAPublicKey())
    $fixture = [Text.Encoding]::UTF8.GetBytes('RustTranslate/windows-x64/0.0.0/' + (Get-FileHash $public).Hash.ToLowerInvariant())
    [IO.File]::WriteAllBytes("$PSScriptRoot\fixture.sig", $rsa.SignData($fixture, [Security.Cryptography.HashAlgorithmName]::SHA256, [Security.Cryptography.RSASignaturePadding]::Pkcs1))
    return
}
if ($Version -cnotmatch '^\d+\.\d+\.\d+$' -or !(Test-Path -LiteralPath $Installer)) { throw 'Installer and version required' }
$private = [Security.Cryptography.ProtectedData]::Unprotect([IO.File]::ReadAllBytes($key), $null, $scope)
$used = 0
$rsa.ImportPkcs8PrivateKey($private, [ref]$used)
if ([Convert]::ToBase64String($rsa.ExportRSAPublicKey()) -cne [Convert]::ToBase64String([IO.File]::ReadAllBytes($public))) {
    throw 'Wrong signing key'
}
$payload = [Text.Encoding]::UTF8.GetBytes("RustTranslate/windows-x64/$Version/" + (Get-FileHash -LiteralPath $Installer).Hash.ToLowerInvariant())
[IO.File]::WriteAllBytes("$Installer.sig", $rsa.SignData($payload, [Security.Cryptography.HashAlgorithmName]::SHA256, [Security.Cryptography.RSASignaturePadding]::Pkcs1))
