; Cloudinary Manager Windows Installer (Inno Setup 6.7.4+)
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceExe
  #error Pass /DSourceExe=<path to CloudinaryManager.exe>
#endif

[Setup]
AppId={{7C4E91A2-8B3F-4D62-A9F1-4E2B6C8D9013}
AppName=Cloudinary Manager
AppVersion={#AppVersion}
AppVerName=Cloudinary Manager {#AppVersion}
AppPublisher=Ankesh Kumawat
AppPublisherURL=https://github.com/Ankesh-Kumawat/CloudinaryManager
AppSupportURL=https://github.com/Ankesh-Kumawat/CloudinaryManager/issues
AppUpdatesURL=https://github.com/Ankesh-Kumawat/CloudinaryManager/releases
VersionInfoVersion={#Copy(AppVersion, 1, Pos("-", AppVersion + "-") - 1)}
VersionInfoProductName=Cloudinary Manager
VersionInfoDescription=Cloudinary Manager Setup
DefaultDirName={localappdata}\Programs\CloudinaryManager
DisableProgramGroupPage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputBaseFilename=CloudinaryManager-{#AppVersion}-setup
SetupIconFile=..\crates\app\assets\brand\arke.ico
UninstallDisplayIcon={app}\CloudinaryManager.exe
UninstallDisplayName=Cloudinary Manager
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
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "CloudinaryManager.exe"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\NOTICE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD_PARTY_LICENSES.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Cloudinary Manager"; Filename: "{app}\CloudinaryManager.exe"
Name: "{autodesktop}\Cloudinary Manager"; Filename: "{app}\CloudinaryManager.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\CloudinaryManager.exe"; Description: "{cm:LaunchProgram,Cloudinary Manager}"; Flags: nowait postinstall skipifsilent
