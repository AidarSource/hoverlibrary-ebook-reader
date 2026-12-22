[Setup]
AppId=HoverLibrary
AppName=HoverLibrary
AppVersion={#AppVersion}
DefaultDirName={autopf64}\HoverLibrary
DisableDirPage=no
DisableProgramGroupPage=yes
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
SetupIconFile=..\icon.ico
UninstallDisplayIcon={app}\HoverLibrary.exe
OutputDir=..\dist
OutputBaseFilename=HoverLibrary-Windows-Setup
WizardStyle=modern
AppMutex=HoverLibraryInstance
Compression=lzma2
SolidCompression=yes

[Messages]
SelectDirDesc=Choose where to install HoverLibrary. The folder name stays HoverLibrary.

[Tasks]
Name: desktopicon; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "..\dist\HoverLibrary\HoverLibrary.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\fonts\Inter-OFL.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\fonts\OpenSans-OFL.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\HoverLibrary"; Filename: "{app}\HoverLibrary.exe"; AppUserModelID: HoverLibrary
Name: "{autodesktop}\HoverLibrary"; Filename: "{app}\HoverLibrary.exe"; AppUserModelID: HoverLibrary; Tasks: desktopicon

[Run]
Filename: "{app}\HoverLibrary.exe"; Description: "Launch HoverLibrary"; Flags: postinstall nowait skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\.hoverlibrary-*.old"

[Code]
function NextButtonClick(CurPageID: Integer): Boolean;
var
  Dir: String;
begin
  Result := True;
  if CurPageID = wpSelectDir then
  begin
    Dir := RemoveBackslashUnlessRoot(WizardDirValue);
    if CompareText(ExtractFileName(Dir), 'HoverLibrary') = 0 then
      Dir := ExtractFileDir(Dir);
    WizardForm.DirEdit.Text := AddBackslash(Dir) + 'HoverLibrary';
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Earlier: String;
  Code, Tries: Integer;
begin
  Result := '';
  if ExtractFileName(ExpandConstant('{app}')) <> 'HoverLibrary' then
    Result := 'Select a destination ending in HoverLibrary.';
  if FileExists(ExpandConstant('{app}\Start Menu Shortcut.cmd')) then
    Result := 'This folder contains a portable copy. Choose another location.';
  if Result <> '' then
    Exit;
  if not RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{#SetupSetting("AppId")}_is1', 'UninstallString', Earlier) then
    Exit;
  Earlier := RemoveQuotes(Earlier);
  if not FileExists(Earlier) then
    Exit;
  if FileExists(ExpandConstant('{userdesktop}\HoverLibrary.lnk')) then
    WizardSelectTasks('desktopicon');
  if not ExecAsOriginalUser(Earlier, '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART', '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) then
  begin
    Result := 'Uninstall the earlier HoverLibrary copy in Windows Settings, then run Setup again.';
    Exit;
  end;
  for Tries := 1 to 50 do
    if FileExists(Earlier) then
      Sleep(100);
end;
