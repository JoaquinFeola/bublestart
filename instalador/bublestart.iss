; Instalador de bublestart. Se compila en GitHub Actions: ISCC /DVersion=1.2.3 instalador\bublestart.iss
; Instala solo para el usuario, así no pide permiso de administrador y se puede guardar la lista junto al .exe.

[Setup]
AppId={{7C1E0B52-6E0B-4B0B-9C55-2F1C9A3D8E41}
AppName=bublestart
AppVersion={#Version}
AppPublisher=JoaquinFeola
AppPublisherURL=https://github.com/JoaquinFeola/bublestart
DefaultDirName={localappdata}\Programs\bublestart
DisableProgramGroupPage=yes
DisableDirPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile=..\ui\bublestart.ico
UninstallDisplayIcon={app}\bublestart.exe
OutputDir=..\dist
OutputBaseFilename=bublestart-{#Version}-instalador
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[Tasks]
Name: "escritorio"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "..\target\release\bublestart.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\bublestart"; Filename: "{app}\bublestart.exe"
Name: "{autodesktop}\bublestart"; Filename: "{app}\bublestart.exe"; Tasks: escritorio

[Run]
Filename: "{app}\bublestart.exe"; Description: "{cm:LaunchProgram,bublestart}"; Flags: nowait postinstall skipifsilent
