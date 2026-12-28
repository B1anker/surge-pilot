; Surge Pilot native Windows installer (Inno Setup 6).
; Standard Windows wizard: welcome -> choose install folder -> extra shortcuts -> progress -> finish & launch.
; Per-user install (no UAC by default), no console windows, uninstall entry in Windows Settings.

#ifndef AppVersion
  #define AppVersion "0.3.5"
#endif

#define MyAppName "Surge Pilot"
#define MyAppExeName "surge-pilot.exe"
#define MyAppURL "https://github.com/B1anker/surge-pilot"

[Setup]
AppId={{8E2D6C1A-4B57-4C93-A0F1-7D3B9E5A2C48}
AppName={#MyAppName}
AppVersion={#AppVersion}
AppVerName={#MyAppName} {#AppVersion}
AppPublisher={#MyAppName}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}/issues
AppUpdatesURL={#MyAppURL}/releases
DefaultDirName={localappdata}\Programs\Surge Pilot
DefaultGroupName={#MyAppName}
UninstallDisplayName={#MyAppName}
UninstallDisplayIcon={app}\{#MyAppExeName}
PrivilegesRequired=lowest
DisableDirPage=no
UsePreviousAppDir=yes
AppendDefaultDirName=yes
DisableProgramGroupPage=yes
DisableWelcomePage=no
ShowLanguageDialog=no
SetupIconFile=..\assets\AppIcon.ico
OutputDir=..\target
OutputBaseFilename=Surge-Pilot-Setup-{#AppVersion}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no
ChangesAssociations=no

[Languages]
Name: "chinesesimplified"; MessagesFile: "{#SourcePath}ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\target\installer-stage\surge-pilot.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\installer-stage\README-Windows.md"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#MyAppName}}"; Flags: nowait postinstall skipifsilent
