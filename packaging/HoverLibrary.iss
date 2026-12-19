[Setup]
AppId=HoverLibrary
AppName=HoverLibrary
AppVersion={#AppVersion}
DefaultDirName={autopf64}\HoverLibrary
DisableDirPage=no
DisableProgramGroupPage=yes
PrivilegesRequired=admin
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
SetupIconFile=..\icon.ico
UninstallDisplayIcon={app}\HoverLibrary.exe
OutputDir=..\dist
OutputBaseFilename=HoverLibrary-Setup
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
begin
  Result := '';
  if ExtractFileName(ExpandConstant('{app}')) <> 'HoverLibrary' then
    Result := 'Select a destination ending in HoverLibrary.';
  if FileExists(ExpandConstant('{app}\Start Menu Shortcut.cmd')) then
    Result := 'This folder contains a portable copy. Choose another location.';
end;
