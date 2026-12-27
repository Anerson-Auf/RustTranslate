[Setup]
AppId={{80EBA96E-8511-4BBB-84F2-00C8468C68B2}
AppName=RustTranslate
AppVersion={#Version}
VersionInfoVersion={#Version}.0
DefaultDirName={localappdata}\Programs\RustTranslate
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
WizardStyle=modern
Compression=zip/5
OutputDir=..\dist
OutputBaseFilename=RustTranslate-{#Version}-windows-x64-setup
SetupIconFile=..\assets\rusttranslate.ico
UninstallDisplayIcon={app}\rusttranslate.exe
RestartApplications=no
[Languages]
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"
[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
[Files]
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Binary}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\runtime\*.dll"; DestDir: "{app}\runtime"; Flags: ignoreversion
Source: "..\runtime\det.onnx"; DestDir: "{app}\runtime"; Flags: ignoreversion
Source: "..\runtime\rec.onnx"; DestDir: "{app}\runtime"; Flags: ignoreversion
Source: "..\runtime\rec.yml"; DestDir: "{app}\runtime"; Flags: ignoreversion
Source: "..\runtime\ONNX-*.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "..\runtime\tessdata\*.traineddata"; DestDir: "{app}\runtime\tessdata"; Flags: ignoreversion
Source: "Apache-2.0.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "Leptonica.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "Notices.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
[Icons]
Name: "{autoprograms}\RustTranslate"; Filename: "{app}\rusttranslate.exe"
Name: "{autodesktop}\RustTranslate"; Filename: "{app}\rusttranslate.exe"; Tasks: desktopicon
[Run]
Filename: "{app}\rusttranslate.exe"; Description: "{cm:LaunchProgram,RustTranslate}"; Flags: postinstall nowait skipifsilent
Filename: "{app}\rusttranslate.exe"; Flags: nowait; Check: Relaunch
[Code]
function Relaunch(): Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
    if WizardSilent and (ParamStr(I) = '/RELAUNCH') then Result := True;
end;
