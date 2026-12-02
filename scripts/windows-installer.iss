; Inno Setup script for Reframe-windows-x86_64-setup.exe, compiled by scripts/package-windows.sh from the
; already verified dist/Reframe folder. REFRAME_VERSION comes from the environment (the Cargo version).
; Per-user install (no administrator prompt) into %LOCALAPPDATA%\Programs\Reframe, so the in-app updater
; (crates/update) can rewrite the folder; it carries reframe-package.txt like the zip does.
; The wizard art (graphite ground, the mark, the wordmark, a timeline cut by a playhead) and reframe.ico are
; generated from the brand masters by scripts/brand-assets.sh.
; Authenticode signing is not done (needs the owner's certificate).
#define Version GetEnv("REFRAME_VERSION")
#if Version == ""
  #error REFRAME_VERSION is not set
#endif
#define Brand "..\crates\app\assets\brand"

[Setup]
AppId={{DCFDA243-8CA1-4FC2-9771-E51F173C4101}
AppName=Reframe
AppVersion={#Version}
AppVerName=Reframe {#Version}
AppPublisher=Reframe contributors
AppPublisherURL=https://github.com/skepjandi/reframe
AppSupportURL=https://github.com/skepjandi/reframe/issues
AppUpdatesURL=https://github.com/skepjandi/reframe/releases
AppCopyright=Mozilla Public License 2.0
DefaultDirName={autopf}\Reframe
DefaultGroupName=Reframe
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=yes
RestartApplications=no
UninstallDisplayName=Reframe
UninstallDisplayIcon={app}\reframe-app.exe
VersionInfoVersion={#Version}.0
VersionInfoProductName=Reframe
VersionInfoDescription=Reframe setup
VersionInfoCompany=Reframe contributors
OutputDir=..\dist
OutputBaseFilename=Reframe-windows-x86_64-setup
Compression=lzma2/ultra64
SolidCompression=yes
SetupIconFile={#Brand}\reframe.ico
LicenseFile=..\LICENSE
WizardStyle=modern
WizardSizePercent=120,110
WizardImageFile={#Brand}\installer\wizard-164.bmp,{#Brand}\installer\wizard-328.bmp
WizardSmallImageFile={#Brand}\installer\wizard-small-55.bmp,{#Brand}\installer\wizard-small-110.bmp
WizardImageBackColor=$12100F
DisableWelcomePage=no
DisableReadyPage=yes
ShowLanguageDialog=no

[Messages]
WelcomeLabel1=Welcome to Reframe
WelcomeLabel2=Reframe is a local-first video editor: your projects and media stay on this computer, with no account and no watermark.%n%nSetup installs Reframe {#Version} for your user account only. No administrator rights are needed.%n%nClick Next to continue.
FinishedHeadingLabel=Reframe is ready
FinishedLabel=Reframe {#Version} is installed. Launch it from the Start menu or the desktop shortcut whenever you like.

[Files]
Source: "..\dist\Reframe\*"; DestDir: "{app}"; Flags: recursesubdirs createallsubdirs ignoreversion

[Icons]
Name: "{autoprograms}\Reframe"; Filename: "{app}\reframe-app.exe"; Comment: "Edit video locally with Reframe"
Name: "{autodesktop}\Reframe"; Filename: "{app}\reframe-app.exe"; Comment: "Edit video locally with Reframe"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Shortcuts:"

[Run]
Filename: "{app}\reframe-app.exe"; Description: "Launch Reframe"; Flags: nowait postinstall skipifsilent
