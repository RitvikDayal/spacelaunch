; Built by the release workflow: iscc /DVersion=0.3.2 installer\spacelaunch.iss
#ifndef Version
  #error Give the version: iscc /DVersion=x.y.z
#endif
#ifndef Bin
  #define Bin "..\target\release"
#endif

[Setup]
AppId={{6E1C2B0F-7E2B-4C0E-9B55-2D1B6D0F3A71}
AppName=SpaceLaunch
AppVersion={#Version}
UninstallDisplayName=SpaceLaunch
AppPublisher=SpaceLaunch
AppPublisherURL=https://github.com/RitvikDayal/spacelaunch
; For this user only, so it asks for no administrator.
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\SpaceLaunch
DisableProgramGroupPage=yes
DisableDirPage=yes
DisableReadyPage=yes
MinVersion=10.0
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile=spacelaunch.ico
UninstallDisplayIcon={app}\spacelaunch.ico
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
; An open orb holds the program file.
CloseApplications=force
RestartApplications=no
OutputDir=..\target\installer
OutputBaseFilename=spacelaunch-setup-x64

[Files]
Source: "{#Bin}\spacelaunch.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Bin}\spacelaunch-orb.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "spacelaunch.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\NOTICE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\SpaceLaunch"; Filename: "{app}\spacelaunch-orb.exe"; IconFilename: "{app}\spacelaunch.ico"

[Registry]
; The app itself sets this, in its first run or its settings.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "SpaceLaunch"; Flags: dontcreatekey uninsdeletevalue

[Run]
Filename: "{app}\spacelaunch-orb.exe"; Description: "Open SpaceLaunch"; Flags: nowait postinstall skipifsilent

[UninstallRun]
; Only the programs in this folder: another copy keeps running.
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -Command ""Get-Process spacelaunch,spacelaunch-orb -ErrorAction SilentlyContinue | Where-Object Path -like '{app}\*' | Stop-Process -Force; Start-Sleep 1"""; Flags: runhidden; RunOnceId: "CloseOrb"
