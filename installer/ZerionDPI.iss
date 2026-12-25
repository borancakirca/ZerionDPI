; Installs for the current user only, so Windows never asks for admin rights.
#ifndef Version
  #define Version "0.0.0"
#endif

[Setup]
AppId={{B0C6E8B1-5B0E-4C55-9C1B-7D2B7A4F9E31}
AppName=ZerionDPI
AppVersion={#Version}
AppPublisher=borancakirca
AppPublisherURL=https://github.com/borancakirca/ZerionDPI
DefaultDirName={localappdata}\Programs\ZerionDPI
DisableProgramGroupPage=yes
DisableDirPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
LicenseFile=..\LICENSE
SetupIconFile=..\assets\on.ico
UninstallDisplayIcon={app}\ZerionDPI.exe
OutputDir=..\dist
OutputBaseFilename=ZerionDPI-Setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=no

[Languages]
Name: "turkish"; MessagesFile: "compiler:Languages\Turkish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
turkish.Autostart=Bilgisayar açılınca ZerionDPI başlasın
english.Autostart=Start ZerionDPI when the computer starts

[Tasks]
Name: "autostart"; Description: "{cm:Autostart}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"

[Files]
Source: "..\target\release\ZerionDPI.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\ZerionDPI-cli.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\ZerionDPI"; Filename: "{app}\ZerionDPI.exe"
Name: "{autodesktop}\ZerionDPI"; Filename: "{app}\ZerionDPI.exe"; Tasks: desktopicon

[Registry]
; The same value that the switch in the app adds and removes.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "ZerionDPI"; ValueData: """{app}\ZerionDPI.exe"" --autostart"; Tasks: autostart

[Run]
Filename: "{app}\ZerionDPI.exe"; Description: "{cm:LaunchProgram,ZerionDPI}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\ZerionDPI.exe"; Parameters: "--quit"; RunOnceId: "Quit"

[UninstallDelete]
Type: filesandordirs; Name: "{localappdata}\ZerionDPI"

[Code]
// Close a running copy before its files are replaced.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  if FileExists(ExpandConstant('{app}\ZerionDPI.exe')) then
    Exec(ExpandConstant('{app}\ZerionDPI.exe'), '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Result := '';
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if Step = usPostUninstall then
    RegDeleteValue(HKEY_CURRENT_USER, 'Software\Microsoft\Windows\CurrentVersion\Run', 'ZerionDPI');
end;
