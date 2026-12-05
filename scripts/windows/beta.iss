[Setup]
AppId=ORIS.Windows.Beta
AppName=ORIS Beta
AppVersion={#GetEnv("ORIS_BETA_TAG")}
DefaultDirName={localappdata}\Programs\ORIS Beta
DefaultGroupName=ORIS Beta
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
; Windows 11 desktop and the Windows Server 2022 build runner.
MinVersion=10.0.20348
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\oris-desktop.exe
OutputDir={#GetEnv("RUNNER_TEMP")}
OutputBaseFilename=ORIS-{#GetEnv("ORIS_BETA_TAG")}-Windows-x64-Setup
Compression=lzma2
SolidCompression=yes

[Files]
Source: "{#GetEnv("ORIS_BETA_PAYLOAD")}\*"; DestDir: "{app}"; Excludes: "development-artifacts.json"; Flags: recursesubdirs createallsubdirs ignoreversion

[Icons]
Name: "{group}\ORIS Beta"; Filename: "{app}\oris-service.exe"; Parameters: "--launch-user"; IconFilename: "{app}\oris-desktop.exe"; WorkingDir: "{app}"

[Run]
Filename: "{app}\oris-service.exe"; Parameters: "--launch-user"; Description: "Open ORIS Beta"; Flags: postinstall nowait skipifsilent
