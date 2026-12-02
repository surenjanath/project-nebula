; Inno Setup script for Project Nebula (per-user install, no admin needed)
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
[Setup]
AppId={{6B1C2F4E-8E1D-4C5B-9A57-4E0B5A1D7C31}
AppName=Project Nebula
AppVersion={#AppVersion}
AppPublisher=Surenjanath Systems
AppPublisherURL=https://github.com/surenjanath/project-nebula
DefaultDirName={localappdata}\Programs\Project Nebula
DefaultGroupName=Project Nebula
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=..\..\dist
OutputBaseFilename=Project-Nebula-windows-setup
SetupIconFile=..\..\assets\Nebula.ico
UninstallDisplayIcon={app}\ProjectNebula.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[Files]
Source: "..\..\target\release\ProjectNebula.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\assets\Nebula.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\Project Nebula"; Filename: "{app}\ProjectNebula.exe"; IconFilename: "{app}\Nebula.ico"
Name: "{userdesktop}\Project Nebula"; Filename: "{app}\ProjectNebula.exe"; IconFilename: "{app}\Nebula.ico"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked
Name: "startup"; Description: "Start Project Nebula when I sign in"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "ProjectNebula"; ValueData: """{app}\ProjectNebula.exe"" --background"; Flags: uninsdeletevalue; Tasks: startup

[Run]
Filename: "{app}\ProjectNebula.exe"; Description: "Launch Project Nebula"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "taskkill"; Parameters: "/IM ProjectNebula.exe /F"; Flags: runhidden; RunOnceId: "KillNebula"
