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

; The command line tool was removed in v0.6.1: take away an older copy.
[InstallDelete]
Type: files; Name: "{app}\heatlog-cli.exe"
Type: files; Name: "{app}\heatlog-cli.exe.old"

[Files]
Source: "..\target\release\heatlog.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "heatlog.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
; Licences of the fonts bundled inside heatlog.exe.
Source: "..\assets\fonts\*-OFL.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion

; AppUserModelID matches the id heatlog sets on its own window, so
; Windows treats a pinned shortcut and the running app as one app - which
; is what keeps a taskbar pin working after an in-app update.
[Icons]
Name: "{autoprograms}\heatlog"; Filename: "{app}\heatlog.exe"; IconFilename: "{app}\heatlog.ico"; AppUserModelID: "HamiKhatri.heatlog"
Name: "{autodesktop}\heatlog"; Filename: "{app}\heatlog.exe"; IconFilename: "{app}\heatlog.ico"; AppUserModelID: "HamiKhatri.heatlog"; Tasks: desktopicon

; "Start with Windows" is set from inside heatlog; uninstalling removes it,
; so Windows is not left starting a program that is gone. Never created here.
[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "heatlog"; Flags: uninsdeletevalue dontcreatekey

[Run]
; Windows caches icons by path; an upgrade that changes the icon would
; otherwise keep showing the old one in shortcuts and jump lists.
Filename: "{sys}\ie4uinit.exe"; Parameters: "-show"; Flags: runhidden nowait
Filename: "{app}\heatlog.exe"; Description: "Start heatlog"; Flags: nowait postinstall skipifsilent

[Code]
// Before v0.6.0 the app was heatlog-gui.exe and heatlog.exe the command
// line. heatlog's updater installs v0.6.0 by running this installer with
// /SILENT and exiting, so this code finishes the move.
const
  OldApp = 'heatlog-gui.exe';

// Points the shortcuts in Folder that open the old app at the new one.
// Load and Save keep the rest of a shortcut, including the
// AppUserModelID that ties a taskbar pin to the running app.
procedure RepointShortcuts(Folder: String);
var
  Shell, Link: Variant;
  Found: TFindRec;
  Old, Target, Icon: String;
begin
  Old := ExpandConstant('{app}\') + OldApp;
  if not FindFirst(Folder + '\*.lnk', Found) then
    exit;
  try
    Shell := CreateOleObject('WScript.Shell');
    repeat
      try
        Link := Shell.CreateShortcut(Folder + '\' + Found.Name);
        Target := Link.TargetPath;
        Icon := Link.IconLocation;
        if CompareText(Target, Old) = 0 then begin
          Link.TargetPath := ExpandConstant('{app}\heatlog.exe');
          if Pos(Lowercase(OldApp), Lowercase(Icon)) > 0 then
            Link.IconLocation := ExpandConstant('{app}\heatlog.exe') + ',0';
          Link.Save;
        end;
      except
        Log('Could not check shortcut ' + Found.Name);
      end;
    until not FindNext(Found);
  except
    Log('Could not check the shortcuts in ' + Folder);
  end;
  FindClose(Found);
end;

// Offers to put back the Windows settings heatlog changed. Some (in HKLM)
// need administrator rights, so a second try asks Windows for them.
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  LogFile, App: String;
  Changes: AnsiString;
  Code: Integer;
begin
  if CurUninstallStep <> usUninstall then
    exit;
  LogFile := ExpandConstant('{userappdata}\heatlog\tweaks.json');
  App := ExpandConstant('{app}\heatlog.exe');
  // An empty log is "[]": nothing to put back.
  if UninstallSilent or not FileExists(App) or not LoadStringFromFile(LogFile, Changes)
     or (Pos('"key"', Changes) = 0) then
    exit;
  if MsgBox('heatlog changed some Windows settings for you. Put them back as they were?',
            mbConfirmation, MB_YESNO) <> IDYES then
    exit;
  if Exec(App, '--undo-tweaks', '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0) then
    exit;
  if MsgBox('Some settings need administrator rights to put back. Try again as administrator?',
            mbConfirmation, MB_YESNO) = IDYES then
    ShellExec('runas', App, '--undo-tweaks', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  I, Code: Integer;
  Old: String;
begin
  if CurStep <> ssPostInstall then
    exit;
  Old := ExpandConstant('{app}\') + OldApp;
  // The old app may still be closing after starting this update.
  for I := 1 to 20 do begin
    if (not FileExists(Old)) or DeleteFile(Old) then
      break;
    Sleep(500);
  end;
  DeleteFile(Old + '.old');
  RepointShortcuts(ExpandConstant('{userappdata}\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar'));
  RepointShortcuts(ExpandConstant('{userdesktop}'));
  RepointShortcuts(ExpandConstant('{userprograms}'));
  // Installed from inside heatlog, which has exited: start the new one.
  if WizardSilent then
    ExecAsOriginalUser(ExpandConstant('{app}\heatlog.exe'), '', '', SW_SHOWNORMAL, ewNoWait, Code);
end;
