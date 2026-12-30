[Setup]
AppId=ProjectNoirBrowser
AppName=Noir
AppVersion=0.2.0
AppPublisher=Rico
DefaultDirName={autopf}\Noir
DisableProgramGroupPage=yes
DisableWelcomePage=no
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
WizardStyle=modern dark hidebevels
WizardImageFile=packaging\wizard.bmp
WizardSmallImageFile=packaging\wizard-small.bmp
SetupIconFile=packaging\noir.ico
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=dist
OutputBaseFilename=NoirSetup
UninstallDisplayIcon={app}\noir.exe
Compression=lzma2
SolidCompression=yes

[Messages]
WelcomeLabel1=Good evening.
WelcomeLabel2=Noir is about to move in.%n%nNo AI. Encrypted history. Tabs that nap while you game.
FinishedHeadingLabel=Lights out.
FinishedLabel=Noir is installed. Nothing here is watching you. Except you.

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"

[Files]
Source: "target\release\noir.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "target\release\*.dll"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{autoprograms}\Noir"; Filename: "{app}\noir.exe"
Name: "{autodesktop}\Noir"; Filename: "{app}\noir.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\noir.exe"; Description: "Start Noir"; Flags: nowait postinstall skipifsilent

[Code]
procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if (Step = usPostUninstall) and not UninstallSilent then
    if MsgBox('Also delete your Noir settings and encrypted history?', mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
      DelTree(ExpandConstant('{userappdata}\Noir'), True, True, True);
end;
