; Установщик Arronax Colour (Inno Setup 6, для текущего пользователя, без прав администратора).
; Сборка из корня проекта: "C:\Users\User\AppData\Local\Programs\Inno Setup 6\ISCC.exe" installer\arronax-colour.iss
; Результат: publish\ArronaxColour-Setup-<версия>.exe

#define MyAppName "Arronax Colour"
#define MyAppExe "arronax-colour.exe"
#define MyAppVersion "0.24.0"
#define MyAppPublisher "Rusty Inc"
#define MyAppGroup "Rusty Inc"

[Setup]
AppId={{7E4B8D3A-6C21-4F6B-9E2A-3A5C1D9B7F50}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={localappdata}\Programs\ArronaxColour
DefaultGroupName={#MyAppGroup}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=..\publish
OutputBaseFilename=ArronaxColour-Setup-{#MyAppVersion}
SetupIconFile=..\assets\arronax-colour.ico
UninstallDisplayIcon={app}\{#MyAppExe}
UninstallDisplayName={#MyAppName}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
SetupLogging=yes
CloseApplications=yes
RestartApplications=no
ArchitecturesInstallIn64BitMode=x64compatible

[Languages]
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Создать ярлык на рабочем столе"; GroupDescription: "Дополнительно:"; Flags: unchecked

[Files]
Source: "..\publish\release\{#MyAppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assets\anatomy\*.json"; DestDir: "{app}\assets\anatomy"; Flags: ignoreversion recursesubdirs
Source: "..\assets\skull-search\models\*.obj"; DestDir: "{app}\assets\skull-search\models"; Flags: ignoreversion
Source: "..\assets\skull-search\LICENSE-x6ud-MIT.txt"; DestDir: "{app}\assets\skull-search"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExe}"; IconFilename: "{app}\{#MyAppExe}"
Name: "{group}\Удалить {#MyAppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExe}"; IconFilename: "{app}\{#MyAppExe}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExe}"; Description: "Запустить {#MyAppName}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\{#MyAppExe}"; Flags: nowait; Check: AutoRestartParam

[Code]
function AutoRestartParam: Boolean;
begin
  Result := ExpandConstant('{param:AUTORESTART|0}') = '1';
end;
