[Setup]
AppName=Noir
AppVersion=0.1.0
AppPublisher=Rico
DefaultDirName={autopf}\Noir
DefaultGroupName=Noir
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=dist
OutputBaseFilename=NoirSetup
UninstallDisplayIcon={app}\noir.exe
Compression=lzma2
SolidCompression=yes

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "target\release\noir.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "target\release\*.dll"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{autoprograms}\Noir"; Filename: "{app}\noir.exe"
Name: "{autodesktop}\Noir"; Filename: "{app}\noir.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\noir.exe"; Description: "Start Noir"; Flags: nowait postinstall skipifsilent
