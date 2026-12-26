param([Parameter(Mandatory)][string]$Binary)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..").Path
$version = (Get-Item -LiteralPath $Binary).VersionInfo.ProductVersion
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw "Invalid version $version" }
$vswhere = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio\Installer\vswhere.exe'
$vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
$crt = Get-ChildItem "$vs\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT\msvcp140.dll" | Sort-Object FullName -Descending | Select-Object -First 1
if (!$crt) { throw 'MSVC runtime not found' }
foreach ($dll in 'msvcp140.dll','vcruntime140.dll','vcruntime140_1.dll') {
    Copy-Item -LiteralPath (Join-Path $crt.DirectoryName $dll) -Destination "$root\runtime\$dll"
}
$compiler = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Inno Setup 6\ISCC.exe'
& $compiler '/Qp' "/DVersion=$version" "/DBinary=$((Resolve-Path $Binary).Path)" "$PSScriptRoot\setup.iss"
if ($LASTEXITCODE) { throw 'Packaging failed' }
