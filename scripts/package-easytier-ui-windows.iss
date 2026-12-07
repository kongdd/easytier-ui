[Setup]
AppId=org.course-assistant.easytier-ui
AppName=EasyTier UI
AppVersion=0.1.0
DefaultDirName={autopf}\EasyTier UI
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
PrivilegesRequired=admin
OutputDir=..\dist
OutputBaseFilename=EasyTier-UI-Setup-x64

[Files]
Source: "{#RustDeskMsi}"; DestName: "rustdesk.msi"; Flags: dontcopy noencryption
Source: "{#Payload}\*"; Excludes: "rustdesk*.msi"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{commonprograms}\EasyTier UI"; Filename: "{app}\easytier-ui.exe"

[Code]
const
  MsiInstallKey = 'Software\RustDesk\InstallState\RustDesk';
  LegacyInstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{54E86BC2-6C85-41F3-A9EB-1A94AC9B1F93}_is1';
  RustDeskHash = 'ed73b724f3e35adadf5c8ec424a03fee88729b37b7553379719a50f2b99c65fd';

function InstalledAtKey(RootKey: Integer; Key: String): Boolean;
var
  Location: String;
begin
  Result := RegQueryStringValue(RootKey, Key, 'InstallLocation', Location) and
    (Location <> '') and FileExists(AddBackslash(Location) + 'RustDesk.exe');
end;

function RustDeskInstalled: Boolean;
begin
  Result := FileExists(ExpandConstant('{commonpf64}\RustDesk\RustDesk.exe')) or
    FileExists(ExpandConstant('{commonpf32}\RustDesk\RustDesk.exe')) or
    InstalledAtKey(HKLM64, MsiInstallKey) or InstalledAtKey(HKLM32, MsiInstallKey) or
    InstalledAtKey(HKLM64, LegacyInstallKey) or InstalledAtKey(HKLM32, LegacyInstallKey);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Msi: String;
  Code: Integer;
begin
  Result := '';
  if RustDeskInstalled then
    Exit;

  ExtractTemporaryFile('rustdesk.msi');
  Msi := ExpandConstant('{tmp}\rustdesk.msi');
  if CompareText(GetSHA256OfFile(Msi), RustDeskHash) <> 0 then
    Result := 'The bundled RustDesk installer failed checksum verification.'
  else if not Exec(ExpandConstant('{sys}\msiexec.exe'), '/i "' + Msi + '" /norestart', '',
    SW_SHOW, ewWaitUntilTerminated, Code) then
    Result := 'Unable to start the RustDesk installer.'
  else if (Code = 3010) or (Code = 1641) then begin
    NeedsRestart := True;
    Result := 'Restart Windows, then run the EasyTier UI installer again.';
  end else if Code = 1602 then
    Result := 'RustDesk installation was cancelled.'
  else if (Code <> 0) or not RustDeskInstalled then
    Result := Format('RustDesk installation could not be confirmed (MSI exit code %d).', [Code]);
end;
