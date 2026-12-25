; C Drive Windows Installer (Inno Setup 6.7.4+)
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceExe
  #error Pass /DSourceExe=<path to CDrive.exe>
#endif

[Setup]
AppId={{7C4E91A2-8B3F-4D62-A9F1-4E2B6C8D9013}
AppName=C Drive
AppVersion={#AppVersion}
AppVerName=C Drive {#AppVersion}
AppPublisher=Ankesh Kumawat
AppPublisherURL=https://github.com/Ankesh-Kumawat/C-Drive
AppSupportURL=https://github.com/Ankesh-Kumawat/C-Drive/issues
AppUpdatesURL=https://github.com/Ankesh-Kumawat/C-Drive/releases
VersionInfoVersion={#Copy(AppVersion, 1, Pos("-", AppVersion + "-") - 1)}
VersionInfoProductName=C Drive
VersionInfoDescription=C Drive Setup
DefaultDirName={localappdata}\Programs\CDrive
DisableProgramGroupPage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputBaseFilename=CDrive-{#AppVersion}-setup
SetupIconFile=..\crates\app\assets\brand\arke.ico
UninstallDisplayIcon={app}\CDrive.exe
UninstallDisplayName=C Drive
WizardStyle=modern dynamic
Compression=lzma2/max
SolidCompression=yes
CloseApplications=yes
RestartApplications=no
SetupLogging=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "CDrive.exe"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\NOTICE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD_PARTY_LICENSES.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\C Drive"; Filename: "{app}\CDrive.exe"
Name: "{autodesktop}\C Drive"; Filename: "{app}\CDrive.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\CDrive.exe"; Description: "{cm:LaunchProgram,C Drive}"; Flags: nowait postinstall skipifsilent
