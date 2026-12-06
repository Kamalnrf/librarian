; The Windows installer, built by Inno Setup in the release workflow:
;   iscc /DVersion=0.2.0 /DSource=target\release /DOut=dist app\windows\librarian.iss
; It installs for the current user only, so it asks for no administrator rights, adds a Start menu
; entry, and puts the folder holding librarian.exe on the user's PATH for terminals and agents.

#define Name "Librarian"

[Setup]
AppId={{5B0B6C2E-7F0A-4E7B-9C61-4C1B9E2A7D11}
AppName={#Name}
AppVersion={#Version}
AppPublisher=Kamal
AppPublisherURL=https://github.com/Kamalnrf/librarian
DefaultDirName={localappdata}\Programs\{#Name}
DefaultGroupName={#Name}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesEnvironment=yes
OutputDir={#Out}
OutputBaseFilename=Librarian-windows-x64-setup
SetupIconFile=librarian.ico
UninstallDisplayIcon={app}\librarian-app.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Files]
Source: "{#Source}\librarian-app.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\librarian.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#Name}"; Filename: "{app}\librarian-app.exe"
Name: "{autodesktop}\{#Name}"; Filename: "{app}\librarian-app.exe"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "Add a desktop shortcut"; Flags: unchecked

[Registry]
; The install folder on the user's PATH, once, so `librarian` works in a new terminal.
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Check: NotOnPath(ExpandConstant('{app}'))

[Run]
Filename: "{app}\librarian-app.exe"; Description: "Open Librarian"; Flags: nowait postinstall skipifsilent

[Code]
function NotOnPath(Dir: string): Boolean;
var
  Path: string;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', Path) then
    Path := '';
  Result := Pos(';' + Uppercase(Dir) + ';', ';' + Uppercase(Path) + ';') = 0;
end;
