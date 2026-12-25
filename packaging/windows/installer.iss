; Makes the installer. build.ps1 calls this and gives Source and Output.

#define Exe AddBackslash(Source) + "plainshell.exe"
; The name and the version come from the program itself.
#define Name GetStringFileInfo(Exe, "ProductName")
#define Version GetStringFileInfo(Exe, "ProductVersion")

[Setup]
; Never change this: a new version finds the old one by it.
AppId={{C1863E39-2849-4054-A6DE-7314A6085A9A}
AppName={#Name}
AppVersion={#Version}
AppVerName={#Name} {#Version}
AppPublisherURL=https://github.com/Eylexander/plainshell
AppSupportURL=https://github.com/Eylexander/plainshell/issues
AppUpdatesURL=https://github.com/Eylexander/plainshell/releases
VersionInfoVersion={#Version}
; For one user, so nobody needs an administrator.
PrivilegesRequired=lowest
DefaultDirName={autopf}\{#Name}
DisableProgramGroupPage=yes
DisableReadyPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Version 1703, the first with all the parts of Windows that the program uses.
MinVersion=10.0.15063
; A running copy has to close before its file can be replaced.
CloseApplications=yes
RestartApplications=no
SetupIconFile=..\icon.ico
UninstallDisplayIcon={app}\plainshell.exe
UninstallDisplayName={#Name}
WizardStyle=modern dynamic
Compression=lzma2/max
SolidCompression=yes
OutputDir={#Output}
OutputBaseFilename=plainshell-{#Version}-windows-x64-setup

[Tasks]
Name: desktop; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#AddBackslash(Source)}*"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#Name}"; Filename: "{app}\plainshell.exe"
Name: "{autodesktop}\{#Name}"; Filename: "{app}\plainshell.exe"; Tasks: desktop

[Run]
Filename: "{app}\plainshell.exe"; Description: "{cm:LaunchProgram,{#Name}}"; Flags: nowait postinstall skipifsilent

; The uninstaller removes only what it installed. The vault and the settings are somewhere else and stay.

[Code]
// Windows does not let anyone open the file of a running program for writing.
function Running: Boolean;
var
  Exe: String;
begin
  Exe := ExpandConstant('{app}\plainshell.exe');
  Result := False;
  if FileExists(Exe) then
    try
      TFileStream.Create(Exe, fmOpenReadWrite or fmShareExclusive).Free;
    except
      Result := True;
    end;
end;

// Without this, uninstalling with the app open would leave its file behind.
function InitializeUninstall: Boolean;
begin
  Result := not Running;
  while not Result and not UninstallSilent do begin
    if MsgBox('{#Name} is open. Close it, then try again.', mbError, MB_RETRYCANCEL) = IDCANCEL then
      Exit;
    Result := not Running;
  end;
end;
