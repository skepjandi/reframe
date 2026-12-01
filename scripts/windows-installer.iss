; Inno Setup script for Reframe-windows-x86_64-setup.exe, compiled by scripts/package-windows.sh from the
; already verified dist/Reframe folder. REFRAME_VERSION comes from the environment (the Cargo version).
; Per-user install (no administrator prompt) into %LOCALAPPDATA%\Programs\Reframe, so the in-app updater
; (crates/update) can rewrite the folder; it carries reframe-package.txt like the zip does.
; Authenticode signing is not done (needs the owner's certificate).
#define Version GetEnv("REFRAME_VERSION")
#if Version == ""
  #error REFRAME_VERSION is not set
#endif

[Setup]
AppId={{DCFDA243-8CA1-4FC2-9771-E51F173C4101}
AppName=Reframe
AppVersion={#Version}
AppVerName=Reframe {#Version}
AppPublisher=Reframe contributors
AppPublisherURL=https://github.com/skepjandi/reframe
DefaultDirName={autopf}\Reframe
DefaultGroupName=Reframe
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayIcon={app}\reframe-app.exe
OutputDir=..\dist
OutputBaseFilename=Reframe-windows-x86_64-setup
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern

[Files]
Source: "..\dist\Reframe\*"; DestDir: "{app}"; Flags: recursesubdirs createallsubdirs ignoreversion

[Icons]
Name: "{autoprograms}\Reframe"; Filename: "{app}\reframe-app.exe"
Name: "{autodesktop}\Reframe"; Filename: "{app}\reframe-app.exe"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Run]
Filename: "{app}\reframe-app.exe"; Description: "Launch Reframe"; Flags: nowait postinstall skipifsilent
