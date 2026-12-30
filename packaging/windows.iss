; Builds dist\DopeDB-windows-x64-setup.exe for Inno Setup 6:
;
;   cargo build --release --locked -p dopedb-app -p dopedb-cli
;   python packaging\licenses.py x86_64-pc-windows-msvc dist\Licenses.txt
;   iscc /DVersion=0.9.0 packaging\windows.iss
;
; It installs for one person and needs no administrator.

[Setup]
; Never change this: Windows recognizes an installed DopeDB by it.
AppId={{AB4DF595-B91D-4D57-AA49-B6EF5E67BFAF}
AppName=DopeDB
AppVersion={#Version}
AppPublisher=DopeDB
AppPublisherURL=https://dopedb.dev
AppSupportURL=https://github.com/json-choi/dopedb/issues
DefaultDirName={autopf}\DopeDB
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SetupIconFile=..\assets\brand\icon.ico
UninstallDisplayIcon={app}\dopedb-app.exe
OutputDir=..\dist
OutputBaseFilename=DopeDB-windows-x64-setup
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "ko"; MessagesFile: "compiler:Languages\Korean.isl"

[Files]
Source: "..\target\release\dopedb-app.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\dopedb.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\Licenses.txt"; DestDir: "{app}"

[Icons]
Name: "{autoprograms}\DopeDB"; Filename: "{app}\dopedb-app.exe"

[Run]
Filename: "{app}\dopedb-app.exe"; Description: "{cm:LaunchProgram,DopeDB}"; Flags: nowait postinstall skipifsilent
