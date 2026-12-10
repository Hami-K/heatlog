; Inno Setup script for heatlog. Per-user install under %LOCALAPPDATA%, so
; no admin prompt is needed and the in-app updater can replace the files.
; Build:  ISCC.exe /DAppVersion=0.2.0 installer\heatlog.iss

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
AppId={{4C9F5B2E-18D7-4C44-9A3B-7F1A6E2D5C10}
AppName=heatlog
AppVersion={#AppVersion}
AppPublisher=Hami Khatri
AppPublisherURL=https://github.com/Hami-K/heatlog
AppSupportURL=https://github.com/Hami-K/heatlog/issues
DefaultDirName={localappdata}\Programs\heatlog
DefaultGroupName=heatlog
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=dist
OutputBaseFilename=heatlog-setup
SetupIconFile=heatlog.ico
UninstallDisplayIcon={app}\heatlog.ico
UninstallDisplayName=heatlog {#AppVersion}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
; Close a running heatlog so its files can be replaced during an update.
CloseApplications=yes
RestartApplications=no

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "..\target\release\heatlog-gui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\heatlog.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "heatlog.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
; Licences of the fonts bundled inside heatlog-gui.exe.
Source: "..\assets\fonts\*-OFL.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion

; AppUserModelID matches the id heatlog sets on its own window, so
; Windows treats a pinned shortcut and the running app as one app - which
; is what keeps a taskbar pin working after an in-app update.
[Icons]
Name: "{autoprograms}\heatlog"; Filename: "{app}\heatlog-gui.exe"; IconFilename: "{app}\heatlog.ico"; AppUserModelID: "HamiKhatri.heatlog"
Name: "{autodesktop}\heatlog"; Filename: "{app}\heatlog-gui.exe"; IconFilename: "{app}\heatlog.ico"; AppUserModelID: "HamiKhatri.heatlog"; Tasks: desktopicon

; "Start with Windows" is set from inside heatlog; uninstalling removes it,
; so Windows is not left starting a program that is gone. Never created here.
[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "heatlog"; Flags: uninsdeletevalue dontcreatekey

[Run]
; Windows caches icons by path; an upgrade that changes the icon would
; otherwise keep showing the old one in shortcuts and jump lists.
Filename: "{sys}\ie4uinit.exe"; Parameters: "-show"; Flags: runhidden nowait
Filename: "{app}\heatlog-gui.exe"; Description: "Start heatlog"; Flags: nowait postinstall skipifsilent
; v0.6.0 (heatlog.exe is the app, heatlog-cli.exe the command line): heatlog
; 0.5.4 and later install it by running this installer with /SILENT and
; exiting, so this script must then start heatlog.exe itself (no
; skipifsilent), remove the old heatlog-gui.exe, and point the shortcuts at
; heatlog.exe; the app must move its "Start with Windows" and "Always
; start as administrator" settings over to the new name.
