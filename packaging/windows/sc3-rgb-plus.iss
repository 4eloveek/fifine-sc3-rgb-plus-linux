; Native Rust/PySide6 port. Original UI/protocol: wopln/FIFINE-SC3-RGB-Plus v2.5.2.
#ifndef AppVersion
  #error AppVersion is required
#endif
#ifndef AppSource
  #error AppSource is required
#endif
#ifndef PackageOutput
  #error PackageOutput is required
#endif

[Setup]
AppId={{F0E3C661-F718-4A33-A9EF-A2513EF93D9B}
AppName=FIFINE SC3 RGB+ (Rust)
AppVersion={#AppVersion}
AppPublisher=SC3 RGB+ contributors
AppPublisherURL=https://github.com/4eloveek/fifine-sc3-rgb-plus-linux
DefaultDirName={localappdata}\Programs\FIFINE SC3 RGB+ Rust
DefaultGroupName=FIFINE SC3 RGB+ (Rust)
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Qt 6.12 supports Windows 10 1809 (17763) and Windows 11.
MinVersion=10.0.17763
DisableProgramGroupPage=yes
OutputDir={#PackageOutput}
OutputBaseFilename=sc3-rgb-plus-{#AppVersion}-windows-preview-x64-Setup
SetupIconFile={#AppSource}\sc3-rgb-plus.ico
UninstallDisplayIcon={app}\sc3-rgb-plus.exe
LicenseFile={#AppSource}\LICENSE
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#AppSource}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\FIFINE SC3 RGB+"; Filename: "{app}\sc3-rgb-plus.exe"
Name: "{autodesktop}\FIFINE SC3 RGB+"; Filename: "{app}\sc3-rgb-plus.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\sc3-rgb-plus.exe"; Description: "{cm:LaunchProgram,FIFINE SC3 RGB+}"; Flags: nowait postinstall skipifsilent

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "FIFINE SC3 RGB+ Rust"; Flags: uninsdeletevalue
